use halberd::board::*;
fn p(fen: &str, d: u32) -> u64 { Board::from_fen(fen).unwrap().perft(d) }
#[test] fn perft_reference() {
    assert_eq!(Board::startpos().perft(5), 4_865_609);
    assert_eq!(p("r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1", 4), 4_085_603);
    assert_eq!(p("8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1", 5), 674_624);
    assert_eq!(p("r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1", 4), 422_333);
    assert_eq!(p("rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8", 4), 2_103_487);
    assert_eq!(p("r4rk1/1pp1qppp/p1np1n2/2b1p1B1/2B1P1b1/P1NP1N2/1PP1QPPP/R4RK1 w - - 0 10", 4), 3_894_594);
}
fn walk(b: &Board, d: u32) {
    assert_eq!(b.hash, b.full_hash());
    if d > 0 { for m in b.legal() { walk(&b.make(m).unwrap(), d - 1); } }
}
#[test] fn incremental_hash_matches() { walk(&Board::from_fen("r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1").unwrap(), 3); }
#[test] fn eval_is_colour_symmetric() {
    let a = Board::from_fen("r1bqkbnr/pppp1ppp/2n5/4p3/2B1P3/5N2/PPPP1PPP/RNBQK2R b KQkq - 3 3").unwrap();
    let b = Board::from_fen("rnbqk2r/pppp1ppp/5n2/2b1p3/4P3/2N5/PPPP1PPP/R1BQKBNR w KQkq - 3 3").unwrap();
    assert_eq!(halberd::eval::evaluate(&a), halberd::eval::evaluate(&b));
}
