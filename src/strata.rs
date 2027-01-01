//! Rock layers on the cut sides of the base: a made-up cross-section through the ground.
//!
//! The layers are painted into one picture that runs once around the base. Its columns are places
//! along the outline and its rows go from the ground's surface (top row) to the bottom of the base
//! (last row), so the sides always use the whole picture, however high or low the land is there.
//! Everything is worked out from the real place of each dot, so layers meet at the corners and
//! the same settings always give the same rock.

use crate::clouds::Perlin;
use crate::grid::{lin3, parse_color, Grid, Img};
use crate::threads::PLock;
use rayon::prelude::*;
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, PartialEq)]
pub struct Strata {
    pub on: bool,
    /// the thin band just under the ground, the palest and darkest layers, and the deep rock
    pub colors: [String; 4],
    /// how many layers there are from the highest ground to the bottom of the base
    pub layers: f32,
    /// 1 = the layers rise and fall with the land; 0 = level layers that the land cuts through
    pub follow: f32,
    /// big, slow bends
    pub folds: f32,
    /// uneven thickness, wavy edges, and grain
    pub rough: f32,
    /// how far the layers lean, in degrees, and the compass direction they go down towards
    pub tilt: f32,
    pub tilt_direction: f32,
    /// thickness of the band under the ground, as a share of the block's height
    pub top_band: f32,
    /// how much of the height, from the bottom, is rough deep rock
    pub deep: f32,
    /// how much the layers differ from each other
    pub contrast: f32,
    /// how far the plain base colour shows through: 0 = solid rock, 1 = only the base colour
    pub fade: f32,
    pub seed: u32,
}

impl Default for Strata {
    fn default() -> Self {
        Strata {
            on: false,
            colors: PRESETS[0].1.map(|c| c.to_string()),
            layers: 16.0,
            follow: 0.85,
            folds: 0.25,
            rough: 0.5,
            tilt: 0.0,
            tilt_direction: 90.0,
            top_band: 0.06,
            deep: 0.3,
            contrast: 0.6,
            fade: 0.0,
            seed: 1,
        }
    }
}

/// Ready-made rocks: (name, colours, what it looks like).
pub const PRESETS: [(&str, [&str; 4], &str); 6] = [
    ("Brown rock", ["#c9bba9", "#a48c6d", "#5f4833", "#3c2a1f"], "Brown and grey layers with a pale band under the ground and dark rock below"),
    ("Red canyon", ["#edd3a8", "#dc9159", "#9d472a", "#64301f"], "Orange, cream and rust-red sandstone in level layers that the land cuts through"),
    ("Pale limestone", ["#f3ecda", "#ddd1b5", "#a99b7f", "#85785f"], "Cream and soft grey layers"),
    ("Dark slate", ["#aab1b4", "#7f898f", "#454e57", "#292f36"], "Cool blue-grey layers, leaning to one side"),
    ("Volcanic", ["#a5745a", "#746761", "#35302e", "#1f1b1b"], "Black and ash-grey lava flows, with rust at the top"),
    ("Desert ochre", ["#f0deb4", "#d9b26a", "#a87437", "#6f4a26"], "Yellow and ochre layers in gentle folds"),
];

impl Strata {
    /// One of the `PRESETS`, switched on, keeping the pattern number.
    pub fn preset(i: usize, seed: u32) -> Strata {
        let mut s = Strata { on: true, colors: PRESETS[i].1.map(|c| c.to_string()), seed, ..Default::default() };
        match i {
            1 => (s.follow, s.folds, s.layers, s.deep, s.contrast) = (0.1, 0.12, 20.0, 0.12, 0.8),
            2 => (s.follow, s.layers, s.deep, s.contrast) = (0.5, 22.0, 0.1, 0.55),
            3 => (s.follow, s.layers, s.tilt, s.deep) = (0.3, 28.0, 8.0, 0.2),
            4 => (s.follow, s.layers, s.rough, s.deep) = (0.7, 11.0, 0.8, 0.35),
            5 => (s.follow, s.folds, s.deep) = (0.5, 0.6, 0.12),
            _ => {}
        }
        s
    }

    /// The preset these settings are, whatever the pattern number and transparency.
    pub fn preset_now(&self) -> Option<usize> {
        (0..PRESETS.len()).find(|&i| Strata { on: self.on, fade: self.fade, ..Strata::preset(i, self.seed) } == *self)
    }

    /// The four colours made from one (the base colour).
    pub fn colors_from(base: &str) -> [String; 4] {
        let c = parse_color(base).unwrap_or([0.38, 0.29, 0.14]);
        let to = |t: f32, k: f32| {
            let f = |v: f32| ((v + (t - v) * k) * 255.0).round().clamp(0.0, 255.0) as u8;
            format!("#{:02x}{:02x}{:02x}", f(c[0]), f(c[1]), f(c[2]))
        };
        [to(1.0, 0.55), to(1.0, 0.25), to(0.0, 0.2), to(0.0, 0.5)]
    }

    /// The same settings when both are off, or all the same.
    pub fn same(&self, o: &Strata) -> bool {
        self.on == o.on && (!self.on || self == o)
    }
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a).max(1e-6)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A number from 0 to 1 that belongs to a whole number.
fn hash(k: i32, seed: u32) -> f32 {
    let mut h = (k as u32).wrapping_mul(0x9E37_79B1) ^ seed.wrapping_mul(0x85EB_CA77);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    ((h ^ (h >> 15)) & 0xFF_FFFF) as f32 / 16_777_215.0
}

/// A place on the outline: where it is (cells from the middle, east and south) and the height of
/// the ground there (scene units).
type Spot = [f32; 3];

/// Where column `c` of `n` around the outline is. The way round is the one `build_scene` lays
/// pictures on the sides with: clockwise from the north-west corner, or by angle when the outline
/// isn't the whole rectangle.
fn spot(hm: &Grid, zs: f32, whole: bool, c: usize, n: usize) -> Spot {
    let (ox, oy) = ((hm.w - 1) as f32 / 2.0, (hm.h - 1) as f32 / 2.0);
    let t = c as f32 / (n - 1) as f32;
    if whole {
        let d = t * (4.0 * ox + 4.0 * oy);
        let (x, z) = if d <= 2.0 * ox {
            (d - ox, -oy)
        } else if d <= 2.0 * ox + 2.0 * oy {
            (ox, d - 2.0 * ox - oy)
        } else if d <= 4.0 * ox + 2.0 * oy {
            (ox - (d - 2.0 * ox - 2.0 * oy), oy)
        } else {
            (-ox, oy - (d - 4.0 * ox - 2.0 * oy))
        };
        return [x, z, hm.sample(x + ox, z + oy) / zs];
    }
    // from outside inwards to the first ground
    let a = t * std::f32::consts::TAU - std::f32::consts::PI;
    let (sx, sz) = (a.cos(), a.sin());
    let mut r = ((ox * ox + oy * oy).sqrt()).ceil();
    while r > 0.0 {
        let (x, z) = (sx * r, sz * r);
        let (cx, cy) = ((x + ox).round(), (z + oy).round());
        if cx >= 0.0 && cy >= 0.0 && cx < hm.w as f32 && cy < hm.h as f32 {
            let e = hm.get(cx as usize, cy as usize);
            if e.is_finite() {
                return [x, z, e / zs];
            }
        }
        r -= 0.5;
    }
    [0.0, 0.0, f32::NAN]
}

/// The pictures of the last rocks made, so the quick and the full view (and a high-quality
/// picture) share one.
static MADE: Mutex<Vec<(String, Mips)>> = Mutex::new(Vec::new());

/// The same picture at full height, half, a quarter...: far-off sides are drawn from a lower one,
/// so thin layers don't flicker.
pub type Mips = Arc<Vec<Arc<Img>>>;

/// The rock for the sides of the base. `base_y` is the bottom of the base in scene units, and
/// `base` the plain base colour, which shows through as the rock fades.
pub fn picture(hm: &Grid, zs: f32, base_y: f32, s: &Strata, base: &str) -> Mips {
    let under = if s.fade > 0.0 { base } else { "" };
    let key = format!("{s:?} {under} {zs} {base_y} {}", crate::memo::grid_key(hm));
    if let Some(m) = MADE.plock().iter().find(|m| m.0 == key) {
        return m.1.clone();
    }
    let (w, h) = (((hm.w + hm.h) * 3).clamp(1536, if cfg!(target_arch = "wasm32") { 3072 } else { 6144 }), 384);
    let mut made = vec![Arc::new(paint(hm, zs, base_y, s, base, w, h))];
    while made.last().unwrap().h > 16 {
        let a = made.last().unwrap();
        let mut b = Img::new(a.w, a.h / 2, [0.0; 4]);
        for y in 0..b.h {
            for x in 0..b.w {
                let (p, q) = (a.get(x, y * 2), a.get(x, y * 2 + 1));
                b.set(x, y, [0, 1, 2, 3].map(|k| (p[k] + q[k]) / 2.0));
            }
        }
        made.push(Arc::new(b));
    }
    let made = Arc::new(made);
    let mut kept = MADE.plock();
    if kept.len() >= 2 {
        kept.remove(0);
    }
    kept.push((key, made.clone()));
    made
}

fn paint(hm: &Grid, zs: f32, base_y: f32, s: &Strata, base: &str, w: usize, h: usize) -> Img {
    let whole = !hm.has_missing();
    let mut spots: Vec<Spot> = (0..w).into_par_iter().map(|c| spot(hm, zs, whole, c, w)).collect();
    let low = hm.min_max().0 / zs;
    for p in &mut spots {
        if !p[2].is_finite() {
            p[2] = low;
        }
    }
    let top = spots.iter().fold(f32::MIN, |a, p| a.max(p[2]));
    let tall = (top - base_y).max(1e-6);
    let side = hm.w.max(hm.h) as f32;

    let (slow, fine) = (Perlin::new(s.seed.wrapping_mul(7).wrapping_add(11)), Perlin::new(s.seed.wrapping_mul(7).wrapping_add(12)));
    let layers = s.layers.clamp(2.0, 80.0);
    let rough = s.rough.clamp(0.0, 1.0);
    let follow = s.follow.clamp(0.0, 1.0);
    let lean = s.tilt.clamp(-60.0, 60.0).to_radians().tan();
    let (ta, tb) = (s.tilt_direction.to_radians().sin(), -s.tilt_direction.to_radians().cos());
    let cols = s.colors.each_ref().map(|c| parse_color(c).unwrap_or([0.4, 0.3, 0.2]));
    let (base, fade) = (parse_color(base).unwrap_or([0.38, 0.29, 0.14]), s.fade.clamp(0.0, 1.0));
    let mix = |a: [f32; 3], b: [f32; 3], t: f32| [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * t);

    // what depends on the column alone: how far the layers are pushed down or up there
    let push: Vec<f32> = spots
        .par_iter()
        .map(|p| {
            let (x, z) = (p[0] / side, p[1] / side);
            let bend = slow.noise(x * 1.7, z * 1.7, 0.5) + 0.35 * slow.noise(x * 4.3, z * 4.3, 7.5);
            s.folds.clamp(0.0, 1.0) * bend * 0.45 - lean * (p[0] * ta + p[1] * tb) / tall
        })
        .collect();

    // where the boundaries between layers lie along the outline (they thin and swell), and the
    // thickness of the band under the ground
    let reach = push.iter().fold((0.0f32, 1.0f32), |a, v| (a.0.min(*v), a.1.max(1.0 + *v)));
    let uneven = |p: f32| p + 0.9 * slow.noise(p * 0.37, 3.3, 9.1);
    let first = ((reach.0 - 0.1) * layers).floor() as i32 - 3;
    let count = (((reach.1 + 0.1) * layers).ceil() as i32 + 4 - first) as usize;
    let edges: Vec<Vec<f32>> = (0..count)
        .into_par_iter()
        .map(|i| {
            let k = (first + i as i32) as f32;
            spots.iter().map(|p| k + rough * 0.7 * slow.noise(p[0] / side * 5.0, p[1] / side * 5.0, k * 3.7 + 0.5)).collect()
        })
        .collect();
    let thick: Vec<f32> = spots
        .iter()
        .map(|p| {
            let here = (p[2] - base_y).max(0.0) / tall;
            s.top_band.min(0.5).min(here * 0.4) * (1.0 + rough * 0.7 * slow.noise(p[0] / side * 11.0, p[1] / side * 11.0, 55.5))
        })
        .collect();

    let rows: Vec<Vec<[f32; 4]>> = (0..h)
        .into_par_iter()
        .map(|r| {
            let t = r as f32 / (h - 1) as f32;
            (0..w)
                .map(|c| {
                    let [x, z, ground] = spots[c];
                    let here = (ground - base_y).max(0.0);
                    let y = ground - t * here;
                    let (px, pz, py) = (x / side, z / side, y / side);
                    // depth in layers: following the land, or level
                    let mut d = follow * t + (1.0 - follow) * (top - y) / tall + push[c];
                    let wave = slow.noise(px * 9.0, pz * 9.0, d * 3.0 + 20.0);
                    let ripple = fine.noise(px * 34.0, pz * 34.0, d * 9.0);
                    d += rough * (wave * 0.035 + ripple * 0.011);
                    // layers of different thickness, each thinning and swelling along its way
                    let p = uneven(d * layers);
                    let edge = |k: i32| edges[(k - first).clamp(0, count as i32 - 1) as usize][c];
                    let mut k = p.floor() as i32;
                    let (mut lo, mut hi) = (edge(k), edge(k + 1));
                    if p < lo {
                        (k, hi) = (k - 1, lo);
                        lo = edge(k);
                    } else if p >= hi {
                        (k, lo) = (k + 1, hi);
                        hi = edge(k + 1);
                    }
                    // its shade, between the darkest and the palest, with thin beds inside it
                    let beds = fine.noise(p * 3.1, px * 2.0, pz * 2.0 + 40.0) + 0.6 * fine.noise(p * 7.7, px * 5.0, pz * 5.0 + 80.0);
                    let streak = fine.noise(px * 18.0, pz * 18.0, d * layers * 6.5);
                    let grit = fine.noise(px * 110.0, pz * 110.0, py * 230.0);
                    let con = s.contrast.clamp(0.0, 1.0);
                    let pale = 0.5 + (hash(k, s.seed) - 0.5) * 1.5 * con + beds * 0.42 * con + streak * 0.22 * rough;
                    let mut col = mix(cols[2], cols[1], pale.clamp(0.0, 1.0));
                    // a dark line where two layers meet, on some of them
                    let gap = (p - lo).min(hi - p).max(0.0);
                    let line = (1.0 - smooth(0.0, 0.16, gap)) * (0.15 + 0.35 * hash(k.wrapping_add(900), s.seed)) * con;
                    let mut light = (1.0 - line) * (1.0 + grit * 0.16 * rough);
                    // the rough rock at the bottom
                    if t > 1.0 - s.deep - 0.4 && s.deep > 0.0 {
                        let blot = slow.noise(px * 11.0, pz * 11.0, py * 60.0) + 0.7 * fine.noise(px * 32.0, pz * 32.0, py * 130.0);
                        let deep = smooth(1.0 - s.deep - 0.14, 1.0 - s.deep + 0.14, t + 0.16 * blot * rough.max(0.2));
                        col = mix(col, mix(cols[3], cols[2], (0.18 + 0.75 * blot).clamp(0.0, 0.8)), deep * 0.88);
                        light *= 1.0 + 0.22 * deep * grit;
                    }
                    // the band under the ground: a thread of soil, then the pale band
                    let (under, thick) = (t * here / tall, thick[c]);
                    if under < thick * 1.1 {
                        let band = 1.0 - smooth(thick * 0.8, thick * 1.1, under);
                        let soil = 1.0 - smooth(thick * 0.22, thick * 0.36, under);
                        let pale = [0, 1, 2].map(|i| cols[0][i] * (1.0 + 0.12 * beds + 0.1 * streak));
                        col = mix(col, mix(pale, cols[2], soil * 0.85), band);
                    }
                    // a little darker with depth, as less light gets there
                    light *= 1.0 - 0.14 * t;
                    let o = lin3(mix(col.map(|v| (v * light).clamp(0.0, 1.0)), base, fade));
                    [o[0], o[1], o[2], 1.0]
                })
                .collect()
        })
        .collect();
    let mut img = Img::new(w, h, [0.0; 4]);
    for (y, row) in rows.into_iter().enumerate() {
        img.data[y * w..(y + 1) * w].copy_from_slice(&row);
    }
    img
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hill() -> Grid {
        let mut g = Grid::new(60, 40, 0.0);
        for y in 0..40 {
            for x in 0..60 {
                g.set(x, y, 100.0 + 40.0 * (x as f32 * 0.2).sin() * (y as f32 * 0.15).cos());
            }
        }
        g
    }

    #[test]
    fn layers_join_up_and_differ_by_pattern() {
        let g = hill();
        for i in 0..PRESETS.len() {
            let s = Strata::preset(i, 3);
            assert_eq!(s.preset_now(), Some(i));
            let img = paint(&g, 5.0, 2.0, &s, "#624924", 400, 64);
            // the picture's two ends are the same corner of the model
            for y in 0..64 {
                let (a, b) = (img.get(0, y), img.get(399, y));
                assert!((0..3).all(|k| (a[k] - b[k]).abs() < 1e-3), "{i} row {y}: {a:?} {b:?}");
            }
            assert!(img.data.iter().all(|p| p.iter().all(|v| v.is_finite())));
            assert!(img.data != paint(&g, 5.0, 2.0, &Strata { seed: 4, fade: 0.0, ..s.clone() }, "#624924", 400, 64).data);
            // fully faded, only the base colour is left
            let bare = paint(&g, 5.0, 2.0, &Strata { fade: 1.0, ..s }, "#336699", 400, 64);
            let want = lin3(parse_color("#336699").unwrap());
            assert!(bare.data.iter().all(|p| (0..3).all(|k| (p[k] - want[k]).abs() < 1e-4)));
        }
    }

    #[test]
    fn round_and_flat_models_work() {
        let mut g = hill();
        for y in 0..40 {
            for x in 0..60 {
                if (x as f32 - 29.5).hypot(y as f32 - 19.5) > 18.0 {
                    g.set(x, y, f32::NAN);
                }
            }
        }
        for (g, base) in [(g, 2.0), (Grid::new(20, 20, 5.0), 5.0)] {
            let m = picture(&g, 1.0, base, &Strata::preset(0, 1), "#624924");
            assert!(m.iter().all(|i| i.data.iter().all(|p| p.iter().all(|v| v.is_finite()))));
        }
    }

    /// How long the picture takes (run with --ignored --nocapture).
    #[test]
    #[ignore]
    fn timing() {
        let g = hill().resized(500, 500);
        for w in [3072, 6144] {
            let t = std::time::Instant::now();
            paint(&g, 5.0, 2.0, &Strata::preset(0, 1), "#624924", w, 384);
            println!("{w} x 384: {} ms", t.elapsed().as_millis());
        }
    }
}
