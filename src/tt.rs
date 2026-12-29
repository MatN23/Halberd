//! Lock-free transposition table shared by all search threads (key^data verification).
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
pub const UPPER: u8 = 1; pub const LOWER: u8 = 2; pub const EXACT: u8 = 3;
#[derive(Clone, Copy)] pub struct Entry { pub mv: u16, pub score: i32, pub eval: i32, pub depth: i32, pub bound: u8 }
#[derive(Default)] struct Slot { k: AtomicU64, d: AtomicU64 }
pub struct TT { slots: Vec<[Slot; 2]> }
impl TT {
    pub fn new(mb: usize) -> TT {
        let n = (mb.max(1) << 20) / std::mem::size_of::<[Slot; 2]>();
        let mut slots = Vec::new(); slots.resize_with(n, Default::default); TT { slots }
    }
    pub fn clear(&self) { for b in &self.slots { for s in b { s.k.store(0, Relaxed); s.d.store(0, Relaxed); } } }
    fn index(&self, key: u64) -> usize { ((key as u128 * self.slots.len() as u128) >> 64) as usize }
    pub fn probe(&self, key: u64) -> Option<Entry> {
        for s in &self.slots[self.index(key)] {
            let d = s.d.load(Relaxed);
            if d != 0 && s.k.load(Relaxed) ^ d == key {
                return Some(Entry { mv: d as u16, score: (d >> 16) as i16 as i32, eval: (d >> 32) as i16 as i32,
                    depth: (d >> 48) as u8 as i32, bound: ((d >> 56) & 3) as u8 });
            }
        }
        None
    }
    pub fn store(&self, key: u64, mut mv: u16, score: i32, eval: i32, depth: i32, bound: u8) {
        let b = &self.slots[self.index(key)];
        let d0 = b[0].d.load(Relaxed);
        let same = d0 != 0 && b[0].k.load(Relaxed) ^ d0 == key;
        // Slot 0 keeps the deeper search, slot 1 always takes the newest.
        let s = if d0 == 0 || same || depth >= (d0 >> 48) as u8 as i32 { &b[0] } else { &b[1] };
        if mv == 0 { if let Some(e) = self.probe(key) { mv = e.mv; } }
        let d = mv as u64 | (score as i16 as u16 as u64) << 16 | (eval as i16 as u16 as u64) << 32 | (depth.clamp(0, 255) as u64) << 48 | (bound as u64) << 56;
        s.k.store(key ^ d, Relaxed); s.d.store(d, Relaxed);
    }
    pub fn hashfull(&self) -> usize { self.slots.iter().take(500).flatten().filter(|s| s.d.load(Relaxed) != 0).count() * 1000 / 1000.min(self.slots.len() * 2) }
}
