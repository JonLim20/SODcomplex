//! Terrain detail: quick, deterministic ways to make coarse elevation data look natural up close
//! (fractal rock texture, channels carved along the paths water takes, softened slopes and
//! rock strata). Every step passes over the grid once or a few times, so even large grids stay
//! quick; grids are only refined when small.

use crate::clouds::Perlin;
use crate::grid::Grid;
use rayon::prelude::*;

#[derive(Clone, Debug, PartialEq)]
pub struct TerrainDetail {
    /// the tick box: terrain detail on or off (the sliders keep their values either way)
    pub enabled: bool,
    /// most times finer the grid may be made before adding detail (1..12; only up to about 1600
    /// cells a side, so big data isn't slowed down). Refining adds natural detail between the
    /// data's cells, as rough as the data itself is at its finest.
    pub refine: usize,
    /// fractal rock texture, strongest on steep ground (0..2)
    pub roughness: f32,
    /// size of that texture, in cells of the refined grid
    pub roughness_size: f32,
    /// 0 = rounded bumps, 1 = sharp ridged crests, up to 4 = alpine horns and knife-edge ridges
    pub ridged: f32,
    /// channels carved along where water would flow (0..2)
    pub gullies: f32,
    /// rock strata: stepped ledges (0..1) and how many across the height range
    pub terraces: f32,
    pub terrace_count: f32,
    /// how wavy, tilted and uneven the strata are (0 = even, level layers; 1 = very irregular)
    pub strata_irregular: f32,
    pub seed: u32,
    /// debris: rock fall and scree heaped at the foot of slopes, only scattered on flat ground
    /// (0..1), the size of its blocks in cells, and where they lie
    pub debris: f32,
    pub debris_size: f32,
    pub debris_seed: u32,
    /// clean-up of fine stripes and whole-metre steps in the data (0..1), applied even with the
    /// detail box unticked
    pub clean: f32,
    /// erosion simulation (water cutting valleys and laying down sediment, slopes slumping):
    /// how long it runs (0 = off, 1 = long), then its settings (see erosion.rs)
    pub erosion: f32,
    pub fluvial: f32,
    pub softness: f32,
    pub downcutting: f32,
    pub base_level: f32,
    pub thermal: f32,
    /// Terrain Details Beta: the filter stack, applied top to bottom after the classic detail
    pub beta: Vec<crate::beta::Filter>,
    /// the beta section's own refining (used when the classic section isn't refining)
    pub beta_refine: usize,
}

impl Default for TerrainDetail {
    fn default() -> Self {
        // the starting sliders when the box is first ticked
        TerrainDetail {
            enabled: false,
            refine: 3,
            roughness: 0.6,
            roughness_size: 8.0,
            ridged: 0.7,
            gullies: 0.6,
            terraces: 0.0,
            terrace_count: 12.0,
            strata_irregular: 0.0,
            seed: 1,
            debris: 0.0,
            debris_size: 2.0,
            debris_seed: 1,
            clean: 0.0,
            erosion: 0.0,
            fluvial: 1.0,
            softness: 0.5,
            downcutting: 0.6,
            base_level: 0.0,
            thermal: 0.3,
            beta: Vec::new(),
            beta_refine: 1,
        }
    }
}

impl TerrainDetail {
    /// Older saved projects named a landscape preset; these are its slider values.
    pub fn preset(name: &str) -> TerrainDetail {
        let p = |refine, roughness, roughness_size, ridged, gullies, _weathering: f32, terraces, terrace_count| TerrainDetail {
            enabled: true,
            refine,
            roughness,
            roughness_size,
            ridged,
            gullies,
            terraces,
            terrace_count,
            ..TerrainDetail::default()
        };
        match name {
            "desert" => p(3, 0.55, 5.0, 0.65, 0.45, 0.25, 0.55, 16.0),
            "alpine" => p(3, 0.7, 9.0, 0.85, 0.75, 0.2, 0.0, 12.0),
            "hills" => p(3, 0.25, 14.0, 0.0, 0.35, 0.6, 0.0, 12.0),
            "badlands" => p(3, 0.45, 4.0, 0.45, 1.0, 0.1, 0.35, 24.0),
            "off" => TerrainDetail::default(),
            _ => TerrainDetail { enabled: true, ..TerrainDetail::default() },
        }
    }

    /// Nothing at all to do (no clean-up, no detail and no beta filters).
    pub fn is_off(&self) -> bool {
        self.clean <= 0.0 && !self.detail_active() && !self.beta_active()
    }

    /// The Terrain Details Beta stack has a filter that does something.
    pub fn beta_active(&self) -> bool {
        crate::beta::active(&self.beta)
    }

    /// How many times finer the working grid ends up (classic refining, or the beta section's).
    pub fn total_refine(&self, w: usize, h: usize) -> usize {
        if self.detail_active() {
            self.refine_for(w, h)
        } else if self.beta_active() && self.beta_refine > 1 {
            self.beta_refine.clamp(1, Self::max_refine(w, h))
        } else {
            1
        }
    }

    /// The detail sliders are ticked on and do something.
    pub fn detail_active(&self) -> bool {
        self.enabled && !(self.refine <= 1 && self.roughness <= 0.0 && self.gullies <= 0.0 && self.terraces <= 0.0 && self.debris <= 0.0 && self.ridged <= 1.0 && self.erosion <= 0.0)
    }

    /// The erosion simulation's settings, when it's on.
    pub fn erosion_settings(&self) -> Option<crate::erosion::ErosionSettings> {
        (self.enabled && self.erosion > 0.0).then(|| crate::erosion::ErosionSettings {
            amount: self.erosion,
            fluvial: self.fluvial,
            softness: self.softness,
            downcutting: self.downcutting,
            base_level: self.base_level,
            thermal: self.thermal,
            seed: self.seed,
        })
    }

    /// How strongly the mountains are reshaped into alpine horns (0..1, from Sharp crests 1..4).
    pub fn alpine(&self) -> f32 {
        ((self.ridged - 1.0) / 3.0).clamp(0.0, 1.0)
    }

    /// The refinement actually used for a grid of this size.
    pub fn refine_for(&self, w: usize, h: usize) -> usize {
        self.refine.clamp(1, Self::max_refine(w, h))
    }

    /// The most a grid of this size can be refined (the top of the refine slider): up to 12
    /// times, while it stays within about 1600 cells a side.
    pub fn max_refine(w: usize, h: usize) -> usize {
        let mut k = 12;
        while k > 1 && (w.max(h).max(2) - 1) * k + 1 > 1600 {
            k -= 1;
        }
        k
    }

    /// The code arguments (for use_heightmap and add_terrain_detail).
    pub fn code_args(&self) -> String {
        let n = |v: f32| {
            let r = (v * 1000.0).round() / 1000.0;
            if r == r.trunc() {
                format!("{}", r as i64)
            } else {
                format!("{r}")
            }
        };
        let erosion = if self.erosion > 0.0 {
            format!(
                ",\n  erosion = {}, fluvial = {}, softness = {}, downcutting = {}, base_level = {}, thermal = {}",
                n(self.erosion),
                n(self.fluvial),
                n(self.softness),
                n(self.downcutting),
                n(self.base_level),
                n(self.thermal)
            )
        } else {
            String::new()
        };
        let beta = if self.beta.is_empty() {
            String::new()
        } else {
            let r = if self.beta_refine > 1 { format!(", beta_refine = {}", self.beta_refine) } else { String::new() };
            format!(",\n  beta = \"{}\"{r}", crate::beta::to_spec(&self.beta))
        };
        format!(
            "terrain = {}, clean = {}, refine = {}, roughness = {}, roughness_size = {}, ridged = {}, gullies = {}, terraces = {}, terrace_count = {}, strata_irregular = {}, detail_seed = {},\n  debris = {}, debris_size = {}, debris_seed = {}",
            if self.enabled { "TRUE" } else { "FALSE" },
            n(self.clean),
            self.refine,
            n(self.roughness),
            n(self.roughness_size),
            n(self.ridged),
            n(self.gullies),
            n(self.terraces),
            n(self.terrace_count),
            n(self.strata_irregular),
            self.seed,
            n(self.debris),
            n(self.debris_size),
            self.debris_seed
        ) + &erosion
            + &beta
    }
}

/// Catmull-Rom refinement by a whole factor (missing values fall back to bilinear).
fn refine(g: &Grid, k: usize) -> Grid {
    if k <= 1 {
        return g.clone();
    }
    let (nw, nh) = ((g.w - 1) * k + 1, (g.h - 1) * k + 1);
    let cr = |p0: f32, p1: f32, p2: f32, p3: f32, t: f32| {
        let t2 = t * t;
        let t3 = t2 * t;
        0.5 * (2.0 * p1 + (-p0 + p2) * t + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2 + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t3)
    };
    let at = |x: isize, y: isize| g.get(x.clamp(0, g.w as isize - 1) as usize, y.clamp(0, g.h as isize - 1) as usize);
    let rows: Vec<Vec<f32>> = (0..nh)
        .into_par_iter()
        .map(|y| {
            let fy = y as f32 / k as f32;
            let y1 = fy.floor() as isize;
            let ty = fy - y1 as f32;
            (0..nw)
                .map(|x| {
                    let fx = x as f32 / k as f32;
                    let x1 = fx.floor() as isize;
                    let tx = fx - x1 as f32;
                    let mut col = [0.0f32; 4];
                    let mut ok = true;
                    for (j, c) in col.iter_mut().enumerate() {
                        let yy = y1 - 1 + j as isize;
                        let r = [at(x1 - 1, yy), at(x1, yy), at(x1 + 1, yy), at(x1 + 2, yy)];
                        if r.iter().any(|v| !v.is_finite()) {
                            ok = false;
                            break;
                        }
                        *c = cr(r[0], r[1], r[2], r[3], tx);
                    }
                    if ok {
                        cr(col[0], col[1], col[2], col[3], ty)
                    } else {
                        g.sample(fx, fy)
                    }
                })
                .collect()
        })
        .collect();
    Grid { w: nw, h: nh, data: rows.into_iter().flatten().collect() }
}

/// Natural detail between the data's cells after refining by k: fractal noise whose strength
/// follows how rough the data is at its finest at each place (craggy ground gets craggy detail,
/// smooth plains stay smooth). The noise is zero at the data's own cells, so their heights stay.
fn sub_cell_detail(g: &mut Grid, src: &Grid, k: usize, seed: u32) {
    let (sw, sh) = (src.w, src.h);
    // the data's finest roughness: how far each cell stands from the mean of its neighbours
    let mut rough = vec![0.0f32; sw * sh];
    for y in 0..sh {
        for x in 0..sw {
            let c = src.get(x, y);
            if !c.is_finite() {
                continue;
            }
            let (mut s, mut n) = (0.0f32, 0.0f32);
            for (dx, dy) in [(-1i32, 0i32), (1, 0), (0, -1), (0, 1), (-1, -1), (1, 1), (-1, 1), (1, -1)] {
                let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                if nx < 0 || ny < 0 || nx >= sw as i32 || ny >= sh as i32 {
                    continue;
                }
                let v = src.get(nx as usize, ny as usize);
                if v.is_finite() {
                    s += v;
                    n += 1.0;
                }
            }
            if n > 0.0 {
                rough[y * sw + x] = (c - s / n).abs();
            }
        }
    }
    // spread a little, so the detail's strength changes smoothly
    let rough = Grid { w: sw, h: sh, data: blur3(&rough, sw, sh) };
    let octaves: Vec<Perlin> = (0..4).map(|o| Perlin::new(seed.wrapping_mul(97).wrapping_add(1000 + o))).collect();
    let (w, h) = (g.w, g.h);
    let kf = k as f32;
    let add: Vec<f32> = (0..h)
        .into_par_iter()
        .flat_map_iter(|y| {
            let octaves = &octaves;
            let rough = &rough;
            (0..w).map(move |x| {
                let (u, v) = (x as f32 / kf, y as f32 / kf);
                let amp = rough.sample(u, v) * 1.6;
                let (mut sum, mut a, mut f) = (0.0f32, 1.0f32, 1.0f32);
                for p in octaves {
                    sum += a * p.noise(u * f, v * f, 0.37);
                    a *= 0.6;
                    f *= 2.0;
                }
                sum * amp
            })
        })
        .collect();
    for (z, a) in g.data.iter_mut().zip(add) {
        if z.is_finite() {
            *z += a;
        }
    }
}

/// Local steepness of each cell, 0..1 (relative to the steep end of the grid).
fn steepness(g: &Grid) -> Vec<f32> {
    let (w, h) = (g.w, g.h);
    let mut s = vec![0.0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let c = g.get(x, y);
            if !c.is_finite() {
                continue;
            }
            let gx = g.get((x + 1).min(w - 1), y) - g.get(x.saturating_sub(1), y);
            let gy = g.get(x, (y + 1).min(h - 1)) - g.get(x, y.saturating_sub(1));
            let m = (gx * gx + gy * gy).sqrt();
            s[y * w + x] = if m.is_finite() { m } else { 0.0 };
        }
    }
    // the 95th percentile counts as fully steep
    let mut v: Vec<f32> = s.iter().step_by((s.len() / 50_000).max(1)).copied().collect();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let top = v.get((v.len() as f32 * 0.95) as usize).copied().unwrap_or(1.0).max(1e-6);
    for x in s.iter_mut() {
        *x = (*x / top).min(1.0);
    }
    s
}

/// How much water would pass through each cell (D8 steepest descent, highest cells first).
fn flow(g: &Grid) -> Vec<f32> {
    let (w, h) = (g.w, g.h);
    let n = w * h;
    let mut order: Vec<u32> = (0..n as u32).filter(|&i| g.data[i as usize].is_finite()).collect();
    // highest first; ties by index so the result never changes between runs
    order.sort_by(|&a, &b| g.data[b as usize].partial_cmp(&g.data[a as usize]).unwrap_or(std::cmp::Ordering::Equal).then(a.cmp(&b)));
    let mut acc = vec![1.0f32; n];
    for &i in &order {
        let i = i as usize;
        let (x, y) = (i % w, i / w);
        let z = g.data[i];
        let mut best = None;
        let mut drop = 0.0f32;
        for (dx, dy, dist) in [(-1i32, 0i32, 1.0f32), (1, 0, 1.0), (0, -1, 1.0), (0, 1, 1.0), (-1, -1, 1.414), (1, -1, 1.414), (-1, 1, 1.414), (1, 1, 1.414)] {
            let (nx, ny) = (x as i32 + dx, y as i32 + dy);
            if nx < 0 || ny < 0 || nx >= w as i32 || ny >= h as i32 {
                continue;
            }
            let j = ny as usize * w + nx as usize;
            let zz = g.data[j];
            if zz.is_finite() && (z - zz) / dist > drop {
                drop = (z - zz) / dist;
                best = Some(j);
            }
        }
        if let Some(j) = best {
            acc[j] += acc[i];
        }
    }
    acc
}

fn blur3(v: &[f32], w: usize, h: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; v.len()];
    for y in 0..h {
        for x in 0..w {
            let mut s = 0.0;
            let mut c = 0.0;
            for dy in -1i32..=1 {
                for dx in -1i32..=1 {
                    let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                    if nx >= 0 && ny >= 0 && nx < w as i32 && ny < h as i32 {
                        let k = if dx == 0 && dy == 0 { 2.0 } else { 1.0 };
                        s += v[ny as usize * w + nx as usize] * k;
                        c += k;
                    }
                }
            }
            out[y * w + x] = s / c;
        }
    }
    out
}

/// Add the chosen detail to a grid. The same settings always give the same result.
/// Remove thin stripes and whole-metre steps: 3x3 median passes (thin lines vanish, real edges
/// stay) with a little smoothing.
pub fn clean(g: &Grid, strength: f32) -> Grid {
    let s = strength.clamp(0.0, 1.0);
    if s <= 0.0 {
        return g.clone();
    }
    let passes = 1 + (s * 2.0).round() as usize;
    let (w, h) = (g.w, g.h);
    let mut cur = g.data.clone();
    for _ in 0..passes {
        let src = &cur;
        let med: Vec<f32> = (0..h)
            .into_par_iter()
            .flat_map_iter(|y| {
                (0..w).map(move |x| {
                    let c = src[y * w + x];
                    if !c.is_finite() {
                        return c;
                    }
                    let mut v = [0.0f32; 9];
                    let mut n = 0;
                    for dy in -1i32..=1 {
                        for dx in -1i32..=1 {
                            let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                            if nx >= 0 && ny >= 0 && nx < w as i32 && ny < h as i32 {
                                let z = src[ny as usize * w + nx as usize];
                                if z.is_finite() {
                                    v[n] = z;
                                    n += 1;
                                }
                            }
                        }
                    }
                    let v = &mut v[..n];
                    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
                    v[n / 2]
                })
            })
            .collect();
        let filled: Vec<f32> = med.iter().map(|z| if z.is_finite() { *z } else { 0.0 }).collect();
        let soft = blur3(&filled, w, h);
        cur = med.iter().zip(soft.iter()).map(|(m, b)| if m.is_finite() { m + (b - m) * s * 0.5 } else { *m }).collect();
    }
    Grid { w, h, data: cur }
}

pub fn apply(g: &Grid, d: &TerrainDetail) -> Grid {
    apply_cell(g, d, 0.0)
}

/// As apply, knowing the data's cell size (in height units; 0 = guess it), which the erosion
/// simulation's talus angle needs. The classic terrain detail first, then the Terrain Details
/// Beta filter stack on what it made.
pub fn apply_cell(g: &Grid, d: &TerrainDetail, cell: f32) -> Grid {
    let out = apply_classic(g, d, cell);
    if !d.beta_active() || out.w < 3 || out.h < 3 {
        return out;
    }
    // the cell size of the grid the beta filters get: after the classic refining, or the beta
    // section's own refining when the classic one isn't refining
    let k_classic = if d.detail_active() { d.refine_for(g.w, g.h) } else { 1 };
    let mut cell_now = if cell > 0.0 { cell / k_classic as f32 } else { 0.0 };
    let mut g2 = out;
    if k_classic == 1 && d.beta_refine > 1 {
        let k = d.beta_refine.clamp(1, TerrainDetail::max_refine(g2.w, g2.h));
        if k > 1 {
            g2 = refine(&g2, k);
            cell_now /= k as f32;
        }
    }
    crate::beta::apply(&g2, &d.beta, cell_now)
}

/// The classic terrain detail (the former "Terrain detail" section, still run for projects and
/// presets that use it).
pub(crate) fn apply_classic(g: &Grid, d: &TerrainDetail, cell: f32) -> Grid {
    if d.clean <= 0.0 && !d.detail_active() || g.w < 3 || g.h < 3 {
        return g.clone();
    }
    // clean-up first, on the data's own cells (where its stripes are one cell wide)
    let cleaned;
    let g = if d.clean > 0.0 {
        cleaned = clean(g, d.clean);
        &cleaned
    } else {
        g
    };
    if !d.detail_active() {
        return g.clone();
    }
    let k = d.refine_for(g.w, g.h);
    let src = g;
    let mut g = refine(src, k);
    if k > 1 {
        sub_cell_detail(&mut g, src, k, d.seed);
    }
    let (w, h) = (g.w, g.h);
    let (lo, hi) = g.min_max();
    let range = (hi - lo).abs().max(1e-6);
    // 0. alpine crests: beyond 1, "Sharp crests" also reshapes the mountains themselves into
    // pointed horns and knife-edge ridges above broad valleys
    let alp = d.alpine();
    if alp > 0.0 {
        alpine(&mut g, alp, range);
    }
    let steep = steepness(&g);

    // 1. rock strata: flat ledges and steeper risers, wobbling a little so they aren't contours
    if d.terraces > 0.0 && d.terrace_count >= 1.0 {
        let step = range / d.terrace_count;
        let wobble = Perlin::new(d.seed.wrapping_add(17));
        let sharp = 1.0 + 4.0 * d.terraces;
        // irregular strata: broad folds, finer kinks and a dip across the map bend the layers;
        // each layer gets its own thickness and hardness (0 = the even, level layers)
        let irr = d.strata_irregular.clamp(0.0, 1.0);
        let fold = Perlin::new(d.seed.wrapping_add(71));
        let kink = Perlin::new(d.seed.wrapping_add(113));
        let dip_dir = hash01(3, 5, d.seed) * std::f32::consts::TAU;
        let (dip_x, dip_y) = (dip_dir.cos() * irr * 1.5 / w.max(h) as f32, dip_dir.sin() * irr * 1.5 / w.max(h) as f32);
        let pad = 12i64;
        let n_layers = d.terrace_count.ceil() as i64;
        // layer boundaries in even-layer units, from -pad to n_layers + pad
        let thick: Vec<f32> = (-pad..n_layers + pad).map(|k| 1.0 + irr * 1.4 * (hash01(k, 11, d.seed) - 0.5)).collect();
        let mut bounds = vec![-(pad as f32)];
        for t in &thick {
            let b = *bounds.last().unwrap() + t;
            bounds.push(b);
        }
        let hard: Vec<f32> = (-pad..n_layers + pad).map(|k| sharp * (1.0 + irr * 1.2 * (hash01(k, 29, d.seed) - 0.5))).collect();
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                let z = g.data[i];
                if !z.is_finite() {
                    continue;
                }
                let (fx, fy) = (x as f32, y as f32);
                let mut warp = wobble.noise(fx * 0.02, fy * 0.02, 0.4) * 0.35;
                if irr > 0.0 {
                    warp += irr * (fold.noise(fx * 0.007, fy * 0.007, 1.3) * 1.6 + kink.noise(fx * 0.05, fy * 0.05, 2.1) * 0.45) + (fx * dip_x + fy * dip_y) * n_layers as f32 * 0.25;
                }
                let t = (z - lo) / step + warp;
                let shaped = if irr <= 0.0 {
                    let f = t - t.floor();
                    t.floor() + f.powf(sharp)
                } else {
                    // which uneven layer t falls in, and how far through it
                    let k = bounds.partition_point(|b| *b <= t).saturating_sub(1).min(thick.len() - 1);
                    let f = ((t - bounds[k]) / thick[k]).clamp(0.0, 1.0);
                    bounds[k] + thick[k] * f.powf(hard[k])
                };
                let zt = lo + (shaped - warp) * step;
                // strongest on the slopes, where strata show; flat ground stays as it is
                let s = d.terraces * (0.25 + 0.75 * steep[i]);
                g.data[i] = z + (zt - z) * s;
            }
        }
    }

    // 2. fractal rock texture, stronger on steep ground
    if d.roughness > 0.0 {
        let octaves: Vec<Perlin> = (0..4).map(|o| Perlin::new(d.seed.wrapping_mul(31).wrapping_add(o))).collect();
        let f0 = 1.0 / d.roughness_size.max(1.0);
        // beyond 1, the crests get narrower, sharper and a little taller
        let amp = d.roughness * range * 0.025 * (1.0 + 0.35 * (d.ridged - 1.0).clamp(0.0, 3.0));
        let ridged = d.ridged.clamp(0.0, 1.0);
        let sharpen = 1.0 / (1.0 + (d.ridged - 1.0).clamp(0.0, 3.0) * 1.5);
        let gref = &g;
        let add: Vec<f32> = (0..h)
            .into_par_iter()
            .flat_map_iter(|y| {
                let octaves = &octaves;
                let steep = &steep;
                (0..w).map(move |x| {
                    let i = y * w + x;
                    if !gref.data[i].is_finite() {
                        return 0.0;
                    }
                    let (mut sum, mut a, mut f) = (0.0f32, 1.0f32, f0);
                    for p in octaves {
                        let n = p.noise(x as f32 * f, y as f32 * f, 0.7);
                        // ridged noise: sharp crests from folded noise
                        let r = 0.5 - n.abs().powf(sharpen);
                        sum += a * (n * (1.0 - ridged) + r * ridged);
                        a *= 0.5;
                        f *= 2.03;
                    }
                    sum * amp * (0.08 + 0.92 * steep[i] * steep[i].sqrt())
                })
            })
            .collect();
        for (z, a) in g.data.iter_mut().zip(add) {
            if z.is_finite() {
                *z += a;
            }
        }
    }

    // 2b. erosion simulation: water cutting valleys and laying down sediment, slopes slumping
    if let Some(es) = d.erosion_settings() {
        // the cell size of the refined grid; guessed, when not known, as a grid spanning about
        // four times its height range
        let c = if cell > 0.0 { cell / k as f32 } else { range * 4.0 / w.max(h) as f32 };
        g = crate::erosion::erode(&g, &es, c).0;
    }

    // 3. channels carved along the paths water takes (fluvial pathways)
    if d.gullies > 0.0 {
        let acc = flow(&g);
        let maxacc = acc.iter().cloned().fold(1.0f32, f32::max).ln().max(1.0);
        let min_acc = (w.max(h) as f32 / 40.0).max(6.0);
        let raw: Vec<f32> = acc
            .iter()
            .map(|&a| {
                if a < min_acc {
                    0.0
                } else {
                    let t = ((a.ln() - min_acc.ln()) / (maxacc - min_acc.ln()).max(1e-3)).clamp(0.0, 1.0);
                    t.sqrt()
                }
            })
            .collect();
        // widen the channels a little so they read as valleys, not scratches
        let carve = blur3(&blur3(&raw, w, h), w, h);
        let depth = d.gullies * range * 0.045;
        let steep_now = steepness(&g);
        for (i, z) in g.data.iter_mut().enumerate() {
            if z.is_finite() {
                // rivers cut into slopes; on flat ground (lake beds, plains) they barely show
                *z -= carve[i] * depth * (0.15 + 0.85 * steep_now[i].sqrt());
            }
        }
    }

    // 5. debris: scree aprons heaped at the foot of slopes, and fallen blocks scattered mostly
    // there (only a few on open flat ground)
    if d.debris > 0.0 {
        debris(&mut g, d, range);
    }
    g
}

/// Running minimum (or maximum) over a window of radius r along rows, then columns.
fn minmax_filter(v: &[f32], w: usize, h: usize, r: usize, max: bool) -> Vec<f32> {
    let pick = move |a: f32, b: f32| if max { a.max(b) } else { a.min(b) };
    let init = if max { f32::NEG_INFINITY } else { f32::INFINITY };
    let rows: Vec<f32> = (0..h)
        .into_par_iter()
        .flat_map_iter(|y| {
            let row = &v[y * w..(y + 1) * w];
            (0..w).map(move |x| {
                let (a, b) = (x.saturating_sub(r), (x + r).min(w - 1));
                row[a..=b].iter().filter(|z| z.is_finite()).fold(init, |m, z| pick(m, *z))
            })
        })
        .collect();
    let cols: Vec<Vec<f32>> = (0..w)
        .into_par_iter()
        .map(|x| {
            let col: Vec<f32> = (0..h).map(|y| rows[y * w + x]).collect();
            (0..h)
                .map(|y| {
                    let (a, b) = (y.saturating_sub(r), (y + r).min(h - 1));
                    col[a..=b].iter().filter(|z| z.is_finite()).fold(init, |m, z| pick(m, *z))
                })
                .collect()
        })
        .collect();
    let mut out = vec![0.0f32; w * h];
    for (x, c) in cols.into_iter().enumerate() {
        for (y, z) in c.into_iter().enumerate() {
            out[y * w + x] = z;
        }
    }
    out
}

/// Box blur of radius r (rows then columns, from running sums).
fn box_blur(v: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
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

/// Alpine reshaping: each place's height between its surroundings' low and high points is
/// raised to a power above 1, so summits narrow into horns, ridges into knife edges, and
/// valley floors widen (as glaciers carve them). Flat country barely changes.
fn alpine(g: &mut Grid, amount: f32, range: f32) {
    let (w, h) = (g.w, g.h);
    let r = (w.max(h) / 30).max(4);
    let lo = box_blur(&minmax_filter(&g.data, w, h, r, false).iter().map(|z| if z.is_finite() { *z } else { 0.0 }).collect::<Vec<_>>(), w, h, r / 2);
    let hi = box_blur(&minmax_filter(&g.data, w, h, r, true).iter().map(|z| if z.is_finite() { *z } else { 0.0 }).collect::<Vec<_>>(), w, h, r / 2);
    let k = 1.0 + amount * 3.0;
    // summits are lifted a little, so the horns stand up above the ridges
    let lift = 0.45 * amount;
    for (i, z) in g.data.iter_mut().enumerate() {
        if !z.is_finite() {
            continue;
        }
        let (a, b) = (lo[i].min(*z), hi[i].max(*z));
        let span = b - a;
        if span <= 1e-6 {
            continue;
        }
        let t = (*z - a) / span;
        let shaped = a + span * t.powf(k) * (1.0 + lift * t.powi(8));
        // only where there is real relief to sharpen
        let s = (span / (range * 0.06)).clamp(0.0, 1.0);
        let wgt = s * s * (3.0 - 2.0 * s);
        *z += (shaped - *z) * wgt;
    }
}

/// A repeatable random number 0..1 for a lattice point.
fn hash01(x: i64, y: i64, seed: u32) -> f32 {
    let mut h = (x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (y as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F) ^ (seed as u64).wrapping_mul(0x1656_67B1_9E37_79F9);
    h ^= h >> 31;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 29;
    (h >> 40) as f32 / (1u64 << 24) as f32
}

fn debris(g: &mut Grid, d: &TerrainDetail, range: f32) {
    let (w, h) = (g.w, g.h);
    let steep = steepness(g);
    // how much steep ground lies just uphill: the slope above, spread a few cells downhill
    let mut above = steep.clone();
    for _ in 0..3 {
        above = blur3(&above, w, h);
    }
    let fill: Vec<f32> = g.data.iter().map(|z| if z.is_finite() { *z } else { 0.0 }).collect();
    let smooth = blur3(&blur3(&fill, w, h), w, h);
    // the foot of a slope: steep ground nearby, gentler here, and lying in a hollow
    let foot: Vec<f32> = (0..w * h)
        .map(|i| {
            let hollow = ((smooth[i] - fill[i]) / (range * 0.004).max(1e-6)).clamp(0.0, 1.0);
            ((above[i] * 1.6).min(1.0) * (1.0 - steep[i] * 0.7) * (0.45 + 0.55 * hollow)).clamp(0.0, 1.0)
        })
        .collect();
    // a gentle scree apron where material collects
    let apron_h = d.debris * range * 0.012;
    let apron = blur3(&foot, w, h);
    for (i, z) in g.data.iter_mut().enumerate() {
        if z.is_finite() {
            *z += apron[i] * apron_h;
        }
    }
    // fallen blocks: one chance per lattice square of about the block size, far likelier at the
    // foot of slopes than on open flats
    let size = d.debris_size.clamp(0.5, 40.0);
    let spacing = (size * 1.7).max(1.2);
    // block height follows how steep the steep ground is (rise per cell), so blocks read at any
    // vertical scale
    let cell_rise = {
        let mut gr: Vec<f32> = Vec::new();
        let step = ((w * h) / 40_000).max(1);
        let mut i = 0;
        while i < w * h {
            let (x, y) = (i % w, i / w);
            if x + 1 < w && y + 1 < h {
                let (a, b, c) = (g.data[i], g.data[i + 1], g.data[i + w]);
                if a.is_finite() && b.is_finite() && c.is_finite() {
                    gr.push(((b - a).powi(2) + (c - a).powi(2)).sqrt());
                }
            }
            i += step;
        }
        gr.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        gr.get((gr.len() as f32 * 0.9) as usize).copied().unwrap_or(range / w.max(h) as f32).max(range / w.max(h) as f32) * 0.55
    };
    let (nx, ny) = ((w as f32 / spacing).ceil() as i64 + 1, (h as f32 / spacing).ceil() as i64 + 1);
    for j in 0..ny {
        for i in 0..nx {
            let cx = (i as f32 + hash01(i, j, d.debris_seed)) * spacing;
            let cy = (j as f32 + hash01(i, j, d.debris_seed.wrapping_add(101))) * spacing;
            if cx >= w as f32 || cy >= h as f32 {
                continue;
            }
            let k = (cy as usize).min(h - 1) * w + (cx as usize).min(w - 1);
            if !g.data[k].is_finite() {
                continue;
            }
            // mostly at the foot of slopes; only a sparse scattering on open flats
            let density = d.debris * 0.75 * (0.03 + 0.97 * foot[k] * foot[k]);
            if hash01(i, j, d.debris_seed.wrapping_add(202)) >= density {
                continue;
            }
            let r = size * (0.45 + 0.55 * hash01(i, j, d.debris_seed.wrapping_add(303)));
            let peak = r * cell_rise * 0.45 * (0.6 + 0.8 * hash01(i, j, d.debris_seed.wrapping_add(404)));
            let (x0, x1) = ((cx - r).floor().max(0.0) as usize, ((cx + r).ceil() as usize).min(w - 1));
            let (y0, y1) = ((cy - r).floor().max(0.0) as usize, ((cy + r).ceil() as usize).min(h - 1));
            for y in y0..=y1 {
                for x in x0..=x1 {
                    let dd = ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)) / (r * r);
                    if dd < 1.0 {
                        let z = &mut g.data[y * w + x];
                        if z.is_finite() {
                            // a rounded block: high in the middle, easing to the ground
                            *z += peak * (1.0 - dd).powf(0.6);
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn same_result_each_time() {
        let mut g = Grid::new(40, 30, 0.0);
        for y in 0..30 {
            for x in 0..40 {
                g.set(x, y, ((x as f32 * 0.3).sin() + (y as f32 * 0.2).cos()) * 100.0);
            }
        }
        let d = TerrainDetail::preset("desert");
        let a = apply(&g, &d);
        let b = apply(&g, &d);
        assert_eq!(a.w, 118);
        assert!(a.data.iter().zip(b.data.iter()).all(|(x, y)| x == y));
    }
}
