//! High-quality output, after rayshader's render_highquality, render_depth, render_snapshot extras
//! and render_movie video files.
//!
//! render_highquality in rayshader path-traces the scene with rayrender. SODcomplex instead ray-traces
//! the light with its own shadow and sky tracers (the same ones as ray_shade / ambient_shade) over
//! the model *and* the ground around it, so it gets soft sun shadows from a sized sun, sky light,
//! the model's shadow cast onto a lit ground, and water that darkens with depth.

use crate::grid::{lin3, parse_color, Grid, Img};
use crate::render3d::{self, BasePicture, Camera, CloudLayer, HqScene, View3D};
use crate::shade;
use std::path::Path;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub struct HqSettings {
    /// compass direction of the sun, degrees (rayshader lightdirection 315)
    pub light_direction: f32,
    /// sun height above the horizon, degrees (rayshader lightaltitude 45)
    pub light_altitude: f32,
    /// angular size of the sun, degrees: bigger = softer shadows
    pub light_size: f32,
    pub sun_strength: f32,
    pub sky_strength: f32,
    pub sun_color: String,
    pub sky_color: String,
    pub ground: bool,
    pub ground_color: String,
    /// sky directions traced per point (quality)
    pub samples: usize,
    pub exposure: f32,
    /// how quickly water darkens with depth
    pub water_absorption: f32,
    /// print resolution written into the PNG (dots per inch)
    pub dpi: f32,
    /// print width in inches; 0 = use the snapshot width in pixels
    pub print_width_in: f32,
    /// exact pixel width from code (rayshader width); 0 = not set
    pub width_px: usize,
    /// "Like the 3D view" (true, the default): the picture keeps the look the person works with:
    /// the map's own colours and light, the 3D view's water, and its ground shadow (on or off,
    /// its colour and darkness); the traced sun and sky only reshape the light by `relight`.
    /// False ("Fully re-lit"): the surface is lit again from scratch by the traced sun and sky
    /// with the exposure curve, the water darkening with depth (the earlier render).
    pub match_view: bool,
    /// Like the 3D view: how much the traced light (soft sun shadows, sky shading) reshapes the
    /// map's own light, 0-1. NaN = chosen when the render starts (less when the map already has
    /// its own sun shading)
    pub relight: f32,
}

impl HqSettings {
    /// Output width in pixels: code's width, else print width × DPI, else the snapshot width.
    pub fn pixel_width(&self, snapshot_width: usize) -> usize {
        if self.width_px > 0 {
            self.width_px.clamp(64, 12000)
        } else if self.print_width_in > 0.0 {
            ((self.print_width_in * self.dpi).round() as usize).clamp(64, 12000)
        } else {
            snapshot_width
        }
    }
}

impl Default for HqSettings {
    fn default() -> Self {
        HqSettings {
            // not set here: taken from the "Sun and shadows" menu when the render starts
            light_direction: f32::NAN,
            light_altitude: f32::NAN,
            light_size: f32::NAN,
            sun_strength: 1.2,
            sky_strength: 0.6,
            sun_color: "#fff3e0".into(),
            sky_color: "#d6e6ff".into(),
            ground: true,
            ground_color: "#e8e8e8".into(),
            samples: 24,
            exposure: 1.6,
            water_absorption: 1.0,
            dpi: 300.0,
            print_width_in: 0.0,
            width_px: 0,
            match_view: true,
            relight: f32::NAN,
        }
    }
}

pub struct HqInput {
    pub hm: Arc<Grid>,
    pub tex: Arc<Img>,
    pub view: View3D,
    pub clouds: Vec<CloudLayer>,
    pub base_pic: Option<BasePicture>,
    pub cam: Camera,
    /// light left after the clouds, per map cell (from the Clouds menu), if cloud shadows are on
    pub cloud_shadow: Option<Grid>,
}

/// Ray-traced lighting render. `stage` reports progress.
pub fn render_highquality(inp: &HqInput, w: usize, h: usize, ss: usize, s: &HqSettings, stage: &dyn Fn(&str)) -> (Img, Vec<f32>) {
    let mut v = inp.view.clone();
    let hm = &*inp.hm;
    let zs = v.zscale.max(1e-6);
    let matching = s.match_view;
    // like the 3D view: the ground shadow is there when the 3D view shows it
    let ground = if matching { inp.view.shadow } else { s.ground };
    let relight = if s.relight.is_finite() { s.relight.clamp(0.0, 1.0) } else { 0.35 };
    if ground {
        v.shadow = true;
        // the model stands on the ground: the floor is at the bottom of the base
        let d0 = render3d::depths(hm, &v);
        let (mn0, _) = hm.min_max();
        let floor = if v.solid { d0.solid } else { mn0 / zs };
        v.shadowdepth = Some(floor * zs - 1e-3 * zs);
    } else {
        // no ground at all (a ground plane left at the usual shadow depth would sit below the
        // base and show through the gap)
        v.shadow = false;
    }
    let d = render3d::depths(hm, &v);
    let (mn, _) = hm.min_max();
    let p = if v.shadow { d.shadow_width.round().max(1.0) as usize } else { 0 };
    let ground_elev = if v.shadow { d.shadow * zs } else if v.solid { d.solid * zs } else { mn };
    // the model and the ground as one height field (the base is solid down to the ground)
    let (ew, eh) = (hm.w + 2 * p, hm.h + 2 * p);
    let mut e = Grid::new(ew, eh, ground_elev);
    for y in 0..hm.h {
        for x in 0..hm.w {
            let z = hm.get(x, y);
            if z.is_finite() {
                e.set(x + p, y + p, z);
            }
        }
    }
    // the ground is a shadow catcher: in the background colour wherever it is fully lit, so only
    // real shadows show on it (no visible square)
    let bgc = lin3(parse_color(&v.background).unwrap_or([1.0; 3]));
    let suncol = lin3(parse_color(&s.sun_color).unwrap_or([1.0; 3]));
    let skycol = lin3(parse_color(&s.sky_color).unwrap_or([0.8, 0.9, 1.0]));
    stage("High quality: tracing sunlight");
    let ab = shade::sun_anglebreaks(s.light_altitude, s.light_size.max(0.1));
    let sun = shade::ray_shade(&e, s.light_altitude, s.light_direction, zs, false, Some(&ab), None);
    stage("High quality: tracing sky light");
    let sky = shade::ambient_shade(&e, s.samples.clamp(4, 96), 40.0, zs);
    let normals = shade::calculate_normals(&e, zs);
    let az = s.light_direction.to_radians();
    let alt = s.light_altitude.to_radians();
    let l = [az.sin() * alt.cos(), az.cos() * alt.cos(), alt.sin()];
    let water_lin = lin3(parse_color(&shade::water_color_3d(&v.watercolor)).unwrap_or([0.1, 0.4, 0.8]));
    // cloud shadows from the Clouds menu (light reaching the ground, already mapped by its darkness)
    let cloud = inp.cloud_shadow.as_ref().filter(|g| g.w == hm.w && g.h == hm.h);
    stage("High quality: lighting the surface");
    let mut lit = Img::new(ew, eh, [0.0, 0.0, 0.0, 1.0]);
    let open = [
        suncol[0] * s.sun_strength * l[2].max(0.0) + skycol[0] * s.sky_strength,
        suncol[1] * s.sun_strength * l[2].max(0.0) + skycol[1] * s.sky_strength,
        suncol[2] * s.sun_strength * l[2].max(0.0) + skycol[2] * s.sky_strength,
    ];
    let fade_w = (p as f32 * 0.6).max(1.0);
    // like the 3D view: the colour of the ground in full shadow is the 3D view's shadow colour
    // (its own colour, or the background darkened by its darkness), and the light ratio of a cell
    // in full sun shadow with open sky
    let shadow_lin = lin3(match &v.shadowcolor {
        Some(c) => parse_color(c).unwrap_or([0.3; 3]),
        None => crate::grid::darken_color(parse_color(&v.background).unwrap_or([1.0; 3]), v.shadow_darkness),
    });
    let sky_only = [0, 1, 2].map(|k| (skycol[k] * s.sky_strength / open[k].max(1e-6)).clamp(0.0, 0.95));
    for y in 0..eh {
        for x in 0..ew {
            let i = y * ew + x;
            let inside = x >= p && y >= p && x < p + hm.w && y < p + hm.h && hm.get(x - p, y - p).is_finite();
            let n = normals.n[i];
            let ndl = (n[0] * l[0] + n[1] * l[1] + n[2] * l[2]).max(0.0);
            let cloud_k = if inside { cloud.map(|g| g.get(x - p, y - p)).unwrap_or(1.0) } else { 1.0 };
            // (like the 3D view the cloud shadows are already in the map's colours)
            let sv = sun.data[i] * ndl * s.sun_strength * if matching { 1.0 } else { cloud_k };
            let kv = sky.data[i] * s.sky_strength;
            if !inside {
                // ground: background colour darkened only by the shadow it receives, fading to
                // nothing before the edge of the ground so no outline ever shows
                let edge = x.min(y).min(ew - 1 - x).min(eh - 1 - y) as f32;
                let fade = (edge / fade_w).clamp(0.0, 1.0);
                let fade = fade * fade * (3.0 - 2.0 * fade);
                let mut c = [0.0f32; 3];
                for k in 0..3 {
                    let ratio = ((suncol[k] * sv + skycol[k] * kv) / open[k].max(1e-6)).clamp(0.0, 1.0);
                    c[k] = if matching {
                        // from the background to the 3D view's shadow colour as the sun is blocked
                        let shade = ((1.0 - ratio) / (1.0 - sky_only[k])).clamp(0.0, 1.0) * fade;
                        bgc[k] + (shadow_lin[k] - bgc[k]) * shade
                    } else {
                        bgc[k] * (1.0 - (1.0 - ratio) * fade)
                    };
                }
                lit.data[i] = [c[0], c[1], c[2], 1.0];
                continue;
            }
            let t = inp.tex.sample_uv((x - p) as f32 / (hm.w - 1).max(1) as f32, (y - p) as f32 / (hm.h - 1).max(1) as f32);
            let albedo = [t[0], t[1], t[2]];
            let mut c = [0.0f32; 3];
            if matching {
                // the map's own colours and light, reshaped by part of the traced light: open,
                // sunlit flat ground keeps exactly its colour; the sun's tint only shows in shade
                for k in 0..3 {
                    let ratio = ((suncol[k] * sv + skycol[k] * kv) / open[k].max(1e-6)).clamp(0.0, 1.6);
                    c[k] = (albedo[k] * (1.0 + relight * (ratio - 1.0))).clamp(0.0, 1.0);
                }
                lit.data[i] = [c[0], c[1], c[2], 1.0];
                continue;
            }
            for k in 0..3 {
                c[k] = albedo[k] * (suncol[k] * sv + skycol[k] * kv);
            }
            if inside && v.water {
                let depth = v.waterdepth - e.data[i];
                if depth > 0.0 {
                    // water: light is absorbed with depth, the water colour shows through, and
                    // a little sky is reflected
                    let t = (-depth / zs * 0.35 * s.water_absorption).exp();
                    let lw = s.sky_strength * 0.7 + s.sun_strength * l[2].max(0.0) * 0.5;
                    for k in 0..3 {
                        c[k] = c[k] * t + water_lin[k] * lw * (1.0 - t) * 0.6 + skycol[k] * 0.04 * s.sky_strength;
                    }
                }
            }
            for k in 0..3 {
                c[k] = 1.0 - (-c[k] * s.exposure).exp();
            }
            lit.data[i] = [c[0], c[1], c[2], 1.0];
        }
    }
    let mut model = Img::new(hm.w, hm.h, [0.0, 0.0, 0.0, 1.0]);
    for y in 0..hm.h {
        for x in 0..hm.w {
            model.set(x, y, lit.get(x + p, y + p));
        }
    }
    // the ground never carries the map's colours: under the model it is the background colour in
    // full shadow (sky light only), so nothing of the terrain or water can show below or beside
    // the base
    let under = [
        bgc[0] * (skycol[0] * s.sky_strength * 0.5 / open[0].max(1e-6)).clamp(0.0, 1.0),
        bgc[1] * (skycol[1] * s.sky_strength * 0.5 / open[1].max(1e-6)).clamp(0.0, 1.0),
        bgc[2] * (skycol[2] * s.sky_strength * 0.5 / open[2].max(1e-6)).clamp(0.0, 1.0),
        1.0,
    ];
    for y in 0..hm.h {
        for x in 0..hm.w {
            if hm.get(x, y).is_finite() {
                lit.set(x + p, y + p, under);
            }
        }
    }
    // the ground quad spans exactly the padded height field the lighting was traced on
    v.shadowwidth = Some(p as f32);
    if v.water && !matching {
        // the water colour is now in the surface; keep only a faint sheen on top
        v.wateralpha *= 0.25;
    }
    // objects, points and the base: lit by the sun (fully re-lit), or as the 3D view lights them
    let hq = HqScene {
        ground_tex: Arc::new(lit),
        // world: x east, y up, z south
        sun: [l[0], l[2], -l[1]],
        ambient: (s.sky_strength * 0.6).min(1.0),
        strength: s.sun_strength * 0.8,
        headlight: matching,
    };
    stage("High quality: drawing");
    let mut scene = render3d::build_scene(hm, Arc::new(model), &v, &inp.clouds, inp.base_pic.as_ref(), Some(&hq), 900);
    // the same framing as the 3D view: the render's ground sits at the foot of the base (not at
    // the 3D view's shadow depth), which would otherwise move the model in the picture
    let (center, radius) = {
        let shown = render3d::build_scene(hm, inp.tex.clone(), &inp.view, &inp.clouds, inp.base_pic.as_ref(), None, 700);
        (shown.center, shown.radius)
    };
    scene.center = center;
    scene.radius = radius;
    render3d::render_with_depth(&scene, &inp.cam, w, h, ss)
}

// ----------------------------------------------------------------- depth of field

/// rayshader render_depth, simplified: focus distance, blur amount and bokeh highlights.
#[derive(Clone, Debug, PartialEq)]
pub struct DofSettings {
    pub enabled: bool,
    /// 0 = nearest part of the scene, 1 = farthest; None = whatever is in the centre of the picture
    pub focus: Option<f32>,
    /// 0..1: how blurry out-of-focus parts get (like a wider aperture / lower f-stop)
    pub blur: f32,
    /// brighten highlights before blurring so they bloom into bokeh discs
    pub bokeh_intensity: f32,
    /// brightness above which a pixel counts as a highlight
    pub bokeh_limit: f32,
}

impl Default for DofSettings {
    fn default() -> Self {
        DofSettings { enabled: false, focus: None, blur: 0.5, bokeh_intensity: 1.0, bokeh_limit: 0.8 }
    }
}

fn box_blur(src: &Img, r: usize) -> Img {
    if r == 0 {
        return src.clone();
    }
    let (w, h) = (src.w, src.h);
    let mut a = src.clone();
    let mut b = src.clone();
    for _ in 0..3 {
        // horizontal
        for y in 0..h {
            let mut acc = [0.0f32; 3];
            let cnt = (2 * r + 1) as f32;
            for k in 0..=2 * r {
                let x = (k as isize - r as isize).clamp(0, w as isize - 1) as usize;
                let p = a.get(x, y);
                for c in 0..3 {
                    acc[c] += p[c];
                }
            }
            for x in 0..w {
                b.set(x, y, [acc[0] / cnt, acc[1] / cnt, acc[2] / cnt, 1.0]);
                let out = (x as isize - r as isize).clamp(0, w as isize - 1) as usize;
                let inn = (x as isize + r as isize + 1).clamp(0, w as isize - 1) as usize;
                let po = a.get(out, y);
                let pi = a.get(inn, y);
                for c in 0..3 {
                    acc[c] += pi[c] - po[c];
                }
            }
        }
        // vertical
        for x in 0..w {
            let mut acc = [0.0f32; 3];
            let cnt = (2 * r + 1) as f32;
            for k in 0..=2 * r {
                let y = (k as isize - r as isize).clamp(0, h as isize - 1) as usize;
                let p = b.get(x, y);
                for c in 0..3 {
                    acc[c] += p[c];
                }
            }
            for y in 0..h {
                a.set(x, y, [acc[0] / cnt, acc[1] / cnt, acc[2] / cnt, 1.0]);
                let out = (y as isize - r as isize).clamp(0, h as isize - 1) as usize;
                let inn = (y as isize + r as isize + 1).clamp(0, h as isize - 1) as usize;
                let po = b.get(x, out);
                let pi = b.get(x, inn);
                for c in 0..3 {
                    acc[c] += pi[c] - po[c];
                }
            }
        }
    }
    a
}

/// Blur each pixel by how far it is from the focus distance.
pub fn apply_dof(img: &Img, depth: &[f32], s: &DofSettings) -> Img {
    let (w, h) = (img.w, img.h);
    let focus = s.focus.unwrap_or_else(|| {
        let mut v = Vec::new();
        for dy in 0..5 {
            for dx in 0..5 {
                let x = (w / 2 + dx).saturating_sub(2).min(w - 1);
                let y = (h / 2 + dy).saturating_sub(2).min(h - 1);
                v.push(depth[y * w + x]);
            }
        }
        v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        v[v.len() / 2]
    });
    let maxr = (s.blur.clamp(0.0, 1.0) * 0.015 * w as f32).max(0.0);
    if maxr < 0.5 {
        return img.clone();
    }
    // bokeh: push bright highlights up so they spread into visible discs
    let mut boosted = img.clone();
    let lim = s.bokeh_limit.clamp(0.0, 0.99);
    for p in boosted.data.iter_mut() {
        let lum = 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2];
        if lum > lim {
            let k = 1.0 + s.bokeh_intensity * (lum - lim) / (1.0 - lim) * 2.0;
            for c in 0..3 {
                p[c] *= k;
            }
        }
    }
    // negative depth marks flat things drawn on top (the legend): always sharp
    let coc: Vec<f32> = depth.iter().map(|&d| if d < 0.0 { 0.0 } else { ((d - focus).abs() * 2.5).clamp(0.0, 1.0) * maxr }).collect();
    blur_by_radius(img, &boosted, &coc, maxr)
}

// ----------------------------------------------------------------- tilt-shift

/// Tilt-shift "miniature" look: a sharp band across the picture, blur growing smoothly away
/// from it, and a lift in colour and contrast so the landscape reads like a small model.
#[derive(Clone, Debug, PartialEq)]
pub struct TiltShiftSettings {
    pub enabled: bool,
    /// where the sharp band runs, 0 = top of the picture, 1 = bottom
    pub center: f32,
    /// height of the fully sharp band, as a share of the picture height
    pub band: f32,
    /// how gradually the blur grows past the band, as a share of the picture height
    pub falloff: f32,
    /// tilt of the band, degrees (0 = level, positive turns it anticlockwise)
    pub angle: f32,
    /// 0..1: how blurry the picture gets far from the band
    pub blur: f32,
    /// colour boost, 1 = unchanged
    pub saturation: f32,
    /// contrast boost, 1 = unchanged
    pub contrast: f32,
}

impl Default for TiltShiftSettings {
    fn default() -> Self {
        TiltShiftSettings { enabled: false, center: 0.55, band: 0.12, falloff: 0.3, angle: 0.0, blur: 0.6, saturation: 1.35, contrast: 1.1 }
    }
}

/// How blurred each pixel should be, 0 = sharp, 1 = full blur, for a tilt-shift band.
pub fn tilt_shift_mask(w: usize, h: usize, s: &TiltShiftSettings) -> Vec<f32> {
    let (sa, ca) = s.angle.to_radians().sin_cos();
    let (cx, cy) = (w as f32 * 0.5, s.center.clamp(0.0, 1.0) * h as f32);
    let half = s.band.max(0.0) * h as f32 * 0.5;
    let fall = (s.falloff.max(0.01) * h as f32).max(1.0);
    let mut m = vec![0.0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            // distance across the band (the band's normal, turned by the angle)
            let d = ((x as f32 + 0.5 - cx) * sa + (y as f32 + 0.5 - cy) * ca).abs();
            let t = ((d - half) / fall).clamp(0.0, 1.0);
            m[y * w + x] = t * t * (3.0 - 2.0 * t);
        }
    }
    m
}

/// Blend between a stack of ever blurrier copies: `coc[i]` is the blur radius wanted at pixel i,
/// in pixels, up to `maxr`. `src` is what gets blurred (it may be brightened for bokeh).
fn blur_by_radius(img: &Img, src: &Img, coc: &[f32], maxr: f32) -> Img {
    let radii = [0.0, maxr / 8.0, maxr / 4.0, maxr / 2.0, maxr];
    let levels: Vec<Img> = radii.iter().map(|r| box_blur(src, (r / 1.7).round() as usize)).collect();
    let mut out = img.clone();
    for i in 0..img.w * img.h {
        let c = coc[i];
        let mut k = 0;
        while k + 1 < radii.len() - 1 && c > radii[k + 1] {
            k += 1;
        }
        let (r0, r1) = (radii[k], radii[k + 1]);
        let t = if r1 > r0 { ((c - r0) / (r1 - r0)).clamp(0.0, 1.0) } else { 0.0 };
        let a = if k == 0 { img.data[i] } else { levels[k].data[i] };
        let b = levels[k + 1].data[i];
        out.data[i] = [
            (a[0] + (b[0] - a[0]) * t).min(1.0),
            (a[1] + (b[1] - a[1]) * t).min(1.0),
            (a[2] + (b[2] - a[2]) * t).min(1.0),
            1.0,
        ];
    }
    out
}

/// Tilt-shift: colour and contrast lift, then blur by distance from the sharp band.
pub fn apply_tilt_shift(img: &Img, s: &TiltShiftSettings) -> Img {
    let (w, h) = (img.w, img.h);
    if w == 0 || h == 0 {
        return img.clone();
    }
    let mut graded = img.clone();
    let (sat, con) = (s.saturation.max(0.0), s.contrast.max(0.0));
    if (sat - 1.0).abs() > 1e-3 || (con - 1.0).abs() > 1e-3 {
        for p in graded.data.iter_mut() {
            // colours are linear; grade in a perceptual-ish space so mid-tones stay put
            let mut c = [p[0].max(0.0).powf(1.0 / 2.2), p[1].max(0.0).powf(1.0 / 2.2), p[2].max(0.0).powf(1.0 / 2.2)];
            let l = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
            for v in c.iter_mut() {
                *v = ((l + (*v - l) * sat - 0.5) * con + 0.5).clamp(0.0, 1.0);
            }
            *p = [c[0].powf(2.2), c[1].powf(2.2), c[2].powf(2.2), p[3]];
        }
    }
    let maxr = s.blur.clamp(0.0, 1.0) * 0.02 * w.max(h) as f32;
    if maxr < 0.5 {
        return graded;
    }
    let coc: Vec<f32> = tilt_shift_mask(w, h, s).into_iter().map(|m| m * maxr).collect();
    blur_by_radius(&graded, &graded, &coc, maxr)
}

// ----------------------------------------------------------------- snapshot extras

/// rayshader render_snapshot extras: title (text, colour, size, font, alignment, offset, bar),
/// a picture laid over the top, and a vignette (strength, colour, radius).
#[derive(Clone, Debug, PartialEq)]
pub struct SnapshotExtras {
    pub title: String,
    pub title_color: String,
    /// text size as rayshader's title_size (30 = default) for a 600-pixel-wide window
    pub title_size: f32,
    pub title_font: String,
    pub title_just: String,
    pub title_offset: [f32; 2],
    pub title_bar: bool,
    pub title_bar_color: String,
    pub title_bar_alpha: f32,
    pub overlay_path: Option<String>,
    pub overlay_alpha: f32,
    pub vignette: f32,
    pub vignette_color: String,
    pub vignette_radius: f32,
}

impl Default for SnapshotExtras {
    fn default() -> Self {
        SnapshotExtras {
            title: String::new(),
            title_color: "black".into(),
            title_size: 30.0,
            title_font: "Arial".into(),
            title_just: "left".into(),
            title_offset: [20.0, 20.0],
            title_bar: false,
            title_bar_color: "white".into(),
            title_bar_alpha: 0.5,
            overlay_path: None,
            overlay_alpha: 1.0,
            vignette: 0.0,
            vignette_color: "black".into(),
            vignette_radius: 1.3,
        }
    }
}

pub fn apply_extras(img: &mut Img, ex: &SnapshotExtras) {
    if ex.vignette > 0.0 {
        let c = parse_color(&ex.vignette_color).unwrap_or([0.0; 3]);
        render3d::vignette(img, ex.vignette * 2.5, ex.vignette_radius, c);
    }
    if let Some(p) = &ex.overlay_path {
        if let Ok(ov) = crate::grid::load_picture(Path::new(p), 4096) {
            let ov = ov.resized(img.w, img.h);
            let a0 = ex.overlay_alpha.clamp(0.0, 1.0);
            for (d, o) in img.data.iter_mut().zip(ov.data.iter()) {
                let a = o[3] * a0;
                for k in 0..3 {
                    d[k] = d[k] * (1.0 - a) + o[k] * a;
                }
            }
        }
    }
    if !ex.title.trim().is_empty() {
        let scale = img.w as f32 / 600.0;
        let px = ex.title_size * scale;
        let dot = px / (7.0 * 1.45);
        let (ox, oy) = (ex.title_offset[0] * scale, ex.title_offset[1] * scale);
        let tw = crate::text::label_width(&ex.title_font, &ex.title, dot);
        let cx = match ex.title_just.as_str() {
            "center" | "centre" => img.w as f32 / 2.0,
            "right" => img.w as f32 - ox - tw / 2.0,
            _ => ox + tw / 2.0,
        };
        let by = oy + px;
        if ex.title_bar {
            let bc = lin3(parse_color(&ex.title_bar_color).unwrap_or([1.0; 3]));
            let a = ex.title_bar_alpha.clamp(0.0, 1.0);
            let bottom = ((by + px * 0.35) as usize).min(img.h);
            for y in 0..bottom {
                for x in 0..img.w {
                    let p = img.get(x, y);
                    img.set(x, y, [p[0] + (bc[0] - p[0]) * a, p[1] + (bc[1] - p[1]) * a, p[2] + (bc[2] - p[2]) * a, 1.0]);
                }
            }
        }
        let tc = lin3(parse_color(&ex.title_color).unwrap_or([0.0; 3]));
        let (w, h) = (img.w as isize, img.h as isize);
        crate::text::draw_label(&ex.title_font, &ex.title, cx, by, dot, false, &mut |x, y, a, _| {
            if x >= 0 && y >= 0 && x < w && y < h {
                let p = img.get(x as usize, y as usize);
                img.set(x as usize, y as usize, [p[0] + (tc[0] - p[0]) * a, p[1] + (tc[1] - p[1]) * a, p[2] + (tc[2] - p[2]) * a, 1.0]);
            }
        });
    }
}

// ----------------------------------------------------------------- video files

/// Write frames as an animated GIF (loops forever).
pub fn save_gif(frames: &[Img], path: &Path, fps: f32) -> Result<(), String> {
    use image::codecs::gif::{GifEncoder, Repeat};
    let f = crate::vfs::File::create(path).map_err(|e| e.to_string())?;
    let mut enc = GifEncoder::new_with_speed(std::io::BufWriter::new(f), 10);
    enc.set_repeat(Repeat::Infinite).map_err(|e| e.to_string())?;
    let ms = (1000.0 / fps.max(1.0)).round() as u32;
    for fr in frames {
        let bytes = render3d::to_srgb_bytes(fr);
        let buf = image::RgbaImage::from_raw(fr.w as u32, fr.h as u32, bytes).ok_or("bad frame")?;
        let frame = image::Frame::from_parts(buf, 0, 0, image::Delay::from_numer_denom_ms(ms, 1));
        enc.encode_frame(frame).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Find R's Rscript (on the PATH or in the usual install folder).
pub fn find_rscript() -> Option<std::path::PathBuf> {
    if let Ok(path) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path) {
            for n in ["Rscript.exe", "Rscript"] {
                let p = dir.join(n);
                if p.exists() {
                    return Some(p);
                }
            }
        }
    }
    for root in ["C:/Program Files/R", "C:/Program Files (x86)/R"] {
        if let Ok(rd) = crate::vfs::read_dir(root) {
            let mut v: Vec<_> = rd.filter_map(|e| e.ok()).map(|e| e.path().join("bin").join("Rscript.exe")).filter(|p| p.exists()).collect();
            v.sort();
            if let Some(p) = v.pop() {
                return Some(p);
            }
        }
    }
    for p in ["/usr/local/bin/Rscript", "/usr/bin/Rscript", "/opt/homebrew/bin/Rscript", "/Library/Frameworks/R.framework/Resources/bin/Rscript"] {
        if Path::new(p).exists() {
            return Some(p.into());
        }
    }
    None
}

/// Encode numbered PNG frames in `dir` to an MP4 with R's av package (what rayshader's
/// render_movie uses).
pub fn save_mp4_with_r(dir: &Path, out: &Path, fps: f32) -> Result<(), String> {
    let rs = find_rscript().ok_or("MP4 needs R with the 'av' package. R was not found; save as GIF or frames instead.")?;
    let d = dir.display().to_string().replace('\\', "/");
    let o = out.display().to_string().replace('\\', "/");
    let code = format!(
        "if (!requireNamespace('av', quietly = TRUE)) quit(status = 3); f <- list.files('{d}', pattern = '[.]png$', full.names = TRUE); av::av_encode_video(sort(f), output = '{o}', framerate = {fps}, verbose = FALSE)"
    );
    let st = std::process::Command::new(rs).arg("-e").arg(code).output().map_err(|e| e.to_string())?;
    if st.status.code() == Some(3) {
        return Err("R's 'av' package is not installed. In R run install.packages('av'), or save as GIF instead.".into());
    }
    if !st.status.success() || !out.exists() {
        return Err(format!("R could not write the video: {}", String::from_utf8_lossy(&st.stderr).lines().last().unwrap_or("")));
    }
    Ok(())
}
#[cfg(test)]
mod tests {

    #[test]
    fn tilt_shift_keeps_band_sharp_and_blurs_edges() {
        let (w, h) = (64, 64);
        let mut img = Img::new(w, h, [0.0, 0.0, 0.0, 1.0]);
        for y in 0..h {
            for x in 0..w {
                if (x / 2 + y / 2) % 2 == 0 {
                    img.set(x, y, [1.0, 1.0, 1.0, 1.0]);
                }
            }
        }
        let s = TiltShiftSettings { enabled: true, center: 0.5, band: 0.2, falloff: 0.2, angle: 0.0, blur: 1.0, saturation: 1.0, contrast: 1.0 };
        let m = tilt_shift_mask(w, h, &s);
        assert_eq!(m[32 * w + 10], 0.0);
        assert!(m[0] > 0.99 && m[(h - 1) * w] > 0.99);
        let out = apply_tilt_shift(&img, &s);
        // in the band: the checkerboard is untouched; at the top it is smeared towards grey
        assert_eq!(out.data[32 * w + 10], img.data[32 * w + 10]);
        let top = out.get(10, 1)[0];
        assert!(top > 0.2 && top < 0.8, "top {top}");
    }
    use super::*;

    /// The mean colour difference between two pictures (0-1 per channel).
    fn diff(a: &Img, b: &Img) -> f32 {
        let mut s = 0.0f64;
        for (p, q) in a.data.iter().zip(&b.data) {
            for k in 0..3 {
                s += (p[k] - q[k]).abs() as f64;
            }
        }
        (s / (a.data.len() * 3) as f64) as f32
    }

    #[test]
    fn like_the_3d_view_keeps_the_views_look() {
        let (g, _) = crate::terrain::sample("kayira", 240, 1);
        let g = Arc::new(g);
        let mut tex = Img::new(g.w, g.h, [0.0; 4]);
        for y in 0..g.h {
            for x in 0..g.w {
                let (u, v) = (x as f32 / g.w as f32, y as f32 / g.h as f32);
                tex.set(x, y, [0.15 + 0.5 * u, 0.35 + 0.2 * v, 0.2 + 0.3 * (1.0 - u), 1.0]);
            }
        }
        let tex = Arc::new(tex);
        let view = View3D { zscale: 15.0, ..View3D::default() };
        let cam = Camera::default();
        let (w, h) = (320, 220);
        let scene = render3d::build_scene(&g, tex.clone(), &view, &[], None, None, 700);
        let (shown, _) = render3d::render_with_depth(&scene, &cam, w, h, 1);
        let inp = HqInput { hm: g.clone(), tex, view, clouds: Vec::new(), base_pic: None, cam, cloud_shadow: None };
        let sun = |match_view: bool, relight: f32| HqSettings { light_direction: 315.0, light_altitude: 45.0, light_size: 1.0, samples: 8, match_view, relight, ..HqSettings::default() };
        let quiet = |_: &str| {};
        let (same, _) = render_highquality(&inp, w, h, 1, &sun(true, 0.0), &quiet);
        let (touch, _) = render_highquality(&inp, w, h, 1, &sun(true, 0.25), &quiet);
        let (relit, _) = render_highquality(&inp, w, h, 1, &sun(false, 0.0), &quiet);
        let (d0, d1, d2) = (diff(&shown, &same), diff(&shown, &touch), diff(&shown, &relit));
        eprintln!("3D view vs like-the-view (no traced light) {d0:.4}, (0.25) {d1:.4}, fully re-lit {d2:.4}");
        if let Ok(dir) = std::env::var("SOD_SAVE_HQ_TEST") {
            for (n, img) in [("view", &shown), ("like_view", &same), ("like_view_025", &touch), ("relit", &relit)] {
                let _ = crate::export::save_png(img, &std::path::Path::new(&dir).join(format!("hq_{n}.png")));
            }
        }
        assert!(d0 < 0.015,"like the 3D view with no traced light should be the 3D view's picture: {d0}");
        assert!(d1 < d2 * 0.6, "like the 3D view ({d1}) should stay much closer to the 3D view than fully re-lit ({d2})");
    }
}