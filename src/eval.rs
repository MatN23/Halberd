//! Tapered linear evaluation. Every term is (feature, count); weights are fitted by tools/tune.py.
use crate::board::*;
use crate::weights::W;

const MAT: usize = 0;            // 6
const PST: usize = 6;            // 384
const MOB: usize = 390;          // 4 pieces x 28
const PASSED: usize = 502;       // 8
const PASSED_FREE: usize = 510;  // 8
const PASSED_SAFE: usize = 518;  // 8
const PHALANX: usize = 526;      // 8
const DEFENDED: usize = 534;     // 8
const KING_OWN: usize = 542;     // 8
const KING_THEIR: usize = 550;   // 8
const ISOLATED: usize = 558; const DOUBLED: usize = 559; const BACKWARD: usize = 560;
const PAIR: usize = 561; const ROOK_OPEN: usize = 562; const ROOK_SEMI: usize = 563; const ROOK_7: usize = 564;
const OUTPOST_N: usize = 565; const OUTPOST_B: usize = 566; const THREAT_PAWN: usize = 567; const THREAT_MINOR: usize = 568;
const THREAT_ROOK: usize = 569; const HANGING: usize = 570; const SPACE: usize = 571; const TEMPO: usize = 572;
const SHELTER: usize = 573;      // 8
const STORM: usize = 581;        // 8
const RING: usize = 589;         // 5
const ATTACKERS: usize = 594;    // 8
const SAFECHECK: usize = 602;    // 5
const NOQUEEN: usize = 607; const OPENKING: usize = 608; const BAD_BISHOP: usize = 609; const TRAPPED: usize = 610;
pub const NF: usize = 611;

pub trait Sink { fn add(&mut self, idx: usize, n: i32); }
pub struct Score { pub mg: i32, pub eg: i32 }
impl Sink for Score { #[inline] fn add(&mut self, i: usize, n: i32) { self.mg += W[i].0 as i32 * n; self.eg += W[i].1 as i32 * n; } }
pub struct Trace(pub Vec<i32>);
impl Sink for Trace { fn add(&mut self, i: usize, n: i32) { self.0[i] += n; } }

fn pawn_att(c: usize, p: u64) -> u64 {
    if c == 0 { ((p & !FILE_A) << 7) | ((p & !FILE_H) << 9) } else { ((p & !FILE_A) >> 9) | ((p & !FILE_H) >> 7) }
}
fn front(c: usize, s: usize) -> u64 { let r = s / 8; if c == 0 { if r == 7 { 0 } else { !0u64 << (8 * (r + 1)) } } else { (1u64 << (8 * r)) - 1 } }
fn dist(a: usize, b: usize) -> usize { ((a / 8).abs_diff(b / 8)).max((a % 8).abs_diff(b % 8)) }

pub fn phase(b: &Board) -> i32 {
    ((b.pieces[N] | b.pieces[B]).count_ones() + 2 * b.pieces[R].count_ones() + 4 * b.pieces[Q].count_ones()).min(24) as i32
}

/// Adds White-minus-Black features into `s`.
pub fn features<S: Sink>(b: &Board, s: &mut S) {
    let t = t();
    let occ = b.occ();
    let pa = [pawn_att(0, b.bb(0, P)), pawn_att(1, b.bb(1, P))];
    let mut att = [[0u64; 6]; 2];
    let mut all = [pa[0], pa[1]];
    for c in 0..2 {
        let k = b.king_sq(c);
        att[c][P] = pa[c]; att[c][K] = t.king[k]; all[c] |= t.king[k];
    }
    let ring = [t.king[b.king_sq(0)] | 1u64 << b.king_sq(0), t.king[b.king_sq(1)] | 1u64 << b.king_sq(1)];
    for c in 0..2 {
        let sg: i32 = if c == 0 { 1 } else { -1 };
        let e = c ^ 1;
        let area = !(pa[e] | b.bb(c, K) | b.bb(c, P) & (if c == 0 { 0xffff00 } else { 0x00ffff0000000000 }));
        let mut attackers = 0;
        for p in 0..6 {
            let mut bb = b.bb(c, p);
            while bb != 0 {
                let sq = pop(&mut bb);
                let rel = if c == 0 { sq } else { sq ^ 56 };
                s.add(MAT + p, sg);
                s.add(PST + p * 64 + rel, sg);
                if p == P || p == K { continue; }
                let a = match p {
                    N => t.knight[sq],
                    B => bishop_att(sq, occ ^ b.bb(c, Q)),
                    R => rook_att(sq, occ ^ b.bb(c, Q) ^ b.bb(c, R)),
                    _ => bishop_att(sq, occ) | rook_att(sq, occ),
                };
                att[c][p] |= a; all[c] |= a;
                let mob = (a & area).count_ones();
                s.add(MOB + (p - 1) * 28 + mob as usize, sg);
                let hit = (a & ring[e]).count_ones();
                if hit > 0 { attackers += 1; s.add(RING + p - 1, sg * hit as i32); }
                if p == N || p == B {
                    let r = rel / 8;
                    let span = front(c, sq) & (((FILE_A << (sq % 8)) & !FILE_A) >> 1 | ((FILE_A << (sq % 8)) & !FILE_H) << 1);
                    if (3..=5).contains(&r) && pa[c] & (1u64 << sq) != 0 && span & b.bb(e, P) == 0 { s.add(if p == N { OUTPOST_N } else { OUTPOST_B }, sg); }
                }
                if p == B {
                    let col = if (sq / 8 + sq % 8) % 2 == 0 { 0xAA55AA55AA55AA55u64 } else { 0x55AA55AA55AA55AA };
                    s.add(BAD_BISHOP, sg * (b.bb(c, P) & col).count_ones() as i32);
                }
                if p == R {
                    let file = FILE_A << (sq % 8);
                    if file & b.bb(c, P) == 0 { s.add(if file & b.bb(e, P) == 0 { ROOK_OPEN } else { ROOK_SEMI }, sg); }
                    else if mob <= 3 { s.add(TRAPPED, sg); }
                    if rel / 8 == 6 { s.add(ROOK_7, sg); }
                }
            }
        }
        if attackers > 0 { s.add(ATTACKERS + (attackers as usize).min(7), sg); if b.bb(c, Q) == 0 { s.add(NOQUEEN, sg); } }
        if b.bb(c, B).count_ones() >= 2 { s.add(PAIR, sg); }
    }
    for c in 0..2 {
        let sg: i32 = if c == 0 { 1 } else { -1 };
        let e = c ^ 1;
        let ours = b.bb(c, P);
        let theirs = b.bb(e, P);
        let ksq = b.king_sq(c);
        let eksq = b.king_sq(e);
        let up: i32 = if c == 0 { 8 } else { -8 };
        let mut bb = ours;
        while bb != 0 {
            let sq = pop(&mut bb);
            let r = if c == 0 { sq / 8 } else { 7 - sq / 8 };
            let file = FILE_A << (sq % 8);
            let adj = ((file & !FILE_A) >> 1) | ((file & !FILE_H) << 1);
            let stop = (sq as i32 + up) as usize;
            let rank = 0xffu64 << (sq / 8 * 8);
            if adj & ours == 0 { s.add(ISOLATED, sg); }
            else if adj & ours & !front(c, sq) == 0 && pa[e] & (1u64 << stop) != 0 { s.add(BACKWARD, sg); }
            if file & front(c, sq) & ours != 0 { s.add(DOUBLED, sg); }
            if adj & rank & ours != 0 { s.add(PHALANX + r, sg); }
            if pa[c] & (1u64 << sq) != 0 { s.add(DEFENDED + r, sg); }
            if (file | adj) & front(c, sq) & theirs == 0 && file & front(c, sq) & ours == 0 {
                s.add(PASSED + r, sg);
                if occ & (1u64 << stop) == 0 {
                    s.add(PASSED_FREE + r, sg);
                    if all[e] & (1u64 << stop) == 0 { s.add(PASSED_SAFE + r, sg); }
                }
                if r >= 3 { s.add(KING_OWN + dist(ksq, stop), sg); s.add(KING_THEIR + dist(eksq, stop), sg); }
            }
        }
        // Pawn shelter and storm on the three files around our king.
        let kf = (ksq % 8).clamp(1, 6);
        for f in kf - 1..=kf + 1 {
            let file = FILE_A << f;
            let near = |pawns: u64| -> usize {
                let x = pawns & file & (front(c, ksq) | 0xffu64 << (ksq / 8 * 8));
                if x == 0 { return 0; }
                let sq = if c == 0 { x.trailing_zeros() as usize } else { 63 - x.leading_zeros() as usize };
                (sq / 8).abs_diff(ksq / 8).min(6) + 1
            };
            s.add(SHELTER + near(ours), sg);
            s.add(STORM + near(theirs), sg);
            if file & ours == 0 { s.add(OPENKING, sg); }
        }
        // Threats made by side c.
        let their_minors = b.bb(e, N) | b.bb(e, B);
        let their_big = b.bb(e, R) | b.bb(e, Q);
        s.add(THREAT_PAWN, sg * (pa[c] & (their_minors | their_big)).count_ones() as i32);
        s.add(THREAT_MINOR, sg * ((att[c][N] | att[c][B]) & their_big).count_ones() as i32);
        s.add(THREAT_ROOK, sg * (att[c][R] & b.bb(e, Q)).count_ones() as i32);
        s.add(HANGING, sg * (all[c] & !all[e] & b.colors[e] & !b.pieces[K]).count_ones() as i32);
        // Safe checks available to side c.
        let safe = !all[e] & !b.colors[c];
        let ba = bishop_att(eksq, occ);
        let ra = rook_att(eksq, occ);
        for (i, mask) in [t.knight[eksq] & att[c][N], ba & att[c][B], ra & att[c][R], (ba | ra) & att[c][Q]].iter().enumerate() {
            if mask & safe != 0 { s.add(SAFECHECK + i, sg); }
        }
        let zone = if c == 0 { 0x000000003c3c3c00u64 } else { 0x003c3c3c00000000 };
        if phase(b) >= 12 { s.add(SPACE, sg * (zone & !b.bb(c, P) & !pa[e]).count_ones() as i32); }
    }
    s.add(TEMPO, if b.stm == 0 { 1 } else { -1 });
}

/// Static evaluation in centipawns from the side to move's point of view.
pub fn evaluate(b: &Board) -> i32 {
    let mut s = Score { mg: 0, eg: 0 };
    features(b, &mut s);
    let ph = phase(b);
    let mut eg = s.eg;
    // Scale down endgames the stronger side will struggle to convert.
    let strong = if eg >= 0 { 0 } else { 1 };
    if b.bb(strong, P) == 0 {
        let npm = |c: usize| 3 * (b.bb(c, N) | b.bb(c, B)).count_ones() as i32 + 5 * b.bb(c, R).count_ones() as i32 + 9 * b.bb(c, Q).count_ones() as i32;
        if npm(strong) - npm(strong ^ 1) < 4 { eg /= 8; }
    } else if ph == 2 && b.pieces[B].count_ones() == 2 && b.bb(0, B).count_ones() == 1 {
        let dark = 0xAA55AA55AA55AA55u64;
        if (b.bb(0, B) & dark != 0) != (b.bb(1, B) & dark != 0) { eg /= 2; }
    }
    let v = (s.mg * ph + eg * (24 - ph)) / 24;
    let v = v * (200 - b.half.min(100) as i32) / 200;
    if b.stm == 0 { v } else { -v }
}
