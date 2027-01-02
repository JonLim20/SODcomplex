//! Colour layers: colours laid over the landscape where its height and slope allow, with soft
//! ("fuzzy") edges and fractal breakup, after the idea of the distribution shaders and surface
//! layers in landscape renderers such as Terragen. Its parameter set was studied (coverage,
//! fractal breakup with feature scale, contrast, invert and lead-in warp; altitude and slope
//! limits each with a fuzzy zone; lean towards a direction; intersect underlying favouring
//! depressions or rises; smoothing; colour functions with a colour contrast; child layers); the
//! arithmetic here is SODcomplex's own.

use crate::clouds::{NoiseSlice, Perlin};
use crate::grid::{lin3, parse_color, Grid, Img};
use rayon::prelude::*;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub struct ColourLayer {
    pub name: String,
    pub enabled: bool,
    /// the layer's colour, and how strongly it covers what's below (0..1)
    pub color: String,
    pub opacity: f32,
    /// a second colour mixed in by large soft patches (empty = none), their size in cells, and
    /// how sharply the two colours part (colour contrast)
    pub color2: String,
    pub color_scale: f32,
    pub color_contrast: f32,
    /// share of the allowed ground the layer covers (0..1); with breakup, it decides how many
    /// patches there are
    pub coverage: f32,
    /// altitude limits in elevation units; each limit fades in over its fuzzy zone (inside the
    /// allowed band)
    pub limit_min_alt: bool,
    pub min_alt: f32,
    pub min_alt_fuzzy: f32,
    pub limit_max_alt: bool,
    pub max_alt: f32,
    pub max_alt_fuzzy: f32,
    /// slope limits in degrees, the same way
    pub limit_min_slope: bool,
    pub min_slope: f32,
    pub min_slope_fuzzy: f32,
    pub limit_max_slope: bool,
    pub max_slope: f32,
    pub max_slope_fuzzy: f32,
    /// lean: prefer slopes facing `lean_direction` (compass degrees the slope faces, 0 = north);
    /// 0 = any direction, 1 = only slopes facing that way. Flat ground is left alone.
    pub lean: f32,
    pub lean_direction: f32,
    /// favour hollows (below 0) or rises (above 0), measured against the ground within about
    /// `favour_zone` cells: snow and sediment gather in hollows, bare rock shows on ridges
    pub favour: f32,
    pub favour_zone: f32,
    /// only where the layer below in the list lies (a child layer)
    pub inside_below: bool,
    /// fractal breakup: 0 = smooth fades, 1 = patches with ragged edges
    pub breakup: f32,
    /// size of the largest breakup features, in cells
    pub feature_scale: f32,
    /// how fine the breakup detail goes (0 = smooth blobs, 1 = rough down to single cells)
    pub roughness: f32,
    /// sharpness of the patch edges (higher = crisper)
    pub contrast: f32,
    /// swirl the breakup pattern into flowing, less blobby shapes (0..1)
    pub warp: f32,
    pub invert_breakup: bool,
    pub seed: u32,
    /// light and dark mottling of the colour (0..1)
    pub variation: f32,
    /// raise the ground where the layer lies (elevation units; negative lowers it), roughened
    /// into bumps of about `displace_size` cells (`displace_roughness` 0 = a smooth sheet, 1 =
    /// fully lumpy, like tree crowns seen from afar)
    pub displace: f32,
    pub displace_roughness: f32,
    pub displace_size: f32,
    /// the raise or dig's edges: 0 = sharp walls, 1 = a gradual bowl (or rounded mound) that
    /// reaches full depth about `edge_width` cells in from the edge
    pub edge_shape: f32,
    pub edge_width: f32,
    /// soften the ground under the layer (0..1) over about `smooth_size` cells, as snow or
    /// sediment blankets it
    pub smooth_ground: f32,
    pub smooth_size: f32,
    /// a painted area: the layer appears only where painted (0..1), still shaped by all the
    /// other settings
    pub paint: Option<PaintMask>,
    /// painted over the raster that colours the surface (such as a satellite image) instead of
    /// under it. In a list of layers, those above the raster come after all those under it.
    pub above_raster: bool,
}

impl Default for ColourLayer {
    fn default() -> Self {
        ColourLayer {
            name: "Layer".into(),
            enabled: true,
            color: "#8a8378".into(),
            opacity: 1.0,
            color2: String::new(),
            color_scale: 60.0,
            color_contrast: 1.0,
            coverage: 1.0,
            limit_min_alt: false,
            min_alt: 0.0,
            min_alt_fuzzy: 50.0,
            limit_max_alt: false,
            max_alt: 1000.0,
            max_alt_fuzzy: 50.0,
            limit_min_slope: false,
            min_slope: 30.0,
            min_slope_fuzzy: 8.0,
            limit_max_slope: false,
            max_slope: 30.0,
            max_slope_fuzzy: 8.0,
            lean: 0.0,
            lean_direction: 0.0,
            favour: 0.0,
            favour_zone: 8.0,
            inside_below: false,
            breakup: 0.5,
            feature_scale: 40.0,
            roughness: 0.55,
            contrast: 1.0,
            warp: 0.0,
            invert_breakup: false,
            seed: 1,
            variation: 0.15,
            displace: 0.0,
            displace_roughness: 0.7,
            displace_size: 2.0,
            edge_shape: 0.0,
            edge_width: 15.0,
            smooth_ground: 0.0,
            smooth_size: 3.0,
            paint: None,
            above_raster: false,
        }
    }
}

/// A starting stack for a landscape between `lo` and `hi`: grass on gentle ground (two greens),
/// bare rock on steep slopes and ridges, and snow high up, gathering in hollows and on the
/// shaded (north-facing) side and softening the ground beneath it.
pub fn example_stack(lo: f32, hi: f32) -> Vec<ColourLayer> {
    let span = (hi - lo).max(1.0);
    let d = ColourLayer::default();
    vec![
        ColourLayer {
            name: "Grass".into(),
            color: "#6f8f45".into(),
            color2: "#9aa55a".into(),
            color_scale: 50.0,
            limit_max_slope: true,
            max_slope: 28.0,
            max_slope_fuzzy: 10.0,
            limit_max_alt: true,
            max_alt: lo + span * 0.7,
            max_alt_fuzzy: span * 0.1,
            breakup: 0.6,
            feature_scale: 30.0,
            warp: 0.4,
            seed: 11,
            variation: 0.2,
            ..d.clone()
        },
        ColourLayer {
            name: "Rock".into(),
            color: "#7d766c".into(),
            color2: "#9a8f80".into(),
            color_scale: 25.0,
            limit_min_slope: true,
            min_slope: 32.0,
            min_slope_fuzzy: 10.0,
            favour: 0.4,
            favour_zone: 6.0,
            breakup: 0.5,
            feature_scale: 18.0,
            seed: 23,
            variation: 0.25,
            ..d.clone()
        },
        ColourLayer {
            name: "Snow".into(),
            color: "#f4f6f8".into(),
            limit_min_alt: true,
            min_alt: lo + span * 0.75,
            min_alt_fuzzy: span * 0.12,
            limit_max_slope: true,
            max_slope: 40.0,
            max_slope_fuzzy: 12.0,
            lean: 0.4,
            lean_direction: 0.0,
            favour: -0.5,
            favour_zone: 8.0,
            breakup: 0.7,
            feature_scale: 25.0,
            warp: 0.5,
            seed: 37,
            variation: 0.05,
            smooth_ground: 0.4,
            smooth_size: 3.0,
            ..d
        },
    ]
}

/// A forest to start from: dark mottled greens on gentle and moderate ground below the upper
/// slopes, in flowing patches, raised into a lumpy canopy.
pub fn example_forest(lo: f32, hi: f32) -> ColourLayer {
    let span = (hi - lo).max(1.0);
    ColourLayer {
        name: "Forest".into(),
        color: "#3f5f2e".into(),
        color2: "#2f4a2a".into(),
        color_scale: 40.0,
        coverage: 0.8,
        limit_max_slope: true,
        max_slope: 35.0,
        max_slope_fuzzy: 10.0,
        limit_max_alt: true,
        max_alt: lo + span * 0.55,
        max_alt_fuzzy: span * 0.1,
        favour: -0.25,
        favour_zone: 10.0,
        breakup: 0.85,
        feature_scale: 35.0,
        roughness: 0.65,
        warp: 0.5,
        seed: 53,
        variation: 0.3,
        displace: 12.0,
        displace_roughness: 0.8,
        displace_size: 1.5,
        ..ColourLayer::default()
    }
}

/// Smooth 0..1 ramp from a to b.
fn ramp(a: f32, b: f32, x: f32) -> f32 {
    if b <= a {
        return if x >= a { 1.0 } else { 0.0 };
    }
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A noise from each seed.
fn noises(seeds: impl Iterator<Item = u32>) -> Vec<Perlin> {
    seeds.map(Perlin::new).collect()
}

/// The height at which octave `k` of a fractal noise is read.
fn octave_height(k: usize) -> f32 {
    0.37 + k as f32 * 1.91
}

/// The octaves of a fractal noise (see `fbm`).
fn octaves(p: &[Perlin]) -> Vec<NoiseSlice> {
    p.iter().enumerate().map(|(k, p)| p.slice(octave_height(k))).collect()
}

/// `fbm` for a stretch of a row of cells, starting at cell `from` (the same numbers, quicker).
/// `one` is room to work in, as long as `out`.
fn fbm_line(p: &[Perlin], slices: &[NoiseSlice], from: usize, y: f32, scale: f32, gain: f32, one: &mut [f32], out: &mut [f32]) {
    out.fill(0.0);
    let (mut amp, mut norm, mut f) = (1.0f32, 0.0f32, 1.0 / scale.max(1.0));
    for (k, o) in p.iter().enumerate() {
        if f < 0.2 {
            o.line(|i| (from + i) as f32 * f, y * f, octave_height(k), one);
        } else {
            // features only a few cells across: nothing for neighbours to share
            for (i, n) in one.iter_mut().enumerate() {
                *n = slices[k].noise((from + i) as f32 * f, y * f);
            }
        }
        for (sum, n) in out.iter_mut().zip(&*one) {
            *sum += amp * n;
        }
        norm += amp;
        amp *= gain;
        f *= 2.0;
    }
    for sum in out {
        *sum = *sum / norm.max(1e-6) * 1.6;
    }
}

/// Fractal noise in about -1..1, `octaves` from the feature scale down.
fn fbm(p: &[NoiseSlice], x: f32, y: f32, scale: f32, gain: f32) -> f32 {
    let (mut sum, mut amp, mut norm, mut f) = (0.0f32, 1.0f32, 0.0f32, 1.0 / scale.max(1.0));
    for o in p {
        sum += amp * o.noise(x * f, y * f);
        norm += amp;
        amp *= gain;
        f *= 2.0;
    }
    sum / norm.max(1e-6) * 1.6
}

/// Box blur of radius r cells (rows then columns, from running sums), ignoring missing cells.
fn box_blur(v: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    if r == 0 {
        return v.to_vec();
    }
    // blur one line; `pre` holds the running sums and counts
    let line = |src: &[f32], out: &mut [f32], pre: &mut Vec<(f64, u32)>| {
        let n = src.len();
        pre.clear();
        let (mut s, mut c) = (0.0f64, 0u32);
        pre.push((s, c));
        for z in src {
            if z.is_finite() {
                s += *z as f64;
                c += 1;
            }
            pre.push((s, c));
        }
        for i in 0..n {
            let (a, b) = (i.saturating_sub(r), (i + r).min(n - 1));
            let (s, c) = (pre[b + 1].0 - pre[a].0, pre[b + 1].1 - pre[a].1);
            out[i] = if c > 0 && src[i].is_finite() { (s / c as f64) as f32 } else { src[i] };
        }
    };
    // the columns as rows, blurred, and turned back
    let turned = |src: &[f32], w: usize, h: usize| -> Vec<f32> {
        let mut out = vec![0.0f32; src.len()];
        out.par_chunks_mut(h).enumerate().for_each(|(x, col)| {
            for (y, o) in col.iter_mut().enumerate() {
                *o = src[y * w + x];
            }
        });
        out
    };
    let pass = |src: &[f32], n: usize| -> Vec<f32> {
        let mut out = vec![0.0f32; src.len()];
        out.par_chunks_mut(n).zip(src.par_chunks(n)).for_each_init(Vec::new, |pre, (o, s)| line(s, o, pre));
        out
    };
    let rows = pass(v, w);
    let cols = pass(&turned(&rows, w, h), h);
    turned(&cols, h, w)
}

/// What the layers need to know about the ground: slope and the compass direction each slope
/// faces, worked out when a layer asks for them.
pub struct Ground<'a> {
    hm: &'a Grid,
    cell: f32,
    /// the heights' fingerprint and the cell size, for finding kept results
    key: String,
}

impl Ground<'_> {
    pub fn of(hm: &Grid, cell: f32) -> Ground<'_> {
        let cell = cell.abs().max(1e-6);
        Ground { hm, cell, key: format!("{} {cell}", crate::memo::grid_key(hm)) }
    }

    /// The rise per metre eastwards and southwards (rows run north to south); none where the
    /// height is missing.
    #[inline]
    fn rise(&self, x: usize, y: usize) -> Option<(f32, f32)> {
        let (hm, c) = (self.hm, self.cell);
        let z = hm.get(x, y);
        if !z.is_finite() {
            return None;
        }
        let g = |xx: usize, yy: usize| {
            let v = hm.get(xx, yy);
            if v.is_finite() {
                v
            } else {
                z
            }
        };
        let (xl, xr) = (x.saturating_sub(1), (x + 1).min(hm.w - 1));
        let (yu, yd) = (y.saturating_sub(1), (y + 1).min(hm.h - 1));
        let ge = (g(xr, y) - g(xl, y)) / (c * (xr - xl).max(1) as f32);
        let gs = (g(x, yd) - g(x, yu)) / (c * (yd - yu).max(1) as f32);
        Some((ge, gs))
    }

    /// The slope of every cell (degrees).
    pub fn slope(&self) -> Arc<Vec<f32>> {
        crate::memo::values(format!("slope {}", self.key), || {
            let mut out = vec![0.0f32; self.hm.w * self.hm.h];
            out.par_chunks_mut(self.hm.w).enumerate().for_each(|(y, row)| {
                for (x, o) in row.iter_mut().enumerate() {
                    *o = self.rise(x, y).map_or(0.0, |(ge, gs)| (ge * ge + gs * gs).sqrt().atan().to_degrees());
                }
            });
            out
        })
    }

    /// The compass direction a cell's slope faces (degrees, 0 = north, 90 = east): downhill,
    /// east part -ge, north part +gs.
    #[inline]
    fn aspect(&self, x: usize, y: usize) -> f32 {
        self.rise(x, y).map_or(0.0, |(ge, gs)| (-ge).atan2(gs).to_degrees().rem_euclid(360.0))
    }
}

/// How much of one layer each cell gets (0..1), before its opacity. `below` is the mask of the
/// layer under it, for a child layer. Kept for the next time the same layer is asked for on the
/// same ground: raising the ground, colouring the map and the panel's own map all need it.
pub fn mask(l: &ColourLayer, hm: &Grid, ground: &Ground, below: Option<&[f32]>) -> Arc<Vec<f32>> {
    let d = ColourLayer::default();
    // the settings that only colour or raise the layer don't change where it lies
    let place = ColourLayer {
        name: String::new(),
        opacity: d.opacity,
        color: String::new(),
        color2: String::new(),
        color_scale: d.color_scale,
        color_contrast: d.color_contrast,
        variation: d.variation,
        displace: d.displace,
        displace_roughness: d.displace_roughness,
        displace_size: d.displace_size,
        edge_shape: d.edge_shape,
        edge_width: d.edge_width,
        smooth_ground: d.smooth_ground,
        smooth_size: d.smooth_size,
        paint: None,
        above_raster: false,
        ..l.clone()
    };
    let paint = l.paint.as_ref().map(|p| (p.w, p.h, crate::memo::print_of(&p.data)));
    let under = below.filter(|_| l.inside_below).map(crate::memo::print_of);
    let key = format!("mask {place:?} {paint:?} {under:?} {}", ground.key);
    crate::memo::values(key, || work_out_mask(l, hm, ground, below))
}

fn work_out_mask(l: &ColourLayer, hm: &Grid, ground: &Ground, below: Option<&[f32]>) -> Vec<f32> {
    let (w, h) = (hm.w, hm.h);
    let count = ((l.feature_scale.max(1.0).log2() * (0.35 + 0.65 * l.roughness.clamp(0.0, 1.0))).ceil() as usize).clamp(1, 9);
    let noise = noises((0..count as u32).map(|k| l.seed.wrapping_mul(7919).wrapping_add(k * 131)));
    let slices = octaves(&noise);
    let warp_noise = [0u32, 1].map(|k| Perlin::new(l.seed.wrapping_mul(3301).wrapping_add(71 + k * 17)));
    let gain = 0.35 + 0.3 * l.roughness.clamp(0.0, 1.0);
    let breakup = l.breakup.clamp(0.0, 1.0);
    let edge = (0.12 / l.contrast.max(0.05)).clamp(0.005, 0.5);
    // hollows and rises: height above the surrounding ground, in units of its usual spread
    let favour = l.favour.clamp(-1.0, 1.0);
    let relief: Option<Vec<f32>> = (favour != 0.0).then(|| {
        let r = (l.favour_zone.max(1.0).round() as usize).max(1);
        let around = box_blur(&hm.data, w, h, r);
        let d: Vec<f32> = hm.data.iter().zip(&around).map(|(z, a)| if z.is_finite() && a.is_finite() { z - a } else { 0.0 }).collect();
        let n = d.len().max(1) as f64;
        let sd = ((d.iter().map(|v| (*v as f64) * (*v as f64)).sum::<f64>() / n).sqrt() as f32).max(1e-6);
        d.into_iter().map(|v| v / sd).collect()
    });
    let lean = l.lean.clamp(0.0, 1.0);
    let warp = l.warp.clamp(0.0, 1.0) * l.feature_scale.max(1.0) * 0.6;
    let below = if l.inside_below { below } else { None };
    let slope = (l.limit_min_slope || l.limit_max_slope || lean > 0.0).then(|| ground.slope());
    let mut out = vec![0.0f32; w * h];
    out.par_chunks_mut(w).enumerate().for_each_init(
        || (vec![0.0f32; w], vec![0.0f32; w], vec![0.0f32; w], vec![0.0f32; w]),
        |(fx, fy, n, one), (y, row)| {
            // how much of the layer the limits allow
            for (x, o) in row.iter_mut().enumerate() {
                let i = y * w + x;
                let z = hm.get(x, y);
                if !z.is_finite() {
                    continue;
                }
                let s = slope.as_ref().map_or(0.0, |s| s[i]);
                // the limits: each fades in over its fuzzy zone, inside the allowed band
                let mut m = 1.0f32;
                if l.limit_min_alt {
                    m *= ramp(l.min_alt, l.min_alt + l.min_alt_fuzzy.max(0.0), z);
                }
                if l.limit_max_alt {
                    m *= 1.0 - ramp(l.max_alt - l.max_alt_fuzzy.max(0.0), l.max_alt, z);
                }
                if l.limit_min_slope {
                    m *= ramp(l.min_slope, l.min_slope + l.min_slope_fuzzy.max(0.0), s);
                }
                if l.limit_max_slope {
                    m *= 1.0 - ramp(l.max_slope - l.max_slope_fuzzy.max(0.0), l.max_slope, s);
                }
                // lean: slopes facing away from the chosen direction lose the layer; flat
                // ground (under about 2-10°) has no facing, so it is left alone
                if lean > 0.0 {
                    let d = (ground.aspect(x, y) - l.lean_direction).to_radians();
                    let facing = 0.5 + 0.5 * d.cos();
                    m *= 1.0 - lean * (1.0 - facing) * ramp(2.0, 10.0, s);
                }
                // hollows or rises
                if let Some(rel) = &relief {
                    let t = if favour > 0.0 { rel[i] } else { -rel[i] };
                    m *= 1.0 - favour.abs() * (1.0 - ramp(-1.0, 1.0, t));
                }
                if let Some(p) = &l.paint {
                    m *= p.sample(x as f32 / (w.max(2) - 1) as f32, y as f32 / (h.max(2) - 1) as f32);
                }
                if let Some(b) = below {
                    m *= b.get(i).copied().unwrap_or(0.0);
                }
                *o = (m * l.coverage.clamp(0.0, 1.0)).clamp(0.0, 1.0);
            }
            if breakup <= 0.0 {
                return;
            }
            // fractal breakup: the noise becomes a threshold spread evenly over 0..1, and a
            // cell is covered where the density beats it, so fuzzy zones and partial
            // coverage turn into patches with ragged edges; the warp swirls the pattern
            let Some((a, b)) = span(row, |d| d > 0.0) else { return };
            let (n, one) = (&mut n[a..b], &mut one[a..b]);
            if warp > 0.0 {
                let ws = l.feature_scale.max(1.0) * 1.5;
                let (fx, fy) = (&mut fx[a..b], &mut fy[a..b]);
                let y = y as f32;
                warp_noise[0].line(|i| (a + i) as f32 / ws, y / ws, 0.5, one);
                for (i, (fx, n)) in fx.iter_mut().zip(&*one).enumerate() {
                    *fx = (a + i) as f32 + warp * n;
                }
                warp_noise[1].line(|i| fx[i] / ws, y / ws, 1.5, one);
                for (fy, n) in fy.iter_mut().zip(&*one) {
                    *fy = y + warp * n;
                }
                for (i, n) in n.iter_mut().enumerate().filter(|(i, _)| row[a + i] > 0.0) {
                    *n = fbm(&slices, fx[i], fy[i], l.feature_scale, gain);
                }
            } else {
                fbm_line(&noise, &slices, a, y as f32, l.feature_scale, gain, one, n);
            }
            for (o, n) in row[a..b].iter_mut().zip(&*n).filter(|(d, _)| **d > 0.0) {
                let density = *o;
                let n = if l.invert_breakup { -n } else { *n };
                let u = 0.5 + 0.5 * (n * 2.2).tanh();
                let patchy = ramp(u - edge, u + edge, density);
                *o = density + (patchy - density) * breakup;
            }
        },
    );
    out
}

/// From the first to just past the last cell of a row that counts.
fn span(row: &[f32], counts: impl Fn(f32) -> bool) -> Option<(usize, usize)> {
    let a = row.iter().position(|v| counts(*v))?;
    Some((a, row.iter().rposition(|v| counts(*v))? + 1))
}

/// The masks of every enabled layer, bottom first (None for a layer that's off), each child
/// layer limited to the layer under it.
pub fn masks(layers: &[ColourLayer], hm: &Grid, cell: f32) -> Vec<Option<Arc<Vec<f32>>>> {
    if !layers.iter().any(|l| l.enabled && l.opacity > 0.0) {
        return vec![None; layers.len()];
    }
    let ground = Ground::of(hm, cell);
    let mut out: Vec<Option<Arc<Vec<f32>>>> = Vec::with_capacity(layers.len());
    let mut below: Option<usize> = None;
    for (k, l) in layers.iter().enumerate() {
        if !(l.enabled && l.opacity > 0.0) {
            out.push(None);
            continue;
        }
        let m = mask(l, hm, &ground, below.and_then(|b| out[b].as_deref().map(|m| &m[..])));
        out.push(Some(m));
        below = Some(k);
    }
    out
}

/// Colour one layer onto a map with its mask.
pub fn colour_one(img: &mut Img, l: &ColourLayer, mask: &[f32]) {
    let c1 = lin3(parse_color(&l.color).unwrap_or([0.5, 0.5, 0.5]));
    let c2 = parse_color(l.color2.trim()).map(lin3);
    let var = l.variation.clamp(0.0, 1.0);
    let vn = noises((0..4u32).map(|k| l.seed.wrapping_mul(104729).wrapping_add(977 + k)));
    let cn = noises((0..4u32).map(|k| l.seed.wrapping_mul(15485863).wrapping_add(433 + k)));
    let (vs, cs) = (octaves(&vn), octaves(&cn));
    let cedge = (0.3 / l.color_contrast.max(0.05)).clamp(0.01, 0.5);
    let op = l.opacity.clamp(0.0, 1.0);
    let w = img.w;
    let room = || (vec![0.0f32; w], vec![0.0f32; w], vec![0.0f32; w]);
    img.data.par_chunks_mut(w).zip(mask.par_chunks(w)).enumerate().for_each_init(room, |(mix, mottle, one), (y, (row, mask))| {
        let Some((from, to)) = span(mask, |m| m * op > 0.0) else { return };
        if c2.is_some() {
            fbm_line(&cn, &cs, from, y as f32, l.color_scale.max(2.0), 0.5, &mut one[from..to], &mut mix[from..to]);
        }
        if var > 0.0 {
            fbm_line(&vn, &vs, from, y as f32, (l.feature_scale * 0.5).max(2.0), 0.55, &mut one[from..to], &mut mottle[from..to]);
        }
        for (x, p) in row.iter_mut().enumerate().take(to).skip(from) {
            let a = mask[x] * op;
            if a <= 0.0 {
                continue;
            }
            // two colours mixed by large soft patches (the colour contrast sets how sharply)
            let c = match c2 {
                Some(c2) => {
                    let t = 0.5 + 0.5 * mix[x];
                    let k = ramp(0.5 - cedge, 0.5 + cedge, t);
                    [c1[0] + (c2[0] - c1[0]) * k, c1[1] + (c2[1] - c1[1]) * k, c1[2] + (c2[2] - c1[2]) * k]
                }
                None => c1,
            };
            // mottled colour: a little lighter and darker in soft patches
            let k = if var > 0.0 { 1.0 + var * 0.6 * mottle[x] } else { 1.0 };
            for ch in 0..3 {
                p[ch] = p[ch] * (1.0 - a) + (c[ch] * k).clamp(0.0, 1.0) * a;
            }
        }
    });
}

/// Lay the enabled layers over a colour map, bottom first. Where they lie is decided on `hm`.
pub fn apply(img: &mut Img, hm: &Grid, layers: &[ColourLayer], cell: f32) {
    lay(img, layers, &masks(layers, hm, cell), |_| true);
}

/// Lay the layers that `wanted` picks over a colour map, bottom first, with the masks of them all.
pub fn lay(img: &mut Img, layers: &[ColourLayer], masks: &[Option<Arc<Vec<f32>>>], wanted: impl Fn(&ColourLayer) -> bool) {
    for (l, m) in layers.iter().zip(masks).filter(|(l, _)| wanted(l)) {
        if let Some(m) = m.as_ref().filter(|m| m.len() == img.data.len()) {
            colour_one(img, l, m);
        }
    }
}

/// The raster's place in the list of layers: how many lie under it.
pub fn under_raster(layers: &[ColourLayer]) -> usize {
    layers.iter().filter(|l| !l.above_raster).count()
}

/// Put a layer on top of its part of the list: under the raster, or above it.
pub fn add(layers: &mut Vec<ColourLayer>, l: ColourLayer) {
    let at = if l.above_raster { layers.len() } else { under_raster(layers) };
    layers.insert(at, l);
}

/// The row a layer has in the panel's box, counted from the bottom (the raster, when `raster`,
/// has a row of its own there).
pub fn row_of(layers: &[ColourLayer], raster: bool, i: usize) -> usize {
    i + (raster && layers[i].above_raster) as usize
}

/// The layer in a row of the panel's box, counted from the bottom (None = the raster's row).
pub fn layer_in_row(layers: &[ColourLayer], raster: bool, row: usize) -> Option<usize> {
    match under_raster(layers) {
        k if raster && row == k => None,
        k if raster && row > k => Some(row - 1),
        _ => Some(row),
    }
}

/// Move a row of the panel's box (see `row_of`) to another place. Passing the raster's row, or
/// moving that row itself, changes which layers lie above the raster.
pub fn move_row(layers: &mut Vec<ColourLayer>, raster: bool, from: usize, to: usize) {
    let mut k = under_raster(layers);
    if raster {
        let mut rows: Vec<Option<ColourLayer>> = layers.drain(..).map(Some).collect();
        rows.insert(k, None);
        let r = rows.remove(from);
        rows.insert(to, r);
        k = rows.iter().position(|r| r.is_none()).unwrap_or(k);
        layers.extend(rows.into_iter().flatten());
    } else {
        let l = layers.remove(from);
        layers.insert(to, l);
    }
    for (i, l) in layers.iter_mut().enumerate() {
        l.above_raster = i >= k;
    }
}

/// Does this layer change the shape of the ground?
pub fn shapes_ground(l: &ColourLayer) -> bool {
    l.enabled && l.opacity > 0.0 && (l.displace != 0.0 || l.smooth_ground > 0.0)
}

/// When any layer changes the ground: every enabled layer (a child layer depends on the layer
/// under it), else none. A change in this list rebuilds the terrain.
pub fn displacing(layers: &[ColourLayer]) -> Vec<ColourLayer> {
    if layers.iter().any(shapes_ground) {
        // (on which side of the raster a layer is painted makes no difference to the ground)
        layers.iter().filter(|l| l.enabled && l.opacity > 0.0).map(|l| ColourLayer { above_raster: false, ..l.clone() }).collect()
    } else {
        Vec::new()
    }
}

/// Shape the ground under one layer: soften it, then raise it into lumps.
pub fn shape_one(target: &mut Grid, l: &ColourLayer, mask: &[f32]) {
    if !shapes_ground(l) {
        return;
    }
    let w = target.w;
    let op = l.opacity.clamp(0.0, 1.0);
    let smooth = l.smooth_ground.clamp(0.0, 1.0);
    if smooth > 0.0 {
        let soft = box_blur(&target.data, target.w, target.h, (l.smooth_size.max(1.0).round() as usize).max(1));
        for (i, z) in target.data.iter_mut().enumerate() {
            let a = mask.get(i).copied().unwrap_or(0.0) * op * smooth;
            if a > 0.0 && z.is_finite() && soft[i].is_finite() {
                *z += (soft[i] - *z) * a;
            }
        }
    }
    if l.displace == 0.0 {
        return;
    }
    let bumps = octaves(&noises((0..3u32).map(|k| l.seed.wrapping_mul(6007).wrapping_add(4001 + k))));
    let r = l.displace_roughness.clamp(0.0, 1.0);
    let amount = l.displace * op;
    let size = l.displace_size.max(0.5);
    // raised where the colour visibly covers: faint fuzzy fringes (under 15 %) stay flat and the
    // raise reaches full height by about half cover, so the raised ground lines up with the patch
    let cover: Vec<f32> = mask.par_iter().map(|m| ramp(0.15, 0.55, *m)).collect();
    // edge shape: from sharp walls (0) to a gradual bowl or rounded mound (1), by how far each
    // place lies inside the patch
    let edge_shape = l.edge_shape.clamp(0.0, 1.0);
    let profile: Option<Vec<f32>> = (edge_shape > 0.0).then(|| {
        let d = inside_distance(&cover, w, target.h);
        let ew = l.edge_width.max(0.5);
        d.into_iter()
            .map(|d| {
                let b = (d / ew).clamp(0.0, 1.0);
                // a round-bottomed bowl: steep near the rim, flattening towards the middle
                let bowl = 1.0 - (1.0 - b) * (1.0 - b);
                1.0 - edge_shape + edge_shape * bowl
            })
            .collect()
    });
    target.data.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        for (x, z) in row.iter_mut().enumerate() {
            let i = y * w + x;
            let mut m = cover[i];
            if let Some(p) = &profile {
                m *= p[i];
            }
            if m <= 0.0 || !z.is_finite() {
                continue;
            }
            // rounded lumps: fine noise pushed towards domes, so the surface reads as crowns
            // and clumps rather than a smooth sheet
            let b = if r > 0.0 {
                let n = fbm(&bumps, x as f32, y as f32, size, 0.5);
                let t = (0.5 + 0.55 * n).clamp(0.0, 1.0);
                t * t * (3.0 - 2.0 * t)
            } else {
                1.0
            };
            *z += amount * m * (1.0 - r + r * b);
        }
    });
}

/// How far each cell lies inside the patch (cover above one half), in cells, to the nearest cell
/// outside it (two-pass chamfer distance: 1 straight, 1.414 diagonal).
fn inside_distance(cover: &[f32], w: usize, h: usize) -> Vec<f32> {
    let big = (w + h) as f32 * 2.0;
    let mut d: Vec<f32> = cover.iter().map(|c| if *c > 0.5 { big } else { 0.0 }).collect();
    let s2 = std::f32::consts::SQRT_2;
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if d[i] == 0.0 {
                continue;
            }
            let mut v = d[i];
            if x > 0 {
                v = v.min(d[i - 1] + 1.0);
            }
            if y > 0 {
                v = v.min(d[i - w] + 1.0);
                if x > 0 {
                    v = v.min(d[i - w - 1] + s2);
                }
                if x + 1 < w {
                    v = v.min(d[i - w + 1] + s2);
                }
            }
            d[i] = v;
        }
    }
    for y in (0..h).rev() {
        for x in (0..w).rev() {
            let i = y * w + x;
            if d[i] == 0.0 {
                continue;
            }
            let mut v = d[i];
            if x + 1 < w {
                v = v.min(d[i + 1] + 1.0);
            }
            if y + 1 < h {
                v = v.min(d[i + w] + 1.0);
                if x + 1 < w {
                    v = v.min(d[i + w + 1] + s2);
                }
                if x > 0 {
                    v = v.min(d[i + w - 1] + s2);
                }
            }
            d[i] = v;
        }
    }
    d
}

/// Shape `target` under every layer that changes the ground; where the layers lie is decided on
/// `base` (the ground before shaping), so a layer's own bumps never change its limits.
pub fn displace(target: &mut Grid, base: &Grid, layers: &[ColourLayer], cell: f32) {
    if !layers.iter().any(shapes_ground) || target.w != base.w || target.h != base.h {
        return;
    }
    for (l, m) in layers.iter().zip(masks(layers, base, cell)) {
        if let Some(m) = m {
            shape_one(target, l, &m);
        }
    }
}

/// A painted area for a layer: values 0..1 on its own grid (sampled by position, so it stays put
/// when the elevation detail changes), kept in a PNG file at `path` once a stroke ends.
#[derive(Clone)]
pub struct PaintMask {
    pub w: usize,
    pub h: usize,
    pub data: std::sync::Arc<Vec<f32>>,
    pub path: String,
}

impl PartialEq for PaintMask {
    fn eq(&self, o: &Self) -> bool {
        self.w == o.w && self.h == o.h && std::sync::Arc::ptr_eq(&self.data, &o.data) && self.path == o.path
    }
}

impl std::fmt::Debug for PaintMask {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "PaintMask({}x{} {})", self.w, self.h, self.path)
    }
}

impl PaintMask {
    pub fn new(w: usize, h: usize, fill: f32) -> PaintMask {
        PaintMask { w: w.max(2), h: h.max(2), data: std::sync::Arc::new(vec![fill; w.max(2) * h.max(2)]), path: String::new() }
    }

    /// The painted amount at a place (u, v from 0 to 1 across and down), smoothly between cells.
    pub fn sample(&self, u: f32, v: f32) -> f32 {
        let x = u.clamp(0.0, 1.0) * (self.w - 1) as f32;
        let y = v.clamp(0.0, 1.0) * (self.h - 1) as f32;
        let (x0, y0) = (x.floor() as usize, y.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(self.w - 1), (y0 + 1).min(self.h - 1));
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let d = &self.data;
        let a = d[y0 * self.w + x0] * (1.0 - fx) + d[y0 * self.w + x1] * fx;
        let b = d[y1 * self.w + x0] * (1.0 - fx) + d[y1 * self.w + x1] * fx;
        a * (1.0 - fy) + b * fy
    }

    /// Paint (or erase) a soft round dab at (u, v), radius in cells of this mask.
    pub fn dab(&mut self, u: f32, v: f32, radius: f32, strength: f32, softness: f32, erase: bool) {
        let (w, h) = (self.w, self.h);
        let (cx, cy) = (u * (w - 1) as f32, v * (h - 1) as f32);
        let r = radius.max(0.5);
        let data = std::sync::Arc::make_mut(&mut self.data);
        let (x0, x1) = ((cx - r).floor().max(0.0) as usize, ((cx + r).ceil().max(0.0) as usize).min(w - 1));
        let (y0, y1) = ((cy - r).floor().max(0.0) as usize, ((cy + r).ceil().max(0.0) as usize).min(h - 1));
        let inner = r * (1.0 - softness.clamp(0.0, 1.0));
        for y in y0..=y1 {
            for x in x0..=x1 {
                let d = ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt();
                if d > r {
                    continue;
                }
                let k = if d <= inner { 1.0 } else { 1.0 - ramp(inner, r, d) } * strength.clamp(0.0, 1.0);
                let p = &mut data[y * w + x];
                *p = if erase { *p * (1.0 - k) } else { *p + (1.0 - *p) * k };
            }
        }
    }

    pub fn save_png(&self, path: &std::path::Path) -> Result<(), String> {
        let px: Vec<u8> = self.data.iter().map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8).collect();
        let img = image::GrayImage::from_raw(self.w as u32, self.h as u32, px).ok_or("bad paint size")?;
        if let Some(dir) = path.parent() {
            let _ = crate::vfs::create_dir_all(dir);
        }
        crate::vfs::save_image_buffer(path, img.as_raw(), img.width(), img.height(), image::ColorType::L8).map_err(|e| e.to_string())
    }

    pub fn load_png(path: &std::path::Path) -> Result<PaintMask, String> {
        let img = crate::vfs::open_image(path).map_err(|e| format!("{}: {e}", path.display()))?.to_luma8();
        let (w, h) = (img.width() as usize, img.height() as usize);
        let data: Vec<f32> = img.into_raw().into_iter().map(|b| b as f32 / 255.0).collect();
        Ok(PaintMask { w, h, data: std::sync::Arc::new(data), path: path.display().to_string() })
    }
}

/// A grid shared without copying, compared by identity (the ground before layers shape it).
#[derive(Clone)]
pub struct GridRef(pub std::sync::Arc<Grid>);

impl PartialEq for GridRef {
    fn eq(&self, o: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &o.0)
    }
}

impl std::fmt::Debug for GridRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "GridRef({}x{})", self.0.w, self.0.h)
    }
}

/// The code arguments that describe a layer (shared by add_colour_layer and
/// add_layer_displacement). `first` = the bottom layer, which has no layer under it.
pub fn code_args(l: &ColourLayer) -> String {
    let n = |v: f32| {
        let r = (v * 1000.0).round() / 1000.0;
        if r == r.trunc() {
            format!("{}", r as i64)
        } else {
            format!("{r}")
        }
    };
    let q = |t: &str| format!("\"{}\"", t.replace('"', "'"));
    let mut a = format!("name = {}, color = {}, opacity = {}, coverage = {}", q(&l.name), q(&l.color), n(l.opacity), n(l.coverage));
    if !l.color2.trim().is_empty() {
        a += &format!(", color2 = {}, color_scale = {}, color_contrast = {}", q(l.color2.trim()), n(l.color_scale), n(l.color_contrast));
    }
    if l.limit_min_alt {
        a += &format!(", min_altitude = {}, min_alt_fuzzy = {}", n(l.min_alt), n(l.min_alt_fuzzy));
    }
    if l.limit_max_alt {
        a += &format!(", max_altitude = {}, max_alt_fuzzy = {}", n(l.max_alt), n(l.max_alt_fuzzy));
    }
    if l.limit_min_slope {
        a += &format!(", min_slope = {}, min_slope_fuzzy = {}", n(l.min_slope), n(l.min_slope_fuzzy));
    }
    if l.limit_max_slope {
        a += &format!(", max_slope = {}, max_slope_fuzzy = {}", n(l.max_slope), n(l.max_slope_fuzzy));
    }
    if l.lean > 0.0 {
        a += &format!(", lean = {}, lean_direction = {}", n(l.lean), n(l.lean_direction));
    }
    if l.favour != 0.0 {
        a += &format!(", favour = {}, favour_zone = {}", n(l.favour), n(l.favour_zone));
    }
    if l.inside_below {
        a += ", inside_below = TRUE";
    }
    a += &format!(
        ",\n    breakup = {}, feature_scale = {}, roughness = {}, contrast = {}, seed = {}, variation = {}",
        n(l.breakup),
        n(l.feature_scale),
        n(l.roughness),
        n(l.contrast),
        l.seed,
        n(l.variation)
    );
    if l.warp > 0.0 {
        a += &format!(", warp = {}", n(l.warp));
    }
    if l.invert_breakup {
        a += ", invert_breakup = TRUE";
    }
    if l.displace != 0.0 {
        a += &format!(",\n    displacement = {}, displacement_roughness = {}, displacement_size = {}", n(l.displace), n(l.displace_roughness), n(l.displace_size));
        if l.edge_shape > 0.0 {
            a += &format!(", edge_shape = {}, edge_width = {}", n(l.edge_shape), n(l.edge_width));
        }
    }
    if l.smooth_ground > 0.0 {
        a += &format!(", smooth_ground = {}, smooth_size = {}", n(l.smooth_ground), n(l.smooth_size));
    }
    if let Some(p) = &l.paint {
        a += &format!(",\n    paint = {}", q(&p.path.replace('\\', "/")));
    }
    if l.above_raster {
        a += ", above_raster = TRUE";
    }
    if !l.enabled {
        a += ", enabled = FALSE";
    }
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stack(spec: &[(&str, bool)]) -> Vec<ColourLayer> {
        spec.iter().map(|(n, above)| ColourLayer { name: n.to_string(), above_raster: *above, ..Default::default() }).collect()
    }

    fn shown(l: &[ColourLayer]) -> String {
        l.iter().map(|l| format!("{}{}", l.name, if l.above_raster { "+" } else { "" })).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn rows_move_past_the_raster() {
        // the rows from the bottom: a, b, the raster, c
        let start = stack(&[("a", false), ("b", false), ("c", true)]);
        assert_eq!((0..4).map(|r| layer_in_row(&start, true, r)).collect::<Vec<_>>(), [Some(0), Some(1), None, Some(2)]);
        assert_eq!((0..3).map(|i| row_of(&start, true, i)).collect::<Vec<_>>(), [0, 1, 3]);
        for (from, to, after) in [(1, 2, "a b+ c+"), (3, 2, "a b c"), (0, 3, "b c+ a+"), (2, 0, "a+ b+ c+"), (2, 3, "a b c"), (0, 1, "b a c+")] {
            let mut l = start.clone();
            move_row(&mut l, true, from, to);
            assert_eq!(shown(&l), after, "{from} to {to}");
        }
        // with no raster there is no row to pass, and as many layers stay above its place
        let mut l = start.clone();
        move_row(&mut l, false, 2, 0);
        assert_eq!(shown(&l), "c a b+");
        // new layers go on top of their part of the list
        add(&mut l, stack(&[("d", false)]).remove(0));
        add(&mut l, stack(&[("e", true)]).remove(0));
        assert_eq!(shown(&l), "c a d b+ e+");
    }
}
