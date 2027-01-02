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
    /// how softly one layer passes into the next: 0 = crisp, rippled borders, 1 = they melt together
    pub soft: f32,
    /// short dark and pale streaks along the layers, and speckle
    pub grain: f32,
    /// threads of mineral along the layers and across them
    pub veins: f32,
    /// stones and lenses caught in the rock
    pub inclusions: f32,
    /// the colour of the veins and of most of the stones
    pub spot: String,
    /// how far the plain base colour shows through: 0 = solid rock, 1 = only the base colour
    pub fade: f32,
    /// how much the finished picture is sharpened (0..`raster::SHARPEN_MAX`; 0 = as painted)
    pub sharpen: f32,
    pub seed: u32,
    /// painted small, while a slider is dragged (never saved)
    pub quick: bool,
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
            soft: 0.5,
            grain: 0.65,
            veins: 0.35,
            inclusions: 0.45,
            spot: "#8a5238".into(),
            fade: 0.0,
            sharpen: 0.0,
            seed: 1,
            quick: false,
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
        let (spot, grain, veins, inclusions) = match i {
            1 => ("#f0d9b0", 0.4, 0.15, 0.12),
            2 => ("#8a7a66", 0.35, 0.12, 0.25),
            3 => ("#c9ced0", 0.5, 0.4, 0.06),
            4 => ("#9c4a2c", 0.6, 0.15, 0.6),
            5 => ("#8f4f27", 0.45, 0.3, 0.2),
            _ => return s,
        };
        (s.spot, s.grain, s.veins, s.inclusions) = (spot.into(), grain, veins, inclusions);
        s
    }

    /// How much grain, veins and stones there are, beside those of preset `i`: 0 = none, 0.5 = as
    /// the preset comes, 1 = as much as there can be. None when they were set one by one.
    pub fn detail(&self, i: usize) -> Option<f32> {
        let p = Strata::preset(i, self.seed);
        let d = if self.grain <= p.grain { self.grain / p.grain * 0.5 } else { 0.5 + (self.grain - p.grain) / (1.0 - p.grain) * 0.5 };
        let mut t = self.clone();
        t.set_detail(i, d);
        ((t.veins - self.veins).abs() < 2e-3 && (t.inclusions - self.inclusions).abs() < 2e-3).then_some(d)
    }

    pub fn set_detail(&mut self, i: usize, d: f32) {
        let p = Strata::preset(i, self.seed);
        let to = |v: f32| if d <= 0.5 { v * 2.0 * d } else { v + (1.0 - v) * (d - 0.5) * 2.0 };
        (self.grain, self.veins, self.inclusions) = (to(p.grain), to(p.veins), to(p.inclusions));
    }

    /// Preset `i` with this rock's pattern number, transparency and sharpness, which belong to no
    /// rock in particular.
    pub fn restyled(&self, i: usize) -> Strata {
        Strata { fade: self.fade, sharpen: self.sharpen, ..Strata::preset(i, self.seed) }
    }

    /// The preset these settings are, whatever the pattern number, transparency
    /// and sharpness.
    pub fn preset_now(&self) -> Option<usize> {
        (0..PRESETS.len()).find(|&i| Strata { on: self.on, ..self.restyled(i) } == *self)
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
    let keep = |made: Mips, most: usize| {
        let mut kept = MADE.plock();
        while kept.len() >= most {
            kept.remove(0);
        }
        kept.push((key.clone(), made.clone()));
        made
    };
    if s.sharpen > 0.0 {
        // from the plain picture, which is kept as well: moving the slider needn't paint it again
        let plain = picture(hm, zs, base_y, &Strata { sharpen: 0.0, ..s.clone() }, base);
        // how many columns are as long as one row is high, at the full height
        let (lo, hi) = hm.min_max();
        let tall = ((lo + hi) / 2.0 / zs - base_y).max(1e-3);
        let square = tall / plain[0].h as f32 * plain[0].w as f32 / (2.0 * (hm.w + hm.h) as f32);
        // each height on its own, so the effect is as strong on a far-off side as on a near one
        return keep(Arc::new(plain.iter().map(|m| Arc::new(sharpen(m, s.sharpen, square * (plain[0].h / m.h) as f32))).collect()), 3);
    }
    let (w, h) = (((hm.w + hm.h) * 3).clamp(1536, if cfg!(target_arch = "wasm32") { 3072 } else { 6144 }), 384);
    let (w, h) = if s.quick { (w / 2, h / 2) } else { (w, h) };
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
    keep(Arc::new(made), 2)
}

/// Sharpen a painted picture, in which `square` columns are as long as one row is high.
fn sharpen(img: &Img, amount: f32, square: f32) -> Img {
    /// how many rows the mask reaches
    const ROWS: f32 = 1.6;
    let across = (ROWS * square).clamp(0.7, 8.0);
    // the picture's ends are the same place: carry on round the corner on both sides
    let (w, pad) = (img.w, ((across * 4.0).ceil() as usize).min(img.w - 1));
    let mut wide = Img::new(w + 2 * pad, img.h, [0.0; 4]);
    for (to, from) in wide.data.chunks_mut(w + 2 * pad).zip(img.data.chunks(w)) {
        to[pad..pad + w].copy_from_slice(from);
        to[..pad].copy_from_slice(&from[w - 1 - pad..w - 1]);
        to[pad + w..].copy_from_slice(&from[1..1 + pad]);
    }
    let wide = crate::raster::unsharp(&wide, amount, across, ROWS);
    let mut out = img.clone();
    for (to, from) in out.data.chunks_mut(w).zip(wide.data.chunks(w + 2 * pad)) {
        to.copy_from_slice(&from[pad..pad + w]);
    }
    out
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

    let (soft, grain, veins, stones) = (s.soft.clamp(0.0, 1.0), s.grain.clamp(0.0, 1.0), s.veins.clamp(0.0, 1.0), s.inclusions.clamp(0.0, 1.0));
    let con = s.contrast.clamp(0.0, 1.0);
    let spot_col = parse_color(&s.spot).unwrap_or([0.6, 0.4, 0.3]);
    // stones lie on a loose lattice: this many around the whole outline and from top to bottom,
    // about three times as long as they are high
    let around = 150i32;
    let down = (tall / side * 110.0).round().clamp(7.0, 40.0);

    let rows: Vec<Vec<[f32; 4]>> = (0..h)
        .into_par_iter()
        .map(|r| {
            let t = r as f32 / (h - 1) as f32;
            // how deep each place is (0 at the top to 1 at the bottom, moved by folds and waves)
            let flat = |c: usize| {
                let here = (spots[c][2] - base_y).max(0.0);
                follow * t + (1.0 - follow) * (top - spots[c][2] + t * here) / tall + push[c]
            };
            // the broad waves and blotches change slowly along the row: worked out at every
            // eighth place, and straight lines in between
            const STEP: usize = 8;
            let slowly = |f: &dyn Fn(usize) -> f32| -> Vec<f32> {
                let at: Vec<f32> = (0..=(w - 1).div_ceil(STEP)).map(|i| f((i * STEP).min(w - 1))).collect();
                (0..w)
                    .map(|c| {
                        let i = c / STEP;
                        let span = ((i + 1) * STEP).min(w - 1).saturating_sub(i * STEP).max(1);
                        at[i] + (at[(i + 1).min(at.len() - 1)] - at[i]) * (c - i * STEP) as f32 / span as f32
                    })
                    .collect()
            };
            let along = |c: usize, f: f32| (spots[c][0] / side * f, spots[c][1] / side * f);
            let waves = slowly(&|c| {
                let (x, z) = along(c, 9.0);
                slow.noise(x, z, flat(c) * 3.0 + 20.0)
            });
            let near_deep = s.deep > 0.0 && t > 1.0 - s.deep - 0.4;
            let blots = if near_deep {
                slowly(&|c| {
                    let (x, z) = along(c, 11.0);
                    slow.noise(x, z, (spots[c][2] - t * (spots[c][2] - base_y).max(0.0)) / side * 60.0)
                })
            } else {
                Vec::new()
            };
            let deep_at: Vec<f32> = (0..w)
                .map(|c| {
                    let d = flat(c) + rough * waves[c] * 0.035;
                    // small ripples, fewer of them as the borders are made smoother
                    let ripple = rough * (1.0 - soft);
                    if ripple <= 0.0 {
                        return d;
                    }
                    let (x, z) = along(c, 34.0);
                    d + ripple * 0.011 * fine.noise(x, z, d * 9.0)
                })
                .collect();
            let bed_at: Vec<f32> = deep_at.iter().map(|d| uneven(d * layers)).collect();
            (0..w)
                .map(|c| {
                    let [x, z, ground] = spots[c];
                    let here = (ground - base_y).max(0.0);
                    let y = ground - t * here;
                    let (px, pz, py) = (x / side, z / side, y / side);
                    let (d, p) = (deep_at[c], bed_at[c]);
                    // how much of a layer one dot of the picture covers, across and down: borders
                    // are blended over that much, so they never show as steps
                    let dot = {
                        // (the picture's two ends are the same place)
                        let (a, b) = (if c == 0 { w - 2 } else { c - 1 }, if c == w - 1 { 1 } else { c + 1 });
                        let across = (bed_at[b] - bed_at[a]).abs() / 2.0;
                        across + layers * (follow + (1.0 - follow) * here / tall) * 1.2 / (h - 1) as f32
                    };
                    // the layer here: different thickness, each thinning and swelling along its way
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
                    // (half and half with the next layer right at the border)
                    let (gap, next) = if p - lo < hi - p { ((p - lo).max(0.0), k - 1) } else { ((hi - p).max(0.0), k + 1) };
                    let blend = (dot * 1.1).max(soft * soft * 0.5).min((hi - lo) * 0.5);
                    let other = 0.5 * (1.0 - smooth(0.0, blend, gap));
                    let own = |k: i32, what: i32| hash(k.wrapping_add(what), s.seed);
                    let shade = own(k, 0) + (own(next, 0) - own(k, 0)) * other;
                    // its shade, between the darkest and the palest, with thin beds inside it
                    let beds = fine.noise(p * 3.1, px * 2.0, pz * 2.0 + 40.0) + 0.6 * fine.noise(p * 7.7, px * 5.0, pz * 5.0 + 80.0);
                    let grit = fine.noise(px * 110.0, pz * 110.0, py * 230.0);
                    let mut pale = 0.5 + (shade - 0.5) * 1.5 * con + beds * 0.42 * con;
                    let mut light = 1.0 + grit * (0.1 * rough + 0.22 * grain);
                    // grain: short streaks along the layers, dark wisps and paler ones between
                    if grain > 0.0 {
                        let long = fine.noise(px * 21.0, pz * 21.0, d * 58.0);
                        let short = fine.noise(px * 44.0, pz * 44.0 + 30.0, d * 74.0);
                        let wisp = smooth(0.06, 0.5, long + 0.45 * short);
                        light *= 1.0 - 0.52 * grain * wisp;
                        pale += grain * 0.38 * (-long - 0.4 * short).max(0.0);
                    }
                    let mut col = mix(cols[2], cols[1], pale.clamp(0.0, 1.0));
                    // a dark line where two layers meet, on some of them
                    let wide = (0.14 + 0.12 * soft).max(dot * 1.5);
                    light *= 1.0 - (1.0 - smooth(0.0, wide, gap)) * (0.15 + 0.35 * own(k.max(next), 900)) * con * (1.0 - 0.55 * soft);
                    // the rough rock at the bottom
                    let mut deep = 0.0;
                    if near_deep {
                        let blot = blots[c] + 0.7 * fine.noise(px * 32.0, pz * 32.0, py * 130.0);
                        deep = smooth(1.0 - s.deep - 0.14, 1.0 - s.deep + 0.14, t + 0.16 * blot * rough.max(0.2));
                        col = mix(col, mix(cols[3], cols[2], (0.18 + 0.75 * blot).clamp(0.0, 0.8)), deep * 0.88);
                        light *= 1.0 + 0.22 * deep * grit;
                    }
                    // mineral veins: broken threads along the layers, and a few steep ones
                    if veins > 0.0 {
                        let flow = slow.noise(px * 4.0, pz * 4.0, d * 15.0 + 60.0);
                        let steep = slow.noise(px * 9.0 + d * 2.0, pz * 9.0 - d * 2.0, 31.0 + d * 1.5);
                        let broken = smooth(-0.15, 0.3, fine.noise(px * 9.0, pz * 9.0, d * 7.0 + 12.0));
                        let thread = (1.0 - smooth(0.02, 0.1, flow.abs())) * broken;
                        let dyke = (1.0 - smooth(0.006, 0.03, steep.abs())) * smooth(0.0, 0.3, broken - 0.45);
                        col = mix(col, mix(spot_col, cols[0], 0.3), veins * (0.7 * thread).max(0.8 * dyke));
                    }
                    // stones and lenses caught in the rock, more of them further down
                    if stones > 0.0 {
                        let (u, v) = (c as f32 / (w - 1) as f32 * around as f32, d * down);
                        // broken, angular outlines
                        let wobble = 0.55 * fine.noise(px * 71.0, pz * 71.0, v * 1.9) + 0.3 * fine.noise(px * 172.0, pz * 172.0, v * 4.6);
                        let (cu, cv) = ((u - 0.5).floor() as i32, (v - 0.5).floor() as i32);
                        for (i, j) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                            let (gu, gv) = (cu + i, cv + j);
                            let id = gu.rem_euclid(around).wrapping_add(gv.wrapping_mul(7919));
                            let rnd = |n: i32| hash(id.wrapping_mul(8).wrapping_add(n), s.seed ^ 0x5bd1);
                            if rnd(0) > stones * (0.22 + 0.7 * deep.max(t * 0.35)) {
                                continue;
                            }
                            let size = 0.13 + 0.37 * rnd(1) * rnd(1);
                            let du = (u - gu as f32 - 0.5 - 0.3 * (rnd(2) - 0.5)) / size;
                            let dv = (v - gv as f32 - 0.5 - 0.3 * (rnd(3) - 0.5)) / (size * (0.4 + 0.6 * rnd(4)));
                            let far = (du * du + dv * dv).sqrt() + wobble;
                            let inside = 1.0 - smooth(0.74, 1.04, far);
                            // a shadow round it, heavier below
                            light *= 1.0 - 0.3 * (1.0 - smooth(0.9, 1.5, far)) * (1.0 - inside) * (0.7 + 0.3 * dv.clamp(-1.0, 1.0));
                            if inside > 0.0 {
                                let kind = rnd(5);
                                let stone = if kind < 0.5 { mix(spot_col, cols[2], 0.6 * rnd(6)) } else if kind < 0.68 { mix(cols[1], cols[0], 0.7 * rnd(6)) } else { mix(cols[3], cols[2], 0.4 * rnd(6)) };
                                // lit from above
                                let lit = 1.0 - 0.16 * dv.clamp(-1.0, 1.0) + 0.25 * grit;
                                col = mix(col, stone.map(|v| v * lit), inside * 0.72);
                            }
                        }
                    }
                    // the band under the ground: a thread of soil, then the pale band
                    let (under, thick) = (t * here / tall, thick[c]);
                    if under < thick * 1.3 {
                        let band = 1.0 - smooth(thick * (0.8 - 0.25 * soft), thick * (1.1 + 0.2 * soft), under);
                        let soil = 1.0 - smooth(thick * (0.22 - 0.1 * soft), thick * (0.36 + 0.1 * soft), under);
                        let pale = [0, 1, 2].map(|i| cols[0][i] * (1.0 + 0.12 * beds - 0.1 * grain * (beds + grit).max(0.0)));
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
    fn sharpening_adds_contrast_and_keeps_the_corner_joined() {
        let g = hill();
        let plain = Strata::preset(0, 3);
        let step = |m: &Img| -> f32 { (1..m.h).flat_map(|y| (0..m.w).map(move |x| (x, y))).map(|(x, y)| (m.get(x, y)[1] - m.get(x, y - 1)[1]).abs()).sum::<f32>() };
        let img = paint(&g, 5.0, 2.0, &plain, "#624924", 400, 64);
        let mut last = step(&img);
        for amount in [1.0, 2.0, 4.0] {
            let m = sharpen(&img, amount, 1.5);
            assert!(step(&m) > last * 1.05, "{amount}");
            last = step(&m);
            for y in 0..64 {
                let (a, b) = (m.get(0, y), m.get(399, y));
                assert!((0..3).all(|k| (a[k] - b[k]).abs() < 2e-3), "row {y}: {a:?} {b:?}");
            }
        }
        // it is no rock's own: a sharpened preset is still that preset
        let s = Strata { sharpen: 2.0, ..plain };
        assert_eq!(s.preset_now(), Some(0));
        assert_eq!(s.restyled(2).sharpen, 2.0);
        assert!(picture(&g, 5.0, 2.0, &s, "#624924").iter().all(|i| i.data.iter().all(|p| p.iter().all(|v| v.is_finite()))));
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

    #[test]
    fn natural_detail_goes_from_none_to_full() {
        for i in 0..PRESETS.len() {
            let mut s = Strata::preset(i, 1);
            assert!((s.detail(i).unwrap() - 0.5).abs() < 1e-4);
            for d in [0.0, 0.3, 0.8, 1.0] {
                s.set_detail(i, d);
                assert!((s.detail(i).unwrap() - d).abs() < 1e-3, "{i} {d}");
            }
            (s.grain, s.inclusions) = (0.1, 0.9);
            assert_eq!(s.detail(i), None);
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
            let img = Img::new(w, 384, [0.5; 4]);
            let t = std::time::Instant::now();
            sharpen(&img, 1.0, 1.5);
            println!("sharpened: {} ms", t.elapsed().as_millis());
        }
    }
}
