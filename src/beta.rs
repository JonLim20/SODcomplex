//! Terrain details: a stack of quick terrain filters applied top to bottom, after the idea
//! of the filter stacks in landscape tools such as World Creator (hydraulic erosion, talus,
//! sediment, terraces, ridges, distortion, noise, dunes, smoothing, sharpening, height curves
//! and plateaus, each with a strength and limits on where it works). The arithmetic is
//! SODcomplex's own and every filter is one or a few passes over the grid, so the stack stays
//! quick.
//!
//! The stack is written in code as one text, `beta = "erosion strength=0.8 depth=1 width=2;
//! talus angle=38 passes=8 min_slope=15 min_slope_fuzzy=20"`: filters separated by `;`, each its
//! name then `key=value` settings (its limits too) and `off` when it's switched off.

use crate::clouds::{NoiseSlice, Perlin};
use crate::grid::Grid;
use rayon::prelude::*;

/// The kinds of filter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Erosion,
    Talus,
    Sediment,
    Terraces,
    Ridges,
    Warp,
    Noise,
    Dunes,
    Smooth,
    Sharpen,
    Curve,
    Plateau,
}

pub const KINDS: [Kind; 12] = [
    Kind::Erosion,
    Kind::Talus,
    Kind::Sediment,
    Kind::Terraces,
    Kind::Ridges,
    Kind::Warp,
    Kind::Noise,
    Kind::Dunes,
    Kind::Smooth,
    Kind::Sharpen,
    Kind::Curve,
    Kind::Plateau,
];

/// One setting of a filter: its label, its name in code, range, default and explanation.
pub struct Param {
    pub label: &'static str,
    pub key: &'static str,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub tip: &'static str,
}

const fn p(label: &'static str, key: &'static str, min: f32, max: f32, default: f32, tip: &'static str) -> Param {
    Param { label, key, min, max, default, tip }
}

impl Kind {
    /// The filter's name in code.
    pub fn key(self) -> &'static str {
        match self {
            Kind::Erosion => "erosion",
            Kind::Talus => "talus",
            Kind::Sediment => "sediment",
            Kind::Terraces => "terraces",
            Kind::Ridges => "ridges",
            Kind::Warp => "warp",
            Kind::Noise => "noise",
            Kind::Dunes => "dunes",
            Kind::Smooth => "smooth",
            Kind::Sharpen => "sharpen",
            Kind::Curve => "curve",
            Kind::Plateau => "plateau",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::Erosion => "Hydraulic erosion",
            Kind::Talus => "Slope collapse (talus)",
            Kind::Sediment => "Sediment fill",
            Kind::Terraces => "Terraces",
            Kind::Ridges => "Sharp ridges",
            Kind::Warp => "Distort",
            Kind::Noise => "Detail noise",
            Kind::Dunes => "Dunes",
            Kind::Smooth => "Smooth",
            Kind::Sharpen => "Sharpen",
            Kind::Curve => "Height curve",
            Kind::Plateau => "Plateaus (mesas)",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Kind::Erosion => "Water gathers downhill into branching streams that cut valleys, deeper where more water flows and the ground is steeper",
            Kind::Talus => "Ground steeper than the angle of repose slides down until it can stand: straight scree slopes below cliffs",
            Kind::Sediment => "Valleys and hollows fill with sediment into flat floors, as rivers and lakes lay down silt",
            Kind::Terraces => "Stepped ledges across the slopes, like layered rock or rice terraces",
            Kind::Ridges => "Sharper crests and knife-edge ridges on the high ground, with ridged rock detail",
            Kind::Warp => "Bends and twists the land sideways, so regular shapes look natural and folded",
            Kind::Noise => "Fine fractal bumps for natural roughness up close",
            Kind::Dunes => "Rows of wind-blown dunes on flat ground, gentle on the windward side and steep on the lee",
            Kind::Smooth => "Softens the land: removes noise and rounds sharp shapes",
            Kind::Sharpen => "Brings out detail: valleys deeper and crests crisper at the chosen size",
            Kind::Curve => "Reshapes heights: broad lowlands and steep peaks, or lifted valleys",
            Kind::Plateau => "Flattens the land above a level into table-top mesas with steep edges",
        }
    }

    /// The two settings of the filter.
    pub fn params(self) -> [Param; 2] {
        match self {
            Kind::Erosion => [
                p("Depth", "depth", 0.0, 3.0, 1.0, "How deep the streams cut (1 = about 6% of the height range for the biggest rivers)"),
                p("Valley width", "width", 0.5, 10.0, 2.0, "How wide the valleys open around the streams, in cells"),
            ],
            Kind::Talus => [
                p("Angle", "angle", 15.0, 70.0, 38.0, "Steepest slope that can stand, in degrees: lower = more collapse"),
                p("Passes", "passes", 1.0, 40.0, 8.0, "How long the ground keeps sliding (more = closer to the angle everywhere; slower)"),
            ],
            Kind::Sediment => [
                p("Reach", "radius", 2.0, 80.0, 12.0, "How wide a hollow is filled, in cells"),
                p("Fill", "fill", 0.0, 1.0, 0.6, "How full the hollows get: 1 = filled up to the surrounding ground"),
            ],
            Kind::Terraces => [
                p("Steps", "steps", 2.0, 60.0, 12.0, "How many ledges across the height range"),
                p("Sharpness", "sharpness", 0.0, 1.0, 0.7, "0 = soft waves, 1 = flat ledges with steep risers"),
            ],
            Kind::Ridges => [
                p("Size", "size", 5.0, 200.0, 30.0, "Size of the ridges and rock detail, in cells"),
                p("Height", "height", 0.0, 1.0, 0.5, "How much the crests are sharpened and raised"),
            ],
            Kind::Warp => [
                p("Size", "size", 5.0, 300.0, 60.0, "Size of the bends, in cells"),
                p("Amount", "amount", 0.0, 1.0, 0.5, "How far the land is pushed sideways (1 = half the size)"),
            ],
            Kind::Noise => [
                p("Size", "size", 1.0, 100.0, 6.0, "Size of the bumps, in cells"),
                p("Roughness", "roughness", 0.0, 1.0, 0.5, "0 = smooth bumps, 1 = rough and craggy"),
            ],
            Kind::Dunes => [
                p("Wavelength", "wavelength", 4.0, 80.0, 14.0, "Distance from one dune crest to the next, in cells"),
                p("Wind from", "wind", 0.0, 360.0, 270.0, "Compass direction the wind blows from (the steep sides face away from it)"),
            ],
            Kind::Smooth => [
                p("Radius", "radius", 1.0, 30.0, 3.0, "How far the softening reaches, in cells"),
                p("Keep cliffs", "keep", 0.0, 1.0, 0.0, "1 = steep ground is left sharp; only gentle ground is smoothed"),
            ],
            Kind::Sharpen => [
                p("Radius", "radius", 1.0, 30.0, 4.0, "Size of the detail brought out, in cells"),
                p("Amount", "amount", 0.0, 3.0, 1.0, "How strongly it is brought out"),
            ],
            Kind::Curve => [
                p("Curve", "gamma", 0.3, 3.0, 1.6, "Above 1: broad low valleys and steep peaks. Below 1: lifted valleys and rounded tops"),
                p("Contrast", "contrast", 0.0, 1.0, 0.0, "An S-curve: flatter lowlands and highlands with steeper slopes between"),
            ],
            Kind::Plateau => [
                p("Level", "level", 0.0, 1.0, 0.6, "Where the table tops start, as a share of the height range"),
                p("Flatness", "flatness", 0.0, 1.0, 0.85, "How flat the tops become: 1 = perfectly flat"),
            ],
        }
    }

    /// Whether its pattern depends on a seed.
    pub fn seeded(self) -> bool {
        matches!(self, Kind::Terraces | Kind::Ridges | Kind::Warp | Kind::Noise | Kind::Dunes)
    }

    fn from_key(k: &str) -> Option<Kind> {
        KINDS.iter().copied().find(|x| x.key() == k)
    }
}

/// Where a filter works, as for colour layers: limits on altitude and slope, and the way the
/// ground faces, each fading in over its own fuzzy zone. A limit that is None is off.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Limits {
    /// [lowest altitude, fuzzy zone above it] (elevation units)
    pub min_alt: Option<[f32; 2]>,
    /// [highest altitude, fuzzy zone below it]
    pub max_alt: Option<[f32; 2]>,
    /// [gentlest slope, fuzzy zone] (degrees)
    pub min_slope: Option<[f32; 2]>,
    /// [steepest slope, fuzzy zone]
    pub max_slope: Option<[f32; 2]>,
    /// [compass direction the slopes face, how far either side counts, fuzzy zone] (degrees);
    /// flat ground has no facing and is left in
    pub facing: Option<[f32; 3]>,
}

impl Limits {
    pub fn any(&self) -> bool {
        self.min_alt.is_some() || self.max_alt.is_some() || self.min_slope.is_some() || self.max_slope.is_some() || self.facing.is_some()
    }
    fn steep() -> Limits {
        Limits { min_slope: Some([15.0, 20.0]), ..Limits::default() }
    }
    fn gentle() -> Limits {
        Limits { max_slope: Some([20.0, 15.0]), ..Limits::default() }
    }
    /// A short description for the panel.
    pub fn describe(&self) -> String {
        let mut p = Vec::new();
        match (self.min_alt, self.max_alt) {
            (Some(a), Some(b)) => p.push(format!("{:.0}-{:.0} m", a[0], b[0])),
            (Some(a), None) => p.push(format!("above {:.0} m", a[0])),
            (None, Some(b)) => p.push(format!("below {:.0} m", b[0])),
            _ => {}
        }
        match (self.min_slope, self.max_slope) {
            (Some(a), Some(b)) => p.push(format!("slopes {:.0}-{:.0}°", a[0], b[0])),
            (Some(a), None) => p.push(format!("slopes over {:.0}°", a[0])),
            (None, Some(b)) => p.push(format!("slopes under {:.0}°", b[0])),
            _ => {}
        }
        if let Some(f) = self.facing {
            p.push(format!("facing {:.0}° ±{:.0}°", f[0], f[1]));
        }
        if p.is_empty() {
            "everywhere".into()
        } else {
            p.join(", ")
        }
    }
}

/// One filter in the stack.
#[derive(Clone, Debug, PartialEq)]
pub struct Filter {
    pub kind: Kind,
    pub on: bool,
    /// 0 = no effect, 1 = full
    pub strength: f32,
    pub a: f32,
    pub b: f32,
    pub seed: u32,
    pub limits: Limits,
}

impl Filter {
    pub fn new(kind: Kind) -> Filter {
        let [a, b] = kind.params();
        Filter { kind, on: true, strength: 1.0, a: a.default, b: b.default, seed: 1, limits: Limits::default() }
    }
    fn with(kind: Kind, strength: f32, a: f32, b: f32, limits: Limits) -> Filter {
        Filter { strength, a, b, limits, ..Filter::new(kind) }
    }
}

/// Ready-made stacks.
pub const PRESETS: [(&str, &str); 5] = [
    ("Eroded mountains", "Branching river valleys, scree below the cliffs and silted valley floors"),
    ("Alpine", "Sharp ridges and crisp detail, cut by streams, with scree"),
    ("Canyon mesas", "Layered terraces and flat-topped mesas cut by canyons"),
    ("Desert dunes", "Smoothed lowlands covered in rows of dunes"),
    ("Rolling hills", "Soft, folded hills with gentle detail"),
];

pub fn preset(name: &str) -> Vec<Filter> {
    use Kind::*;
    let all = Limits::default;
    match name {
        "Eroded mountains" => vec![
            Filter::with(Erosion, 1.0, 1.2, 2.0, all()),
            Filter::with(Talus, 0.7, 38.0, 8.0, Limits::steep()),
            Filter::with(Sediment, 0.6, 12.0, 0.5, Limits { max_slope: Some([12.0, 10.0]), ..all() }),
        ],
        "Alpine" => vec![
            Filter::with(Ridges, 0.8, 40.0, 0.6, all()),
            Filter::with(Sharpen, 0.5, 5.0, 1.0, all()),
            Filter::with(Erosion, 0.7, 1.0, 1.5, all()),
            Filter::with(Talus, 0.5, 40.0, 6.0, Limits::steep()),
        ],
        "Canyon mesas" => vec![
            Filter::with(Terraces, 0.9, 14.0, 0.8, all()),
            Filter::with(Plateau, 0.7, 0.65, 0.85, all()),
            Filter::with(Erosion, 0.6, 1.0, 1.5, all()),
        ],
        "Desert dunes" => vec![
            Filter::with(Smooth, 0.6, 4.0, 0.0, Limits::gentle()),
            Filter::with(Dunes, 1.0, 16.0, 270.0, Limits::gentle()),
            Filter::with(Noise, 0.3, 3.0, 0.4, all()),
        ],
        "Rolling hills" => vec![
            Filter::with(Smooth, 0.8, 6.0, 0.0, all()),
            Filter::with(Warp, 0.6, 80.0, 0.5, all()),
            Filter::with(Noise, 0.4, 10.0, 0.4, all()),
        ],
        _ => Vec::new(),
    }
}

/// Some filter in the stack is on and does something.
pub fn active(stack: &[Filter]) -> bool {
    stack.iter().any(|f| f.on && f.strength > 0.0)
}

fn num(v: f32) -> String {
    let r = (v * 1000.0).round() / 1000.0;
    if r == r.trunc() {
        format!("{}", r as i64)
    } else {
        format!("{r}")
    }
}

/// The stack as text for code.
pub fn to_spec(stack: &[Filter]) -> String {
    stack
        .iter()
        .map(|f| {
            let [pa, pb] = f.kind.params();
            let mut s = format!("{} strength={} {}={} {}={}", f.kind.key(), num(f.strength), pa.key, num(f.a), pb.key, num(f.b));
            let l = &f.limits;
            for (k, v) in [("min_alt", l.min_alt), ("max_alt", l.max_alt), ("min_slope", l.min_slope), ("max_slope", l.max_slope)] {
                if let Some([x, fz]) = v {
                    s += &format!(" {k}={} {k}_fuzzy={}", num(x), num(fz));
                }
            }
            if let Some([d, spread, fz]) = l.facing {
                s += &format!(" facing={} facing_spread={} facing_fuzzy={}", num(d), num(spread), num(fz));
            }
            if f.kind.seeded() && f.seed != 1 {
                s += &format!(" seed={}", f.seed);
            }
            if !f.on {
                s += " off";
            }
            s
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// Read a stack written by `to_spec`.
pub fn parse_spec(spec: &str) -> Result<Vec<Filter>, String> {
    let mut out = Vec::new();
    for part in spec.split(';') {
        let mut words = part.split_whitespace();
        let Some(name) = words.next() else { continue };
        let kind = Kind::from_key(&name.to_ascii_lowercase()).ok_or_else(|| {
            format!("beta: unknown filter '{name}' (use {})", KINDS.iter().map(|k| k.key()).collect::<Vec<_>>().join(", "))
        })?;
        let mut f = Filter::new(kind);
        let [pa, pb] = kind.params();
        for w in words {
            if w.eq_ignore_ascii_case("off") {
                f.on = false;
                continue;
            }
            let Some((k, v)) = w.split_once('=') else { return Err(format!("beta: '{w}' in {name} should be setting=value")) };
            let k = k.to_ascii_lowercase();
            if k == "where" {
                // (the first beta's simple choice, still read: steep or gentle ground)
                match v.to_ascii_lowercase().as_str() {
                    "steep" => f.limits = Limits::steep(),
                    "flat" => f.limits = Limits::gentle(),
                    _ => {}
                }
                continue;
            }
            let x: f32 = v.parse().map_err(|_| format!("beta: {k}={v} in {name} is not a number"))?;
            let l = &mut f.limits;
            // a limit's value, keeping its fuzzy zone (or a default one)
            let set = |slot: &mut Option<[f32; 2]>, x: f32, fz: f32| *slot = Some([x, slot.map(|s| s[1]).unwrap_or(fz)]);
            let fuzzy = |slot: &mut Option<[f32; 2]>, x: f32| *slot = Some([slot.map(|s| s[0]).unwrap_or(0.0), x.max(0.0)]);
            match k.as_str() {
                "strength" => f.strength = x.clamp(0.0, 1.5),
                "seed" => f.seed = x.max(0.0) as u32,
                "min_alt" => set(&mut l.min_alt, x, 0.0),
                "max_alt" => set(&mut l.max_alt, x, 0.0),
                "min_slope" => set(&mut l.min_slope, x.clamp(0.0, 90.0), 0.0),
                "max_slope" => set(&mut l.max_slope, x.clamp(0.0, 90.0), 0.0),
                "min_alt_fuzzy" => fuzzy(&mut l.min_alt, x),
                "max_alt_fuzzy" => fuzzy(&mut l.max_alt, x),
                "min_slope_fuzzy" => fuzzy(&mut l.min_slope, x),
                "max_slope_fuzzy" => fuzzy(&mut l.max_slope, x),
                "facing" => l.facing = Some([x.rem_euclid(360.0), l.facing.map(|s| s[1]).unwrap_or(45.0), l.facing.map(|s| s[2]).unwrap_or(30.0)]),
                "facing_spread" => l.facing = Some([l.facing.map(|s| s[0]).unwrap_or(0.0), x.clamp(0.0, 180.0), l.facing.map(|s| s[2]).unwrap_or(30.0)]),
                "facing_fuzzy" => l.facing = Some([l.facing.map(|s| s[0]).unwrap_or(0.0), l.facing.map(|s| s[1]).unwrap_or(45.0), x.clamp(0.0, 180.0)]),
                _ if k == pa.key => f.a = x.clamp(pa.min, pa.max),
                _ if k == pb.key => f.b = x.clamp(pb.min, pb.max),
                _ => {
                    return Err(format!(
                        "beta: {name} has no setting '{k}' (it has strength, {}, {}, min_alt, max_alt, min_slope, max_slope, facing and their _fuzzy zones{})",
                        pa.key,
                        pb.key,
                        if kind.seeded() { ", seed" } else { "" }
                    ))
                }
            }
        }
        out.push(f);
    }
    Ok(out)
}

// ------------------------------------------------------------------ helpers

fn ramp(a: f32, b: f32, x: f32) -> f32 {
    if b <= a {
        return if x >= b { 1.0 } else { 0.0 };
    }
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// One box blur pass of radius r along rows then columns (running sums), in parallel.
fn box_pass(v: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    if r == 0 {
        return v.to_vec();
    }
    let rows: Vec<f32> = (0..h)
        .into_par_iter()
        .flat_map_iter(|y| {
            let row = &v[y * w..(y + 1) * w];
            let mut pre = vec![0.0f64; w + 1];
            for i in 0..w {
                pre[i + 1] = pre[i] + row[i] as f64;
            }
            (0..w).map(move |i| {
                let (a, b) = (i.saturating_sub(r), (i + r).min(w - 1));
                ((pre[b + 1] - pre[a]) / (b + 1 - a) as f64) as f32
            })
        })
        .collect();
    // the columns, a band of neighbouring ones at a time (kinder to the memory than one by one)
    const BAND: usize = 16;
    let bands: Vec<Vec<f32>> = (0..w.div_ceil(BAND))
        .into_par_iter()
        .map(|b| {
            let (x0, n) = (b * BAND, BAND.min(w - b * BAND));
            let mut pre = vec![[0.0f64; BAND]; h + 1];
            for y in 0..h {
                let from = &rows[y * w + x0..y * w + x0 + n];
                let mut sum = pre[y];
                for (s, z) in sum.iter_mut().zip(from) {
                    *s += *z as f64;
                }
                pre[y + 1] = sum;
            }
            let mut out = Vec::with_capacity(n * h);
            for i in 0..h {
                let (a, b) = (i.saturating_sub(r), (i + r).min(h - 1));
                let count = (b + 1 - a) as f64;
                out.extend((0..n).map(|k| ((pre[b + 1][k] - pre[a][k]) / count) as f32));
            }
            out
        })
        .collect();
    let mut out = vec![0.0f32; w * h];
    out.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        for (to, band) in row.chunks_mut(BAND).zip(&bands) {
            let n = to.len();
            to.copy_from_slice(&band[y * n..(y + 1) * n]);
        }
    });
    out
}

/// A soft blur of about radius r (three box passes, close to a Gaussian).
fn blur(v: &[f32], w: usize, h: usize, r: f32) -> Vec<f32> {
    let k = ((r / 1.7).round() as usize).max(1);
    let a = box_pass(v, w, h, k);
    let b = box_pass(&a, w, h, k);
    box_pass(&b, w, h, k)
}

/// Slope of every cell in degrees.
fn slopes(v: &[f32], w: usize, h: usize, cell: f32) -> Vec<f32> {
    (0..w * h)
        .into_par_iter()
        .map(|i| {
            let (x, y) = (i % w, i / w);
            let at = |xx: usize, yy: usize| v[yy * w + xx];
            let dx = (at((x + 1).min(w - 1), y) - at(x.saturating_sub(1), y)) / (((x + 1).min(w - 1) - x.saturating_sub(1)).max(1) as f32 * cell);
            let dy = (at(x, (y + 1).min(h - 1)) - at(x, y.saturating_sub(1))) / (((y + 1).min(h - 1) - y.saturating_sub(1)).max(1) as f32 * cell);
            (dx * dx + dy * dy).sqrt().atan().to_degrees()
        })
        .collect()
}

/// The octaves of a fractal noise (see `fbm`), taking turns over the noises given.
fn octaves(n: &[Perlin], count: usize) -> Vec<NoiseSlice> {
    (0..count).map(|i| n[i % n.len()].slice(0.37 + i as f32 * 1.91)).collect()
}

fn fbm(octaves: &[NoiseSlice], x: f32, y: f32, gain: f32) -> f32 {
    let (mut v, mut amp, mut f, mut norm) = (0.0, 1.0, 1.0, 0.0);
    for o in octaves {
        v += amp * o.noise(x * f, y * f);
        norm += amp;
        amp *= gain;
        f *= 2.0;
    }
    v / norm.max(1e-6)
}

fn noises(seed: u32, salt: u32, count: u32) -> Vec<Perlin> {
    (0..count).map(|k| Perlin::new(seed.wrapping_mul(7919).wrapping_add(salt + k * 131))).collect()
}

/// Bilinear sample of a flat grid at a fractional position (clamped to the edges).
fn sample(v: &[f32], w: usize, h: usize, x: f32, y: f32) -> f32 {
    let x = x.clamp(0.0, (w - 1) as f32);
    let y = y.clamp(0.0, (h - 1) as f32);
    let (x0, y0) = (x as usize, y as usize);
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let a = v[y0 * w + x0] * (1.0 - fx) + v[y0 * w + x1] * fx;
    let b = v[y1 * w + x0] * (1.0 - fx) + v[y1 * w + x1] * fx;
    a * (1.0 - fy) + b * fy
}

/// A cell waiting in the flood, lowest first (then by its place), packed into one number that
/// sorts the same way as (height, place): quicker to compare.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Key(std::cmp::Reverse<u64>);
impl Key {
    #[inline]
    fn new(z: f32, i: u32) -> Key {
        // as f32::total_cmp orders them, but as an unsigned number
        let b = z.to_bits();
        let b = if b >> 31 == 1 { !b } else { b | 1 << 31 };
        Key(std::cmp::Reverse((b as u64) << 32 | i as u64))
    }
    #[inline]
    fn place(self) -> u32 {
        self.0 .0 as u32
    }
}

/// Water flowing downhill: each cell's receiver (steepest lower neighbour on the ground with its
/// pits filled) and the area draining through it, from a priority flood from the edges.
fn drainage(v: &[f32], w: usize, h: usize) -> (Vec<f32>, Vec<f32>) {
    let n = w * h;
    let mut filled = v.to_vec();
    let mut done = vec![false; n];
    let mut order: Vec<u32> = Vec::with_capacity(n);
    let mut heap = std::collections::BinaryHeap::with_capacity(2 * (w + h));
    for y in 0..h {
        for x in 0..w {
            if x == 0 || y == 0 || x == w - 1 || y == h - 1 {
                let i = y * w + x;
                done[i] = true;
                heap.push(Key::new(filled[i], i as u32));
            }
        }
    }
    const D8: [(i32, i32); 8] = [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)];
    while let Some(key) = heap.pop() {
        let i = key.place();
        let z = filled[i as usize];
        order.push(i);
        let (x, y) = ((i as usize % w) as i32, (i as usize / w) as i32);
        for (dx, dy) in D8 {
            let (nx, ny) = (x + dx, y + dy);
            if nx < 0 || ny < 0 || nx >= w as i32 || ny >= h as i32 {
                continue;
            }
            let j = ny as usize * w + nx as usize;
            if done[j] {
                continue;
            }
            done[j] = true;
            // a pit is filled to just above where it spills, so water keeps running
            if filled[j] <= z {
                filled[j] = z + 1e-4;
            }
            heap.push(Key::new(filled[j], j as u32));
        }
    }
    // receivers: the steepest lower neighbour on the filled ground
    let recv: Vec<i64> = (0..n)
        .into_par_iter()
        .map(|i| {
            let (x, y) = ((i % w) as i32, (i / w) as i32);
            let mut best = -1i64;
            let mut drop = 0.0f32;
            for (dx, dy) in D8 {
                let (nx, ny) = (x + dx, y + dy);
                if nx < 0 || ny < 0 || nx >= w as i32 || ny >= h as i32 {
                    continue;
                }
                let j = ny as usize * w + nx as usize;
                let d = (filled[i] - filled[j]) / if dx != 0 && dy != 0 { std::f32::consts::SQRT_2 } else { 1.0 };
                if d > drop {
                    drop = d;
                    best = j as i64;
                }
            }
            best
        })
        .collect();
    // area: from the highest cells down (the flood visits cells from lowest to highest)
    let mut acc = vec![1.0f32; n];
    for &i in order.iter().rev() {
        let r = recv[i as usize];
        if r >= 0 {
            acc[r as usize] += acc[i as usize];
        }
    }
    (filled, acc)
}

// ------------------------------------------------------------------ the filters

/// Run one filter on heights `v` (no missing values), giving the filtered heights.
fn run(f: &Filter, v: &[f32], w: usize, h: usize, cell: f32, lo: f32, range: f32) -> Vec<f32> {
    let n = w * h;
    match f.kind {
        Kind::Erosion => {
            let (filled, acc) = drainage(v, w, h);
            let sl = slopes(&filled, w, h, cell);
            // stream power: more water and steeper ground cut harder
            let power: Vec<f32> = (0..n).into_par_iter().map(|i| acc[i].sqrt() * sl[i].to_radians().tan().min(3.0)).collect();
            let mut sorted: Vec<f32> = power.iter().copied().filter(|p| *p > 0.0).collect();
            let top = if sorted.is_empty() {
                1.0
            } else {
                let k = ((sorted.len() as f32 * 0.995) as usize).min(sorted.len() - 1);
                *sorted.select_nth_unstable_by(k, |a, b| a.total_cmp(b)).1
            };
            let min_acc = (w.max(h) as f32 / 60.0).max(4.0);
            let cut: Vec<f32> = (0..n)
                .into_par_iter()
                .map(|i| if acc[i] < min_acc { 0.0 } else { (power[i] / top.max(1e-6)).clamp(0.0, 1.5).powf(0.7) })
                .collect();
            // the cuts widened into valleys: a sharp V from a thin blur, opened up by a wider one
            let narrow = blur(&cut, w, h, 1.0);
            let wide = blur(&cut, w, h, f.b.max(0.5) * 1.5);
            let depth = f.a * range * 0.06;
            (0..n).map(|i| v[i] - depth * (0.55 * narrow[i] + 0.45 * wide[i] * 2.0).min(1.5)).collect()
        }
        Kind::Talus => {
            let t = f.a.to_radians().tan() * cell;
            let passes = f.b.round().clamp(1.0, 40.0) as usize;
            let mut cur = v.to_vec();
            for _ in 0..passes {
                let src = cur;
                cur = (0..n)
                    .into_par_iter()
                    .map(|i| {
                        let (x, y) = (i % w, i / w);
                        let z = src[i];
                        let mut d = 0.0;
                        let mut look = |j: usize| {
                            let diff = z - src[j];
                            // material slides from the higher to the lower cell beyond the angle
                            if diff > t {
                                d -= (diff - t) * 0.2;
                            } else if -diff > t {
                                d += (-diff - t) * 0.2;
                            }
                        };
                        if x > 0 {
                            look(i - 1);
                        }
                        if x + 1 < w {
                            look(i + 1);
                        }
                        if y > 0 {
                            look(i - w);
                        }
                        if y + 1 < h {
                            look(i + w);
                        }
                        z + d
                    })
                    .collect();
            }
            cur
        }
        Kind::Sediment => {
            let around = blur(v, w, h, f.a);
            (0..n).map(|i| if around[i] > v[i] { v[i] + (around[i] - v[i]) * f.b } else { v[i] }).collect()
        }
        Kind::Terraces => {
            let steps = f.a.max(1.0);
            let sharp = 1.0 + 7.0 * f.b.clamp(0.0, 1.0);
            let nz = octaves(&noises(f.seed, 11, 2), 3);
            (0..n)
                .into_par_iter()
                .map(|i| {
                    let (x, y) = ((i % w) as f32, (i / w) as f32);
                    // the ledges wobble a little so they aren't contour lines
                    let wob = 0.35 * fbm(&nz, x / 70.0, y / 70.0, 0.5);
                    let t = (v[i] - lo) / range * steps + wob;
                    let k = t.floor();
                    let fr = t - k;
                    let fr = fr.powf(sharp);
                    lo + (k + fr - wob) / steps * range
                })
                .collect()
        }
        Kind::Ridges => {
            let size = f.a.max(2.0);
            let nz: Vec<NoiseSlice> = noises(f.seed, 23, 5).iter().enumerate().map(|(k, n)| n.slice(0.5 + k as f32)).collect();
            let around = blur(v, w, h, size * 0.25);
            (0..n)
                .into_par_iter()
                .map(|i| {
                    let (x, y) = ((i % w) as f32, (i / w) as f32);
                    // ridged noise: sharp creases where the noise crosses zero
                    let mut r = 0.0;
                    let (mut amp, mut fq, mut norm) = (1.0, 1.0 / size, 0.0);
                    for k in 0..4 {
                        let s = 1.0 - nz[k].noise(x * fq, y * fq).abs();
                        r += s * s * amp;
                        norm += amp;
                        amp *= 0.5;
                        fq *= 2.0;
                    }
                    let r = r / norm;
                    let high = ((v[i] - lo) / range).clamp(0.0, 1.0).sqrt();
                    // crests stand out above their surroundings
                    let crest = (v[i] - around[i]).max(0.0);
                    v[i] + f.b * (crest * 1.2 + (r - 0.45) * range * 0.12 * high)
                })
                .collect()
        }
        Kind::Warp => {
            let size = f.a.max(2.0);
            let d = f.b * size * 0.5;
            let nz = noises(f.seed, 37, 4);
            let (nx, ny) = (octaves(&nz[..2], 3), octaves(&nz[2..], 3));
            (0..n)
                .into_par_iter()
                .map(|i| {
                    let (x, y) = ((i % w) as f32, (i / w) as f32);
                    let ox = fbm(&nx, x / size, y / size, 0.5) * d * 2.0;
                    let oy = fbm(&ny, x / size + 17.3, y / size, 0.5) * d * 2.0;
                    sample(v, w, h, x + ox, y + oy)
                })
                .collect()
        }
        Kind::Noise => {
            let size = f.a.max(0.5);
            let gain = 0.3 + 0.4 * f.b.clamp(0.0, 1.0);
            let amp = size * cell * 0.25;
            let nz = octaves(&noises(f.seed, 53, 5), 5);
            (0..n)
                .into_par_iter()
                .map(|i| {
                    let (x, y) = ((i % w) as f32, (i / w) as f32);
                    v[i] + amp * fbm(&nz, x / size, y / size, gain)
                })
                .collect()
        }
        Kind::Dunes => {
            let lambda = f.a.max(2.0);
            // the wind blows from this bearing: the dunes face across it
            let dir = f.b.to_radians();
            let (ux, uy) = (-dir.sin(), dir.cos()); // downwind, in (east, south)
            let amp = lambda * cell * 0.07;
            let nz = noises(f.seed, 71, 3);
            let (wind, sizes) = (octaves(&nz[..2], 3), octaves(&nz[2..], 2));
            let sl = slopes(v, w, h, cell);
            (0..n)
                .into_par_iter()
                .map(|i| {
                    let (x, y) = ((i % w) as f32, (i / w) as f32);
                    let along = x * ux + y * uy;
                    let across = -x * uy + y * ux;
                    // crests wander and break up
                    let wander = fbm(&wind, across / (lambda * 3.0), along / (lambda * 6.0), 0.5) * lambda * 0.6;
                    let size = 0.6 + 0.4 * fbm(&sizes, x / (lambda * 5.0), y / (lambda * 5.0), 0.5);
                    let ph = ((along + wander) / lambda).rem_euclid(1.0);
                    // gentle windward slope up to the crest, then a steep slip face
                    let prof = if ph < 0.78 { ph / 0.78 } else { (1.0 - ph) / 0.22 };
                    let prof = prof * prof * (3.0 - 2.0 * prof);
                    // only on gentle ground
                    let flat = 1.0 - ramp(6.0, 18.0, sl[i]);
                    v[i] + (prof - 0.5) * amp * size.max(0.0) * flat
                })
                .collect()
        }
        Kind::Smooth => {
            let soft = blur(v, w, h, f.a);
            if f.b <= 0.0 {
                return soft;
            }
            let sl = slopes(v, w, h, cell);
            (0..n).map(|i| v[i] + (soft[i] - v[i]) * (1.0 - f.b * ramp(20.0, 45.0, sl[i]))).collect()
        }
        Kind::Sharpen => {
            let soft = blur(v, w, h, f.a);
            (0..n).map(|i| v[i] + f.b * (v[i] - soft[i])).collect()
        }
        Kind::Curve => {
            let g = f.a.max(0.05);
            let c = f.b.clamp(0.0, 1.0);
            v.par_iter()
                .map(|z| {
                    let t = ((z - lo) / range).clamp(0.0, 1.0).powf(g);
                    let s = t * t * (3.0 - 2.0 * t);
                    lo + (t + (s - t) * c) * range
                })
                .collect()
        }
        Kind::Plateau => {
            let level = lo + f.a.clamp(0.0, 1.0) * range;
            let knee = range * 0.04;
            let keep = 1.0 - f.b.clamp(0.0, 1.0);
            v.par_iter()
                .map(|&z| {
                    if z <= level - knee {
                        z
                    } else {
                        // a soft knee into the flattened top
                        let over = z - (level - knee);
                        let k = ramp(0.0, 2.0 * knee, over);
                        let flat = level - knee + over * keep + knee * (1.0 - keep) * k.min(1.0);
                        z + (flat - z) * k
                    }
                })
                .collect()
        }
    }
}

/// How much of a filter each cell gets from its limits (None when it has none): each limit fades
/// in over its fuzzy zone (smoothstep), as colour layers do.
pub fn limits_mask(l: &Limits, v: &[f32], w: usize, h: usize, cell: f32) -> Option<Vec<f32>> {
    if !l.any() {
        return None;
    }
    let need_ground = l.min_slope.is_some() || l.max_slope.is_some() || l.facing.is_some();
    Some(
        (0..w * h)
            .into_par_iter()
            .map(|i| {
                let z = v[i];
                let mut m = 1.0f32;
                if let Some([a, fz]) = l.min_alt {
                    m *= ramp(a, a + fz.max(0.0), z);
                }
                if let Some([b, fz]) = l.max_alt {
                    m *= 1.0 - ramp(b - fz.max(0.0), b, z);
                }
                if need_ground && m > 0.0 {
                    let (x, y) = (i % w, i / w);
                    let (xl, xr) = (x.saturating_sub(1), (x + 1).min(w - 1));
                    let (yu, yd) = (y.saturating_sub(1), (y + 1).min(h - 1));
                    // rise per unit eastwards and southwards (rows run north to south)
                    let ge = (v[y * w + xr] - v[y * w + xl]) / (cell * (xr - xl).max(1) as f32);
                    let gs = (v[yd * w + x] - v[yu * w + x]) / (cell * (yd - yu).max(1) as f32);
                    let slope = (ge * ge + gs * gs).sqrt().atan().to_degrees();
                    if let Some([a, fz]) = l.min_slope {
                        m *= ramp(a, a + fz.max(0.0), slope);
                    }
                    if let Some([b, fz]) = l.max_slope {
                        m *= 1.0 - ramp(b - fz.max(0.0), b, slope);
                    }
                    if let Some([dir, spread, fz]) = l.facing {
                        // the slope faces downhill (compass bearing); flat ground has no facing
                        let aspect = (-ge).atan2(gs).to_degrees().rem_euclid(360.0);
                        let d = (aspect - dir).rem_euclid(360.0);
                        let off = d.min(360.0 - d);
                        let facing = 1.0 - ramp(spread, spread + fz.max(0.0), off);
                        let tilt = ramp(2.0, 10.0, slope);
                        m *= 1.0 + (facing - 1.0) * tilt;
                    }
                }
                m
            })
            .collect(),
    )
}

/// Run the stack on a grid. `cell` is the cell size in height units (0 = guess it).
pub fn apply(g: &Grid, stack: &[Filter], cell: f32) -> Grid {
    if !active(stack) || g.w < 3 || g.h < 3 {
        return g.clone();
    }
    let (w, h) = (g.w, g.h);
    let missing: Vec<bool> = g.data.iter().map(|z| !z.is_finite()).collect();
    let mut v = g.filled().data;
    if v.iter().any(|z| !z.is_finite()) {
        return g.clone();
    }
    for f in stack.iter().filter(|f| f.on && f.strength > 0.0) {
        let (lo, hi) = v.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), z| (a.min(*z), b.max(*z)));
        let range = (hi - lo).max(1e-3);
        let cell = if cell > 0.0 { cell } else { (range / w.max(h) as f32 * 3.0).max(1e-3) };
        let out = run(f, &v, w, h, cell, lo, range);
        // where it works
        let mask = limits_mask(&f.limits, &v, w, h, cell);
        let k = f.strength.clamp(0.0, 1.5);
        for i in 0..v.len() {
            let m = mask.as_ref().map(|m| m[i]).unwrap_or(1.0);
            let z = out[i];
            if z.is_finite() {
                v[i] += (z - v[i]) * k * m;
            }
        }
    }
    let mut out = Grid { w, h, data: v };
    for (z, miss) in out.data.iter_mut().zip(missing) {
        if miss {
            *z = f32::NAN;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The stack is applied in its order: the first filter (the bottom row of the panel's box)
    /// first, each later one (higher in the box) on the result of the ones before it.
    #[test]
    fn stack_applies_first_to_last() {
        let (g, _) = crate::terrain::sample("kayira", 120, 1);
        let a = Filter::new(Kind::Plateau);
        let b = Filter::new(Kind::Terraces);
        let both = apply(&g, &[a.clone(), b.clone()], 30.0);
        let one_then_other = apply(&apply(&g, &[a.clone()], 30.0), &[b.clone()], 30.0);
        let reversed = apply(&g, &[b, a], 30.0);
        let same = |x: &Grid, y: &Grid| x.data.iter().zip(&y.data).all(|(p, q)| (p - q).abs() < 1e-3 || (p.is_nan() && q.is_nan()));
        assert!(same(&both, &one_then_other), "[A, B] should be A, then B on its result");
        assert!(!same(&both, &reversed), "the order should matter for these two filters");
    }

    fn hills(n: usize) -> Grid {
        let mut g = Grid::new(n, n, 0.0);
        for y in 0..n {
            for x in 0..n {
                let (u, v) = (x as f32 / n as f32, y as f32 / n as f32);
                g.set(x, y, 300.0 + 400.0 * ((u * 7.0).sin() * (v * 5.0).cos()).abs() + 200.0 * u);
            }
        }
        g
    }

    #[test]
    fn spec_round_trip() {
        let mut stack = preset("Eroded mountains");
        stack[1].on = false;
        stack.push(Filter { seed: 7, ..Filter::new(Kind::Warp) });
        stack.push(Filter {
            limits: Limits {
                min_alt: Some([200.0, 50.0]),
                max_alt: Some([900.0, 100.0]),
                min_slope: Some([10.0, 5.0]),
                max_slope: Some([40.0, 10.0]),
                facing: Some([180.0, 60.0, 30.0]),
            },
            ..Filter::new(Kind::Noise)
        });
        let s = to_spec(&stack);
        assert!(!s.contains('"'));
        assert_eq!(parse_spec(&s).unwrap(), stack);
        // the first beta's where= still reads
        assert_eq!(parse_spec("talus where=steep").unwrap()[0].limits, Limits::steep());
        assert!(parse_spec("erosion depth=x").is_err());
        assert!(parse_spec("volcano").is_err());
    }

    #[test]
    fn every_filter_changes_the_land_and_keeps_it_finite() {
        let g = hills(120);
        for k in KINDS {
            let out = apply(&g, &[Filter::new(k)], 30.0);
            assert!(out.data.iter().all(|z| z.is_finite()), "{k:?}");
            let diff: f32 = out.data.iter().zip(&g.data).map(|(a, b)| (a - b).abs()).sum::<f32>() / g.data.len() as f32;
            assert!(diff > 0.01, "{k:?} changed nothing ({diff})");
        }
        // strength 0 and switched-off filters leave it alone
        assert_eq!(apply(&g, &[Filter { strength: 0.0, ..Filter::new(Kind::Smooth) }], 30.0).data, g.data);
        assert_eq!(apply(&g, &[Filter { on: false, ..Filter::new(Kind::Smooth) }], 30.0).data, g.data);
    }

    #[test]
    fn limits_keep_the_filter_where_they_say() {
        let g = hills(120);
        let (lo, hi) = g.min_max();
        let mid = (lo + hi) / 2.0;
        // only above the middle height: cells well below it are untouched
        let f = Filter { limits: Limits { min_alt: Some([mid, 10.0]), ..Limits::default() }, ..Filter::new(Kind::Noise) };
        let out = apply(&g, &[f], 30.0);
        let (mut below_changed, mut above_changed) = (0, 0);
        for (a, b) in g.data.iter().zip(&out.data) {
            if *a < mid - 1.0 && (a - b).abs() > 1e-4 {
                below_changed += 1;
            }
            if *a > mid + 20.0 && (a - b).abs() > 1e-4 {
                above_changed += 1;
            }
        }
        assert_eq!(below_changed, 0);
        assert!(above_changed > 100);
        // a limit that excludes everything leaves the land as it was
        let none = Filter { limits: Limits { min_alt: Some([hi + 100.0, 0.0]), ..Limits::default() }, ..Filter::new(Kind::Smooth) };
        assert_eq!(apply(&g, &[none], 30.0).data, g.data);
        // facing south only: north-facing slopes are untouched
        let south = Filter { limits: Limits { facing: Some([180.0, 30.0, 0.0]), ..Limits::default() }, ..Filter::new(Kind::Noise) };
        let m = limits_mask(&south.limits, &g.data, g.w, g.h, 30.0).unwrap();
        assert!(m.iter().any(|v| *v > 0.99) && m.iter().any(|v| *v < 0.01));
    }

    #[test]
    fn erosion_cuts_down_and_keeps_missing_cells() {
        let mut g = hills(150);
        g.set(3, 3, f32::NAN);
        let out = apply(&g, &[Filter::new(Kind::Erosion)], 30.0);
        assert!(out.get(3, 3).is_nan());
        let lower = g.data.iter().zip(&out.data).filter(|(a, b)| a.is_finite() && **b < **a - 0.5).count();
        assert!(lower > 100, "erosion cut {lower} cells");
        assert!(out.data.iter().zip(&g.data).all(|(a, b)| !a.is_finite() || *a <= *b + 1e-3));
    }

    #[test]
    #[ignore]
    fn ao_stats() {
        // cargo test beta::tests::ao_stats -- --ignored --nocapture
        let (g, _) = crate::terrain::sample("kayira", 400, 1);
        let ao = crate::shade::ambient_shade(&g, 24, 30.0, 30.0);
        let mut v: Vec<f32> = ao.data.iter().copied().filter(|x| x.is_finite()).collect();
        v.sort_by(|a, b| a.total_cmp(b));
        let q = |p: f32| v[((v.len() - 1) as f32 * p) as usize];
        eprintln!("AO p1 {:.3} p5 {:.3} p25 {:.3} p50 {:.3} p75 {:.3} p95 {:.3}", q(0.01), q(0.05), q(0.25), q(0.5), q(0.75), q(0.95));
    }

    #[test]
    #[ignore]
    fn timing() {
        // cargo test beta::tests::timing -- --ignored --nocapture
        let g = hills(1000);
        for k in KINDS {
            let t = web_time::Instant::now();
            let _ = apply(&g, &[Filter::new(k)], 30.0);
            eprintln!("{:<24} {:>6} ms", k.label(), t.elapsed().as_millis());
        }
    }
}
