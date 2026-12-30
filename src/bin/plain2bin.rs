//! Convert Stockfish "plain" training data (stdin) into 100-byte records.
//!   plain2bin OUT.bin --net NET.nnue [--max N] [--all]
//! Plain records are: fen / move / score / ply / result / e. Score and result are from the side to move.
//! Stockfish data uses a different score scale from centipawns. The first 200,000 kept positions are compared with
//! NET's evaluation and every score is multiplied by the measured ratio, so the file can be mixed with other data.
//! Without --all only quiet positions are kept (not in check, move is not a capture or promotion).
use halberd::board::*;
use halberd::nnue::{Cache, Net};
use std::io::{BufRead, Write};

fn square(s: &[u8]) -> Option<usize> {
    let (f, r) = (s.first()?.checked_sub(b'a')?, s.get(1)?.checked_sub(b'1')?);
    (f < 8 && r < 8).then(|| r as usize * 8 + f as usize)
}
fn record(fen: &str, mv: &str, score: i32, result: i32, all: bool) -> Option<[u8; 100]> {
    if score.abs() >= 3000 { return None; } // also drops the 32002 "no value" marker
    let b = Board::from_fen(fen)?;
    if !all {
        let m = mv.as_bytes();
        let (from, to) = (square(m)?, square(m.get(2..)?)?);
        let enemy = b.colors[b.stm ^ 1] & (1u64 << to) != 0;
        let en_passant = b.bb(b.stm, P) & (1u64 << from) != 0 && from % 8 != to % 8;
        if enemy || en_passant || m.len() > 4 || b.in_check() { return None; }
    }
    let mut r = [0u8; 100];
    for c in 0..2 { for p in 0..6 { let i = (c * 6 + p) * 8; r[i..i + 8].copy_from_slice(&b.bb(c, p).to_le_bytes()); } }
    r[96] = b.stm as u8;
    r[97] = (1 + if b.stm == 0 { result } else { -result }).clamp(0, 2) as u8; // White's result: 0, 1, 2
    r[98..].copy_from_slice(&(score as i16).to_le_bytes());
    Some(r)
}
fn rescale(mut r: [u8; 100], k: f64) -> [u8; 100] {
    let v = (i16::from_le_bytes([r[98], r[99]]) as f64 * k).round().clamp(-32000.0, 32000.0) as i16;
    r[98..].copy_from_slice(&v.to_le_bytes());
    r
}
fn flush_sample(file: &mut impl Write, sample: &mut Vec<[u8; 100]>, sum_net: f64, sum_data: f64) -> f64 {
    let k = if sum_data > 0.0 { (sum_net / sum_data).clamp(0.2, 2.0) } else { 1.0 };
    eprintln!("score scale: multiplying by {k:.3} (measured on {} positions)", sample.len());
    for r in sample.drain(..) { file.write_all(&rescale(r, k)).expect("write failed (disk full?)"); }
    k
}
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = args.first().filter(|a| !a.starts_with("--")).expect("usage: plain2bin OUT.bin [--max N] [--all]");
    let all = args.iter().any(|a| a == "--all");
    let max: u64 = args.iter().position(|a| a == "--max").and_then(|i| args.get(i + 1)).and_then(|v| v.parse().ok()).unwrap_or(u64::MAX);
    let net_path = args.iter().position(|a| a == "--net").and_then(|i| args.get(i + 1)).expect("--net NET.nnue is required to match the score scale");
    let net = Net::load(net_path).expect("cannot load --net");
    let file = std::fs::OpenOptions::new().write(true).create_new(true).open(out).expect("cannot create output (does it exist already?)");
    let mut file = std::io::BufWriter::with_capacity(1 << 22, file);
    let (mut fen, mut mv, mut score, mut result) = (String::new(), String::new(), 0i32, 0i32);
    let (mut read, mut written) = (0u64, 0u64);
    let mut cache = Cache::default();
    let mut sample: Vec<[u8; 100]> = Vec::new();
    let (mut sum_net, mut sum_data, mut scale) = (0f64, 0f64, None::<f64>);
    for line in std::io::stdin().lock().lines() {
        let line = line.expect("read failed");
        let (key, value) = line.split_once(' ').unwrap_or((line.as_str(), ""));
        match key {
            "fen" => fen = value.to_string(),
            "move" => mv = value.to_string(),
            "score" => score = value.parse().unwrap_or(32002),
            "result" => result = value.parse().unwrap_or(0),
            "e" => {
                read += 1;
                if let Some(r) = record(&fen, &mv, score, result, all) {
                    written += 1;
                    match scale {
                        Some(k) => file.write_all(&rescale(r, k)).expect("write failed (disk full?)"),
                        None => {
                            if let Some(b) = Board::from_fen(&fen) { sum_net += net.evaluate(&mut cache, &b).abs() as f64; sum_data += score.abs() as f64; }
                            sample.push(r);
                            if sample.len() >= 200_000 { scale = Some(flush_sample(&mut file, &mut sample, sum_net, sum_data)); }
                        }
                    }
                }
                if read % 5_000_000 == 0 { eprintln!("read {read}, kept {written}"); }
                if written >= max { break; }
            }
            _ => {}
        }
    }
    if scale.is_none() { flush_sample(&mut file, &mut sample, sum_net, sum_data); }
    file.flush().expect("write failed");
    eprintln!("done: read {read}, kept {written} -> {out}");
}
