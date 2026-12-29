use crate::board::*;
use crate::search::*;
use crate::tt::TT;
use std::io::BufRead;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::Arc;
use std::thread::JoinHandle;

type NetRef = Option<Arc<crate::nnue::Net>>;
fn new_shared(mb: usize, net: NetRef) -> Arc<Shared> { Arc::new(Shared { net, tt: TT::new(mb), stop: AtomicBool::new(false), pondering: AtomicBool::new(false), nodes: AtomicU64::new(0) }) }

struct Engine { sh: Arc<Shared>, board: Board, keys: Vec<u64>, threads: usize, multipv: usize, overhead: u64,
    // Search state (histories) survives between moves of one game.
    workers: Option<JoinHandle<Vec<Searcher<'static>>>>, idle: Vec<Searcher<'static>>, hash_mb: usize, net: NetRef, use_nnue: bool, limit: bool, elo: i32, level: i32, seed: u64 }

impl Engine {
    fn wait(&mut self) { if let Some(h) = self.workers.take() { self.idle = h.join().expect("search thread"); } }
    fn rebuild(&mut self) { self.idle.clear(); self.sh = new_shared(self.hash_mb, if self.use_nnue { self.net.clone() } else { None }); }
    fn halt(&mut self) { self.sh.pondering.store(false, Relaxed); self.sh.stop.store(true, Relaxed); self.wait(); }
    fn reset(&mut self) { self.seed = crate::strength::new_seed(); self.halt(); self.idle.clear(); self.sh.tt.clear(); }
    fn position(&mut self, w: &[&str]) {
        let moves_at = w.iter().position(|&x| x == "moves").unwrap_or(w.len());
        let board = if w.get(1) == Some(&"fen") { Board::from_fen(&w[2..moves_at].join(" ")) } else { Some(Board::startpos()) };
        let Some(mut board) = board else { println!("info string Invalid FEN: {}", w[2..moves_at].join(" ")); return };
        let mut keys = Vec::new();
        for s in w.iter().skip(moves_at + 1) {
            let Some(m) = board.parse_move(s) else { println!("info string Invalid move: {s}"); break };
            keys.push(board.hash); board = board.make(m).unwrap();
        }
        self.board = board; self.keys = keys;
    }
    fn go(&mut self, w: &[&str]) {
        self.halt();
        let num = |k: &str| w.iter().position(|&x| x == k).and_then(|i| w.get(i + 1)).and_then(|v| v.parse::<i64>().ok());
        let mut lim = Limits::default();
        if let Some(d) = num("depth") { lim.depth = d as i32; }
        if let Some(n) = num("nodes") { lim.nodes = n as u64; }
        if let Some(t) = num("movetime") { lim.hard_ms = (t as u64).saturating_sub(self.overhead).max(1); }
        else if let Some(t) = num(if self.board.stm == 0 { "wtime" } else { "btime" }) {
            let inc = num(if self.board.stm == 0 { "winc" } else { "binc" }).unwrap_or(0).max(0) as u64;
            Searcher::clock(&mut lim, t.max(0) as u64, inc, num("movestogo").unwrap_or(25).max(1) as u64, self.overhead);
        }
        let infinite = w.contains(&"infinite");
        // InternalLevel (used for calibration) overrides UCI_Elo. Analysis (`go infinite`) stays full strength.
        let level = if self.level > 0 { self.level } else if self.limit { crate::strength::level_for(self.elo) } else { 0 };
        let mut threads = self.threads;
        if level > 0 && !infinite {
            let weak = crate::strength::weakness(level, self.seed);
            lim.nodes = lim.nodes.min(weak.nodes);
            lim.weak = Some(weak);
            threads = 1;
            self.sh.tt.clear();
            self.idle.clear();
        }
        self.sh.stop.store(false, Relaxed); self.sh.nodes.store(0, Relaxed);
        self.sh.pondering.store(w.contains(&"ponder") || infinite, Relaxed);
        // SAFETY: `sh` is only replaced after all searchers borrowing it have been joined and dropped.
        let sh: &'static Shared = unsafe { &*Arc::as_ptr(&self.sh) };
        // The GUI checks this line to confirm that the requested level was applied.
        let report = (self.limit && self.elo < 2500 && !infinite).then(|| format!("info string difficulty {} target {} pick Sampled", crate::strength::label(self.elo), self.elo));
        let mut ss = std::mem::take(&mut self.idle);
        ss.resize_with(threads, || Searcher::new(sh));
        let (board, keys, multipv) = (self.board, self.keys.clone(), self.multipv);
        self.workers = Some(std::thread::Builder::new().stack_size(16 << 20).spawn(move || {
            for (i, s) in ss.iter_mut().enumerate() {
                s.main = i == 0; s.verbose = i == 0; s.keys = keys.clone(); s.multipv = if i == 0 { multipv } else { 1 };
                s.lim = if i == 0 { lim.clone() } else { Limits::default() };
            }
            std::thread::scope(|scope| {
                let (first, rest) = ss.split_first_mut().unwrap();
                for s in rest { std::thread::Builder::new().stack_size(16 << 20).spawn_scoped(scope, move || { s.go(&board); }).unwrap(); }
                let r = first.go(&board);
                // `go infinite` and `go ponder` must not answer before stop or ponderhit.
                while sh.pondering.load(Relaxed) && !sh.stop.load(Relaxed) { std::thread::sleep(std::time::Duration::from_millis(1)); }
                sh.stop.store(true, Relaxed);
                if let Some(line) = report { println!("{line}"); }
                println!("bestmove {}", uci(r.0));
            });
            ss
        }).unwrap());
    }
}

pub fn run() {
    let mut e = Engine { limit: false, elo: 2500, level: 0, seed: crate::strength::new_seed(), net: None, use_nnue: false, sh: new_shared(64, None), board: Board::startpos(), keys: Vec::new(), threads: 1, multipv: 1, overhead: 10, workers: None, idle: Vec::new(), hash_mb: 64 };
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let w: Vec<&str> = line.split_whitespace().collect();
        let Some(&cmd) = w.first() else { continue };
        match cmd {
            "uci" => println!("id name Halberd 0.1\nid author built with Claude\noption name Hash type spin default 64 min 1 max 32768\noption name Threads type spin default 1 min 1 max 256\noption name MultiPV type spin default 1 min 1 max 16\noption name Move Overhead type spin default 10 min 0 max 5000\noption name Ponder type check default false\noption name UseNNUE type check default false\noption name UCI_LimitStrength type check default false\noption name UCI_Elo type spin default 2500 min 100 max 2500\noption name InternalLevel type spin default 0 min 0 max 3000\noption name EvalFile type string default <empty>\nuciok"),
            "isready" => println!("readyok"),
            "ucinewgame" => e.reset(),
            "position" => { e.halt(); e.position(&w) }
            "go" => e.go(&w),
            "stop" => e.halt(),
            "ponderhit" => e.sh.pondering.store(false, Relaxed),
            "setoption" => {
                let v = w.iter().position(|&x| x == "value").unwrap_or(w.len());
                if v < 2 || v + 1 >= w.len() { continue; }
                let name = w[2..v].join(" ").to_lowercase();
                e.halt();
                let value = w[v + 1..].join(" ");
                if name == "evalfile" {
                    match crate::nnue::Net::load(&value) { Ok(n) => { e.net = Some(Arc::new(n)); println!("info string NNUE loaded"); e.rebuild(); } Err(x) => println!("info string NNUE load failed: {x}") }
                    continue;
                }
                if name == "uci_limitstrength" { e.limit = value == "true"; continue; }
                if name == "usennue" { e.use_nnue = value == "true"; e.rebuild(); continue; }
                let Ok(n) = value.parse::<usize>() else { continue };
                match name.as_str() {
                    "uci_elo" => e.elo = n.clamp(100, 2500) as i32,
                    "internallevel" => e.level = n.min(3000) as i32,
                    "hash" => { e.hash_mb = n.clamp(1, 32768); e.rebuild(); }
                    "threads" => e.threads = n.clamp(1, 256),
                    "multipv" => e.multipv = n.clamp(1, 16),
                    "move overhead" => e.overhead = n as u64,
                    _ => {}
                }
            }
            "difficulties" => println!("difficulties {}", crate::strength::catalog_json()),
            "perft" => { let d = w.get(1).and_then(|x| x.parse().ok()).unwrap_or(1); let mut total = 0;
                for m in e.board.legal() { let n = e.board.make(m).map_or(0, |b| b.perft(u32::saturating_sub(d, 1))); total += n; println!("{}: {n}", uci(m)); }
                println!("Nodes searched: {total}"); }
            "eval" => println!("info string static eval {} (side to move, cp)", crate::eval::evaluate(&e.board)),
            "quit" => break,
            _ => println!("info string Unknown command: {cmd}"),
        }
    }
    // On end of input, let a bounded search finish.
    e.sh.pondering.store(false, Relaxed);
    e.wait();
}