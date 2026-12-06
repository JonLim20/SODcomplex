//! Map shading: the rayshader layer functions, rewritten from MECHANICS.md.
//!
//! All images are linear-light RGBA; shadow maps are grids of 0 (dark) .. 1 (lit).

use crate::grid::{hsv, lin3, parse_color, Grid, Img};
use rayon::prelude::*;

pub const TEXTURE_SIZE: usize = 512;

/// Unit surface normals (east, north, up) for every cell.
pub struct Normals {
    pub w: usize,
    pub h: usize,
    pub n: Vec<[f32; 3]>,
}

/// Surface normals from central differences of height/zscale (sum of the two
/// cross-product triangle normals used by rayshader's calculate_normal).
pub fn calculate_normals(hm: &Grid, zscale: f32) -> Normals {
    let w = hm.w;
    let h = hm.h;
    let inv = 1.0 / zscale.max(1e-9);
    let mut n = vec![[0.0f32, 0.0, 1.0]; w * h];
    n.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        for x in 0..w {
            let c = hm.get(x, y);
            if !c.is_finite() {
                continue;
            }
            let pick = |xx: isize, yy: isize| -> Option<f32> {
                if xx < 0 || yy < 0 || xx >= w as isize || yy >= h as isize {
                    // rayshader pads the map with copies of its edge (add_padding), so an edge
                    // cell's missing neighbour has the cell's own height
                    return Some(c);
                }
                let v = hm.get(xx as usize, yy as usize);
                if v.is_finite() {
                    Some(v)
                } else {
                    None
                }
            };
            let (xi, yi) = (x as isize, y as isize);
            let (lx, l) = pick(xi - 1, yi).map(|v| (xi - 1, v)).unwrap_or((xi, c));
            let (rx, r) = pick(xi + 1, yi).map(|v| (xi + 1, v)).unwrap_or((xi, c));
            let (ty, t) = pick(xi, yi - 1).map(|v| (yi - 1, v)).unwrap_or((yi, c));
            let (by, b) = pick(xi, yi + 1).map(|v| (yi + 1, v)).unwrap_or((yi, c));
            let dzdx = if rx > lx { (r - l) * inv / (rx - lx) as f32 } else { 0.0 };
            // north is up (row - 1)
            let dzdn = if by > ty { (t - b) * inv / (by - ty) as f32 } else { 0.0 };
            let v = [-dzdx, -dzdn, 1.0];
            let len = (v[0] * v[0] + v[1] * v[1] + 1.0).sqrt();
            row[x] = [v[0] / len, v[1] / len, 1.0 / len];
        }
    });
    Normals { w, h, n }
}

// ----------------------------------------------------------------- textures

/// Built-in sphere_shade palettes: light, shadow, left, right, center (sRGB hex).
pub const PALETTES: &[(&str, [&str; 5])] = &[
    // SODcomplex's own default: the greens of a temperate mosaic grassland (sunlit fresh grass,
    // deep hedgerow green, meadow and pasture greens, pale summer grass)
    ("verdant", ["#e4ee9c", "#24502f", "#86b464", "#4d8a4c", "#a8cd7d"]),
    ("imhof1", ["#fff673", "#55967a", "#8fb28a", "#55967a", "#cfe0a9"]),
    ("imhof2", ["#f5dfca", "#63372c", "#dfa283", "#195f67", "#83a6a0"]),
    ("imhof3", ["#e9e671", "#7f3231", "#cbb387", "#607080", "#7c9695"]),
    ("imhof4", ["#ffe3b3", "#66615e", "#f1c3a9", "#ac9988", "#abaf98"]),
    ("desert", ["#ffe3b3", "#6a463a", "#dbaf70", "#9c9988", "#c09c7c"]),
    ("bw", ["white", "black", "grey75", "grey25", "grey50"]),
    ("unicorn", ["red", "green", "blue", "yellow", "white"]),
];

pub fn palette_colors(name: &str) -> Option<[String; 5]> {
    PALETTES
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, c)| [c[0].to_string(), c[1].to_string(), c[2].to_string(), c[3].to_string(), c[4].to_string()])
}

fn col_lin(s: &str) -> [f32; 3] {
    lin3(parse_color(s).unwrap_or([1.0, 0.0, 1.0]))
}

/// rayshader `create_texture`: a 3x3 colour grid (linear) bilinearly stretched to 512x512.
/// `corners` are NW, NE, SW, SE; when absent they are averages of the adjacent edges.
pub fn create_texture(light: &str, shadow: &str, left: &str, right: &str, center: &str, corners: Option<[&str; 4]>) -> Img {
    let l = col_lin(light);
    let s = col_lin(shadow);
    let lf = col_lin(left);
    let rf = col_lin(right);
    let c0 = col_lin(center);
    let avg = |a: [f32; 3], b: [f32; 3]| [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0, (a[2] + b[2]) / 2.0];
    let (nw, ne, sw, se) = match corners {
        Some(c) => (col_lin(c[0]), col_lin(c[1]), col_lin(c[2]), col_lin(c[3])),
        None => (avg(l, lf), avg(l, rf), avg(s, lf), avg(s, rf)),
    };
    // grid[row][col]: row 0 = top (light), col 0 = left
    let grid = [[nw, l, ne], [lf, c0, rf], [sw, s, se]];
    let n = TEXTURE_SIZE;
    let mut img = Img::new(n, n, [0.0, 0.0, 0.0, 1.0]);
    for y in 0..n {
        for x in 0..n {
            let gy = y as f32 / (n - 1) as f32 * 2.0;
            let gx = x as f32 / (n - 1) as f32 * 2.0;
            let y0 = (gy.floor() as usize).min(1);
            let x0 = (gx.floor() as usize).min(1);
            let fy = gy - y0 as f32;
            let fx = gx - x0 as f32;
            let mut o = [0.0f32, 0.0, 0.0, 1.0];
            for i in 0..3 {
                let a = grid[y0][x0][i];
                let b = grid[y0][x0 + 1][i];
                let c = grid[y0 + 1][x0][i];
                let d = grid[y0 + 1][x0 + 1][i];
                o[i] = (a * (1.0 - fx) + b * fx) * (1.0 - fy) + (c * (1.0 - fx) + d * fx) * fy;
            }
            img.set(x, y, o);
        }
    }
    img
}

pub fn builtin_texture(name: &str) -> Option<Img> {
    let c = palette_colors(name)?;
    Some(create_texture(&c[0], &c[1], &c[2], &c[3], &c[4], None))
}

/// rayshader `sphere_shade`: colour each cell by looking up its normal on a hemispherical
/// texture, rotated so the light colour faces `sunangle` (degrees, 0 = north, clockwise).
/// Normals use zscale = 1 / colorintensity unless `zscale` is given.
pub fn sphere_shade(hm: &Grid, sunangle: f32, texture: &Img, colorintensity: f32, zscale: Option<f32>) -> Img {
    let zs = zscale.unwrap_or(1.0 / colorintensity.max(1e-6));
    let normals = calculate_normals(hm, zs);
    let center = (texture.w as f32) / 2.0;
    let sun = sunangle.to_radians();
    let mut out = Img::new(hm.w, hm.h, [0.0, 0.0, 0.0, 1.0]);
    let w = hm.w;
    out.data.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        for x in 0..w {
            let n = normals.n[y * w + x];
            if !hm.get(x, y).is_finite() {
                row[x] = [1.0, 1.0, 1.0, 1.0];
                continue;
            }
            let r = (1.0 - n[2]) * center;
            let hl = (n[0] * n[0] + n[1] * n[1]).sqrt();
            let (tx, ty) = if hl < 1e-9 || !r.is_finite() {
                (center, center)
            } else {
                let facing = n[0].atan2(n[1]); // azimuth the slope faces
                let d = facing - sun;
                (center + r * d.sin(), center - r * d.cos())
            };
            let tx = (tx.floor().max(0.0) as usize).min(texture.w - 1);
            let ty = (ty.floor().max(0.0) as usize).min(texture.h - 1);
            row[x] = texture.get(tx, ty);
        }
    });
    out
}

/// Height palettes for height_shade (sRGB stops interpolated to 256 colours).
pub const HEIGHT_PALETTES: &[(&str, &[&str])] = &[
    ("default", &["#6AA85B", "#D9CC9A", "#FFFFFF"]),
    ("terrain", &["#00A600", "#63C600", "#E6E600", "#EAB64E", "#EEB99F", "#F2F2F2"]),
    ("topo", &["#4C00FF", "#004CFF", "#00E5FF", "#00FF4D", "#E6FF00", "#FFFF00", "#FFE0B3"]),
    ("viridis", &["#440154", "#3B528B", "#21908C", "#5DC863", "#FDE725"]),
    ("bathymetry", &["#08306B", "#2171B5", "#6BAED6", "#C6DBEF", "#F7FBFF"]),
    ("sand", &["#5C4033", "#A67B5B", "#D2B48C", "#F5DEB3", "#FFFFFF"]),
    ("grey", &["#000000", "#FFFFFF"]),
    ("rainbow", &[]),
];

pub fn height_palette(name: &str) -> Vec<[f32; 3]> {
    let stops: Vec<[f32; 3]> = match HEIGHT_PALETTES.iter().find(|(n, _)| *n == name) {
        Some((_, s)) if !s.is_empty() => s.iter().map(|c| parse_color(c).unwrap()).collect(),
        Some(_) => return (0..256).map(|i| lin3(hsv(i as f32 / 256.0 * 0.75, 1.0, 1.0))).collect(),
        // Fabio Crameri's scientific colour maps (batlow, oleron, bukavu...), as for vector symbols
        None if crate::vector::CRAMERI.iter().any(|(n, _)| n.eq_ignore_ascii_case(name)) => {
            let (_, s) = crate::vector::CRAMERI.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).unwrap();
            s.iter().filter_map(|c| parse_color(c)).collect()
        }
        None => {
            // comma separated user colours
            let v: Vec<[f32; 3]> = name.split(',').filter_map(parse_color).collect();
            if v.len() >= 2 {
                v
            } else {
                HEIGHT_PALETTES[0].1.iter().map(|c| parse_color(c).unwrap()).collect()
            }
        }
    };
    ramp(&stops, 256).into_iter().map(lin3).collect()
}

/// R's colorRampPalette: linear interpolation of sRGB stops.
pub fn ramp(stops: &[[f32; 3]], n: usize) -> Vec<[f32; 3]> {
    (0..n)
        .map(|i| {
            let t = i as f32 / (n - 1) as f32 * (stops.len() - 1) as f32;
            let k = (t.floor() as usize).min(stops.len() - 2);
            let f = t - k as f32;
            let a = stops[k];
            let b = stops[k + 1];
            [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f, a[2] + (b[2] - a[2]) * f]
        })
        .collect()
}

/// rayshader `height_shade`: direct elevation → colour lookup.
pub fn height_shade(hm: &Grid, colors: &[[f32; 3]], range: Option<(f32, f32)>) -> Img {
    let (lo, hi) = range.unwrap_or_else(|| hm.min_max());
    let diff = hi - lo;
    let n = colors.len().max(1);
    let mut out = Img::new(hm.w, hm.h, [1.0; 4]);
    for (i, &v) in hm.data.iter().enumerate() {
        if !v.is_finite() {
            out.data[i] = [1.0, 1.0, 1.0, 1.0];
            continue;
        }
        let t = if diff > 0.0 { ((v - lo) / diff).clamp(0.0, 1.0) } else { 0.0 };
        let idx = ((t * (n - 1) as f32).floor() as usize).min(n - 1);
        let c = colors[idx];
        out.data[i] = [c[0], c[1], c[2], 1.0];
    }
    out
}

/// Heights softened over about `radius` cells (three box blurs, close to a Gaussian), for smooth
/// contour lines; missing cells stay missing.
pub fn smooth_heights(hm: &Grid, radius: f32) -> Grid {
    let (w, h) = (hm.w, hm.h);
    let r = ((radius / 1.7).round() as usize).max(1);
    let pass = |src: &[f32], n: usize, stride: usize, count: usize, step: usize| -> Vec<f32> {
        let mut out = src.to_vec();
        for line in 0..count {
            let base = line * step;
            let mut pre = vec![(0.0f64, 0u32); n + 1];
            for i in 0..n {
                let z = src[base + i * stride];
                let (s, c) = pre[i];
                pre[i + 1] = if z.is_finite() { (s + z as f64, c + 1) } else { (s, c) };
            }
            for i in 0..n {
                if !src[base + i * stride].is_finite() {
                    continue;
                }
                let (a, b) = (i.saturating_sub(r), (i + r).min(n - 1));
                let (s, c) = (pre[b + 1].0 - pre[a].0, pre[b + 1].1 - pre[a].1);
                if c > 0 {
                    out[base + i * stride] = (s / c as f64) as f32;
                }
            }
        }
        out
    };
    let mut d = hm.data.clone();
    for _ in 0..3 {
        d = pass(&d, w, 1, h, w);
        d = pass(&d, h, w, w, 1);
    }
    Grid { w, h, data: d }
}

/// rayshader `constant_shade`.
pub fn constant_shade(hm: &Grid, color: &str, alpha: f32) -> Img {
    let c = col_lin(color);
    Img::new(hm.w, hm.h, [c[0], c[1], c[2], alpha])
}

// ----------------------------------------------------------------- lighting

/// rayshader `lamb_shade`: dot(normal, light) rescaled by its maximum, negatives zeroed.
pub fn lamb_shade(hm: &Grid, sunaltitude: f32, sunangle: f32, zscale: f32) -> Grid {
    // rayshader.dll lambshade_cpp (0x395ab3d40): two triangle normals, each normalised on its own
    // by vcrossnorm (one from the next cells east and south, one from the previous cells west and
    // north), averaged with (v1 + v2) / 2 without renormalising, then dot_product with the sun.
    // Edge cells use the single triangle that exists.
    let az = sunangle.to_radians();
    let alt = sunaltitude.to_radians();
    let l = [az.sin() * alt.cos(), az.cos() * alt.cos(), alt.sin()];
    let inv = 1.0 / zscale.max(1e-9);
    let (w, h) = (hm.w, hm.h);
    let at = |x: usize, y: usize| -> Option<f32> {
        let v = hm.get(x, y);
        if v.is_finite() {
            Some(v * inv)
        } else {
            None
        }
    };
    let unit = |dx_east: f32, dy_south: f32| -> [f32; 3] {
        // surface normal (east, north, up) for a slope rising dx_east per cell east and
        // dy_south per cell south
        let v = [-dx_east, dy_south, 1.0];
        let len = (v[0] * v[0] + v[1] * v[1] + 1.0).sqrt();
        [v[0] / len, v[1] / len, 1.0 / len]
    };
    let mut g = Grid::new(w, h, 0.0);
    let mut mx = f32::NEG_INFINITY;
    for y in 0..h {
        for x in 0..w {
            let Some(c) = at(x, y) else { continue };
            let fwd = match (if x + 1 < w { at(x + 1, y) } else { Some(c) }, if y + 1 < h { at(x, y + 1) } else { Some(c) }) {
                (Some(e), Some(s)) => Some(unit(e - c, s - c)),
                _ => None,
            };
            let back = match (if x > 0 { at(x - 1, y) } else { Some(c) }, if y > 0 { at(x, y - 1) } else { Some(c) }) {
                (Some(wv), Some(nv)) => Some(unit(c - wv, c - nv)),
                _ => None,
            };
            let n = match (fwd, back) {
                (Some(a), Some(b)) => [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0, (a[2] + b[2]) / 2.0],
                (Some(a), None) | (None, Some(a)) => a,
                (None, None) => [0.0, 0.0, 1.0],
            };
            let d = n[0] * l[0] + n[1] * l[1] + n[2] * l[2];
            g.set(x, y, d);
            mx = mx.max(d);
        }
    }
    let mx = if mx > 0.0 { mx } else { 1.0 };
    for v in g.data.iter_mut() {
        *v = (*v / mx).max(0.0);
    }
    g
}

/// The light value rayshader's compiled `rayshade_cpp` (rayshader.dll 0x395ad0a00) writes for one
/// cell, given a test of whether the ray at sun altitude index `i` (sorted ascending) is blocked.
/// Fewer than 3 altitudes: every blocked index i sets 1 − (i+1)/n, the last one wins.
/// Otherwise a bisection that starts at (n−1)/2 between 0 and n−1: a blocked midpoint moves up to
/// (mid+max)/2, a clear one down to (min+mid)/2, stopping when the next midpoint repeats an end;
/// if any test was blocked the cell gets 1 − (last midpoint + 1)/n, else it stays 1.
/// (So a cell blocked at every altitude gets 1/n, and one blocked only at the lowest stays 1.)
pub fn shadow_search(n: usize, blocked: &dyn Fn(usize) -> bool) -> f32 {
    let nf = n as f32;
    if n == 0 {
        return 1.0;
    }
    if n < 3 {
        let mut v = 1.0;
        for i in 0..n {
            if blocked(i) {
                v = 1.0 - (i as f32 + 1.0) / nf;
            }
        }
        return v;
    }
    let (mut lo, mut hi) = (0usize, n - 1);
    let mut cur = hi / 2;
    if cur == hi {
        return 1.0;
    }
    let mut any = false;
    let mut next;
    loop {
        if blocked(cur) {
            any = true;
            next = (cur + hi) / 2;
            lo = cur;
            if next == cur {
                break;
            }
        } else {
            next = (cur + lo) / 2;
            hi = cur;
            if next == lo {
                break;
            }
        }
        cur = next;
        if cur == hi {
            break;
        }
    }
    if any {
        1.0 - (next as f32 + 1.0) / nf
    } else {
        1.0
    }
}

/// Light-width sampling used by ray_shade when no explicit angles are given:
/// ten altitudes across the sun's 0.533 degree disc.
pub fn sun_anglebreaks(sunaltitude: f32, width: f32) -> Vec<f32> {
    let lo = (sunaltitude - width / 2.0).max(0.0);
    let hi = (sunaltitude + width / 2.0).min(90.0);
    (0..10).map(|i| lo + (hi - lo) * i as f32 / 9.0).collect()
}

/// rayshader `ray_shade`: march from each cell toward the sun; the fraction of sun altitudes
/// whose ray clears the terrain is the light value. Optionally multiplied by lamb_shade.
pub fn ray_shade(
    hm: &Grid,
    sunaltitude: f32,
    sunangle: f32,
    zscale: f32,
    lambert: bool,
    anglebreaks: Option<&[f32]>,
    maxsearch: Option<f32>,
) -> Grid {
    let filled = hm.filled();
    let mut angles: Vec<f32> = match anglebreaks {
        Some(a) => a.to_vec(),
        None => sun_anglebreaks(sunaltitude, 0.533),
    };
    angles.sort_by(|a, b| a.partial_cmp(b).unwrap());
    if angles.iter().all(|&a| a <= 0.0) {
        return Grid::new(hm.w, hm.h, 0.0);
    }
    let (lo, hi) = filled.min_max();
    let min_pos = angles.iter().cloned().filter(|&a| a > 0.0).fold(90.0f32, f32::min);
    let diag = ((hm.w * hm.w + hm.h * hm.h) as f32).sqrt();
    let maxdist = maxsearch
        .unwrap_or((hi - lo) / (zscale * min_pos.to_radians().sin()))
        .min(diag)
        .max(1.0);
    let tans: Vec<f32> = angles.iter().map(|a| a.to_radians().tan()).collect();
    let n = tans.len();
    let az = sunangle.to_radians();
    let dx = az.sin();
    let dy = -az.cos();
    let w = hm.w;
    let hgt = hm.h;
    let maxh = hi;
    let mut out = Grid::new(w, hgt, 1.0);
    out.data.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        for x in 0..w {
            let h0 = filled.get(x, y);
            let blocked = |t: f32| -> bool {
                let mut k = 1.0f32;
                while k < maxdist {
                    let px = x as f32 + dx * k;
                    let py = y as f32 + dy * k;
                    // rayshader marches over a map padded by one copied edge cell (add_padding),
                    // so rays may run one cell past the edge; sample() clamps, which equals the copy
                    if px < -1.0 || py < -1.0 || px > w as f32 || py > hgt as f32 {
                        return false;
                    }
                    let rh = h0 + t * k * zscale;
                    if rh > maxh {
                        return false;
                    }
                    if rh < filled.sample(px, py) {
                        return true;
                    }
                    k += 1.0;
                }
                false
            };
            row[x] = shadow_search(n, &|i| blocked(tans[i]));
        }
    });
    if lambert {
        let mean = angles.iter().sum::<f32>() / n as f32;
        let l = lamb_shade(hm, mean, sunangle, zscale);
        for (o, v) in out.data.iter_mut().zip(l.data.iter()) {
            *o *= v;
        }
    }
    for (o, v) in out.data.iter_mut().zip(hm.data.iter()) {
        if !v.is_finite() {
            *o = 0.0;
        }
    }
    out
}

/// Default ambient_shade altitudes: 90 * cos(5..85 by 5 degrees).
pub fn ambient_anglebreaks() -> Vec<f32> {
    (1..=17).map(|i| 90.0 * ((i as f32 * 5.0).to_radians()).cos()).collect()
}

/// rayshader `ambient_shade`: average of ray_shade over `sunbreaks` directions with a sky of
/// 17 altitudes and a short search distance.
pub fn ambient_shade(hm: &Grid, sunbreaks: usize, maxsearch: f32, zscale: f32) -> Grid {
    let sunbreaks = sunbreaks.max(3);
    let angles = ambient_anglebreaks();
    let mut acc = Grid::new(hm.w, hm.h, 0.0);
    for i in 0..sunbreaks {
        let az = 360.0 * i as f32 / sunbreaks as f32;
        let r = ray_shade(hm, 45.0, az, zscale, false, Some(&angles), Some(maxsearch));
        for (a, v) in acc.data.iter_mut().zip(r.data.iter()) {
            *a += v;
        }
    }
    for a in acc.data.iter_mut() {
        *a /= sunbreaks as f32;
    }
    acc
}

/// How strongly ambient occlusion shows (a SODcomplex addition). rayshader's values sit close
/// to 1 (on 30 m data the most enclosed 1% of ground is around 0.9), so its shading is faint.
/// Each value is multiplied by exp(−occlusion × gain), with the gain set from the terrain so the
/// most enclosed 1% of the ground keeps 1 − 0.4 × (strength − 1) of its light (0.4 at 2.5): a
/// smooth roll-off, so even the deepest pockets never go flat black, and open ground stays lit.
/// The occlusion is softened over 3 × 3 cells first, so rayshader's stepped values don't turn
/// into speckle. 1 = rayshader's values unchanged.
pub fn ao_strength(g: Grid, strength: f32) -> Grid {
    let s = strength.clamp(0.1, 10.0);
    if (s - 1.0).abs() < 1e-6 || g.w < 3 || g.h < 3 {
        return g;
    }
    let (w, h) = (g.w, g.h);
    let occ_at = |i: usize| if g.data[i].is_finite() { (1.0 - g.data[i]).clamp(0.0, 1.0) } else { f32::NAN };
    let soft: Vec<f32> = (0..w * h)
        .into_par_iter()
        .map(|i| {
            if !g.data[i].is_finite() {
                return f32::NAN;
            }
            let (x, y) = (i % w, i / w);
            let (mut sum, mut n) = (0.0f32, 0.0f32);
            for yy in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                for xx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                    let o = occ_at(yy * w + xx);
                    if o.is_finite() {
                        sum += o;
                        n += 1.0;
                    }
                }
            }
            sum / n.max(1.0)
        })
        .collect();
    let mut sorted: Vec<f32> = soft.iter().copied().filter(|v| v.is_finite()).collect();
    if sorted.is_empty() {
        return g;
    }
    let k = ((sorted.len() - 1) as f32 * 0.99) as usize;
    let p99 = *sorted.select_nth_unstable_by(k, |a, b| a.total_cmp(b)).1;
    let keep = (1.0 - 0.4 * (s - 1.0)).clamp(0.05, 2.0);
    let gain = -keep.ln() / p99.max(0.01);
    let mut out = g;
    out.data.par_iter_mut().zip(soft.par_iter()).for_each(|(v, o)| {
        if v.is_finite() {
            *v = ((1.0 - o) * (-o * gain).exp()).clamp(0.0, 1.0);
        }
    });
    out
}

// ----------------------------------------------------------------- water

/// rayshader `detect_water`: flat cells (normal z >= cutoff), 4-connected groups larger than
/// `min_area` cells, optionally only below `max_height`. Returns 1 for water.
pub fn detect_water(hm: &Grid, zscale: f32, cutoff: f32, min_area: Option<f32>, max_height: Option<f32>) -> Grid {
    let w = hm.w;
    let h = hm.h;
    let normals = calculate_normals(hm, zscale);
    let mut flat = vec![false; w * h];
    // rayshader pads the map before testing, so the outermost cells can be water too
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let v = hm.data[i];
            if !v.is_finite() {
                continue;
            }
            if normals.n[i][2].abs() < cutoff {
                continue;
            }
            if let Some(mh) = max_height {
                if v > mh {
                    continue;
                }
            }
            flat[i] = true;
        }
    }
    let min_area = min_area.unwrap_or((w * h) as f32 / 400.0);
    let mut out = Grid::new(w, h, 0.0);
    let mut seen = vec![false; w * h];
    let mut stack = Vec::new();
    let mut members = Vec::new();
    for start in 0..w * h {
        if !flat[start] || seen[start] {
            continue;
        }
        members.clear();
        stack.push(start);
        seen[start] = true;
        while let Some(i) = stack.pop() {
            members.push(i);
            let x = i % w;
            let y = i / w;
            let mut push = |j: usize| {
                if flat[j] && !seen[j] {
                    seen[j] = true;
                    stack.push(j);
                }
            };
            if x + 1 < w {
                push(i + 1);
            }
            if x > 0 {
                push(i - 1);
            }
            if y + 1 < h {
                push(i + w);
            }
            if y > 0 {
                push(i - w);
            }
        }
        if members.len() as f32 > min_area {
            for &i in &members {
                out.data[i] = 1.0;
            }
        }
    }
    out
}

/// Water below a level: every connected patch of cells at or below `level` larger than
/// `min_area` cells (default cells/400, as detect_water). SODcomplex addition.
pub fn water_below(hm: &Grid, level: f32, min_area: Option<f32>) -> Grid {
    let (w, h) = (hm.w, hm.h);
    let below: Vec<bool> = hm.data.iter().map(|v| v.is_finite() && *v <= level).collect();
    let min_area = min_area.unwrap_or((w * h) as f32 / 400.0);
    let mut out = Grid::new(w, h, 0.0);
    let mut seen = vec![false; w * h];
    let mut stack = Vec::new();
    let mut members = Vec::new();
    for start in 0..w * h {
        if !below[start] || seen[start] {
            continue;
        }
        members.clear();
        stack.push(start);
        seen[start] = true;
        while let Some(i) = stack.pop() {
            members.push(i);
            let (x, y) = (i % w, i / w);
            let mut push = |j: usize| {
                if below[j] && !seen[j] {
                    seen[j] = true;
                    stack.push(j);
                }
            };
            if x + 1 < w {
                push(i + 1);
            }
            if x > 0 {
                push(i - 1);
            }
            if y + 1 < h {
                push(i + w);
            }
            if y > 0 {
                push(i - w);
            }
        }
        if members.len() as f32 > min_area {
            for &i in &members {
                out.data[i] = 1.0;
            }
        }
    }
    out
}

/// Built-in 2D water colours of add_water.
pub fn water_color_2d(name: &str) -> Option<[f32; 3]> {
    let hex = match name {
        "imhof1" => "#e9f9ee",
        "imhof2" => "#337c73",
        "imhof3" => "#4e7982",
        "imhof4" => "#638d99",
        "desert" => "#b2f4ff",
        "bw" => "#ffffff",
        "unicorn" => return None,
        other => other,
    };
    parse_color(hex).map(lin3)
}

/// Built-in 3D water colours of plot_3d.
pub fn water_color_3d(name: &str) -> String {
    match name {
        "imhof1" => "#defcf5",
        "verdant" => "#d3ece6",
        "imhof2" => "#337c73",
        "imhof3" => "#4e7982",
        "imhof4" => "#638d99",
        "desert" => "#caf0f7",
        "bw" => "#dddddd",
        "unicorn" => "#ff00ff",
        other => other,
    }
    .to_string()
}

pub fn waterline_color_3d(name: &str) -> String {
    match name {
        "imhof1" => "#f9fffb",
        "verdant" => "#bfe6e3",
        "imhof2" => "#8accc4",
        "imhof3" => "#8cd4e2",
        "imhof4" => "#c7dfe5",
        "desert" => "#cde3f2",
        "bw" => "#ffffff",
        "unicorn" => "#ffd1fb",
        other => other,
    }
    .to_string()
}

/// rayshader `add_water`.
pub fn add_water(img: &Img, mask: &Grid, color: &str) -> Img {
    let mut out = img.clone();
    let col = water_color_2d(color);
    for y in 0..out.h {
        for x in 0..out.w {
            let m = if mask.w == out.w && mask.h == out.h {
                mask.get(x, y)
            } else {
                mask.sample(x as f32 * (mask.w - 1) as f32 / (out.w - 1).max(1) as f32, y as f32 * (mask.h - 1) as f32 / (out.h - 1).max(1) as f32)
            };
            if m >= 0.5 {
                let c = match col {
                    Some(c) => c,
                    None => lin3(hsv((x % 256) as f32 / 256.0, 1.0, 1.0)),
                };
                let a = out.get(x, y)[3];
                out.set(x, y, [c[0], c[1], c[2], a]);
            }
        }
    }
    out
}

/// rayshader `add_shadow`: the shadow map is rescaled from 0..1 to max_darken..1 and multiplied in.
pub fn add_shadow(img: &Img, shadow: &Grid, max_darken: f32) -> Img {
    let mut out = img.clone();
    let same = shadow.w == img.w && shadow.h == img.h;
    for y in 0..out.h {
        for x in 0..out.w {
            let s = if same {
                shadow.get(x, y)
            } else {
                shadow.sample(
                    x as f32 * (shadow.w - 1) as f32 / (out.w - 1).max(1) as f32,
                    y as f32 * (shadow.h - 1) as f32 / (out.h - 1).max(1) as f32,
                )
            };
            let s = if s.is_finite() { s.clamp(0.0, 1.0) } else { 1.0 };
            let k = max_darken + s * (1.0 - max_darken);
            let p = out.get(x, y);
            out.set(x, y, [p[0] * k, p[1] * k, p[2] * k, p[3]]);
        }
    }
    out
}

/// rayshader `add_overlay`: alpha-composite an RGBA overlay (alpha scaled by `alphalayer`).
pub fn add_overlay(img: &Img, overlay: &Img, alphalayer: f32) -> Img {
    // a sharper overlay (resolution_multiply) makes the map that much bigger
    let mut out = if overlay.w > img.w && overlay.h > img.h { img.resized(overlay.w, overlay.h) } else { img.clone() };
    let img = &out.clone();
    for y in 0..out.h {
        for x in 0..out.w {
            let o = if overlay.w == img.w && overlay.h == img.h {
                overlay.get(x, y)
            } else {
                overlay.sample_uv(x as f32 / (out.w - 1).max(1) as f32, y as f32 / (out.h - 1).max(1) as f32)
            };
            let a = (o[3] * alphalayer).clamp(0.0, 1.0);
            let p = out.get(x, y);
            out.set(x, y, [p[0] * (1.0 - a) + o[0] * a, p[1] * (1.0 - a) + o[1] * a, p[2] * (1.0 - a) + o[2] * a, p[3]]);
        }
    }
    out
}

/// Contour lines as an RGBA overlay (like generate_contour_overlay): a cell is on a line when
/// its 4-neighbour falls in a lower contour band.
pub fn contour_overlay(hm: &Grid, nlevels: usize, color: &str, linewidth: usize) -> Img {
    let (lo, hi) = hm.min_max();
    if hi <= lo || nlevels == 0 {
        return Img::new(hm.w, hm.h, [0.0; 4]);
    }
    contour_overlay_every(hm, lo, (hi - lo) / (nlevels as f32 + 1.0), color, linewidth)
}

/// Contours every `interval` elevation units (lines at multiples of the interval).
pub fn contour_overlay_interval(hm: &Grid, interval: f32, color: &str, linewidth: usize) -> Img {
    let (lo, hi) = hm.min_max();
    // keep it to a sensible number of lines
    let interval = interval.max((hi - lo).abs() / 500.0).max(1e-6);
    contour_overlay_every(hm, 0.0, interval, color, linewidth)
}

fn contour_overlay_every(hm: &Grid, lo: f32, step: f32, color: &str, linewidth: usize) -> Img {
    let c = col_lin(color);
    let mut out = Img::new(hm.w, hm.h, [0.0; 4]);
    if !(step > 0.0) {
        return out;
    }
    let band = |v: f32| ((v - lo) / step).floor() as i32;
    let mut mark = vec![false; hm.w * hm.h];
    for y in 0..hm.h {
        for x in 0..hm.w {
            let v = hm.get(x, y);
            if !v.is_finite() {
                continue;
            }
            let b = band(v);
            let mut on = false;
            if x + 1 < hm.w {
                let n = hm.get(x + 1, y);
                on |= n.is_finite() && band(n) < b;
            }
            if x > 0 {
                let n = hm.get(x - 1, y);
                on |= n.is_finite() && band(n) < b;
            }
            if y + 1 < hm.h {
                let n = hm.get(x, y + 1);
                on |= n.is_finite() && band(n) < b;
            }
            if y > 0 {
                let n = hm.get(x, y - 1);
                on |= n.is_finite() && band(n) < b;
            }
            mark[y * hm.w + x] = on;
        }
    }
    let r = linewidth.max(1) as isize / 2;
    for y in 0..hm.h {
        for x in 0..hm.w {
            if !mark[y * hm.w + x] {
                continue;
            }
            for dy in -r..=r {
                for dx in -r..=r {
                    let xx = x as isize + dx;
                    let yy = y as isize + dy;
                    if xx >= 0 && yy >= 0 && (xx as usize) < hm.w && (yy as usize) < hm.h {
                        out.set(xx as usize, yy as usize, [c[0], c[1], c[2], 1.0]);
                    }
                }
            }
        }
    }
    out
}

/// Apply rayshader's baseshape cut-out: cells outside a circle or hexagon become missing.
pub fn base_shape(hm: &Grid, shape: &str) -> Grid {
    match shape {
        "circle" | "hex" => {}
        _ => return hm.clone(),
    }
    let cx = (hm.w - 1) as f32 / 2.0;
    let cy = (hm.h - 1) as f32 / 2.0;
    let r = cx.min(cy);
    let mut g = hm.clone();
    for y in 0..hm.h {
        for x in 0..hm.w {
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            let inside = if shape == "circle" {
                dx * dx + dy * dy <= r * r
            } else {
                // flat-topped hexagon with circumradius r
                let ax = dx.abs();
                let ay = dy.abs();
                let s3 = 3f32.sqrt();
                ay <= s3 / 2.0 * r && s3 * ax + ay <= s3 * r
            };
            if !inside {
                g.set(x, y, f32::NAN);
            }
        }
    }
    g
}

#[cfg(test)]
mod tests {
    use super::shadow_search;
    #[test]
    fn matches_rayshade_cpp_bisection() {
        // 10 sun altitudes, ray blocked for indices below k
        let v = |k: usize| shadow_search(10, &|i| i < k);
        assert!((v(10) - 0.1).abs() < 1e-6, "all blocked -> {}", v(10));
        assert!((v(0) - 1.0).abs() < 1e-6);
        assert!((v(1) - 1.0).abs() < 1e-6, "lowest only -> {}", v(1));
        assert!((v(5) - 0.5).abs() < 1e-6, "half -> {}", v(5));
        // fewer than 3 altitudes: last blocked index wins
        assert!((shadow_search(2, &|i| i < 2) - 0.0).abs() < 1e-6);
        assert!((shadow_search(2, &|i| i < 1) - 0.5).abs() < 1e-6);
    }
}
