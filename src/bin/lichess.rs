//! Lichess bot. Settings are environment variables; see README "Lichess".
use halberd::board::*;
use halberd::search::*;
use halberd::tt::TT;
use serde_json::Value;
use std::io::{BufRead, BufReader};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn env(k: &str) -> Option<String> { std::env::var(k).ok().filter(|v| !v.trim().is_empty()) }
fn num(k: &str, d: u64) -> u64 { env(k).and_then(|v| v.parse().ok()).unwrap_or(d) }

struct Api { base: String, auth: String, agent: ureq::Agent }
impl Api {
    fn stream(&self, path: &str) -> Result<Box<dyn BufRead>, String> {
        let r = self.agent.get(&format!("{}{path}", self.base)).set("Authorization", &self.auth).call().map_err(|e| e.to_string())?;
        Ok(Box::new(BufReader::new(r.into_reader())))
    }
    /// POST with the back-off Lichess asks for after HTTP 429.
    fn post(&self, path: &str, form: &[(&str, &str)]) -> Result<(), String> {
        for attempt in 0..4 {
            let req = self.agent.post(&format!("{}{path}", self.base)).set("Authorization", &self.auth).timeout(Duration::from_secs(20));
            match if form.is_empty() { req.call() } else { req.send_form(form) } {
                Ok(_) => return Ok(()),
                Err(ureq::Error::Status(429, _)) => std::thread::sleep(Duration::from_secs(60)),
                Err(ureq::Error::Status(c, r)) => return Err(format!("HTTP {c}: {}", r.into_string().unwrap_or_default())),
                Err(e) if attempt == 3 => return Err(e.to_string()),
                Err(_) => std::thread::sleep(Duration::from_secs(1 << attempt)),
            }
        }
        Err("rate limited".into())
    }
}

/// Returns (move, score, nodes, time budget in ms).
fn think(sh: &Shared, board: &Board, keys: Vec<u64>, time_ms: u64, inc_ms: u64, seed: u64) -> (Move, i32, u64, u64) {
    let mut lim = Limits::default();
    match num("MOVE_TIME_MS", 0) {
        0 => Searcher::clock(&mut lim, time_ms, inc_ms, 25, num("MOVE_OVERHEAD_MS", 500)),
        // Fixed think time, but never more than a third of what is left.
        t => lim.hard_ms = t.min(time_ms / 3).max(20),
    }
    let mut threads = num("THREADS", 1).max(1);
    if let Some(elo) = env("ELO").and_then(|v| v.parse().ok()) {
        let w = halberd::strength::weakness(halberd::strength::level_for(elo), seed);
        lim.nodes = w.nodes; lim.weak = Some(w); threads = 1; sh.tt.clear();
    }
    sh.stop.store(false, Relaxed); sh.nodes.store(0, Relaxed);
    std::thread::scope(|scope| {
        for _ in 1..threads {
            let k = keys.clone();
            std::thread::Builder::new().stack_size(16 << 20).spawn_scoped(scope, move || { let mut s = Searcher::new(sh); s.main = false; s.keys = k; s.go(board); }).unwrap();
        }
        let budget = if lim.soft_ms != u64::MAX { lim.soft_ms } else if lim.hard_ms != u64::MAX { lim.hard_ms } else { 0 };
        let mut s = Searcher::new(sh); s.keys = keys.clone(); s.lim = lim; s.verbose = true;
        let r = s.go(board);
        sh.stop.store(true, Relaxed);
        (r.0, r.2, sh.nodes.load(Relaxed).max(s.nodes()), budget)
    })
}

/// Adds a finished game to (wins, draws, losses) from the bot's side.
fn record(score: &Mutex<(u32, u32, u32)>, white: bool, status: &str, winner: Option<&str>) {
    let mut s = score.lock().unwrap();
    match winner {
        Some(w) if (w == "white") == white => s.0 += 1,
        Some(_) => s.2 += 1,
        None if matches!(status, "draw" | "stalemate" | "outoftime") => s.1 += 1,
        None => return, // aborted games are not counted
    }
}
fn percent((w, d, l): (u32, u32, u32)) -> f64 { 100.0 * (w as f64 + 0.5 * d as f64) / (w + d + l).max(1) as f64 }

fn play(api: &Api, me: &str, id: &str, net: Option<Arc<halberd::nnue::Net>>, score: &Mutex<(u32, u32, u32)>) {
    let sh = Shared { net, tt: TT::new(num("HASH", 128) as usize), stop: AtomicBool::new(false), pondering: AtomicBool::new(false), nodes: AtomicU64::new(0) };
    let seed = halberd::strength::new_seed();
    let (mut white, mut start, mut sent) = (true, Board::startpos(), usize::MAX);
    for _reconnect in 0..20 {
        let Ok(stream) = api.stream(&format!("/api/bot/game/stream/{id}")) else { std::thread::sleep(Duration::from_secs(2)); continue };
        for line in stream.lines().map_while(Result::ok) {
            let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
            let state = match v["type"].as_str() {
                Some("gameFull") => {
                    white = v["white"]["id"].as_str() == Some(me);
                    let name = |c: &str| v[c]["name"].as_str().unwrap_or("?").to_string();
                    println!("[{id}] playing as {} | white: {} ({}) | black: {} ({})", if white { "WHITE" } else { "BLACK" }, name("white"), v["white"]["rating"], name("black"), v["black"]["rating"]);
                    if let Some(f) = v["initialFen"].as_str().filter(|&f| f != "startpos") { match Board::from_fen(f) { Some(b) => start = b, None => return } }
                    &v["state"]
                }
                Some("gameState") => &v,
                _ => continue,
            };
            if !matches!(state["status"].as_str(), Some("started") | Some("created")) { println!("[{id}] game finished: {}{}", state["status"].as_str().unwrap_or("?"), state["winner"].as_str().map(|w| format!(", winner {w}")).unwrap_or_default());
                record(score, white, state["status"].as_str().unwrap_or(""), state["winner"].as_str());
                return; }
            let (mut board, mut keys, mut n) = (start, Vec::new(), 0);
            for s in state["moves"].as_str().unwrap_or("").split_whitespace() {
                let Some(m) = board.parse_move(s) else { eprintln!("[{id}] cannot parse move {s}"); return };
                keys.push(board.hash); board = board.make(m).unwrap(); n += 1;
            }
            if (board.stm == 0) != white || n == sent || board.legal().is_empty() { continue; }
            let (t, i) = if white { ("wtime", "winc") } else { ("btime", "binc") };
            let clock = state[t].as_u64().unwrap_or(60_000);
            let began = std::time::Instant::now();
            let (m, score, nodes, budget) = think(&sh, &board, keys, clock, state[i].as_u64().unwrap_or(0), seed);
            let secs = began.elapsed().as_secs_f64();
            println!("[{id}] ply {:>3}: {:<6} score {:>+6}cp | {nodes} nodes | {secs:.2}s (budget {budget}ms) | {:.2} Mnps | clock {:.1}s",
                n + 1, uci(m), score, nodes as f64 / secs.max(1e-6) / 1e6, clock as f64 / 1000.0);
            match api.post(&format!("/api/bot/game/{id}/move/{}", uci(m)), &[]) { Ok(()) => sent = n, Err(e) => eprintln!("[{id}] move {} rejected: {e}", uci(m)) }
        }
    }
}

fn main() {
    let token = env("LICHESS_TOKEN").expect("set LICHESS_TOKEN (a BOT account token with bot:play and challenge:write)");
    let agent = ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(10)).timeout_read(Duration::from_secs(90)).build();
    let api = Arc::new(Api { base: env("LICHESS_URL").unwrap_or_else(|| "https://lichess.org".into()), auth: format!("Bearer {}", token.trim()), agent });
    let mut body = String::new();
    api.stream("/api/account").and_then(|mut r| r.read_to_string(&mut body).map_err(|e| e.to_string())).expect("cannot read account (bad token?)");
    let account: Value = serde_json::from_str(&body).expect("bad account reply");
    let me = account["id"].as_str().expect("no account id").to_string();
    assert!(account["title"].as_str() == Some("BOT"), "account {me} is not a BOT account; see README");
    let net = env("NNUE_FILE").map(|p| Arc::new(halberd::nnue::Net::load(&p).expect("cannot load NNUE_FILE")));
    let level = num("CHALLENGE_AI", 0);
    let games = num("GAMES", 1) as usize;
    let tc = env("CHALLENGE_TIME").unwrap_or_else(|| "600+5".into());
    let (limit, inc) = tc.split_once('+').expect("CHALLENGE_TIME is seconds+increment, e.g. 600+5");
    let number = std::cell::Cell::new(0usize);
    let challenge = || if level > 0 {
        let form = [("level", level.to_string()), ("clock.limit", limit.to_string()), ("clock.increment", inc.to_string()), ("color", if number.get() % 2 == 0 { "white" } else { "black" }.to_string())];
        let form: Vec<(&str, &str)> = form.iter().map(|(a, b)| (*a, b.as_str())).collect();
        match api.post("/api/challenge/ai", &form) { Ok(()) => number.set(number.get() + 1), Err(e) => eprintln!("could not start AI game: {e}") }
    };
    let base = api.base.clone();
    println!("Logged in as {} ({base}/@/{me})", account["username"].as_str().unwrap_or(&me));
    println!("Initializing engine: {} thread(s), {} MB hash, ponder off, full time budget off", num("THREADS", 1), num("HASH", 128));
    if level > 0 { println!("AI mode: {games} games vs Lichess AI level {level}, {tc}, 1 at a time, alternating colours"); }
    else { println!("Bot running, waiting for challenges (Ctrl+C to stop)"); }
    let score = Arc::new(Mutex::new((0u32, 0u32, 0u32)));
    let (mut started, mut finished, mut first) = (std::collections::HashSet::new(), 0, true);
    loop {
        let Ok(stream) = api.stream("/api/stream/event") else { std::thread::sleep(Duration::from_secs(5)); continue };
        if first { challenge(); first = false; }
        for line in stream.lines().map_while(Result::ok) {
            let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
            let id = v["game"]["id"].as_str().or(v["challenge"]["id"].as_str()).unwrap_or("").to_string();
            match v["type"].as_str() {
                Some("challenge") if v["challenge"]["challenger"]["id"].as_str() != Some(me.as_str()) => {
                    // One game at a time; standard chess only; others are declined.
                    let ok = env("ACCEPT").as_deref() == Some("1") && v["challenge"]["variant"]["key"] == "standard" && started.len() == finished;
                    let _ = api.post(&format!("/api/challenge/{id}/{}", if ok { "accept" } else { "decline" }), &[]);
                }
                Some("gameStart") if started.insert(id.clone()) => {
                    if level > 0 { println!("AI game {}/{games}: {}/{id}", number.get(), api.base); }
                    println!("game started: {}/{id}", api.base);
                    let (api, me, net, score) = (api.clone(), me.clone(), net.clone(), score.clone());
                    std::thread::Builder::new().stack_size(16 << 20).spawn(move || play(&api, &me, &id, net, &score)).unwrap();
                }
                Some("gameFinish") if started.contains(&id) => {
                    finished += 1;
                    println!("game {id} finished");
                    if level > 0 {
                        std::thread::sleep(Duration::from_secs(1)); // let the game thread record the result
                        let s = *score.lock().unwrap();
                        println!("AI score: +{} ={} -{} ({:.1}%) after {} games", s.0, s.1, s.2, percent(s), s.0 + s.1 + s.2);
                        if finished >= games { println!("FINAL vs Lichess AI level {level}: +{} ={} -{}  score {:.1}%", s.0, s.1, s.2, percent(s)); return; }
                        challenge();
                    }
                }
                _ => {}
            }
        }
    }
}