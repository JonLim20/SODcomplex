//! Terrain details: the elevation data's clean-up, the finer working grid, and the stack of
//! terrain filters (beta.rs) the "Terrain details" panel section edits. Every step passes over the
//! grid once or a few times, so even large grids stay quick.

use crate::grid::Grid;
use rayon::prelude::*;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct TerrainDetail {
    /// clean-up of fine stripes and whole-metre steps in the data (0..1)
    pub clean: f32,
    /// the terrain filters, applied top to bottom
    pub beta: Vec<crate::beta::Filter>,
    /// work on a grid this many times finer (1 = the data's own cells), when filters are on
    pub beta_refine: usize,
}

impl TerrainDetail {
    /// Nothing at all to do (no clean-up and no filters).
    pub fn is_off(&self) -> bool {
        self.clean <= 0.0 && !self.beta_active()
    }

    /// The filter stack has a filter that does something.
    pub fn beta_active(&self) -> bool {
        crate::beta::active(&self.beta)
    }

    /// How many times finer the working grid ends up.
    pub fn total_refine(&self, w: usize, h: usize) -> usize {
        if self.beta_active() && self.beta_refine > 1 {
            self.beta_refine.clamp(1, Self::max_refine(w, h))
        } else {
            1
        }
    }

    /// The most a grid of this size can be refined: up to 12 times, while it stays within about
    /// 1600 cells a side.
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
        let mut parts = Vec::new();
        if self.clean > 0.0 {
            parts.push(format!("clean = {}", n(self.clean)));
        }
        if !self.beta.is_empty() {
            let r = if self.beta_refine > 1 { format!(", beta_refine = {}", self.beta_refine) } else { String::new() };
            parts.push(format!("beta = \"{}\"{r}", crate::beta::to_spec(&self.beta)));
        }
        parts.join(", ")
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

/// Clean-up, the finer grid, then the terrain filters. `cell` is the data's cell size in height
/// units (0 = guess it).
pub fn apply_cell(g: &Grid, d: &TerrainDetail, cell: f32) -> Grid {
    if d.is_off() || g.w < 3 || g.h < 3 {
        return g.clone();
    }
    // a project's code makes its terrain, then the window loads the same: kept for the second
    let key = format!("terrain {d:?} {cell} {}", crate::memo::grid_key(g));
    let k = if d.beta_active() { d.total_refine(g.w, g.h).max(1) } else { 1 };
    crate::memo::grid(key, (g.w - 1) * k + 1, (g.h - 1) * k + 1, || work(g, d, cell))
}

/// The work of `apply_cell`.
fn work(g: &Grid, d: &TerrainDetail, cell: f32) -> Grid {
    let mut g2 = if d.clean > 0.0 { clean(g, d.clean) } else { g.clone() };
    if !d.beta_active() {
        return g2;
    }
    let mut cell_now = cell;
    let k = d.total_refine(g2.w, g2.h);
    if k > 1 {
        g2 = refine(&g2, k);
        cell_now /= k as f32;
    }
    crate::beta::apply(&g2, &d.beta, cell_now)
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
        let d = TerrainDetail { beta: crate::beta::preset("Eroded mountains"), beta_refine: 3, ..TerrainDetail::default() };
        let a = apply(&g, &d);
        let b = apply(&g, &d);
        assert_eq!(a.w, 118);
        assert!(a.data.iter().zip(b.data.iter()).all(|(x, y)| x.to_bits() == y.to_bits()));
        // nothing on: the data as it is
        assert_eq!(apply(&g, &TerrainDetail::default()).data, g.data);
    }
}