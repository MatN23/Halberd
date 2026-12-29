//! Reduced-strength play: a node budget plus deterministic evaluation noise, both driven by one "internal level".
//! CALIBRATION maps a target Elo to an internal level; regenerate it with tools/calibrate.py.

/// (target Elo, internal level), measured against Stockfish UCI_Elo. See bench/calibration.md.
pub const CALIBRATION: &[(i32, i32)] = &[(100, 500), (1320, 1640), (1500, 1785), (1600, 1870), (2000, 2320), (2500, 2850)];

pub fn level_for(elo: i32) -> i32 {
    let c = CALIBRATION;
    if elo <= c[0].0 { return c[0].1; }
    for w in c.windows(2) {
        if elo <= w[1].0 { return w[0].1 + (elo - w[0].0) * (w[1].1 - w[0].1) / (w[1].0 - w[0].0); }
    }
    c[c.len() - 1].1
}
#[derive(Clone, Copy)] pub struct Weakness { pub nodes: u64, pub noise: i32, pub seed: u64 }
pub fn weakness(level: i32, seed: u64) -> Weakness {
    let nodes = (40.0 * 2f64.powf((level - 800) as f64 / 200.0)).clamp(20.0, 5e7) as u64;
    Weakness { nodes, noise: ((2600 - level).max(0) * 12 / 100), seed }
}
/// Noise in [-amp, amp], triangular, fixed for a given position and game seed.
pub fn noise(w: &Weakness, hash: u64) -> i32 {
    if w.noise == 0 { return 0; }
    let mut x = (hash ^ w.seed).wrapping_mul(0x9E3779B97F4A7C15);
    x ^= x >> 29; x = x.wrapping_mul(0xBF58476D1CE4E5B9); x ^= x >> 32;
    let n = 2 * w.noise as u64 + 1;
    (((x & 0xffff_ffff) % n) as i32 + ((x >> 32) % n) as i32) / 2 - w.noise
}
pub fn new_seed() -> u64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64) | 1 }

/// Level list in the JSON shape the local GUI reads from the `difficulties` command.
/// Only 1500 and 1600 were re-checked against Stockfish (40 games each), so only they claim a measurement.
pub fn catalog_json() -> String {
    let mut levels: Vec<String> = (1..25).map(|i| {
        let elo = i * 100;
        let tier = match elo { ..=1000 => "Beginner", ..=1500 => "Intermediate", ..=1900 => "Advanced", _ => "Expert" };
        let (status, est, games, lo, hi) = match elo {
            1500 => ("Provisional", "1483", 40, "1375", "1590"),
            1600 => ("Provisional", "1556", 40, "1450", "1665"),
            _ => ("Uncalibrated", "null", 0, "null", "null"),
        };
        format!(r#"{{"elo":{elo},"label":"{tier} {elo}","tier":"{tier}","status":"{status}","estimated_elo":{est},"ci_low":{lo},"ci_high":{hi},"games":{games},"full_strength":false,"max_depth":120,"node_budget":{}}}"#, weakness(level_for(elo), 1).nodes)
    }).collect();
    levels.push(r#"{"elo":2500,"label":"Maximum","tier":"Maximum","status":"FullStrength","estimated_elo":null,"ci_low":null,"ci_high":null,"games":0,"full_strength":true,"max_depth":120,"node_budget":null}"#.to_string());
    format!(r#"{{"calibration_file":null,"default_index":24,"levels":[{}]}}"#, levels.join(","))
}
pub fn label(elo: i32) -> String {
    let tier = match elo { ..=1000 => "Beginner", ..=1500 => "Intermediate", ..=1900 => "Advanced", _ => "Expert" };
    format!("{tier}_{elo}")
}
