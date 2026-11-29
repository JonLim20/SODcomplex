//! Erosion simulation, after the ideas of erosion tools such as Classic Erosion for Terragen (its
//! parameter set was studied: erosion duration and scale, fluvial strength, rock softness,
//! downcutting and base level, random sedimentation for meanders, thermal erosion with a talus
//! angle, river width, and flow / deposition / wear maps). The method here is JTech3D's own:
//!
//! - water is routed downhill each step over the ground with its lakes filled (priority flood),
//!   collecting flow from every cell above;
//! - running water cuts in where it can carry more sediment than it holds (stream power: flow^0.5
//!   x slope), and drops sediment where it slows (valley floors, lakes, below the base level), a
//!   little unevenly so channels wander;
//! - banks are worn back beside the channels (less downcutting = wider valleys);
//! - slopes steeper than the talus angle slump onto the ground below (thermal erosion).
//!
//! It runs on a grid of at most about 400 cells a side and the change is laid back onto the full
//! grid, so it stays interactive.

use crate::clouds::Perlin;
use crate::grid::Grid;
use std::cmp::Reverse;
use std::collections::BinaryHeap;

/// Where water ran, where sediment settled and where the ground was worn away (each 0..1), for
/// colour layers that follow rivers or sediment.
#[derive(Clone, Debug)]
pub struct ErosionMaps {
    pub w: usize,
    pub h: usize,
    pub flow: Vec<f32>,
    pub deposit: Vec<f32>,
    pub wear: Vec<f32>,
}

#[allow(dead_code)]
impl ErosionMaps {
    /// A map's value at a place (u, v from 0 to 1 across and down).
    pub fn sample(&self, which: &str, u: f32, v: f32) -> f32 {
        let d = match which {
            "rivers" => &self.flow,
            "sediment" => &self.deposit,
            "wear" => &self.wear,
            _ => return 1.0,
        };
        let x = u.clamp(0.0, 1.0) * (self.w.max(2) - 1) as f32;
        let y = v.clamp(0.0, 1.0) * (self.h.max(2) - 1) as f32;
        let (x0, y0) = (x.floor() as usize, y.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(self.w - 1), (y0 + 1).min(self.h - 1));
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let a = d[y0 * self.w + x0] * (1.0 - fx) + d[y0 * self.w + x1] * fx;
        let b = d[y1 * self.w + x0] * (1.0 - fx) + d[y1 * self.w + x1] * fx;
        a * (1.0 - fy) + b * fy
    }

    /// The maps turned the way the grid is (rows and columns swapped, then north-south flipped).
    pub fn transformed(&self, swap: bool, flip: bool) -> ErosionMaps {
        let mut m = self.clone();
        if swap {
            let t = |v: &[f32]| -> Vec<f32> {
                let mut o = vec![0.0; v.len()];
                for y in 0..self.h {
                    for x in 0..self.w {
                        o[x * self.h + y] = v[y * self.w + x];
                    }
                }
                o
            };
            m = ErosionMaps { w: self.h, h: self.w, flow: t(&self.flow), deposit: t(&self.deposit), wear: t(&self.wear) };
        }
        if flip {
            let (w, h) = (m.w, m.h);
            let f = |v: &[f32]| -> Vec<f32> {
                let mut o = vec![0.0; v.len()];
                for y in 0..h {
                    o[y * w..(y + 1) * w].copy_from_slice(&v[(h - 1 - y) * w..(h - y) * w]);
                }
                o
            };
            m = ErosionMaps { w, h, flow: f(&m.flow), deposit: f(&m.deposit), wear: f(&m.wear) };
        }
        m
    }
}

/// What the erosion does (the sliders).
#[derive(Clone, Debug, PartialEq)]
pub struct ErosionSettings {
    /// 0 = off; 1 = a long run (more steps)
    pub amount: f32,
    /// how hard running water cuts (0..2)
    pub fluvial: f32,
    /// how easily the rock gives way (0..1): soft rock is cut by many small gullies right up the
    /// slopes, hard rock only by the big rivers
    pub softness: f32,
    /// rivers cutting down (1) or wearing their banks back into wide valleys (0)
    pub downcutting: f32,
    /// no cutting below this share of the height range (0 = the lowest ground; sea or lake level)
    pub base_level: f32,
    /// slope collapse (0..1): ground steeper than the talus angle (42 degrees at 0, 25 at 1) crumbles
    /// and slides down into scree slopes
    pub thermal: f32,
    pub seed: u32,
}

/// Sortable key for a height (works for negative heights too).
#[inline]
fn key(v: f32) -> u32 {
    let b = v.to_bits();
    if b & 0x8000_0000 != 0 {
        !b
    } else {
        b | 0x8000_0000
    }
}

const NB: [(i32, i32, f32); 8] = [(1, 0, 1.0), (-1, 0, 1.0), (0, 1, 1.0), (0, -1, 1.0), (1, 1, 1.414), (-1, 1, 1.414), (1, -1, 1.414), (-1, -1, 1.414)];

/// Lakes filled (each cell raised to its spill height plus a hair) and the cells in the order
/// water reaches them from the outlets (lowest first).
fn flood(h: &[f32], w: usize, hh: usize, eps: f32) -> (Vec<f32>, Vec<u32>) {
    let n = w * hh;
    let mut f = h.to_vec();
    let mut done = vec![false; n];
    let mut heap: BinaryHeap<Reverse<(u32, u32)>> = BinaryHeap::new();
    let mut order: Vec<u32> = Vec::with_capacity(n);
    // outlets: the map's edges and cells beside missing data
    for y in 0..hh {
        for x in 0..w {
            let i = y * w + x;
            if !h[i].is_finite() {
                done[i] = true;
                continue;
            }
            let edge = x == 0 || y == 0 || x + 1 == w || y + 1 == hh || NB[..4].iter().any(|(dx, dy, _)| !h[((y as i32 + dy) as usize) * w + (x as i32 + dx) as usize].is_finite());
            if edge {
                done[i] = true;
                heap.push(Reverse((key(f[i]), i as u32)));
            }
        }
    }
    while let Some(Reverse((_, i))) = heap.pop() {
        let i = i as usize;
        order.push(i as u32);
        let (x, y) = ((i % w) as i32, (i / w) as i32);
        for (dx, dy, _) in NB {
            let (nx, ny) = (x + dx, y + dy);
            if nx < 0 || ny < 0 || nx >= w as i32 || ny >= hh as i32 {
                continue;
            }
            let j = ny as usize * w + nx as usize;
            if done[j] {
                continue;
            }
            done[j] = true;
            f[j] = f[j].max(f[i] + eps);
            heap.push(Reverse((key(f[j]), j as u32)));
        }
    }
    (f, order)
}

/// Erode a grid. Returns the new heights and the maps (at the grid's own size). `cell` is the
/// cell size in the same units as the heights (for the talus angle).
pub fn erode(g: &Grid, s: &ErosionSettings, cell: f32) -> (Grid, ErosionMaps) {
    let (fw, fh) = (g.w, g.h);
    let (lo, hi) = g.min_max();
    let range = (hi - lo).abs().max(1e-6);
    // work on a grid of at most ~400 cells a side
    let scale = (400.0 / fw.max(fh) as f32).min(1.0);
    let small = if scale < 1.0 { g.scale(scale) } else { g.clone() };
    let (w, h) = (small.w, small.h);
    let n = w * h;
    let cell_s = cell.abs().max(1e-6) * fw.max(2) as f32 / w.max(2) as f32;
    let mut z = small.data.clone();
    let start = z.clone();
    let steps = (6.0 + 34.0 * s.amount.clamp(0.0, 1.0)).round() as usize;
    let base = lo + s.base_level.clamp(0.0, 1.0) * range;
    let eps = range * 1e-6;
    let softness = s.softness.clamp(0.0, 1.0);
    let soft = 0.7 + 0.6 * softness;
    let down = s.downcutting.clamp(0.0, 1.0);
    // (fixed: tested as sliders, they hardly changed the result)
    let sed_rate = 0.6;
    // water drops what it carries on ground flatter than this
    let s_crit = 3.5f32.to_radians().tan();
    // cutting per step where the big rivers run
    let f_ref = 0.8 * s.fluvial.clamp(0.0, 3.0) * soft;
    // channels begin where this many cells drain together (hillsides above are left to slumping)
    // (soft rock: channels start high up the slopes, many fine gullies; hard rock: only big valleys)
    let a_head = (n as f32 / 5000.0 * 6.0f32.powf(1.0 - 2.0 * softness)).max(2.0);
    let mut a_ref = 1.0f32;
    // a little natural unevenness in the rock and in where sediment settles
    let meander = 0.3f32;
    let noise = Perlin::new(s.seed.wrapping_mul(7349).wrapping_add(11));
    let mut deposit = vec![0.0f32; n];
    let mut wear = vec![0.0f32; n];
    let mut area = vec![1.0f32; n];
    let thermal = s.thermal.clamp(0.0, 1.0);
    let talus_h = (42.0 - 17.0 * thermal).to_radians().tan() * cell_s;
    for step in 0..steps {
        let (f, order) = flood(&z, w, h, eps);
        // where each cell's water goes: its steepest lower neighbour on the filled ground
        let mut recv = vec![u32::MAX; n];
        let mut rdist = vec![1.0f32; n];
        for &iu in &order {
            let i = iu as usize;
            let (x, y) = ((i % w) as i32, (i / w) as i32);
            let mut best = 0.0f32;
            for (dx, dy, dd) in NB {
                let (nx, ny) = (x + dx, y + dy);
                if nx < 0 || ny < 0 || nx >= w as i32 || ny >= h as i32 {
                    continue;
                }
                let j = ny as usize * w + nx as usize;
                if !f[j].is_finite() {
                    continue;
                }
                let drop = (f[i] - f[j]) / dd;
                if drop > best {
                    best = drop;
                    recv[i] = j as u32;
                    rdist[i] = dd;
                }
            }
        }
        // flow: every cell passes its water on, from the highest down
        area.iter_mut().for_each(|a| *a = 1.0);
        for &iu in order.iter().rev() {
            let i = iu as usize;
            let r = recv[i];
            if r != u32::MAX {
                area[r as usize] += area[i];
            }
        }
        // the reference drainage (the big rivers' share of the map) is set once
        if step == 0 {
            let mut a: Vec<f32> = (0..n).filter(|&i| z[i].is_finite()).map(|i| area[i]).collect();
            a.sort_by(|p, q| p.partial_cmp(q).unwrap_or(std::cmp::Ordering::Equal));
            a_ref = a.get(a.len() * 99 / 100).copied().unwrap_or(1.0).max(4.0);
        }
        // water cutting down (stream power, solved implicitly so it stays steady): each cell
        // moves toward the height of the cell its water runs to, faster the more water there is.
        // Lowest cells first, so each one's outlet is already cut.
        let mut cut = vec![0.0f32; n];
        let mut eroded = vec![0.0f32; n];
        let mut total_e = 0.0f64;
        let mut count_e = 0usize;
        for &iu in &order {
            let i = iu as usize;
            let r = recv[i];
            if r == u32::MAX || !z[i].is_finite() {
                continue;
            }
            let zr = z[r as usize];
            if z[i] <= zr || f[i] > z[i] + eps * 4.0 || z[i] <= base {
                continue;
            }
            let (x, y) = ((i % w) as f32, (i / w) as f32);
            // the rock's hardness varies a little from place to place
            let hard = (1.0 + 0.8 * meander * noise.noise(x * 0.025, y * 0.025, 5.3)).max(0.2);
            let head = ((area[i] - a_head) / (3.0 * a_head)).clamp(0.0, 1.0);
            if head <= 0.0 {
                continue;
            }
            let fct = f_ref * hard * head * (area[i] / a_ref).sqrt() / rdist[i];
            let znew = ((z[i] + fct * zr) / (1.0 + fct)).max(base);
            let e = (z[i] - znew).max(0.0);
            if e > 0.0 {
                let e_down = e * (0.35 + 0.65 * down);
                z[i] -= e_down;
                cut[i] += e - e_down;
                wear[i] += e_down;
                eroded[i] = e;
                total_e += e as f64;
                count_e += 1;
            }
        }
        let mean_e = if count_e > 0 { (total_e / count_e as f64) as f32 } else { 0.0 };
        // what the water carries settles where it slows: in lakes (filling them flat), below the
        // base level, and where the ground flattens out
        let mut load = vec![0.0f32; n];
        let mut dep = vec![0.0f32; n];
        let mut still = vec![0.0f32; n];
        for &iu in order.iter().rev() {
            let i = iu as usize;
            if !z[i].is_finite() {
                continue;
            }
            let mut s_here = load[i] + eroded[i];
            let r = recv[i];
            if r == u32::MAX {
                continue;
            }
            let depth = f[i] - z[i];
            if depth > eps * 4.0 || z[i] <= base {
                // still water: it settles, spread out over the lake or plain below
                let d = (s_here * sed_rate * if depth > eps * 4.0 { 1.0 } else { 0.5 }).clamp(0.0, s_here);
                still[i] += d;
                load[r as usize] += s_here - d;
                continue;
            }
            let d = {
                let slope = ((z[i] - z[r as usize]) / (rdist[i] * cell_s)).max(0.0);
                let capacity = area[i] * mean_e * slope / s_crit;
                if s_here > capacity {
                    let (x, y) = ((i % w) as f32, (i / w) as f32);
                    let wob = (1.0 + meander * 1.5 * noise.noise(x * 0.09, y * 0.09, step as f32 * 0.37)).max(0.0);
                    (s_here - capacity) * sed_rate * 0.5 * wob
                } else {
                    0.0
                }
            }
            .clamp(0.0, s_here);
            dep[i] += d;
            s_here -= d;
            load[r as usize] += s_here;
        }
        // spread a little so the sediment lies in smooth sheets, not heaps
        let dep = blur(&dep, w, h, 1);
        let still = blur(&blur(&still, w, h, 4), w, h, 4);
        for i in 0..n {
            let d = dep[i] + still[i];
            if z[i].is_finite() && d > 0.0 {
                z[i] += d;
                deposit[i] += d;
            }
        }        // bank erosion: the rest of the cutting wears the higher ground beside each channel back
        for i in 0..n {
            let c = cut[i];
            if c <= 0.0 {
                continue;
            }
            let (x, y) = ((i % w) as i32, (i / w) as i32);
            let mut banks: Vec<usize> = Vec::with_capacity(4);
            for (dx, dy, _) in &NB[..4] {
                let (nx, ny) = (x + dx, y + dy);
                if nx < 0 || ny < 0 || nx >= w as i32 || ny >= h as i32 {
                    continue;
                }
                let j = ny as usize * w + nx as usize;
                if z[j].is_finite() && z[j] > z[i] {
                    banks.push(j);
                }
            }
            if banks.is_empty() {
                z[i] -= c;
                wear[i] += c;
            } else {
                let share = c / banks.len() as f32;
                for j in banks {
                    let take = share.min((z[j] - z[i]).max(0.0) * 0.5);
                    z[j] -= take;
                    wear[j] += take;
                }
            }
        }
        // thermal erosion: slopes steeper than the talus angle slump onto the ground below
        if thermal > 0.0 {
            let rate = 0.15 + 0.35 * thermal;
            let mut dz = vec![0.0f32; n];
            for i in 0..n {
                if !z[i].is_finite() {
                    continue;
                }
                let (x, y) = ((i % w) as i32, (i / w) as i32);
                let mut excess = [0.0f32; 8];
                let mut total = 0.0f32;
                for (k, (dx, dy, dd)) in NB.iter().enumerate() {
                    let (nx, ny) = (x + dx, y + dy);
                    if nx < 0 || ny < 0 || nx >= w as i32 || ny >= h as i32 {
                        continue;
                    }
                    let j = ny as usize * w + nx as usize;
                    if !z[j].is_finite() {
                        continue;
                    }
                    let e = (z[i] - z[j]) - talus_h * dd;
                    if e > 0.0 {
                        excess[k] = e;
                        total += e;
                    }
                }
                if total <= 0.0 {
                    continue;
                }
                let max_e = excess.iter().cloned().fold(0.0, f32::max);
                let moved = rate * max_e * 0.5;
                dz[i] -= moved;
                for (k, (dx, dy, _)) in NB.iter().enumerate() {
                    if excess[k] > 0.0 {
                        let j = ((y + dy) as usize) * w + (x + dx) as usize;
                        dz[j] += moved * excess[k] / total;
                    }
                }
            }
            for i in 0..n {
                if z[i].is_finite() {
                    z[i] += dz[i];
                    if dz[i] < 0.0 {
                        wear[i] -= dz[i];
                    } else {
                        deposit[i] += dz[i] * 0.5;
                    }
                }
            }
        }
    }
    // the change, with the cut channels widened when asked
    let mut delta: Vec<f32> = z.iter().zip(&start).map(|(a, b)| if a.is_finite() && b.is_finite() { a - b } else { 0.0 }).collect();
    // valleys worn back at their banks are also broader (less downcutting = wider)
    let widen = (3.0 * (1.0 - down)).round() as usize;
    if widen > 0 {
        let cuts: Vec<f32> = delta.iter().map(|d| d.min(0.0)).collect();
        let fills: Vec<f32> = delta.iter().map(|d| d.max(0.0)).collect();
        let soft_cuts = blur(&cuts, w, h, widen);
        delta = soft_cuts.iter().zip(&fills).map(|(c, f)| c + f).collect();
    }
    // back to the full grid
    let dgrid = Grid { w, h, data: delta };
    let mut out = g.clone();
    let sx = (w.max(2) - 1) as f32 / (fw.max(2) - 1) as f32;
    let sy = (h.max(2) - 1) as f32 / (fh.max(2) - 1) as f32;
    for y in 0..fh {
        for x in 0..fw {
            let i = y * fw + x;
            if out.data[i].is_finite() {
                out.data[i] += dgrid.sample(x as f32 * sx, y as f32 * sy);
            }
        }
    }
    // the maps, each spread over 0..1 and laid onto the full grid
    let amax = area.iter().cloned().fold(1.0f32, f32::max).ln().max(1.0);
    let flow: Vec<f32> = area.iter().map(|a| (a.max(1.0).ln() / amax).clamp(0.0, 1.0)).collect();
    let norm = |v: &[f32]| -> Vec<f32> {
        let mut s: Vec<f32> = v.iter().cloned().filter(|x| *x > 0.0).collect();
        s.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let top = s.get(s.len() * 98 / 100).copied().unwrap_or(1.0).max(1e-9);
        v.iter().map(|x| (x / top).clamp(0.0, 1.0)).collect()
    };
    let small_maps = ErosionMaps { w, h, flow, deposit: norm(&deposit), wear: norm(&wear) };
    let up = |which: &str| -> Vec<f32> {
        (0..fh)
            .flat_map(|y| (0..fw).map(move |x| (x, y)))
            .map(|(x, y)| small_maps.sample(which, x as f32 / (fw.max(2) - 1) as f32, y as f32 / (fh.max(2) - 1) as f32))
            .collect()
    };
    let maps = ErosionMaps { w: fw, h: fh, flow: up("rivers"), deposit: up("sediment"), wear: up("wear") };
    (out, maps)
}

/// Box blur of radius r (rows then columns), keeping the total.
fn blur(v: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    let pass = |src: &[f32], n: usize, stride: usize, count: usize, step: usize| -> Vec<f32> {
        let mut out = vec![0.0f32; src.len()];
        for line in 0..count {
            let base = line * step;
            let mut pre = vec![0.0f64; n + 1];
            for i in 0..n {
                pre[i + 1] = pre[i] + src[base + i * stride] as f64;
            }
            for i in 0..n {
                let (a, b) = (i.saturating_sub(r), (i + r).min(n - 1));
                out[base + i * stride] = ((pre[b + 1] - pre[a]) / (b + 1 - a) as f64) as f32;
            }
        }
        out
    };
    let a = pass(v, w, 1, h, w);
    pass(&a, h, w, w, 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn erosion_cuts_valleys_and_keeps_holes() {
        let (mut g, _) = crate::terrain::sample("bay", 300, 3);
        g.data[5] = f32::NAN;
        let s = ErosionSettings { amount: 0.5, fluvial: 1.0, softness: 0.5, downcutting: 0.6, base_level: 0.0, thermal: 0.4, seed: 1 };
        let t = std::time::Instant::now();
        let (e, maps) = erode(&g, &s, 30.0);
        eprintln!("erosion 300x300: {:?}", t.elapsed());
        assert!(e.data[5].is_nan());
        let (lo, hi) = g.min_max();
        let mut diff = 0.0f64;
        for (a, b) in e.data.iter().zip(&g.data) {
            if a.is_finite() {
                assert!(b.is_finite());
                diff += (a - b).abs() as f64;
            }
        }
        let mean = diff / e.data.len() as f64;
        eprintln!("mean change {mean} of range {}", hi - lo);
        assert!(mean > 0.0005 * (hi - lo) as f64 && mean < 0.1 * (hi - lo) as f64);
        assert!(maps.flow.iter().all(|v| (0.0..=1.0).contains(v)));
    }

    #[test]
    #[ignore]
    fn erosion_report() {
        for kind in ["redlake", "alpine"] {
            let (g, cell) = crate::terrain::sample(kind, 300, 3);
            let (lo, hi) = g.min_max();
            for fl in [1.0f32, 2.0] {
                let s = ErosionSettings { amount: 1.0, fluvial: fl, softness: 0.5, downcutting: 0.6, base_level: 0.0, thermal: 0.4, seed: 1 };
                let (e, _) = erode(&g, &s, cell);
                let d: Vec<f32> = e.data.iter().zip(&g.data).map(|(a, b)| a - b).filter(|v| v.is_finite()).collect();
                let cutmax = d.iter().cloned().fold(0.0f32, f32::min);
                let fillmax = d.iter().cloned().fold(0.0f32, f32::max);
                let big = d.iter().filter(|v| v.abs() > 0.01 * (hi - lo)).count() as f32 / d.len() as f32;
                eprintln!("{kind} cell {cell} range {} fluvial {fl}: deepest cut {cutmax}, highest fill {fillmax}, share changed >1% {big}", hi - lo);
            }
        }
    }

    #[test]
    #[ignore]
    fn slider_report() {
        for kind in ["redlake", "alpine"] {
            let (g, cell) = crate::terrain::sample(kind, 300, 3);
            let base = ErosionSettings { amount: 1.0, fluvial: 1.0, softness: 0.5, downcutting: 0.6, base_level: 0.0, thermal: 0.4, seed: 1 };
            let (b, _) = erode(&g, &base, cell);
            let total: f64 = b.data.iter().zip(&g.data).filter(|(a, _)| a.is_finite()).map(|(a, o)| (a - o).abs() as f64).sum();
            let cases: Vec<(&str, ErosionSettings)> = vec![
                ("fluvial 0", ErosionSettings { fluvial: 0.0, ..base.clone() }),
                ("fluvial 3", ErosionSettings { fluvial: 3.0, ..base.clone() }),
                ("softness 0", ErosionSettings { softness: 0.0, ..base.clone() }),
                ("softness 1", ErosionSettings { softness: 1.0, ..base.clone() }),
                ("downcutting 0", ErosionSettings { downcutting: 0.0, ..base.clone() }),
                ("downcutting 1", ErosionSettings { downcutting: 1.0, ..base.clone() }),
                ("base_level 0.3", ErosionSettings { base_level: 0.3, ..base.clone() }),
                ("thermal 0", ErosionSettings { thermal: 0.0, ..base.clone() }),
                ("thermal 1", ErosionSettings { thermal: 1.0, ..base.clone() }),
                ("thermal 0.7", ErosionSettings { thermal: 0.7, ..base.clone() }),
            ];
            for (name, s) in cases {
                let (e, _) = erode(&g, &s, cell);
                let d: f64 = e.data.iter().zip(&b.data).filter(|(a, _)| a.is_finite()).map(|(a, o)| (a - o).abs() as f64).sum();
                eprintln!("{kind}: {name}: change vs default = {:.0}% of the default erosion", 100.0 * d / total.max(1e-9));
            }
        }
    }
}
