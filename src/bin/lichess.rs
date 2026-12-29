//! Lichess bot. Settings are environment variables; see README "Lichess".
use halberd::board::*;
use halberd::search::*;
use halberd::tt::TT;
use serde_json::Value;
use std::io::{BufRead, BufReader};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::Arc;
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

fn think(sh: &Shared, board: &Board, keys: Vec<u64>, time_ms: u64, inc_ms: u64, seed: u64) -> Move {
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
        let mut s = Searcher::new(sh); s.keys = keys.clone(); s.lim = lim;
        let r = s.go(board);
        sh.stop.store(true, Relaxed);
        println!("  move {} depth {} score {}", uci(r.0), r.3, r.2);
        r.0
    })
}

fn play(api: &Api, me: &str, id: &str, net: Option<Arc<halberd::nnue::Net>>) {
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
                    if let Some(f) = v["initialFen"].as_str().filter(|&f| f != "startpos") { match Board::from_fen(f) { Some(b) => start = b, None => return } }
                    &v["state"]
                }
                Some("gameState") => &v,
                _ => continue,
            };
            if !matches!(state["status"].as_str(), Some("started") | Some("created")) { println!("game {id}: {}", state["status"]); return; }
            let (mut board, mut keys, mut n) = (start, Vec::new(), 0);
            for s in state["moves"].as_str().unwrap_or("").split_whitespace() {
                let Some(m) = board.parse_move(s) else { println!("game {id}: cannot parse {s}"); return };
                keys.push(board.hash); board = board.make(m).unwrap(); n += 1;
            }
            if (board.stm == 0) != white || n == sent || board.legal().is_empty() { continue; }
            let (t, i) = if white { ("wtime", "winc") } else { ("btime", "binc") };
            let m = think(&sh, &board, keys, state[t].as_u64().unwrap_or(60_000), state[i].as_u64().unwrap_or(0), seed);
            match api.post(&format!("/api/bot/game/{id}/move/{}", uci(m)), &[]) { Ok(()) => sent = n, Err(e) => println!("game {id}: move rejected: {e}") }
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
    let challenge = || if level > 0 {
        let form = [("level", level.to_string()), ("clock.limit", limit.to_string()), ("clock.increment", inc.to_string()), ("color", "random".to_string())];
        let form: Vec<(&str, &str)> = form.iter().map(|(a, b)| (*a, b.as_str())).collect();
        match api.post("/api/challenge/ai", &form) { Ok(()) => println!("challenged Lichess Stockfish level {level} at {tc}"), Err(e) => println!("challenge failed: {e}") }
    };
    println!("logged in as {me}");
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
                    println!("game {id} started: {}/{id}", api.base);
                    let (api, me, net) = (api.clone(), me.clone(), net.clone());
                    std::thread::Builder::new().stack_size(16 << 20).spawn(move || play(&api, &me, &id, net)).unwrap();
                }
                Some("gameFinish") if started.contains(&id) => {
                    finished += 1;
                    println!("game {id} finished ({finished}/{games})");
                    if level > 0 { if finished >= games { return; } challenge(); }
                }
                _ => {}
            }
        }
    }
}
