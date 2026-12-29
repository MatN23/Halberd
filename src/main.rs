use halberd::board::Board;
use halberd::eval::{features, phase, Trace, NF};
use std::io::{BufRead, Write};
fn main() {
    // `halberd features`: stdin "FEN;label" lines -> binary sparse rows for tools/tune.py
    if std::env::args().nth(1).as_deref() == Some("features") {
        let mut out = std::io::BufWriter::new(std::io::stdout());
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            let Some((fen, label)) = line.split_once(';') else { continue };
            let Some(b) = Board::from_fen(fen) else { continue };
            let mut t = Trace(vec![0; NF]);
            features(&b, &mut t);
            let nz: Vec<(usize, i32)> = t.0.iter().copied().enumerate().filter(|x| x.1 != 0).collect();
            let sign = if b.stm == 0 { 1.0 } else { -1.0 };
            let head = [label.trim().parse::<f32>().unwrap() * sign, phase(&b) as f32, nz.len() as f32];
            for v in head { out.write_all(&v.to_le_bytes()).unwrap(); }
            for (i, v) in nz { out.write_all(&(i as f32).to_le_bytes()).unwrap(); out.write_all(&(v as f32).to_le_bytes()).unwrap(); }
        }
        return;
    }
    // `halberd nneval <net>`: one FEN per stdin line -> the network's score (used to check parity).
    if std::env::args().nth(1).as_deref() == Some("nneval") {
        let net = halberd::nnue::Net::load(&std::env::args().nth(2).expect("net path")).expect("load net");
        let mut cache = Default::default();
        for fen in std::io::stdin().lock().lines().map_while(Result::ok) {
            println!("{}", net.evaluate(&mut cache, &Board::from_fen(&fen).expect("fen")));
        }
        return;
    }
    if std::env::args().nth(1).as_deref() == Some("datagen") {
        halberd::datagen::run(std::env::args().skip(2).collect());
        return;
    }
    halberd::uci::run();
}
