//! Fractal-noise cloud layers (render_clouds) and their ground shadows (cloud_shade).

use crate::grid::{Grid, Img};
use rayon::prelude::*;

#[derive(Clone, Debug, PartialEq)]
pub struct CloudParams {
    pub start_altitude: f32,
    pub end_altitude: f32,
    pub sun_altitude: f32,
    pub sun_angle: f32,
    pub time: f32,
    pub cloud_cover: f32,
    pub layers: usize,
    pub offset_x: f32,
    pub offset_y: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub scale_z: f32,
    pub frequency: f32,
    pub fractal_levels: usize,
    pub attenuation_coef: f32,
    pub seed: u32,
    // --- SODcomplex additions after the ideas of landscape renderers' cloud layers (Terragen's
    // cloud base/depth, taper top and base, edge sharpness, lead-in warp, micro wisps, drift,
    // light propagation, sun glow / silver lining, environment light and tint). All 0 = rayshader.
    /// thin the cloud towards its top (rounded crowns) and a little at its base (0..1)
    pub taper: f32,
    /// crisp cloud edges instead of soft fades (0..1)
    pub edge_sharpness: f32,
    /// billowing, swirled shapes instead of plain noise blobs (0..1)
    pub warp: f32,
    /// fine wisps fraying the thin edges (0..1)
    pub wisps: f32,
    /// the clouds drift with time: cells per unit of time, towards a compass heading
    pub drift_speed: f32,
    pub drift_heading: f32,
    /// how deep sunlight reaches into the cloud: 0 = layers below others go dark (rayshader),
    /// 1 = bright right through
    pub light_propagation: f32,
    /// glowing thin edges, as when the sun is behind the clouds (0..1)
    pub silver_lining: f32,
    /// light from the sky in the shaded parts (0..1), and its colour
    pub sky_light: f32,
    pub sky_tint: String,
    /// streaks: the pattern drawn out into long strands (0..1) running along a compass direction,
    /// as in cirrus "mares' tails"
    pub streak: f32,
    pub streak_direction: f32,
    /// how thick the cloud is (1 = rayshader; cirrus are thin and see-through, about 0.4)
    pub density: f32,
    /// fill the gaps between the layers with blended in-between sheets and fade the sheets at the
    /// map's edge, so clouds seen from the side look solid instead of sliced (off = rayshader's
    /// separate sheets)
    pub fill_between: bool,
}

impl Default for CloudParams {
    fn default() -> Self {
        CloudParams {
            start_altitude: 1000.0,
            end_altitude: 1100.0,
            sun_altitude: 10.0,
            sun_angle: 315.0,
            time: 0.0,
            cloud_cover: 0.5,
            layers: 15,
            offset_x: 0.0,
            offset_y: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            scale_z: 1.0,
            frequency: 0.005,
            fractal_levels: 16,
            attenuation_coef: 1.0,
            seed: 1,
            taper: 0.0,
            edge_sharpness: 0.0,
            warp: 0.0,
            wisps: 0.0,
            drift_speed: 0.0,
            drift_heading: 90.0,
            light_propagation: 0.0,
            silver_lining: 0.0,
            sky_light: 0.0,
            sky_tint: "#a9c0de".into(),
            streak: 0.0,
            streak_direction: 60.0,
            density: 1.0,
            fill_between: true,
        }
    }
}

/// Classic improved Perlin gradient noise with a seeded permutation.
pub struct Perlin {
    p: [u8; 512],
}

impl Perlin {
    pub fn new(seed: u32) -> Self {
        let mut perm: Vec<u8> = (0..=255u8).collect();
        let mut s = seed.wrapping_mul(2654435761).wrapping_add(0x9E3779B9) as u64 | 1;
        for i in (1..256).rev() {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            let j = (s % (i as u64 + 1)) as usize;
            perm.swap(i, j);
        }
        let mut p = [0u8; 512];
        for i in 0..512 {
            p[i] = perm[i & 255];
        }
        Perlin { p }
    }
    #[inline]
    fn fade(t: f32) -> f32 {
        t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
    }
    #[inline]
    fn grad(h: u8, x: f32, y: f32, z: f32) -> f32 {
        let h = h & 15;
        let u = if h < 8 { x } else { y };
        let v = if h < 4 {
            y
        } else if h == 12 || h == 14 {
            x
        } else {
            z
        };
        (if h & 1 == 0 { u } else { -u }) + (if h & 2 == 0 { v } else { -v })
    }
    /// The noise at one height `z`, for reading it at many places: a good deal quicker, as
    /// everything that depends on `z` alone is worked out once.
    pub fn slice(&self, z: f32) -> NoiseSlice {
        let zf = z.floor();
        let zi = (zf as i32 & 255) as usize;
        let z = z - zf;
        let w = Self::fade(z);
        // each corner's gradient as (x part, y part, the rest)
        let parts = |h: u8, z: f32| [Self::grad(h, 1.0, 0.0, 0.0), Self::grad(h, 0.0, 1.0, 0.0), Self::grad(h, 0.0, 0.0, z)];
        let mut g = [[[0.0f32; 2]; 4]; 256];
        for (v, g) in g.iter_mut().enumerate() {
            // the corners below and above
            let (a, b) = (parts(self.p[v + zi], z), parts(self.p[v + zi + 1], z - 1.0));
            for i in 0..3 {
                g[i] = [a[i], b[i]];
            }
        }
        NoiseSlice { p: self.p, w, g }
    }
    /// `noise` along a line of places with the same `y` and `z`: exactly the same numbers, but
    /// quicker, as neighbours in the same cell of the noise share its corners. `out` is as long
    /// as `xs`.
    pub fn line(&self, xs: impl Fn(usize) -> f32, y: f32, z: f32, out: &mut [f32]) {
        let (yf, zf) = (floor(y), floor(z));
        let (yi, zi) = ((yf as i32 & 255) as usize, (zf as i32 & 255) as usize);
        let (y, z) = (y - yf, z - zf);
        let (v, w) = (Self::fade(y), Self::fade(z));
        let p = &self.p;
        let lerp = |t: f32, a: f32, b: f32| a + t * (b - a);
        // the 16 gradients towards the corners north and south, below and above, each as
        // (x part, the rest)
        let towards = |y: f32, z: f32| -> [[f32; 2]; 16] { std::array::from_fn(|h| [Self::grad(h as u8, 1.0, 0.0, 0.0), Self::grad(h as u8, 0.0, y, z)]) };
        let ways = [towards(y, z), towards(y - 1.0, z), towards(y, z - 1.0), towards(y - 1.0, z - 1.0)];
        let mut i = 0;
        while i < out.len() {
            let xf = floor(xs(i));
            let xi = (xf as i32 & 255) as usize;
            // west and east by turns
            let (a, b) = (p[xi] as usize + yi, p[xi + 1] as usize + yi);
            let c = [p[a] as usize + zi, p[b] as usize + zi, p[a + 1] as usize + zi, p[b + 1] as usize + zi];
            let g: [[f32; 2]; 8] = std::array::from_fn(|k| ways[k / 2][(p[c[k % 4] + k / 4] & 15) as usize]);
            // every following place in the same cell
            let mut end = i + 1;
            while end < out.len() && (0.0..1.0).contains(&(xs(end) - xf)) && floor(xs(end)) == xf {
                end += 1;
            }
            for (k, o) in out[i..end].iter_mut().enumerate() {
                let x = xs(i + k) - xf;
                let u = Self::fade(x);
                let e = |c: usize| lerp(u, g[c][0] * x + g[c][1], g[c + 1][0] * (x - 1.0) + g[c + 1][1]);
                *o = lerp(w, lerp(v, e(0), e(2)), lerp(v, e(4), e(6)));
            }
            i = end;
        }
    }
    pub fn noise(&self, x: f32, y: f32, z: f32) -> f32 {
        let xf = floor(x);
        let yf = floor(y);
        let zf = floor(z);
        let xi = (xf as i32 & 255) as usize;
        let yi = (yf as i32 & 255) as usize;
        let zi = (zf as i32 & 255) as usize;
        let x = x - xf;
        let y = y - yf;
        let z = z - zf;
        let u = Self::fade(x);
        let v = Self::fade(y);
        let w = Self::fade(z);
        let p = &self.p;
        let a = p[xi] as usize + yi;
        let aa = p[a] as usize + zi;
        let ab = p[a + 1] as usize + zi;
        let b = p[xi + 1] as usize + yi;
        let ba = p[b] as usize + zi;
        let bb = p[b + 1] as usize + zi;
        let lerp = |t: f32, a: f32, b: f32| a + t * (b - a);
        lerp(
            w,
            lerp(
                v,
                lerp(u, Self::grad(p[aa], x, y, z), Self::grad(p[ba], x - 1.0, y, z)),
                lerp(u, Self::grad(p[ab], x, y - 1.0, z), Self::grad(p[bb], x - 1.0, y - 1.0, z)),
            ),
            lerp(
                v,
                lerp(u, Self::grad(p[aa + 1], x, y, z - 1.0), Self::grad(p[ba + 1], x - 1.0, y, z - 1.0)),
                lerp(u, Self::grad(p[ab + 1], x, y - 1.0, z - 1.0), Self::grad(p[bb + 1], x - 1.0, y - 1.0, z - 1.0)),
            ),
        )
    }
}

/// Rounds down like `f32::floor`, for numbers within the range of an i32 (noise places). Without
/// newer processor instructions `f32::floor` is a slow library call.
#[inline(always)]
fn floor(v: f32) -> f32 {
    let t = v as i32 as f32;
    if t > v {
        t - 1.0
    } else {
        t
    }
}

/// A Perlin noise at one height (see `Perlin::slice`): exactly the same numbers as `noise`.
#[derive(Clone)]
pub struct NoiseSlice {
    p: [u8; 512],
    /// how far the height lies between the corners below and above
    w: f32,
    /// the gradients of the corner below and the one above, by the place in the permutation
    g: [[[f32; 2]; 4]; 256],
}

impl NoiseSlice {
    #[inline]
    pub fn noise(&self, x: f32, y: f32) -> f32 {
        let xf = floor(x);
        let yf = floor(y);
        let xi = (xf as i32 & 255) as usize;
        let yi = (yf as i32 & 255) as usize;
        let x = x - xf;
        let y = y - yf;
        let u = Perlin::fade(x);
        let v = Perlin::fade(y);
        let a = self.p[xi] as usize + yi;
        let b = self.p[xi + 1] as usize + yi;
        let at = |i: usize, x: f32, y: f32| {
            let g = &self.g[self.p[i] as usize];
            [g[0][0] * x + g[1][0] * y + g[2][0], g[0][1] * x + g[1][1] * y + g[2][1]]
        };
        let lerp = |t: f32, a: [f32; 2], b: [f32; 2]| [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])];
        let [low, high] = lerp(v, lerp(u, at(a, x, y), at(b, x - 1.0, y)), lerp(u, at(a + 1, x, y - 1.0), at(b + 1, x - 1.0, y - 1.0)));
        low + self.w * (high - low)
    }
}

/// gen_fractal_perlin: base octave at frequency/2 plus `levels` octaves at frequency*i
/// weighted 1/i, each with seed + i.
pub struct Fractal {
    octaves: Vec<Perlin>,
    freq: f32,
}

impl Fractal {
    pub fn new(seed: u32, levels: usize, freq: f32) -> Self {
        let octaves = (0..=levels).map(|i| Perlin::new(seed.wrapping_add(i as u32))).collect();
        Fractal { octaves, freq }
    }
    /// `eval` along a line of places with the same `y` and `z` (`one` is room to work in).
    fn line(&self, xs: &[f32], y: f32, z: f32, one: &mut [f32], out: &mut [f32]) {
        let f0 = self.freq / 2.0;
        self.octaves[0].line(|i| xs[i] * f0, y * f0, z * f0, out);
        for (i, p) in self.octaves.iter().enumerate().skip(1) {
            let f = self.freq * i as f32;
            p.line(|k| xs[k] * f, y * f, z * f, one);
            for (o, n) in out.iter_mut().zip(&*one) {
                *o += n / i as f32;
            }
        }
    }
    pub fn eval(&self, x: f32, y: f32, z: f32) -> f32 {
        let f0 = self.freq / 2.0;
        let mut v = self.octaves[0].noise(x * f0, y * f0, z * f0);
        for (i, p) in self.octaves.iter().enumerate().skip(1) {
            let f = self.freq * i as f32;
            v += p.noise(x * f, y * f, z * f) / i as f32;
        }
        v
    }
}

/// Density of every cloud layer on a (possibly reduced) grid.
pub struct CloudField {
    /// grid cells per field cell
    pub step: f32,
    pub altitudes: Vec<f32>,
    pub density: Vec<Grid>,
    pub coef: f32,
}

/// Build the density layers. `max_side` limits the field resolution for speed.
pub fn cloud_field(hm_w: usize, hm_h: usize, p: &CloudParams, max_side: usize) -> CloudField {
    let (start, end) = if p.start_altitude <= p.end_altitude {
        (p.start_altitude, p.end_altitude)
    } else {
        (p.end_altitude, p.start_altitude)
    };
    let layers = if end == start { 1 } else { p.layers.max(1) };
    let step = ((hm_w.max(hm_h) as f32) / max_side as f32).max(1.0);
    let cw = ((hm_w as f32 / step).ceil() as usize).max(2);
    let ch = ((hm_h as f32 / step).ceil() as usize).max(2);
    let cover = p.cloud_cover.clamp(0.0, 1.0);
    let alpha_coef = if cover > 0.0 { 1.0 - 1.0 / cover } else { -1e9 };
    let frac = Fractal::new(p.seed, p.fractal_levels, p.frequency);
    // the SODcomplex shape additions (all off by default, so render_clouds stays rayshader's)
    let warp_noise = [Perlin::new(p.seed.wrapping_add(901)), Perlin::new(p.seed.wrapping_add(907))];
    let wisp_noise = Perlin::new(p.seed.wrapping_add(919));
    let warp = p.warp.clamp(0.0, 1.0) * 0.6 / p.frequency.max(1e-6);
    let heading = p.drift_heading.to_radians();
    // drift: the pattern travels with time towards the heading (east = +x, south = +y)
    let (drift_x, drift_y) = (heading.sin() * p.drift_speed * p.time, -heading.cos() * p.drift_speed * p.time);
    // streak direction as (east, south) components of the compass heading
    let streak = p.streak.clamp(0.0, 1.0);
    let sd = p.streak_direction.to_radians();
    let sdir = (sd.sin(), -sd.cos());
    let density_k = p.density.clamp(0.0, 2.0);
    // layer boundaries; layer i is drawn at its upper boundary
    let altitudes: Vec<f32> = (1..=layers).map(|i| start + (end - start) * i as f32 / layers as f32).collect();
    let density: Vec<Grid> = (0..layers)
        .into_par_iter()
        .map(|l| {
            let mut g = Grid::new(cw, ch, 0.0);
            let yv = l as f32 / p.scale_z.max(1e-6) - p.time;
            // plain clouds: a whole line at once
            let plain = streak <= 0.0 && warp <= 0.0;
            if plain {
                let xs: Vec<f32> = (0..cw).map(|cx| (cx as f32 * step - p.offset_x - drift_x) / p.scale_x.max(1e-6)).collect();
                let mut one = vec![0.0f32; cw];
                for (cy, row) in g.data.chunks_mut(cw).enumerate() {
                    let z = (cy as f32 * step + p.offset_y - drift_y) / p.scale_y.max(1e-6);
                    frac.line(&xs, yv, z, &mut one, row);
                }
            }
            for cy in 0..if plain { 0 } else { ch } {
                for cx in 0..cw {
                    let mut x = (cx as f32 * step - p.offset_x - drift_x) / p.scale_x.max(1e-6);
                    let mut z = (cy as f32 * step + p.offset_y - drift_y) / p.scale_y.max(1e-6);
                    if streak > 0.0 {
                        // streaks: squeeze the pattern along the strands' direction, so it runs
                        // out into long fibres
                        let along = x * sdir.0 + z * sdir.1;
                        let across = -x * sdir.1 + z * sdir.0;
                        let along = along / (1.0 + 9.0 * streak);
                        x = along * sdir.0 - across * sdir.1;
                        z = along * sdir.1 + across * sdir.0;
                    }
                    if warp > 0.0 {
                        // lead-in warp: look the noise up at positions pushed around by a slow noise
                        let f = p.frequency * 0.35;
                        let (wx, wz) = (warp_noise[0].noise(x * f, yv * 0.2, z * f), warp_noise[1].noise(x * f + 31.7, yv * 0.2, z * f));
                        x += wx * warp;
                        z += wz * warp;
                    }
                    g.set(cx, cy, frac.eval(x, yv, z));
                }
            }
            // scales::rescale(range -> alpha_coef..1), negatives are clear sky
            let (lo, hi) = g.min_max();
            let d = (hi - lo).max(1e-9);
            for v in g.data.iter_mut() {
                let t = (*v - lo) / d;
                *v = (alpha_coef + t * (1.0 - alpha_coef)).max(0.0);
            }
            // taper: thinner and smaller towards the top (rounded crowns), a little at the base
            let tpos = if layers > 1 { l as f32 / (layers - 1) as f32 } else { 0.5 };
            let taper = p.taper.clamp(0.0, 1.0);
            let s = taper * (0.9 * tpos.powf(1.5) + 0.35 * (1.0 - tpos).powi(6));
            let sharp = p.edge_sharpness.clamp(0.0, 1.0);
            let wisps = p.wisps.clamp(0.0, 1.0);
            let wf = p.frequency * 7.0;
            for cy in 0..ch {
                for cx in 0..cw {
                    let i = cy * cw + cx;
                    let mut a = g.data[i];
                    if s > 0.0 {
                        a = ((a - s) / (1.0 - s).max(1e-3)).max(0.0);
                    }
                    if sharp > 0.0 && a > 0.0 {
                        // crisp edges: the density rises to full over a shorter span
                        let e = (1.0 - 0.85 * sharp).max(0.05);
                        let t = (a / e).clamp(0.0, 1.0);
                        a = t * t * (3.0 - 2.0 * t);
                    }
                    if wisps > 0.0 && a > 0.0 && a < 1.0 {
                        // micro wisps: fine noise frays the thin edges
                        let n = 0.5 + 0.5 * wisp_noise.noise(cx as f32 * step * wf, yv * 0.7, cy as f32 * step * wf);
                        a *= (1.0 - wisps * (1.0 - a) * n * 1.6).clamp(0.0, 1.0);
                    }
                    if density_k != 1.0 {
                        a = (a * density_k).min(1.0);
                    }
                    g.data[i] = a;
                }
            }
            g
        })
        .collect();
    CloudField { step, altitudes, density, coef: p.attenuation_coef / layers as f32 }
}

impl CloudField {
    #[inline]
    fn dens(&self, l: usize, x: f32, y: f32) -> f32 {
        let g = &self.density[l];
        let fx = x / self.step;
        let fy = y / self.step;
        if fx < 0.0 || fy < 0.0 || fx > (g.w - 1) as f32 || fy > (g.h - 1) as f32 {
            return 0.0;
        }
        g.sample(fx, fy)
    }

    /// Horizontal cells travelled toward the sun per elevation unit climbed.
    fn sun_dir(sun_altitude: f32, sun_angle: f32, zscale: f32) -> (f32, f32, f32) {
        let alt = sun_altitude.clamp(0.5, 90.0).to_radians();
        let per_unit = if sun_altitude >= 90.0 { 0.0 } else { 1.0 / (zscale.max(1e-6) * alt.tan()) };
        let az = sun_angle.to_radians();
        (az.sin(), -az.cos(), per_unit)
    }

    /// RGBA images of the floating layers: grey = light left after the layers above, alpha = density.
    pub fn layer_images(&self, p: &CloudParams, zscale: f32, mask: Option<&Grid>) -> Vec<(f32, Img)> {
        let (dx, dy, per) = Self::sun_dir(p.sun_altitude, p.sun_angle, zscale);
        let n = self.density.len();
        let prop = p.light_propagation.clamp(0.0, 1.0);
        let silver = p.silver_lining.clamp(0.0, 1.0);
        let sky = crate::grid::lin3(crate::grid::parse_color(&p.sky_tint).unwrap_or([0.66, 0.75, 0.87]));
        let sky_k = p.sky_light.clamp(0.0, 1.0);
        (0..n)
            .into_par_iter()
            .map(|l| {
                let g = &self.density[l];
                let mut img = Img::new(g.w, g.h, [1.0, 1.0, 1.0, 0.0]);
                for cy in 0..g.h {
                    for cx in 0..g.w {
                        let x = cx as f32 * self.step;
                        let y = cy as f32 * self.step;
                        let mut atten = 1.0f32;
                        for j in (l + 1)..n {
                            let off = (self.altitudes[j] - self.altitudes[l]) * per;
                            atten *= 1.0 - self.coef * self.dens(j, x + dx * off, y + dy * off);
                        }
                        let atten = atten.max(0.0);
                        let mut a = g.get(cx, cy).min(1.0);
                        if let Some(m) = mask {
                            let mx = (x as usize).min(m.w - 1);
                            let my = (y as usize).min(m.h - 1);
                            if !m.get(mx, my).is_finite() {
                                a = 0.0;
                            }
                        }
                        // light: deeper propagation keeps lower layers brighter; thin edges glow
                        // (silver lining); the shaded part takes the sky's light and colour
                        let lit = (1.0 - (1.0 - atten) * (1.0 - 0.8 * prop) + silver * 0.6 * (1.0 - a) * (1.0 - a)).clamp(0.0, 1.0);
                        let c = [sky[0] * sky_k * (1.0 - lit) + lit, sky[1] * sky_k * (1.0 - lit) + lit, sky[2] * sky_k * (1.0 - lit) + lit];
                        img.set(cx, cy, [c[0], c[1], c[2], a]);
                    }
                }
                (self.altitudes[l], img)
            })
            .collect()
    }

    /// cloud_shade: light reaching the ground through every layer above each cell.
    pub fn ground_shadow(&self, hm: &Grid, p: &CloudParams, sun_altitude: f32, zscale: f32) -> Grid {
        let (dx, dy, per) = Self::sun_dir(sun_altitude, p.sun_angle, zscale);
        let w = hm.w;
        let mut out = Grid::new(w, hm.h, 1.0);
        out.data.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            for x in 0..w {
                let h = hm.get(x, y);
                let h = if h.is_finite() { h } else { 0.0 };
                let mut atten = 1.0f32;
                for (j, &alt) in self.altitudes.iter().enumerate() {
                    if alt <= h {
                        continue;
                    }
                    let off = (alt - h) * per;
                    atten *= 1.0 - self.coef * self.dens(j, x as f32 + dx * off, y as f32 + dy * off);
                }
                row[x] = atten.max(0.0);
            }
        });
        out
    }
}

/// Fill the gaps between cloud layers (lowest first) with blended in-between sheets, each more
/// see-through so the stack keeps the same overall thickness, and fade every sheet out near the
/// map's edge. Seen from the side, the separate slices then merge into a soft, solid cloud.
/// At most about 48 sheets in all.
pub fn fill_between(layers: Vec<(f32, Img)>) -> Vec<(f32, Img)> {
    let n = layers.len();
    if n == 0 {
        return layers;
    }
    let k = if n > 1 { ((48usize.saturating_sub(n)) / (n - 1)).clamp(0, 6) } else { 0 };
    let parts = (k + 1) as f32;
    let fade = |img: &Img, x: usize, y: usize| -> f32 {
        // soft border: fade over the outer 4 % of the map
        let fx = (x as f32 / (img.w.max(2) - 1) as f32).min(1.0 - x as f32 / (img.w.max(2) - 1) as f32);
        let fy = (y as f32 / (img.h.max(2) - 1) as f32).min(1.0 - y as f32 / (img.h.max(2) - 1) as f32);
        let t = (fx.min(fy) / 0.04).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let thin = |a: f32| 1.0 - (1.0 - a.clamp(0.0, 1.0)).powf(1.0 / parts);
    let mut out: Vec<(f32, Img)> = Vec::with_capacity(n + (n - 1) * k);
    for i in 0..n {
        let (alt, img) = &layers[i];
        let mut sheet = img.clone();
        for y in 0..sheet.h {
            for x in 0..sheet.w {
                let mut p = sheet.get(x, y);
                p[3] = thin(p[3]) * fade(img, x, y);
                sheet.set(x, y, p);
            }
        }
        out.push((*alt, sheet));
        if i + 1 < n && k > 0 {
            let (alt2, img2) = &layers[i + 1];
            if img2.w != img.w || img2.h != img.h {
                continue;
            }
            for j in 1..=k {
                let t = j as f32 / parts;
                let mut s = img.clone();
                for (q, (a, b)) in s.data.iter_mut().zip(img.data.iter().zip(img2.data.iter())) {
                    for c in 0..4 {
                        q[c] = a[c] + (b[c] - a[c]) * t;
                    }
                }
                for y in 0..s.h {
                    for x in 0..s.w {
                        let mut p = s.get(x, y);
                        p[3] = thin(p[3]) * fade(img, x, y);
                        s.set(x, y, p);
                    }
                }
                out.push((alt + (alt2 - alt) * t, s));
            }
        }
    }
    out
}

/// The light the clouds leave on the ground (`cloud_field` at 320 cells, then its shadow), kept
/// for the next time it is asked for.
pub fn cloud_shade(hm: &Grid, p: &CloudParams, sun_altitude: f32, zscale: f32) -> Grid {
    // the clouds' own light doesn't change their shadow
    let shape = CloudParams { sun_altitude: 0.0, light_propagation: 0.0, silver_lining: 0.0, sky_light: 0.0, sky_tint: String::new(), ..p.clone() };
    let key = format!("cloud shade {shape:?} {sun_altitude} {zscale} {}", crate::memo::grid_key(hm));
    crate::memo::grid(key, hm.w, hm.h, || cloud_field(hm.w, hm.h, p, 320).ground_shadow(hm, p, sun_altitude, zscale))
}

#[cfg(test)]
mod tests {
    use super::Perlin;
    #[test]
    fn a_slice_is_the_same_noise() {
        for seed in 0..5 {
            let p = Perlin::new(seed);
            for z in [0.37f32, 0.0, -2.6, 300.8] {
                let s = p.slice(z);
                for i in 0..4000 {
                    let (x, y) = (i as f32 * 0.173 - 300.0, i as f32 * -0.091 + 100.0);
                    let (a, b) = (p.noise(x, y, z), s.noise(x, y));
                    assert_eq!(a, b, "{x} {y} {z}");
                }
                for step in [0.013f32, 0.4, 1.7, -0.3] {
                    let xs: Vec<f32> = (0..500).map(|i| i as f32 * step - 20.0).collect();
                    let mut line = vec![0.0; 500];
                    p.line(|i| xs[i], 3.3, z, &mut line);
                    assert!(xs.iter().zip(&line).all(|(x, n)| *n == p.noise(*x, 3.3, z)), "step {step}, z {z}");
                }
            }
        }
    }
    #[test]
    fn continuous_across_cells() {
        let p = Perlin::new(3);
        let mut worst = (0.0f32, 0, 0.0f32);
        for axis in 0..3 {
            for k in 1..40 {
                let c = k as f32;
                let base = [0.37 + k as f32 * 0.61, 0.21 + k as f32 * 0.33, 0.5 + k as f32 * 0.17];
                let mut a = base;
                let mut b = base;
                a[axis] = c - 1e-4;
                b[axis] = c + 1e-4;
                let d = (p.noise(a[0], a[1], a[2]) - p.noise(b[0], b[1], b[2])).abs();
                if d > worst.0 {
                    worst = (d, axis, c);
                }
            }
        }
        assert!(worst.0 < 1e-2, "jump {:?}", worst);
    }
}
