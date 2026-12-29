//! Convert Lichess's evaluation database (JSON lines on stdin) into 100-byte training records.
//!   zstd -dc lichess_db_eval.jsonl.zst | convert OUT.bin [--all] [--max N]
//! Without --all only quiet positions are kept: not in check and the best move is not a capture or promotion.
//! The database has no game results, so every record says "draw": train with LAMBDA 1.0 (scores only).
use halberd::board::*;
use serde_json::Value;
use std::io::{BufRead, Write};

/// Deepest evaluation -> (White-relative centipawns, best move). Mate scores are skipped.
fn best(v: &Value) -> Option<(i64, &str)> {
    let e = v["evals"].as_array()?.iter().max_by_key(|e| e["depth"].as_i64().unwrap_or(0))?;
    let pv = e["pvs"].get(0)?;
    Some((pv["cp"].as_i64()?, pv["line"].as_str()?.split_whitespace().next()?))
}
fn square(s: &[u8]) -> Option<usize> {
    let (f, r) = (s.first()?.checked_sub(b'a')?, s.get(1)?.checked_sub(b'1')?);
    (f < 8 && r < 8).then(|| r as usize * 8 + f as usize)
}
fn record(line: &str, all: bool) -> Option<[u8; 100]> {
    let v: Value = serde_json::from_str(line).ok()?;
    let b = Board::from_fen(v["fen"].as_str()?)?;
    let (cp, mv) = best(&v)?;
    if cp.abs() >= 3000 { return None; }
    if !all {
        let m = mv.as_bytes();
        let (from, to) = (square(m)?, square(m.get(2..)?)?);
        let enemy = b.colors[b.stm ^ 1] & (1u64 << to) != 0;
        // A pawn changing file onto an empty square is en passant.
        let en_passant = b.bb(b.stm, P) & (1u64 << from) != 0 && from % 8 != to % 8;
        if enemy || en_passant || m.len() > 4 || b.in_check() { return None; }
    }
    let mut r = [0u8; 100];
    for c in 0..2 { for p in 0..6 { let i = (c * 6 + p) * 8; r[i..i + 8].copy_from_slice(&b.bb(c, p).to_le_bytes()); } }
    r[96] = b.stm as u8;
    r[97] = 1;
    let score = if b.stm == 0 { cp } else { -cp } as i16; // side to move's point of view
    r[98..].copy_from_slice(&score.to_le_bytes());
    Some(r)
}
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = args.first().filter(|a| !a.starts_with("--")).expect("usage: convert OUT.bin [--all] [--max N]");
    let all = args.iter().any(|a| a == "--all");
    let max: u64 = args.iter().position(|a| a == "--max").and_then(|i| args.get(i + 1)).and_then(|v| v.parse().ok()).unwrap_or(u64::MAX);
    let file = std::fs::OpenOptions::new().write(true).create_new(true).open(out).expect("cannot create output (does it exist already?)");
    let mut file = std::io::BufWriter::with_capacity(1 << 22, file);
    let (mut read, mut written) = (0u64, 0u64);
    for line in std::io::stdin().lock().lines() {
        let line = line.expect("read failed");
        read += 1;
        if let Some(r) = record(&line, all) { file.write_all(&r).expect("write failed (disk full?)"); written += 1; }
        if read % 1_000_000 == 0 { eprintln!("read {read}, kept {written}"); }
        if written >= max { break; }
    }
    file.flush().expect("write failed");
    eprintln!("done: read {read}, kept {written} -> {out}");
}
