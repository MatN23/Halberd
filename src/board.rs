//! Bitboard position, attacks, move generation. Copy-make: a Board is small and cheap to clone.
use std::sync::OnceLock;

pub const P: usize = 0; pub const N: usize = 1; pub const B: usize = 2;
pub const R: usize = 3; pub const Q: usize = 4; pub const K: usize = 5;
pub const NONE: u8 = 12;
pub const FILE_A: u64 = 0x0101010101010101;
pub const FILE_H: u64 = FILE_A << 7;

pub type Move = u16;
pub const QUIET: u16 = 0; pub const DOUBLE: u16 = 1; pub const OO: u16 = 2; pub const OOO: u16 = 3;
pub const CAPTURE: u16 = 4; pub const EP: u16 = 5; pub const PROMO: u16 = 8;
#[inline] pub fn mk(f: usize, t: usize, fl: u16) -> Move { f as u16 | ((t as u16) << 6) | (fl << 12) }
#[inline] pub fn from(m: Move) -> usize { (m & 63) as usize }
#[inline] pub fn to(m: Move) -> usize { ((m >> 6) & 63) as usize }
#[inline] pub fn flag(m: Move) -> u16 { m >> 12 }
#[inline] pub fn is_capture(m: Move) -> bool { flag(m) & 4 != 0 }
#[inline] pub fn is_promo(m: Move) -> bool { flag(m) & 8 != 0 }
#[inline] pub fn promo_piece(m: Move) -> usize { (flag(m) & 3) as usize + N }
pub fn uci(m: Move) -> String {
    if m == 0 { return "0000".into(); }
    let sq = |s: usize| format!("{}{}", (b'a' + (s % 8) as u8) as char, s / 8 + 1);
    let mut r = sq(from(m)) + &sq(to(m));
    if is_promo(m) { r.push(['n', 'b', 'r', 'q'][(flag(m) & 3) as usize]); }
    r
}

#[derive(Clone, Copy)] struct Magic { mask: u64, mul: u64, shift: u32, off: usize }
pub struct Tables {
    pub knight: [u64; 64], pub king: [u64; 64], pub pawn: [[u64; 64]; 2],
    bm: [Magic; 64], rm: [Magic; 64], slide: Vec<u64>,
    pub zp: [[u64; 64]; 12], pub zc: [u64; 16], pub ze: [u64; 8], pub zs: u64,
    castle_keep: [u8; 64],
}
fn rng(s: &mut u64) -> u64 { *s ^= *s << 13; *s ^= *s >> 7; *s ^= *s << 17; *s }
fn ray(sq: usize, occ: u64, dirs: &[(i32, i32)]) -> u64 {
    let mut a = 0;
    for &(dr, df) in dirs {
        let (mut r, mut f) = ((sq / 8) as i32 + dr, (sq % 8) as i32 + df);
        while (0..8).contains(&r) && (0..8).contains(&f) {
            let b = 1u64 << (r * 8 + f); a |= b;
            if occ & b != 0 { break; }
            r += dr; f += df;
        }
    }
    a
}
fn magics(dirs: &[(i32, i32)], slide: &mut Vec<u64>, seed: &mut u64) -> [Magic; 64] {
    let mut out = [Magic { mask: 0, mul: 0, shift: 0, off: 0 }; 64];
    for sq in 0..64 {
        let edges = ((0xffu64 | 0xff << 56) & !(0xffu64 << (sq / 8 * 8))) | ((FILE_A | FILE_H) & !(FILE_A << (sq % 8)));
        let mask = ray(sq, 0, dirs) & !edges;
        let bits = mask.count_ones();
        let mut subs = Vec::new();
        let mut s = 0u64;
        loop { subs.push((s, ray(sq, s, dirs))); s = s.wrapping_sub(mask) & mask; if s == 0 { break; } }
        let off = slide.len();
        let size = 1usize << bits;
        let mut table = vec![0u64; size];
        loop {
            let mul = rng(seed) & rng(seed) & rng(seed);
            table.iter_mut().for_each(|x| *x = 0);
            let ok = subs.iter().all(|&(o, a)| {
                let i = (o.wrapping_mul(mul) >> (64 - bits)) as usize;
                if table[i] == 0 { table[i] = a; true } else { table[i] == a }
            });
            if ok { out[sq] = Magic { mask, mul, shift: 64 - bits, off }; break; }
        }
        slide.extend(table);
    }
    out
}
pub fn t() -> &'static Tables {
    static T: OnceLock<Tables> = OnceLock::new();
    T.get_or_init(|| {
        let mut seed = 0x9E3779B97F4A7C15u64;
        let mut slide = Vec::new();
        let bm = magics(&[(1, 1), (1, -1), (-1, 1), (-1, -1)], &mut slide, &mut seed);
        let rm = magics(&[(1, 0), (-1, 0), (0, 1), (0, -1)], &mut slide, &mut seed);
        let step = |sq: usize, d: &[(i32, i32)]| d.iter().fold(0u64, |a, &(dr, df)| {
            let (r, f) = ((sq / 8) as i32 + dr, (sq % 8) as i32 + df);
            if (0..8).contains(&r) && (0..8).contains(&f) { a | 1u64 << (r * 8 + f) } else { a }
        });
        let mut x = Tables { knight: [0; 64], king: [0; 64], pawn: [[0; 64]; 2], bm, rm, slide,
            zp: [[0; 64]; 12], zc: [0; 16], ze: [0; 8], zs: 0, castle_keep: [15; 64] };
        for s in 0..64 {
            x.knight[s] = step(s, &[(2,1),(2,-1),(-2,1),(-2,-1),(1,2),(1,-2),(-1,2),(-1,-2)]);
            x.king[s] = step(s, &[(1,0),(1,1),(1,-1),(0,1),(0,-1),(-1,0),(-1,1),(-1,-1)]);
            x.pawn[0][s] = step(s, &[(1,1),(1,-1)]);
            x.pawn[1][s] = step(s, &[(-1,1),(-1,-1)]);
        }
        for p in 0..12 { for s in 0..64 { x.zp[p][s] = rng(&mut seed); } }
        for i in 1..16 { x.zc[i] = rng(&mut seed); }
        for i in 0..8 { x.ze[i] = rng(&mut seed); }
        x.zs = rng(&mut seed);
        x.castle_keep[0] = 13; x.castle_keep[7] = 14; x.castle_keep[4] = 12;
        x.castle_keep[56] = 7; x.castle_keep[63] = 11; x.castle_keep[60] = 3;
        x
    })
}
#[inline] pub fn bishop_att(s: usize, occ: u64) -> u64 { let t = t(); let m = &t.bm[s]; t.slide[m.off + ((occ & m.mask).wrapping_mul(m.mul) >> m.shift) as usize] }
#[inline] pub fn rook_att(s: usize, occ: u64) -> u64 { let t = t(); let m = &t.rm[s]; t.slide[m.off + ((occ & m.mask).wrapping_mul(m.mul) >> m.shift) as usize] }
#[inline] pub fn pop(b: &mut u64) -> usize { let s = b.trailing_zeros() as usize; *b &= *b - 1; s }

pub struct MoveList { pub m: [Move; 256], pub n: usize }
impl MoveList {
    pub fn new() -> Self { MoveList { m: [0; 256], n: 0 } }
    #[inline] pub fn push(&mut self, m: Move) { self.m[self.n] = m; self.n += 1; }
    pub fn slice(&self) -> &[Move] { &self.m[..self.n] }
}

#[derive(Clone, Copy)]
pub struct Board {
    pub pieces: [u64; 6], pub colors: [u64; 2], pub mail: [u8; 64],
    pub stm: usize, pub castle: u8, pub ep: u8, pub half: u16, pub full: u16, pub hash: u64,
}
impl Board {
    pub fn occ(&self) -> u64 { self.colors[0] | self.colors[1] }
    pub fn bb(&self, c: usize, p: usize) -> u64 { self.colors[c] & self.pieces[p] }
    fn put(&mut self, pc: usize, s: usize) { let b = 1u64 << s; self.pieces[pc % 6] |= b; self.colors[pc / 6] |= b; self.mail[s] = pc as u8; self.hash ^= t().zp[pc][s]; }
    fn take(&mut self, s: usize) { let pc = self.mail[s] as usize; let b = !(1u64 << s); self.pieces[pc % 6] &= b; self.colors[pc / 6] &= b; self.mail[s] = NONE; self.hash ^= t().zp[pc][s]; }
    pub fn startpos() -> Board { Board::from_fen("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1").unwrap() }
    pub fn from_fen(fen: &str) -> Option<Board> {
        let f: Vec<&str> = fen.split_whitespace().collect();
        if f.len() < 4 { return None; }
        let mut b = Board { pieces: [0; 6], colors: [0; 2], mail: [NONE; 64], stm: 0, castle: 0, ep: 64, half: 0, full: 1, hash: 0 };
        let (mut r, mut file) = (7i32, 0i32);
        for c in f[0].chars() {
            if c == '/' { r -= 1; file = 0; }
            else if let Some(d) = c.to_digit(10) { file += d as i32; }
            else {
                let p = "PNBRQKpnbrqk".find(c)?;
                if !(0..8).contains(&r) || !(0..8).contains(&file) { return None; }
                b.put(p, (r * 8 + file) as usize); file += 1;
            }
        }
        if b.bb(0, K).count_ones() != 1 || b.bb(1, K).count_ones() != 1 { return None; }
        if f[1] == "b" { b.stm = 1; b.hash ^= t().zs; }
        for c in f[2].chars() { if let Some(i) = "KQkq".find(c) { b.castle |= 1 << i; } }
        for (bit, k, rk, c) in [(1u8, 4usize, 7usize, 0usize), (2, 4, 0, 0), (4, 60, 63, 1), (8, 60, 56, 1)] {
            if b.mail[k] as usize != c * 6 + K || b.mail[rk] as usize != c * 6 + R { b.castle &= !bit; }
        }
        b.hash ^= t().zc[b.castle as usize];
        let e = f[3].as_bytes();
        if e.len() == 2 && (b'a'..=b'h').contains(&e[0]) && (e[1] == b'3' || e[1] == b'6') {
            let s = ((e[1] - b'1') * 8 + e[0] - b'a') as usize;
            if t().pawn[b.stm ^ 1][s] & b.bb(b.stm, P) != 0 { b.ep = s as u8; b.hash ^= t().ze[s % 8]; }
        }
        b.half = f.get(4).and_then(|x| x.parse().ok()).unwrap_or(0);
        b.full = f.get(5).and_then(|x| x.parse().ok()).unwrap_or(1);
        if b.attacked(b.king_sq(b.stm ^ 1), b.stm) { return None; }
        Some(b)
    }
    pub fn king_sq(&self, c: usize) -> usize { self.bb(c, K).trailing_zeros() as usize }
    pub fn attackers(&self, s: usize, occ: u64) -> u64 {
        let t = t();
        (t.pawn[0][s] & self.bb(1, P)) | (t.pawn[1][s] & self.bb(0, P)) | (t.knight[s] & self.pieces[N]) | (t.king[s] & self.pieces[K])
            | (bishop_att(s, occ) & (self.pieces[B] | self.pieces[Q])) | (rook_att(s, occ) & (self.pieces[R] | self.pieces[Q]))
    }
    pub fn attacked(&self, s: usize, by: usize) -> bool { self.attackers(s, self.occ()) & self.colors[by] != 0 }
    pub fn in_check(&self) -> bool { self.attacked(self.king_sq(self.stm), self.stm ^ 1) }
    /// Pseudo-legal moves. `noisy` restricts to captures and queen promotions.
    pub fn gen(&self, l: &mut MoveList, noisy: bool) {
        let t = t();
        let (us, them) = (self.stm, self.stm ^ 1);
        let occ = self.occ();
        let enemy = self.colors[them] & !self.pieces[K];
        let mut pawns = self.bb(us, P);
        let up: i32 = if us == 0 { 8 } else { -8 };
        while pawns != 0 {
            let s = pop(&mut pawns);
            let one = (s as i32 + up) as usize;
            let promo = one >= 56 || one < 8;
            let mut caps = t.pawn[us][s] & enemy;
            while caps != 0 {
                let d = pop(&mut caps);
                if promo { for k in (0..4).rev() { if !noisy || k == 3 { l.push(mk(s, d, PROMO | CAPTURE | k)); } } }
                else { l.push(mk(s, d, CAPTURE)); }
            }
            if self.ep < 64 && t.pawn[us][s] & (1u64 << self.ep) != 0 { l.push(mk(s, self.ep as usize, EP)); }
            if occ & (1u64 << one) == 0 {
                if promo { for k in (0..4).rev() { if !noisy || k == 3 { l.push(mk(s, one, PROMO | k)); } } }
                else if !noisy {
                    l.push(mk(s, one, QUIET));
                    let start = if us == 0 { 1 } else { 6 };
                    if s / 8 == start { let two = (one as i32 + up) as usize; if occ & (1u64 << two) == 0 { l.push(mk(s, two, DOUBLE)); } }
                }
            }
        }
        for p in N..=K {
            let mut bb = self.bb(us, p);
            while bb != 0 {
                let s = pop(&mut bb);
                let a = match p { N => t.knight[s], B => bishop_att(s, occ), R => rook_att(s, occ), Q => bishop_att(s, occ) | rook_att(s, occ), _ => t.king[s] };
                let mut c = a & enemy;
                while c != 0 { l.push(mk(s, pop(&mut c), CAPTURE)); }
                if !noisy { let mut q = a & !occ; while q != 0 { l.push(mk(s, pop(&mut q), QUIET)); } }
            }
        }
        if !noisy {
            let base = us * 56;
            let rights = self.castle >> (us * 2);
            if rights & 3 != 0 && !self.attacked(base + 4, them) {
                if rights & 1 != 0 && occ & (0x60u64 << base) == 0 && !self.attacked(base + 5, them) { l.push(mk(base + 4, base + 6, OO)); }
                if rights & 2 != 0 && occ & (0x0eu64 << base) == 0 && !self.attacked(base + 3, them) { l.push(mk(base + 4, base + 2, OOO)); }
            }
        }
    }
    /// Returns the successor position, or None if the move leaves the mover in check.
    pub fn make(&self, m: Move) -> Option<Board> {
        let mut b = *self;
        let t = t();
        let (f, d, fl, us) = (from(m), to(m), flag(m), self.stm);
        let pc = self.mail[f] as usize;
        if b.ep < 64 { b.hash ^= t.ze[b.ep as usize % 8]; b.ep = 64; }
        b.half += 1;
        if fl == EP { b.take(d ^ 8); b.half = 0; }
        else if is_capture(m) { b.take(d); b.half = 0; }
        b.take(f);
        b.put(if is_promo(m) { us * 6 + promo_piece(m) } else { pc }, d);
        if pc % 6 == P { b.half = 0; }
        if fl == DOUBLE { let e = (f + d) / 2; if t.pawn[us][e] & b.bb(us ^ 1, P) != 0 { b.ep = e as u8; b.hash ^= t.ze[e % 8]; } }
        if fl == OO { b.take(d + 1); b.put(us * 6 + R, d - 1); }
        if fl == OOO { b.take(d - 2); b.put(us * 6 + R, d + 1); }
        b.hash ^= t.zc[b.castle as usize];
        b.castle &= t.castle_keep[f] & t.castle_keep[d];
        b.hash ^= t.zc[b.castle as usize];
        b.stm ^= 1; b.hash ^= t.zs; b.full += us as u16;
        if b.attacked(b.king_sq(us), us ^ 1) { None } else { Some(b) }
    }
    pub fn make_null(&self) -> Board {
        let mut b = *self;
        if b.ep < 64 { b.hash ^= t().ze[b.ep as usize % 8]; b.ep = 64; }
        b.stm ^= 1; b.hash ^= t().zs; b.half = 0; b
    }
    pub fn legal(&self) -> Vec<Move> {
        let mut l = MoveList::new(); self.gen(&mut l, false);
        l.slice().iter().copied().filter(|&m| self.make(m).is_some()).collect()
    }
    pub fn parse_move(&self, s: &str) -> Option<Move> { self.legal().into_iter().find(|&m| uci(m) == s) }
    pub fn insufficient(&self) -> bool {
        if self.pieces[P] | self.pieces[R] | self.pieces[Q] != 0 { return false; }
        (self.pieces[N] | self.pieces[B]).count_ones() <= 1
    }
    /// Recompute the key from scratch (used by tests).
    pub fn full_hash(&self) -> u64 {
        let t = t(); let mut h = t.zc[self.castle as usize];
        for s in 0..64 { if self.mail[s] != NONE { h ^= t.zp[self.mail[s] as usize][s]; } }
        if self.ep < 64 { h ^= t.ze[self.ep as usize % 8]; }
        if self.stm == 1 { h ^= t.zs; }
        h
    }
    pub fn perft(&self, depth: u32) -> u64 {
        if depth == 0 { return 1; }
        let mut l = MoveList::new(); self.gen(&mut l, false);
        l.slice().iter().filter_map(|&m| self.make(m)).map(|b| b.perft(depth - 1)).sum()
    }
}
