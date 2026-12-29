//! Inference for the `RCNN` network files used by the baseline engine (v1: 768 inputs, v2: king buckets).
//! The accumulator is updated incrementally by diffing bitboards against the last evaluated position.
use crate::board::*;

pub struct Net { v2: bool, h: usize, ft_w: Vec<i16>, ft_b: Vec<i16>, out_w: Vec<i16>, out_b: i32 }

impl Net {
    pub fn load(path: &str) -> Result<Net, String> {
        let b = std::fs::read(path).map_err(|e| e.to_string())?;
        let word = |o: usize| b.get(o..o + 4).map(|x| u32::from_le_bytes(x.try_into().unwrap())).ok_or("truncated");
        if b.get(..4) != Some(b"RCNN") { return Err("not an RCNN file".into()); }
        let (ver, h) = (word(4)?, word(8)? as usize);
        let (inputs, mut off) = match ver { 1 => (768, 12), 2 => (word(12)? as usize, 16), _ => return Err("bad version".into()) };
        if h == 0 || h > 1024 || (ver == 2 && inputs != 8 * 768) || b.len() != off + 2 * (inputs * h + 3 * h) + 4 { return Err("bad size".into()); }
        let mut take = |n: usize| { let v = b[off..off + 2 * n].chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>(); off += 2 * n; v };
        let (ft_w, ft_b, out_w) = (take(inputs * h), take(h), take(2 * h));
        let out_b = i32::from_le_bytes(b[off..off + 4].try_into().unwrap());
        Ok(Net { v2: ver == 2, h, ft_w, ft_b, out_w, out_b })
    }
    /// (feature base, file flip) for one perspective; changes only with the king bucket.
    fn key(&self, b: &Board, p: usize) -> (usize, usize) {
        if !self.v2 { return (0, 0); }
        let k = b.king_sq(p) ^ (56 * p);
        let flip = if k % 8 >= 4 { 7 } else { 0 };
        let k = k ^ flip;
        let bucket = match k / 8 { 0 => k % 8, 1 => 4 + (k % 8) / 2, 2 | 3 => 6, _ => 7 };
        (bucket * 768, flip)
    }
    fn refresh(&self, c: &mut Side, b: &Board, p: usize) {
        let key = self.key(b, p);
        if c.acc.len() != self.h || c.key != key { c.acc = self.ft_b.clone(); c.bbs = [0; 12]; c.key = key; }
        for color in 0..2 {
            for piece in 0..6 {
                let slot = color * 6 + piece;
                let new = b.bb(color, piece);
                let old = c.bbs[slot];
                let base = key.0 + ((color != p) as usize * 6 + piece) * 64;
                for (mut bits, add) in [(old & !new, false), (new & !old, true)] {
                    while bits != 0 {
                        let s = pop(&mut bits) ^ (56 * p) ^ key.1;
                        let row = &self.ft_w[(base + s) * self.h..][..self.h];
                        if add { for (a, w) in c.acc.iter_mut().zip(row) { *a = a.wrapping_add(*w); } }
                        else { for (a, w) in c.acc.iter_mut().zip(row) { *a = a.wrapping_sub(*w); } }
                    }
                }
                c.bbs[slot] = new;
            }
        }
    }
    /// Centipawns from the side to move's point of view.
    pub fn evaluate(&self, cache: &mut Cache, b: &Board) -> i32 {
        for p in 0..2 { self.refresh(&mut cache.0[p], b, p); }
        let mut sum = 0i32;
        for (half, p) in [b.stm, b.stm ^ 1].into_iter().enumerate() {
            for (a, w) in cache.0[p].acc.iter().zip(&self.out_w[half * self.h..][..self.h]) { sum += (*a).clamp(0, 255) as i32 * *w as i32; }
        }
        (((sum + self.out_b) as i64 * 400) / (255 * 256)) as i32
    }
}
#[derive(Default)] struct Side { acc: Vec<i16>, bbs: [u64; 12], key: (usize, usize) }
#[derive(Default)] pub struct Cache([Side; 2]);
