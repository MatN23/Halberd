//! Principal variation search with the usual selective-search machinery. Lazy SMP via shared TT.
use crate::board::*;
use crate::eval::evaluate;
use crate::see::{see_ge, VAL};
use crate::tt::*;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::Instant;

pub const INF: i32 = 32000; pub const MATE: i32 = 31000; pub const MATE_BOUND: i32 = 30000;
const MAX_PLY: usize = 128;

pub struct Shared { pub net: Option<std::sync::Arc<crate::nnue::Net>>, pub tt: TT, pub stop: AtomicBool, pub pondering: AtomicBool, pub nodes: AtomicU64 }
#[derive(Clone)]
pub struct Limits { pub weak: Option<crate::strength::Weakness>, pub depth: i32, pub nodes: u64, pub soft_ms: u64, pub hard_ms: u64 }
impl Default for Limits { fn default() -> Self { Limits { weak: None, depth: 120, nodes: u64::MAX, soft_ms: u64::MAX, hard_ms: u64::MAX } } }

type ContTable = Vec<[i16; 768]>; // [prev piece*64+to][piece*64+to]

pub struct Searcher<'a> {
    pub sh: &'a Shared, pub lim: Limits, pub main: bool, pub multipv: usize, pub verbose: bool,
    nn: crate::nnue::Cache, start: Instant, nodes: u64, seldepth: usize, stopped: bool, completed: i32,
    history: Vec<i16>, cap_hist: Vec<i16>, cont: ContTable, counter: Vec<Move>, corr: Vec<i32>,
    killers: [[Move; 2]; MAX_PLY + 4], evals: [i32; MAX_PLY + 4], stack: [usize; MAX_PLY + 4],
    pub keys: Vec<u64>, root_excluded: Vec<Move>, pv: Vec<Vec<Move>>, lmr: [[i32; 64]; 64],
}
fn bonus(h: &mut i16, b: i32) { let v = *h as i32; *h = (v + b - v * b.abs() / 16384) as i16; }
const NOPREV: usize = 768;

impl<'a> Searcher<'a> {
    pub fn new(sh: &'a Shared) -> Self {
        let mut lmr = [[0; 64]; 64];
        for d in 1..64 { for m in 1..64 { lmr[d][m] = (0.8 + (d as f64).ln() * (m as f64).ln() / 2.35) as i32; } }
        Searcher { sh, lim: Limits::default(), main: true, multipv: 1, verbose: false, nn: Default::default(), start: Instant::now(), nodes: 0, seldepth: 0, stopped: false, completed: 0,
            history: vec![0; 2 * 4096], cap_hist: vec![0; 768 * 6], cont: vec![[0; 768]; 769], counter: vec![0; 769], corr: vec![0; 2 * 16384],
            killers: [[0; 2]; MAX_PLY + 4], evals: [0; MAX_PLY + 4], stack: [NOPREV; MAX_PLY + 4],
            keys: Vec::new(), root_excluded: Vec::new(), pv: vec![Vec::new(); MAX_PLY + 4], lmr }
    }
    fn check_stop(&mut self) {
        if self.sh.stop.load(Relaxed) { self.stopped = true; }
        if self.nodes & 1023 == 0 {
            self.sh.nodes.fetch_add(1024, Relaxed);
            if !self.sh.pondering.load(Relaxed) && self.start.elapsed().as_millis() as u64 >= self.lim.hard_ms { self.stopped = true; self.sh.stop.store(true, Relaxed); }
        }
        // A node budget never cuts off the first iteration, or the move would be unsearched.
        if self.nodes >= self.lim.nodes && self.completed > 0 { self.stopped = true; }
    }
    fn repetition(&self, b: &Board) -> bool {
        // keys holds every earlier position; only same-side positions since the last irreversible move can match.
        self.keys.iter().rev().take(b.half as usize).skip(1).step_by(2).any(|&k| k == b.hash)
    }
    fn pawn_key(b: &Board) -> usize {
        let h = b.bb(0, P).wrapping_mul(0x9E3779B97F4A7C15) ^ b.bb(1, P).wrapping_mul(0xC2B2AE3D27D4EB4F);
        b.stm * 16384 + (h >> 50) as usize
    }
    /// Network if one is selected, otherwise the classical evaluation.
    fn eval(&mut self, b: &Board) -> i32 {
        let v = match &self.sh.net { Some(n) => n.evaluate(&mut self.nn, b).clamp(-20000, 20000), None => evaluate(b) };
        v + self.lim.weak.map_or(0, |w| crate::strength::noise(&w, b.hash))
    }
    fn static_eval(&self, b: &Board, raw: i32) -> i32 { (raw + self.corr[Self::pawn_key(b)] / 256).clamp(-MATE_BOUND + 1, MATE_BOUND - 1) }

    fn quiet_score(&self, b: &Board, m: Move, ply: usize) -> i32 {
        let pt = b.mail[from(m)] as usize * 64 + to(m);
        let mut s = self.history[b.stm * 4096 + (m & 4095) as usize] as i32;
        for back in [1, 2] { if ply >= back { s += self.cont[self.stack[ply - back]][pt] as i32; } }
        s
    }
    fn score_moves(&self, b: &Board, l: &MoveList, tt: Move, ply: usize) -> [i32; 256] {
        let mut sc = [0i32; 256];
        let cm = if ply > 0 { self.counter[self.stack[ply - 1]] } else { 0 };
        for i in 0..l.n {
            let m = l.m[i];
            sc[i] = if m == tt { 1 << 30 }
            else if is_capture(m) || is_promo(m) {
                let victim = if flag(m) == EP { P } else if is_capture(m) { b.mail[to(m)] as usize % 6 } else { 5 };
                let v = if victim == 5 { 0 } else { VAL[victim] };
                let h = self.cap_hist[(b.mail[from(m)] as usize * 64 + to(m)) * 6 + victim] as i32;
                let good = see_ge(b, m, -h / 50) && (!is_promo(m) || promo_piece(m) == Q);
                (if good { 1 << 24 } else { -(1 << 24) }) + v * 16 + h
            }
            else if m == self.killers[ply][0] { 1 << 22 } else if m == self.killers[ply][1] { (1 << 22) - 1 }
            else if m == cm { (1 << 22) - 2 }
            else { self.quiet_score(b, m, ply) };
        }
        sc
    }
    fn pick(l: &mut MoveList, sc: &mut [i32; 256], i: usize) -> Move {
        let mut best = i;
        for j in i + 1..l.n { if sc[j] > sc[best] { best = j; } }
        l.m.swap(i, best); sc.swap(i, best); l.m[i]
    }

    fn qsearch(&mut self, b: &Board, mut alpha: i32, beta: i32, ply: usize) -> i32 {
        self.nodes += 1; self.check_stop();
        if self.stopped { return 0; }
        self.seldepth = self.seldepth.max(ply);
        if b.insufficient() || b.half >= 100 { return 0; }
        let tte = self.sh.tt.probe(b.hash);
        if let Some(e) = tte {
            let s = from_tt(e.score, ply);
            if e.bound == EXACT || (e.bound == LOWER && s >= beta) || (e.bound == UPPER && s <= alpha) { return s; }
        }
        let check = b.in_check();
        if ply >= MAX_PLY { return self.eval(b); }
        let (mut best, raw) = if check { (-INF, 0) } else {
            let raw = match tte { Some(e) => e.eval, None => self.eval(b) };
            (self.static_eval(b, raw), raw)
        };
        if best >= beta { return best; }
        alpha = alpha.max(best);
        let stand = best;
        let mut l = MoveList::new(); b.gen(&mut l, !check);
        let mut sc = self.score_moves(b, &l, tte.map_or(0, |e| e.mv), ply);
        let mut bm = 0;
        let mut legal = 0;
        for i in 0..l.n {
            let m = Self::pick(&mut l, &mut sc, i);
            if !check {
                if !see_ge(b, m, 0) { continue; }
                if !is_promo(m) && flag(m) != EP && stand + VAL[b.mail[to(m)] as usize % 6] + 180 <= alpha { continue; }
            }
            let Some(nb) = b.make(m) else { continue };
            legal += 1;
            self.stack[ply] = b.mail[from(m)] as usize * 64 + to(m);
            let s = -self.qsearch(&nb, -beta, -alpha, ply + 1);
            if self.stopped { return 0; }
            if s > best { best = s; if s > alpha { alpha = s; bm = m; if s >= beta { break; } } }
        }
        if check && legal == 0 { return -MATE + ply as i32; }
        self.sh.tt.store(b.hash, bm, to_tt(best, ply), raw, 0, if best >= beta { LOWER } else { UPPER });
        best
    }

    fn negamax(&mut self, b: &Board, mut depth: i32, mut alpha: i32, mut beta: i32, ply: usize, cut: bool, excluded: Move) -> i32 {
        let root = ply == 0;
        let pv_node = beta - alpha > 1;
        self.pv[ply].clear();
        let check = b.in_check();
        if check { depth += 1; }
        if depth <= 0 { return self.qsearch(b, alpha, beta, ply); }
        self.nodes += 1; self.check_stop();
        if self.stopped { return 0; }
        if !root {
            if b.insufficient() || self.repetition(b) { return 0; }
            if b.half >= 100 && (!check || !b.legal().is_empty()) { return 0; }
            if ply >= MAX_PLY - 1 { return self.eval(b); }
            alpha = alpha.max(-MATE + ply as i32);
            beta = beta.min(MATE - ply as i32 - 1);
            if alpha >= beta { return alpha; }
        }
        let tte = if excluded == 0 { self.sh.tt.probe(b.hash) } else { None };
        let tt_move = tte.map_or(0, |e| e.mv);
        let tt_score = tte.map_or(0, |e| from_tt(e.score, ply));
        if let Some(e) = tte {
            if !pv_node && e.depth >= depth && b.half < 90
                && (e.bound == EXACT || (e.bound == LOWER && tt_score >= beta) || (e.bound == UPPER && tt_score <= alpha)) { return tt_score; }
        }
        let raw = if check { 0 } else { match tte { Some(e) => e.eval, None => self.eval(b) } };
        let se = if check { -INF } else { self.static_eval(b, raw) };
        // A TT score that bounds the static eval is a better estimate of the position.
        let est = match tte { Some(e) if !check && (e.bound == EXACT || (e.bound == LOWER && tt_score > se) || (e.bound == UPPER && tt_score < se)) => tt_score, _ => se };
        self.evals[ply] = se;
        let improving = !check && ply >= 2 && se > self.evals[ply - 2];
        self.killers[ply + 1] = [0; 2];

        if !pv_node && !check && excluded == 0 && beta.abs() < MATE_BOUND {
            if depth <= 8 && est - 80 * (depth - improving as i32) >= beta { return est; }
            if depth <= 3 && est + 250 * depth < alpha {
                let s = self.qsearch(b, alpha, alpha + 1, ply);
                if s <= alpha { return s; }
            }
            let pieces = b.colors[b.stm] & !(b.pieces[P] | b.pieces[K]);
            if depth >= 3 && est >= beta && se >= beta - 20 * depth + 150 && pieces != 0 && ply > 0 && self.stack[ply - 1] != NOPREV {
                let r = 4 + depth / 4 + ((est - beta) / 200).min(3);
                self.stack[ply] = NOPREV;
                self.keys.push(b.hash);
                let s = -self.negamax(&b.make_null(), depth - r, -beta, -beta + 1, ply + 1, !cut, 0);
                self.keys.pop();
                if self.stopped { return 0; }
                if s >= beta { return if s >= MATE_BOUND { beta } else { s }; }
            }
        }
        // Internal iterative reduction: without a TT move the node is cheap to revisit later.
        if depth >= 4 && tt_move == 0 && (pv_node || cut) { depth -= 1; }

        let mut l = MoveList::new(); b.gen(&mut l, false);
        let mut sc = self.score_moves(b, &l, tt_move, ply);
        let (mut best, mut bm, mut legal, old_alpha) = (-INF, 0 as Move, 0, alpha);
        let mut quiets: Vec<Move> = Vec::new();
        let mut caps: Vec<Move> = Vec::new();
        for i in 0..l.n {
            let m = Self::pick(&mut l, &mut sc, i);
            if m == excluded || (root && self.root_excluded.contains(&m)) { continue; }
            let quiet = !is_capture(m) && !is_promo(m);
            let hist = if quiet { self.quiet_score(b, m, ply) } else { 0 };
            if !root && best > -MATE_BOUND {
                if quiet {
                    if !pv_node && !check && depth <= 8 && legal as i32 >= (3 + depth * depth) / (2 - improving as i32) { continue; }
                    let lmr_d = (depth - self.lmr[depth.min(63) as usize][(legal as usize).min(63)]).max(0);
                    if !check && lmr_d <= 8 && se + 120 + 100 * lmr_d <= alpha && hist < 8000 { continue; }
                    if depth <= 8 && !see_ge(b, m, -60 * depth) { continue; }
                } else if depth <= 6 && !see_ge(b, m, -100 * depth) { continue; }
            }
            // Singular extension: is the TT move much better than every alternative?
            let mut ext = 0;
            if !root && depth >= 7 && m == tt_move && excluded == 0 && (ply as i32) < 2 * depth + 20 {
                if let Some(e) = tte {
                    if e.depth >= depth - 3 && e.bound & LOWER != 0 && tt_score.abs() < MATE_BOUND {
                        let sb = tt_score - 2 * depth;
                        let s = self.negamax(b, (depth - 1) / 2, sb - 1, sb, ply, cut, m);
                        if s < sb { ext = 1; } else if sb >= beta { return sb; } else if tt_score >= beta { ext = -1; }
                    }
                }
            }
            let Some(nb) = b.make(m) else { continue };
            legal += 1;
            self.stack[ply] = b.mail[from(m)] as usize * 64 + to(m);
            self.keys.push(b.hash);
            let nd = depth - 1 + ext;
            let mut s;
            if legal == 1 {
                s = -self.negamax(&nb, nd, -beta, -alpha, ply + 1, !pv_node && !cut, 0);
            } else {
                let mut r = 0;
                if depth >= 3 && legal > 1 + pv_node as usize * 2 && (quiet || sc[i] < 0) {
                    r = self.lmr[depth.min(63) as usize][legal.min(63)];
                    r += cut as i32 + (!improving) as i32 - pv_node as i32 - nb.in_check() as i32;
                    if quiet { r -= (hist / 8192).clamp(-2, 2); if m == self.killers[ply][0] || m == self.killers[ply][1] { r -= 1; } }
                    r = r.clamp(0, (nd - 1).max(0));
                }
                s = -self.negamax(&nb, nd - r, -alpha - 1, -alpha, ply + 1, true, 0);
                if s > alpha && r > 0 { s = -self.negamax(&nb, nd, -alpha - 1, -alpha, ply + 1, !cut, 0); }
                if s > alpha && pv_node { s = -self.negamax(&nb, nd, -beta, -alpha, ply + 1, false, 0); }
            }
            self.keys.pop();
            if self.stopped { return 0; }
            if s > best {
                best = s;
                if s > alpha {
                    bm = m; alpha = s;
                    if pv_node { let tail = std::mem::take(&mut self.pv[ply + 1]); self.pv[ply] = std::iter::once(m).chain(tail.iter().copied()).collect(); self.pv[ply + 1] = tail; }
                    if s >= beta { break; }
                }
            }
            if quiet { quiets.push(m); } else { caps.push(m); }
        }
        if legal == 0 { return if excluded != 0 { alpha } else if check { -MATE + ply as i32 } else { 0 }; }

        if best >= beta {
            let bn = (170 * depth - 100).min(1800);
            let cidx = |m: Move| (b.mail[from(m)] as usize * 64 + to(m)) * 6 + if flag(m) == EP { P } else if is_capture(m) { b.mail[to(m)] as usize % 6 } else { 5 };
            if !is_capture(bm) && !is_promo(bm) {
                if self.killers[ply][0] != bm { self.killers[ply][1] = self.killers[ply][0]; self.killers[ply][0] = bm; }
                if ply > 0 { self.counter[self.stack[ply - 1]] = bm; }
                for &m in quiets.iter().chain(std::iter::once(&bm)) {
                    let v = if m == bm { bn } else { -bn };
                    let pt = b.mail[from(m)] as usize * 64 + to(m);
                    bonus(&mut self.history[b.stm * 4096 + (m & 4095) as usize], v);
                    for back in [1, 2] { if ply >= back { let p = self.stack[ply - back]; bonus(&mut self.cont[p][pt], v); } }
                }
            } else { let i = cidx(bm); bonus(&mut self.cap_hist[i], bn); }
            for &m in &caps { if m != bm { let i = cidx(m); bonus(&mut self.cap_hist[i], -bn); } }
        }
        if excluded == 0 {
            let bound = if best >= beta { LOWER } else if best > old_alpha { EXACT } else { UPPER };
            // Correction history: remember how far the static eval was off for this pawn structure.
            if !check && (bm == 0 || !is_capture(bm)) && !(bound == LOWER && best <= se) && !(bound == UPPER && best >= se) && best.abs() < MATE_BOUND {
                let w = (depth + 1).min(16);
                let k = Self::pawn_key(b);
                self.corr[k] = ((self.corr[k] * (256 - w) + (best - se).clamp(-200, 200) * 256 * w) / 256).clamp(-96 * 256, 96 * 256);
            }
            if !(root && !self.root_excluded.is_empty()) { self.sh.tt.store(b.hash, bm, to_tt(best, ply), raw, depth, bound); }
        }
        best
    }

    /// Time budget from a game clock, shared by UCI and the Lichess bot.
    pub fn clock(lim: &mut Limits, time_ms: u64, inc_ms: u64, moves_to_go: u64, overhead_ms: u64) {
        let avail = time_ms.saturating_sub(overhead_ms).max(1);
        lim.soft_ms = (avail / moves_to_go.clamp(1, 40) + inc_ms * 3 / 4).min(avail * 6 / 10).max(1);
        lim.hard_ms = (lim.soft_ms * 4).min(avail * 7 / 10).max(1);
    }

    /// Iterative deepening with aspiration windows. Returns (best move, ponder move, score, depth).
    pub fn nodes(&self) -> u64 { self.nodes }
    pub fn go(&mut self, root: &Board) -> (Move, Move, i32, i32) {
        self.start = Instant::now(); self.nodes = 0; self.stopped = false; self.seldepth = 0; self.completed = 0;
        let legal = root.legal();
        if legal.is_empty() { return (0, 0, 0, 0); }
        let mut result = (legal[0], 0, 0, 0);
        let lines = self.multipv.min(legal.len()).max(1);
        let mut prev = vec![0; lines];
        let mut stable = 0;
        for depth in 1..=self.lim.depth.min(120) {
            self.root_excluded.clear();
            for line in 0..lines {
                let mut delta = 18;
                let (mut a, mut bt) = if depth >= 5 { (prev[line] - delta, prev[line] + delta) } else { (-INF, INF) };
                let score = loop {
                    let s = self.negamax(root, depth, a.max(-INF), bt.min(INF), 0, false, 0);
                    if self.stopped { break s; }
                    if s <= a { bt = (a + bt) / 2; a = s - delta; }
                    else if s >= bt { bt = s + delta; }
                    else { break s; }
                    delta += delta / 2;
                };
                if self.stopped || self.pv[0].is_empty() { break; }
                prev[line] = score;
                let m = self.pv[0][0];
                if line == 0 {
                    stable = if m == result.0 { stable + 1 } else { 0 };
                    result = (m, self.pv[0].get(1).copied().unwrap_or(0), score, depth);
                }
                self.root_excluded.push(m);
                if self.verbose {
                    let t = self.start.elapsed().as_millis() as u64;
                    let n = self.sh.nodes.load(Relaxed).max(self.nodes);
                    let sc = if score.abs() >= MATE_BOUND { format!("mate {}", if score > 0 { (MATE - score + 1) / 2 } else { -(MATE + score + 1) / 2 }) } else { format!("cp {score}") };
                    // Same layout as Gossan. `multipv` appears only when more than one line was asked for.
                    let line_no = if self.multipv > 1 { format!(" multipv {}", line + 1) } else { String::new() };
                    println!("info depth {depth}{line_no} score {sc} nodes {n} nps {} time {t} pv {}",
                        n * 1000 / t.max(1), self.pv[0].iter().take(10).map(|&m| uci(m)).collect::<Vec<_>>().join(" "));
                }
            }
            if self.stopped { break; }
            self.completed = depth;
            // Like Gossan, stop once a mate we deliver has been searched to its full length (timed searches only).
            if lines == 1 && self.lim.hard_ms != u64::MAX && !self.sh.pondering.load(Relaxed) && result.2 >= MATE_BOUND && depth >= MATE - result.2 { break; }
            if self.nodes >= self.lim.nodes { break; }
            if self.main && !self.sh.pondering.load(Relaxed) && self.lim.soft_ms != u64::MAX {
                let scale = if legal.len() == 1 { 0.1 } else { 1.4 - 0.1 * (stable.min(8) as f64) };
                if self.start.elapsed().as_millis() as f64 >= self.lim.soft_ms as f64 * scale { break; }
            }
        }
        result
    }
}
fn to_tt(s: i32, ply: usize) -> i32 { if s >= MATE_BOUND { s + ply as i32 } else if s <= -MATE_BOUND { s - ply as i32 } else { s } }
fn from_tt(s: i32, ply: usize) -> i32 { if s >= MATE_BOUND { s - ply as i32 } else if s <= -MATE_BOUND { s + ply as i32 } else { s } }