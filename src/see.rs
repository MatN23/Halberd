//! Static exchange evaluation: does the capture sequence on the target square gain at least `threshold`?
use crate::board::*;
pub const VAL: [i32; 7] = [100, 320, 330, 500, 950, 20000, 0];
pub fn see_ge(b: &Board, m: Move, threshold: i32) -> bool {
    let fl = flag(m);
    if fl == OO || fl == OOO || is_promo(m) || fl == EP { return 0 >= threshold; }
    let (f, d) = (from(m), to(m));
    let mut swap = if b.mail[d] == NONE { 0 } else { VAL[b.mail[d] as usize % 6] } - threshold;
    if swap < 0 { return false; }
    swap = VAL[b.mail[f] as usize % 6] - swap;
    if swap <= 0 { return true; }
    let mut occ = b.occ() & !(1u64 << f) & !(1u64 << d);
    let mut stm = b.stm;
    let mut att = b.attackers(d, occ);
    let mut res = true;
    loop {
        stm ^= 1;
        att &= occ;
        let mine = att & b.colors[stm];
        if mine == 0 { break; }
        res = !res;
        let p = (0..6).find(|&p| mine & b.pieces[p] != 0).unwrap();
        if p == K { return if att & b.colors[stm ^ 1] != 0 { !res } else { res }; }
        swap = VAL[p] - swap;
        if swap < res as i32 { break; }
        occ &= !(1u64 << (mine & b.pieces[p]).trailing_zeros());
        att |= (bishop_att(d, occ) & (b.pieces[B] | b.pieces[Q])) | (rook_att(d, occ) & (b.pieces[R] | b.pieces[Q]));
    }
    res
}
