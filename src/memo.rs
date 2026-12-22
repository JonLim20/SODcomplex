//! Results of slow steps, kept for a while so the same step is not done twice.
//!
//! A project's code makes the map, and then the panel makes it again from the same settings; a
//! high-quality picture traces the same light again when only the camera moved. The slow steps
//! (shadows, colour-layer masks, cloud shadows) look here first. A result is found by what it
//! was made from: every setting, and a fingerprint of the heights themselves, so a changed map
//! never finds an old result. The least recently used results go first once `ROOM` is full.

use crate::grid::Grid;
use crate::threads::PLock;
use rayon::prelude::*;
use std::sync::{Arc, Mutex};

/// How much memory the kept results may take, in bytes.
const ROOM: usize = if cfg!(target_arch = "wasm32") { 128 << 20 } else { 384 << 20 };

/// (what it was made from, the result), the most recently used last.
static KEPT: Mutex<Vec<(String, Arc<Vec<f32>>)>> = Mutex::new(Vec::new());

/// The kept result of `key`, or `make` it now and keep it. `key` must name the step and
/// everything the result depends on.
pub fn values(key: String, make: impl FnOnce() -> Vec<f32>) -> Arc<Vec<f32>> {
    {
        let mut kept = KEPT.plock();
        if let Some(i) = kept.iter().position(|(k, _)| *k == key) {
            let hit = kept.remove(i);
            let v = hit.1.clone();
            kept.push(hit);
            return v;
        }
    }
    // not held while working, so other steps can look meanwhile
    let v = Arc::new(make());
    let size = |v: &Arc<Vec<f32>>| v.len() * std::mem::size_of::<f32>();
    let mut gone = Vec::new();
    // one result never takes more than a quarter of the room
    if size(&v) <= ROOM / 4 {
        let mut kept = KEPT.plock();
        kept.retain(|(k, _)| *k != key);
        kept.push((key, v.clone()));
        let mut total: usize = kept.iter().map(|(_, v)| size(v)).sum();
        while total > ROOM {
            let old = kept.remove(0);
            total -= size(&old.1);
            gone.push(old);
        }
    }
    drop(gone);
    v
}

/// `values` for a grid.
pub fn grid(key: String, w: usize, h: usize, make: impl FnOnce() -> Grid) -> Grid {
    let v = values(key, || make().data);
    Grid { w, h, data: Arc::try_unwrap(v).unwrap_or_else(|v| (*v).clone()) }
}

/// A fingerprint of some numbers: the same for the same numbers in the same order.
pub fn print_of(v: &[f32]) -> u64 {
    const K: u64 = 0x9E37_79B9_7F4A_7C15;
    let mix = |h: u64, x: u64| {
        let h = (h ^ x).wrapping_mul(K);
        h ^ (h >> 29)
    };
    let parts: Vec<u64> = v
        .par_chunks(1 << 16)
        .map(|c| {
            let mut two = c.chunks_exact(2);
            let mut h = K;
            for p in &mut two {
                h = mix(h, (p[0].to_bits() as u64) << 32 | p[1].to_bits() as u64);
            }
            two.remainder().iter().fold(h, |h, x| mix(h, x.to_bits() as u64))
        })
        .collect();
    parts.into_iter().fold(v.len() as u64, mix)
}

/// A grid's fingerprint, with its size, for a key.
pub fn grid_key(g: &Grid) -> String {
    format!("{}x{} {:016x}", g.w, g.h, print_of(&g.data))
}

/// Forget everything (so tests time the work itself).
#[cfg(test)]
pub fn clear() {
    KEPT.plock().clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_same_step_only() {
        let g = Grid { w: 3, h: 1, data: vec![1.0, 2.0, 3.0] };
        let mut g2 = g.clone();
        g2.data[1] = 2.0000002;
        assert_ne!(grid_key(&g), grid_key(&g2));
        assert_eq!(grid_key(&g), grid_key(&g.clone()));
        let step = |g: &Grid, k: f32| grid(format!("memo test {k} {}", grid_key(g)), g.w, g.h, || g.map(|v| v * k));
        assert_eq!(step(&g, 2.0).data, vec![2.0, 4.0, 6.0]);
        assert_eq!(step(&g, 3.0).data, vec![3.0, 6.0, 9.0]);
        assert_eq!(step(&g, 2.0).data, vec![2.0, 4.0, 6.0]);
        assert_eq!(step(&g2, 2.0).data[1], 4.0000005);
    }
}
