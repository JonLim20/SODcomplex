//! Mist and haze for the 3D scene.
//!
//! - **Mist** lies low: it pools over valley floors and water and thins out on slopes and high
//!   ground. It is a stack of see-through sheets draped over the smoothed valley floors, each
//!   fading where it nears the ground, so no hard line shows where mist meets a hillside.
//! - **Haze** is the softening of distance: everything fades towards one colour the farther it
//!   lies from the camera. The renderer mixes it in per pixel (`render3d.rs`, `viewer.html`).

use crate::clouds::Perlin;
use crate::grid::{Grid, Img};
use rayon::prelude::*;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub struct Mist {
    pub on: bool,
    /// how thick it is: 0 = clear .. 1 = hides the valley floors
    pub amount: f32,
    /// how high it stands above the valley floors, as a share of the land's relief
    pub depth: f32,
    /// 0 = an even blanket over everything .. 1 = only in the valleys and over water
    pub settle: f32,
    /// 0 = unbroken .. 1 = drifting banks with clear gaps
    pub patchiness: f32,
    /// size of the banks, as a share of the map's longer side
    pub patch_size: f32,
    pub seed: u32,
    pub color: String,
}

impl Default for Mist {
    fn default() -> Self {
        Mist { on: false, amount: 0.7, depth: 0.2, settle: 0.7, patchiness: 0.4, patch_size: 0.2, seed: 1, color: "#f4f6f8".into() }
    }
}

/// The haze colour that follows the scene's background.
pub const BACKGROUND: &str = "background";

#[derive(Clone, Debug, PartialEq)]
pub struct Haze {
    pub on: bool,
    /// how much the farthest land fades: 0 = not at all .. 1 = completely
    pub amount: f32,
    /// where it begins: 0 = at the near edge of the land .. 1 = at the far edge
    pub start: f32,
    /// a colour, or `BACKGROUND` to melt into the colour behind the model
    pub color: String,
}

impl Default for Haze {
    fn default() -> Self {
        Haze { on: false, amount: 0.6, start: 0.1, color: BACKGROUND.into() }
    }
}

/// Number of sheets in the stack.
const SHEETS: usize = 14;
/// Longer side of a sheet's picture, and of its mesh, in points.
const PICTURE: usize = 320;
const MESH: usize = 64;

/// One sheet of mist: heights (elevation units) at the mesh's corners, and its picture.
pub struct Sheet {
    pub heights: Vec<f32>,
    pub img: Arc<Img>,
}

/// The stack, lowest sheet first. The mesh's `nx` x `ny` corners are spread evenly over the map.
pub struct MistStack {
    pub nx: usize,
    pub ny: usize,
    pub sheets: Vec<Sheet>,
}

impl MistStack {
    /// Whether any mist shows in the mesh cell whose north-west corner is (i, j).
    pub fn shows(&self, sheet: &Sheet, i: usize, j: usize) -> bool {
        let img = &sheet.img;
        let range = |k: usize, n: usize, side: usize| {
            let at = |k: usize| k as f32 / (n - 1) as f32 * (side - 1) as f32;
            (at(k).floor() as usize, (at(k + 1).ceil() as usize).min(side - 1))
        };
        let ((x0, x1), (y0, y1)) = (range(i, self.nx, img.w), range(j, self.ny, img.h));
        (y0..=y1).any(|y| (x0..=x1).any(|x| img.get(x, y)[3] > 0.002))
    }
}

fn smooth(a: f32, b: f32, v: f32) -> f32 {
    let t = ((v - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Each value replaced by `f` of its neighbours within `r`, along rows and then along columns.
fn window(g: &Grid, r: usize, f: impl Fn(&[f32]) -> f32) -> Grid {
    let pass = |g: &Grid| {
        // (turned over, so two passes do both ways)
        let mut out = Grid::new(g.h, g.w, 0.0);
        for y in 0..g.h {
            let row = &g.data[y * g.w..(y + 1) * g.w];
            for x in 0..g.w {
                out.data[x * g.h + y] = f(&row[x.saturating_sub(r)..(x + r + 1).min(g.w)]);
            }
        }
        out
    };
    pass(&pass(g))
}
fn mean(v: &[f32]) -> f32 {
    v.iter().sum::<f32>() / v.len() as f32
}

/// How far up the mist a sheet lies, 0 to 1.
fn up(l: usize) -> f32 {
    (l as f32 + 0.5) / SHEETS as f32
}

/// Work out the mist over a landscape. `water` is the water level, when there is water: mist
/// lies on its surface. None when nothing would show.
pub fn stack(hm: &Grid, m: &Mist, water: Option<f32>) -> Option<MistStack> {
    let amount = m.amount.clamp(0.0, 1.0);
    let (lo, hi) = hm.min_max();
    if !m.on || amount <= 0.0 || hm.w < 2 || hm.h < 2 || !(hi - lo).is_finite() {
        return None;
    }
    let side = hm.w.max(hm.h) as f32;
    let sized = |n: usize| {
        let k = (n as f32 / side).min(1.0);
        (((hm.w as f32 * k).round() as usize).max(2), ((hm.h as f32 * k).round() as usize).max(2))
    };
    let (tw, th) = sized(PICTURE);
    let (nx, ny) = sized(MESH);
    // (the colour isn't part of the slow work)
    let key = format!("mist {:?} {water:?} {}", Mist { color: String::new(), ..m.clone() }, crate::memo::grid_key(hm));
    let made = crate::memo::values(key, || make(hm, m, water, (tw, th), (nx, ny), (lo, hi)));
    let (heights, alphas) = made.split_at(SHEETS * nx * ny);
    let c = crate::grid::lin3(crate::grid::parse_color(&m.color).unwrap_or([0.95; 3]));
    let sheets = heights
        .chunks(nx * ny)
        .zip(alphas.chunks(tw * th))
        .enumerate()
        .map(|(l, (h, a))| {
            // a little darker deep down, so the mist has body
            let c = c.map(|c| c * (0.78 + 0.22 * up(l)));
            Sheet { heights: h.to_vec(), img: Arc::new(Img { w: tw, h: th, data: a.iter().map(|&a| [c[0], c[1], c[2], a]).collect() }) }
        })
        .collect();
    Some(MistStack { nx, ny, sheets })
}

/// Every sheet's corner heights, then every sheet's opacities.
fn make(hm: &Grid, m: &Mist, water: Option<f32>, (tw, th): (usize, usize), (nx, ny): (usize, usize), (lo, hi): (f32, f32)) -> Vec<f32> {
    let ground = |x: f32, y: f32| {
        let v = hm.sample(x, y);
        if v.is_finite() { water.map_or(v, |w| v.max(w)) } else { f32::NAN }
    };
    let lo = water.map_or(lo, |w| lo.max(w)).min(hi);
    let relief = (hi - lo).max(1e-6);
    let depth = m.depth.clamp(0.01, 2.0) * relief;
    let settle = m.settle.clamp(0.0, 1.0);
    let at = |k: usize, n: usize, side: usize| k as f32 / (n - 1) as f32 * (side - 1) as f32;

    // --- the valley floors: the lowest ground nearby, smoothed (on a grid of a few cells per
    // mesh corner). Smoothed by no more than it was widened, it never rises above the ground.
    let (fw, fh) = ((nx * 2).min(tw), (ny * 2).min(th));
    let fs = fw.max(fh);
    let (mut low, mut high) = (Grid::new(fw, fh, 0.0), Grid::new(fw, fh, 0.0));
    for y in 0..fh {
        for x in 0..fw {
            let v = ground(at(x, fw, hm.w), at(y, fh, hm.h));
            // (missing land never counts as the lowest, nor as the highest)
            low.set(x, y, if v.is_finite() { v } else { hi });
            high.set(x, y, if v.is_finite() { v } else { lo });
        }
    }
    let r = (fs / 64).max(1);
    let floor = {
        let lowest = window(&low, r * 3, |v| v.iter().copied().fold(f32::INFINITY, f32::min));
        (0..3).fold(lowest, |g, _| window(&g, r, mean))
    };
    // how much mist a place holds: level valley floors keep it, steep and high ground doesn't
    let wide = (0..2).fold(floor.clone(), |g, _| window(&g, fs / 6, mean));
    let spread = {
        let (a, b) = (window(&floor, r * 2, |v| v.iter().copied().fold(f32::INFINITY, f32::min)), window(&floor, r * 2, |v| v.iter().copied().fold(f32::NEG_INFINITY, f32::max)));
        Grid { w: fw, h: fh, data: a.data.iter().zip(&b.data).map(|(a, b)| b - a).collect() }
    };
    let mut holds = Grid::new(fw, fh, 0.0);
    for i in 0..holds.data.len() {
        let f = floor.data[i];
        let above = smooth(0.02, 0.22, (f - wide.data[i]) / relief);
        let steep = smooth(1.0, 4.0, spread.data[i] / depth);
        let tall = smooth(0.45, 0.9, (f - lo) / relief) * 0.7;
        holds.data[i] = 1.0 - settle * above.max(steep).max(tall);
    }
    let holds = window(&holds, r, mean);

    // --- the sheets, each at a share of the way up the mist
    let mut out = Vec::with_capacity(SHEETS * (nx * ny + tw * th));
    let corner = |g: &Grid, i: usize, j: usize| g.sample(at(i, nx, fw), at(j, ny, fh));
    let mut base = Grid::new(nx, ny, 0.0);
    let mut tall = Grid::new(nx, ny, 0.0);
    for j in 0..ny {
        for i in 0..nx {
            base.set(i, j, corner(&floor, i, j));
            tall.set(i, j, depth * (0.35 + 0.65 * corner(&holds, i, j)));
        }
    }
    for l in 0..SHEETS {
        out.extend(base.data.iter().zip(&tall.data).map(|(b, t)| b + t * up(l)));
    }

    // soft edges at the map's border and along a cut-out shape
    let (inside, rim) = {
        let mut g = Grid::new(tw + 2, th + 2, 0.0);
        for y in 0..th {
            for x in 0..tw {
                g.set(x + 1, y + 1, if hm.sample(at(x, tw, hm.w), at(y, th, hm.h)).is_finite() { 1.0 } else { 0.0 });
            }
        }
        let r = (tw.max(th) / 110).max(1);
        // (beyond the border counts as outside)
        let n = (2 * r + 1) as f32;
        let sum = |v: &[f32]| v.iter().sum::<f32>() / n;
        // (a place on a straight border still has this much inside around it)
        (window(&g, r, sum), (r + 1) as f32 / n)
    };
    let noise: Vec<Perlin> = (0..4).map(|o| Perlin::new(m.seed.wrapping_add(701 + o))).collect();
    let fbm = |x: f32, y: f32, z: f32| -> f32 { noise.iter().enumerate().map(|(o, p)| p.noise(x * (1 << o) as f32, y * (1 << o) as f32, z * (1 << o) as f32) / (1 << o) as f32).sum() };
    let f = 1.0 / (m.patch_size.clamp(0.01, 2.0) * tw.max(th) as f32);
    let patchy = m.patchiness.clamp(0.0, 1.0);
    // the sheets share the thickness, the lower ones holding more of it
    let share: Vec<f32> = (0..SHEETS).map(|l| 1.0 - 0.6 * up(l)).collect();
    let all: f32 = share.iter().sum();
    let clear = (1.0 - m.amount.clamp(0.0, 1.0) * 0.985f32).ln() * 1.9;
    let pictures: Vec<Vec<f32>> = (0..SHEETS)
        .into_par_iter()
        .map(|l| {
            let u = up(l);
            let mut a = vec![0.0f32; tw * th];
            for y in 0..th {
                for x in 0..tw {
                    let (bx, by) = (at(x, tw, nx), at(y, th, ny));
                    let edge = smooth(rim, 1.0, inside.get(x + 1, y + 1));
                    let hold = holds.sample(at(x, tw, fw), at(y, th, fh));
                    let g = ground(at(x, tw, hm.w), at(y, th, hm.h));
                    if edge <= 0.0 || hold <= 0.01 || !g.is_finite() {
                        continue;
                    }
                    // fade out as the sheet nears the ground (less so over flat floors, where the
                    // lowest sheets lie right on it)
                    let over = base.sample(bx, by) + tall.sample(bx, by) * u - g;
                    let near = smooth(0.0, 0.22 * depth, over);
                    if near <= 0.0 {
                        continue;
                    }
                    let (px, py) = (x as f32 * f, y as f32 * f);
                    let n = fbm(px, py, u * 0.6);
                    // an uneven top, and gaps between the banks
                    let top = 1.0 - 0.5 * (0.5 - 0.7 * fbm(px * 1.7 + 31.7, py * 1.7, 3.1)).clamp(0.0, 1.0);
                    let body = smooth(0.0, 0.45, top - u);
                    let bank = 1.0 + patchy * (smooth(0.32, 0.72, 0.5 + 0.75 * n) * 1.3 - 1.0);
                    a[y * tw + x] = 1.0 - (clear * share[l] / all * edge * hold * near * body * bank).exp();
                }
            }
            a
        })
        .collect();
    for p in pictures {
        out.extend(p);
    }
    out
}

/// How far into the haze each thing lies, for one view: 0 up to `from`, then rising to the
/// full amount at `to` (distances from the camera along its line of sight).
#[derive(Clone)]
pub struct HazeView {
    pub color: [f32; 3],
    /// the colour in display values (filled in by the renderer)
    pub shown: [f32; 3],
    /// `at` for evenly spaced distances from `from` to `to` (working it out for every pixel of
    /// every sheet is slow)
    table: Vec<f32>,
    amount: f32,
    from: f32,
    to: f32,
}

impl HazeView {
    /// `near` and `far` are the distances of the land's nearest and farthest corners; `across`
    /// is how wide the land is (width and height added, halved). Looking straight down, every place is about as far away, so the
    /// haze stays faint there instead of filling the small difference between hill and valley.
    pub fn new(h: &Haze, color: [f32; 3], near: f32, far: f32, across: f32) -> Option<HazeView> {
        if !h.on || h.amount <= 0.0 {
            return None;
        }
        let deep = (far - near).max(across * 0.8).max(1e-6);
        let from = near + deep * h.start.clamp(0.0, 0.95);
        let mut v = HazeView { color, shown: color, table: Vec::new(), amount: h.amount.min(1.0), from, to: near + deep };
        v.table = (0..=256).map(|i| v.at(from + (v.to - from) * i as f32 / 256.0)).collect();
        Some(v)
    }
    /// `at`, looked up.
    #[inline]
    pub fn share(&self, dist: f32) -> f32 {
        let x = ((dist - self.from) / (self.to - self.from)).clamp(0.0, 1.0) * 256.0;
        let i = (x as usize).min(255);
        self.table[i] + (self.table[i + 1] - self.table[i]) * (x - i as f32)
    }
    /// The share of haze colour at a distance.
    #[inline]
    pub fn at(&self, dist: f32) -> f32 {
        let t = ((dist - self.from) / (self.to - self.from)).clamp(0.0, 1.0);
        // light lost over a distance, scaled to reach the amount at the far edge
        self.amount * (1.0 - (-1.5 * t).exp()) / (1.0 - (-1.5f32).exp())
    }
    /// A colour as it looks at a distance. (Mixed in display values like the see-through parts:
    /// mixed as light, dark forest would turn pale long before anything else.)
    #[inline]
    pub fn over(&self, c: [f32; 3], dist: f32, enc: impl Fn(f32) -> f32, dec: impl Fn(f32) -> f32) -> [f32; 3] {
        let k = self.share(dist);
        if k <= 0.0 {
            return c;
        }
        std::array::from_fn(|i| dec(enc(c[i]) * (1.0 - k) + enc(self.color[i]) * k))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A valley running north-south between two ridges.
    fn valley() -> Grid {
        let (w, h) = (120, 90);
        Grid { w, h, data: (0..w * h).map(|i| 100.0 + ((i % w) as f32 / 119.0 * 2.0 - 1.0).powi(2) * 800.0).collect() }
    }
    /// The share of light mist takes away above a place.
    fn hidden(s: &MistStack, u: f32, v: f32) -> f32 {
        1.0 - s.sheets.iter().map(|s| 1.0 - s.img.sample_uv(u, v)[3]).product::<f32>()
    }

    #[test]
    fn mist_lies_in_the_valley_and_not_on_the_ridges() {
        let m = Mist { on: true, patchiness: 0.0, ..Default::default() };
        let s = stack(&valley(), &m, None).unwrap();
        assert!(hidden(&s, 0.5, 0.5) > 0.35, "{}", hidden(&s, 0.5, 0.5));
        assert!(hidden(&s, 0.06, 0.5) < 0.05, "{}", hidden(&s, 0.06, 0.5));
        // and fades out at the map's edge
        assert!(hidden(&s, 0.5, 0.0) < 0.02);
        assert!(s.sheets.iter().all(|s| s.heights.iter().all(|h| h.is_finite()) && s.img.data.iter().all(|p| (0.0..=1.0).contains(&p[3]))));
    }

    #[test]
    fn more_mist_hides_more_and_none_is_none() {
        let at = |amount: f32| stack(&valley(), &Mist { on: true, amount, ..Default::default() }, None).map_or(0.0, |s| hidden(&s, 0.5, 0.5));
        assert!(at(0.0) == 0.0 && at(0.3) > 0.0 && at(0.3) < at(0.6) && at(0.6) < at(1.0));
        assert!(stack(&valley(), &Mist::default(), None).is_none());
    }

    #[test]
    fn mist_rests_on_the_water() {
        let m = Mist { on: true, patchiness: 0.0, ..Default::default() };
        let s = stack(&valley(), &m, Some(300.0)).unwrap();
        assert!(s.sheets[0].heights.iter().all(|&h| h >= 300.0));
        assert!(hidden(&s, 0.5, 0.5) > 0.35);
    }

    #[test]
    fn cut_out_and_flat_land_are_fine() {
        let mut g = valley();
        for y in 0..g.h {
            for x in 0..30 {
                g.set(x, y, f32::NAN);
            }
        }
        let m = Mist { on: true, settle: 0.0, ..Default::default() };
        let s = stack(&g, &m, None).unwrap();
        assert!(hidden(&s, 0.1, 0.5) == 0.0);
        assert!(s.sheets.iter().all(|s| s.heights.iter().all(|h| h.is_finite())));
        let flat = stack(&Grid::new(20, 20, 5.0), &m, None);
        assert!(flat.unwrap().sheets.iter().all(|s| s.heights.iter().all(|h| h.is_finite())));
    }

    #[test]
    fn haze_grows_with_distance_up_to_its_amount() {
        let h = HazeView::new(&Haze { on: true, amount: 0.6, start: 0.2, ..Default::default() }, [1.0; 3], 100.0, 200.0, 100.0).unwrap();
        assert_eq!(h.at(110.0), 0.0);
        assert!(h.at(130.0) > 0.0 && h.at(130.0) < h.at(170.0));
        assert!((h.at(200.0) - 0.6).abs() < 1e-5 && (h.at(900.0) - 0.6).abs() < 1e-5);
        assert!(HazeView::new(&Haze::default(), [1.0; 3], 0.0, 1.0, 1.0).is_none());
    }
}
