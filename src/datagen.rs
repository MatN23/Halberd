//! Self-play training data. Record layout matches the baseline's nnue_datagen (100 bytes):
//! 12 x u64 bitboards (white P..K, black P..K), side to move, white result 0/1/2, i16 score (side to move).
use crate::board::*;
use crate::search::*;
use crate::tt::TT;
use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

pub fn run(args: Vec<String>) {
    let get = |k: &str, d: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned().unwrap_or_else(|| d.to_string());
    let num = |k: &str, d: u64| get(k, &d.to_string()).parse::<u64>().unwrap_or(d);
    let (target, nodes, workers, seed) = (num("--positions", 100_000), num("--nodes", 25_000), num("--workers", 1), num("--seed", 1));
    let net = match get("--net", "").as_str() { "" => None, p => Some(Arc::new(crate::nnue::Net::load(p).expect("cannot load --net"))) };
    let file = Mutex::new(std::fs::OpenOptions::new().create(true).append(true).open(get("--out", "data.bin")).expect("cannot open --out"));
    let written = AtomicU64::new(0);
    std::thread::scope(|scope| {
        for w in 0..workers {
            let (net, file, written) = (net.clone(), &file, &written);
            std::thread::Builder::new().stack_size(16 << 20).spawn_scoped(scope, move || {
                let sh = Shared { net, tt: TT::new(8), stop: AtomicBool::new(false), pondering: AtomicBool::new(false), nodes: AtomicU64::new(0) };
                let mut s = (seed.wrapping_mul(0x9E3779B97F4A7C15) ^ (w + 1).wrapping_mul(0xC2B2AE3D27D4EB4F)) | 1;
                let mut rnd = move |n: usize| { s ^= s << 13; s ^= s >> 7; s ^= s << 17; (s % n as u64) as usize };
                while written.load(Relaxed) < target {
                    let mut b = Board::startpos();
                    let mut keys = Vec::new();
                    for _ in 0..8 + rnd(2) {
                        let l = b.legal();
                        if l.is_empty() { break; }
                        keys.push(b.hash); b = b.make(l[rnd(l.len())]).unwrap();
                    }
                    sh.tt.clear();
                    let mut se = Searcher::new(&sh);
                    let mut recs: Vec<[u8; 100]> = Vec::new();
                    let (mut result, mut decided) = (1u8, 0);
                    for ply in 0..400 {
                        if b.legal().is_empty() { if b.in_check() { result = if b.stm == 0 { 0 } else { 2 }; } break; }
                        if b.insufficient() || b.half >= 100 || keys.iter().filter(|&&k| k == b.hash).count() >= 2 { break; }
                        se.keys = keys.clone();
                        se.lim = Limits { nodes, ..Default::default() };
                        sh.stop.store(false, Relaxed);
                        let (m, _, score, _) = se.go(&b);
                        if ply == 0 && score.abs() > 300 { break; } // unbalanced random opening
                        if !b.in_check() && !is_capture(m) && !is_promo(m) && score.abs() < 3000 {
                            let mut r = [0u8; 100];
                            for c in 0..2 { for p in 0..6 { r[(c * 6 + p) * 8..(c * 6 + p) * 8 + 8].copy_from_slice(&b.bb(c, p).to_le_bytes()); } }
                            r[96] = b.stm as u8;
                            r[98..].copy_from_slice(&(score as i16).to_le_bytes());
                            recs.push(r);
                        }
                        decided = if score.abs() > 1500 { decided + 1 } else { 0 };
                        if decided >= 4 { result = if (score > 0) == (b.stm == 0) { 2 } else { 0 }; break; }
                        keys.push(b.hash); b = b.make(m).unwrap();
                    }
                    if recs.is_empty() { continue; }
                    let mut f = file.lock().unwrap();
                    for r in recs.iter_mut() { r[97] = result; f.write_all(r).expect("write failed"); }
                    written.fetch_add(recs.len() as u64, Relaxed);
                }
            }).unwrap();
        }
    });
    println!("wrote {} positions", written.load(Relaxed));
}
