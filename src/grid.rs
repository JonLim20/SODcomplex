//! Elevation grids, linear-light RGBA images and colour helpers.
//!
//! Convention used everywhere in SODcomplex: row 0 is the northern edge, x grows east.

#[derive(Clone, Debug)]
pub struct Grid {
    pub w: usize,
    pub h: usize,
    pub data: Vec<f32>,
}

impl Grid {
    pub fn new(w: usize, h: usize, v: f32) -> Self {
        Grid { w, h, data: vec![v; w * h] }
    }
    #[inline]
    pub fn get(&self, x: usize, y: usize) -> f32 {
        self.data[y * self.w + x]
    }
    #[inline]
    pub fn set(&mut self, x: usize, y: usize, v: f32) {
        self.data[y * self.w + x] = v;
    }
    pub fn min_max(&self) -> (f32, f32) {
        let mut lo = f32::INFINITY;
        let mut hi = f32::NEG_INFINITY;
        for &v in &self.data {
            if v.is_finite() {
                lo = lo.min(v);
                hi = hi.max(v);
            }
        }
        if !lo.is_finite() {
            (0.0, 0.0)
        } else {
            (lo, hi)
        }
    }
    pub fn mean(&self) -> f32 {
        let mut s = 0.0f64;
        let mut n = 0usize;
        for &v in &self.data {
            if v.is_finite() {
                s += v as f64;
                n += 1;
            }
        }
        if n == 0 {
            0.0
        } else {
            (s / n as f64) as f32
        }
    }
    pub fn has_missing(&self) -> bool {
        self.data.iter().any(|v| !v.is_finite())
    }
    /// Missing values replaced by the minimum (used by the shaders, like rayshader's padding).
    pub fn filled(&self) -> Grid {
        let (lo, _) = self.min_max();
        let mut g = self.clone();
        for v in g.data.iter_mut() {
            if !v.is_finite() {
                *v = lo;
            }
        }
        g
    }
    /// Bilinear sample in cell coordinates, clamped to the grid.
    #[inline]
    pub fn sample(&self, x: f32, y: f32) -> f32 {
        let x = x.clamp(0.0, (self.w - 1) as f32);
        let y = y.clamp(0.0, (self.h - 1) as f32);
        // (never below 0 here, so cutting off the fraction rounds down)
        let x0 = x as i32 as usize;
        let y0 = y as i32 as usize;
        let x1 = (x0 + 1).min(self.w - 1);
        let y1 = (y0 + 1).min(self.h - 1);
        let fx = x - x0 as f32;
        let fy = y - y0 as f32;
        let a = self.get(x0, y0);
        let b = self.get(x1, y0);
        let c = self.get(x0, y1);
        let d = self.get(x1, y1);
        (a * (1.0 - fx) + b * fx) * (1.0 - fy) + (c * (1.0 - fx) + d * fx) * fy
    }
    /// Resize by bilinear interpolation (rayshader `resize_matrix`).
    pub fn resized(&self, nw: usize, nh: usize) -> Grid {
        let nw = nw.max(2);
        let nh = nh.max(2);
        let mut g = Grid::new(nw, nh, 0.0);
        let sx = (self.w - 1) as f32 / (nw - 1) as f32;
        let sy = (self.h - 1) as f32 / (nh - 1) as f32;
        for y in 0..nh {
            for x in 0..nw {
                let fx = x as f32 * sx;
                let fy = y as f32 * sy;
                // nearest for missing data so holes stay holes
                let n = self.get(fx.round() as usize, fy.round() as usize);
                let v = if n.is_finite() { self.sample(fx, fy) } else { f32::NAN };
                g.set(x, y, if v.is_finite() { v } else { n });
            }
        }
        g
    }
    pub fn scale(&self, s: f32) -> Grid {
        let nw = ((self.w as f32) * s).round().max(2.0) as usize;
        let nh = ((self.h as f32) * s).round().max(2.0) as usize;
        self.resized(nw, nh)
    }
    /// Swap rows and columns (R's t()). An R matrix's rows run west to east in rayshader.
    pub fn transposed(&self) -> Grid {
        let mut g = Grid::new(self.h, self.w, 0.0);
        for y in 0..self.h {
            for x in 0..self.w {
                g.set(y, x, self.get(x, y));
            }
        }
        g
    }
    pub fn flip_vertical(&self) -> Grid {
        let mut g = self.clone();
        for y in 0..self.h {
            for x in 0..self.w {
                g.set(x, y, self.get(x, self.h - 1 - y));
            }
        }
        g
    }
    pub fn map(&self, f: impl Fn(f32) -> f32) -> Grid {
        Grid { w: self.w, h: self.h, data: self.data.iter().map(|&v| f(v)).collect() }
    }
}

/// `min_max` of a shared grid, remembered while the grid lives: the panels ask for it many times
/// for every frame, and a big grid takes several milliseconds to look through.
pub fn range_of(g: &std::sync::Arc<Grid>) -> (f32, f32) {
    use std::sync::{Arc, Weak};
    type Seen = Vec<(Weak<Grid>, (f32, f32))>;
    thread_local!(static SEEN: std::cell::RefCell<Seen> = const { std::cell::RefCell::new(Vec::new()) });
    SEEN.with_borrow_mut(|seen| {
        if let Some(s) = seen.iter().find(|s| std::ptr::eq(s.0.as_ptr(), Arc::as_ptr(g))) {
            return s.1;
        }
        let r = g.min_max();
        // (a grid that is gone keeps its address until its entry goes too, so none is mistaken)
        seen.retain(|s| s.0.strong_count() > 0);
        if seen.len() >= 6 {
            seen.remove(0);
        }
        seen.push((Arc::downgrade(g), r));
        r
    })
}

/// RGBA image in linear light, values 0..1.
#[derive(Clone, Debug)]
pub struct Img {
    pub w: usize,
    pub h: usize,
    pub data: Vec<[f32; 4]>,
}

impl Img {
    pub fn new(w: usize, h: usize, c: [f32; 4]) -> Self {
        Img { w, h, data: vec![c; w * h] }
    }
    #[inline]
    pub fn get(&self, x: usize, y: usize) -> [f32; 4] {
        self.data[y * self.w + x]
    }
    #[inline]
    pub fn set(&mut self, x: usize, y: usize, c: [f32; 4]) {
        self.data[y * self.w + x] = c;
    }
    /// Bilinear sample with u,v in 0..1 (u east, v south).
    #[inline]
    pub fn sample_uv(&self, u: f32, v: f32) -> [f32; 4] {
        let x = (u * (self.w - 1) as f32).clamp(0.0, (self.w - 1) as f32);
        let y = (v * (self.h - 1) as f32).clamp(0.0, (self.h - 1) as f32);
        let x0 = x as usize;
        let y0 = y as usize;
        let x1 = (x0 + 1).min(self.w - 1);
        let y1 = (y0 + 1).min(self.h - 1);
        let fx = x - x0 as f32;
        let fy = y - y0 as f32;
        let a = self.get(x0, y0);
        let b = self.get(x1, y0);
        let c = self.get(x0, y1);
        let d = self.get(x1, y1);
        let mut o = [0.0; 4];
        for i in 0..4 {
            o[i] = (a[i] * (1.0 - fx) + b[i] * fx) * (1.0 - fy) + (c[i] * (1.0 - fx) + d[i] * fx) * fy;
        }
        o
    }
    /// `sample_uv` for a mostly clear picture: None where it is at most `clear` opaque.
    #[inline]
    pub fn sample_seen(&self, u: f32, v: f32, clear: f32) -> Option<[f32; 4]> {
        let x = (u * (self.w - 1) as f32).clamp(0.0, (self.w - 1) as f32);
        let y = (v * (self.h - 1) as f32).clamp(0.0, (self.h - 1) as f32);
        let (x0, y0) = (x as usize, y as usize);
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let (r0, r1) = (y0 * self.w, (y0 + 1).min(self.h - 1) * self.w);
        let x1 = (x0 + 1).min(self.w - 1);
        let (a, b, c, d) = (&self.data[r0 + x0], &self.data[r0 + x1], &self.data[r1 + x0], &self.data[r1 + x1]);
        let (wa, wb, wc, wd) = ((1.0 - fx) * (1.0 - fy), fx * (1.0 - fy), (1.0 - fx) * fy, fx * fy);
        let mut o = [0.0f32; 4];
        for i in 0..4 {
            o[i] = a[i] * wa + b[i] * wb + c[i] * wc + d[i] * wd;
        }
        (o[3] > clear).then_some(o)
    }
    pub fn resized(&self, nw: usize, nh: usize) -> Img {
        let mut o = Img::new(nw, nh, [0.0; 4]);
        for y in 0..nh {
            for x in 0..nw {
                let u = if nw > 1 { x as f32 / (nw - 1) as f32 } else { 0.0 };
                let v = if nh > 1 { y as f32 / (nh - 1) as f32 } else { 0.0 };
                o.set(x, y, self.sample_uv(u, v));
            }
        }
        o
    }
    /// sRGB-encoded 8-bit RGBA bytes.
    pub fn to_srgba8(&self) -> Vec<u8> {
        use rayon::prelude::*;
        let mut out = vec![0u8; self.w * self.h * 4];
        out.par_chunks_mut(1 << 14).zip(self.data.par_chunks(1 << 12)).for_each(|(o, i)| {
            for (o, p) in o.chunks_exact_mut(4).zip(i) {
                for k in 0..3 {
                    o[k] = to_u8(linear_to_srgb(p[k]));
                }
                o[3] = to_u8(p[3]);
            }
        });
        out
    }
    pub fn clamp(&mut self) {
        for p in self.data.iter_mut() {
            for c in p.iter_mut() {
                *c = c.clamp(0.0, 1.0);
            }
        }
    }
}

#[inline]
pub fn to_u8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

#[inline]
pub fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

#[inline]
pub fn linear_to_srgb(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.0031308 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

pub fn lin3(c: [f32; 3]) -> [f32; 3] {
    [srgb_to_linear(c[0]), srgb_to_linear(c[1]), srgb_to_linear(c[2])]
}

/// Parse a colour: `#rgb`, `#rrggbb`, `#rrggbbaa`, `greyNN`/`grayNN` or a common R colour name.
/// Returns sRGB components 0..1.
pub fn parse_color(s: &str) -> Option<[f32; 3]> {
    let t = s.trim().to_ascii_lowercase();
    if let Some(hex) = t.strip_prefix('#') {
        let v = |i: usize, n: usize| u8::from_str_radix(&hex[i..i + n], 16).ok();
        return match hex.len() {
            3 => Some([
                v(0, 1)? as f32 * 17.0 / 255.0,
                v(1, 1)? as f32 * 17.0 / 255.0,
                v(2, 1)? as f32 * 17.0 / 255.0,
            ]),
            6 | 8 => Some([v(0, 2)? as f32 / 255.0, v(2, 2)? as f32 / 255.0, v(4, 2)? as f32 / 255.0]),
            _ => None,
        };
    }
    for p in ["grey", "gray"] {
        if let Some(n) = t.strip_prefix(p) {
            if n.is_empty() {
                return Some([190.0 / 255.0; 3]);
            }
            if let Ok(k) = n.parse::<f32>() {
                let g = (k / 100.0 * 255.0).round() / 255.0;
                return Some([g, g, g]);
            }
        }
    }
    let rgb: (u8, u8, u8) = match t.as_str() {
        "white" => (255, 255, 255),
        "black" => (0, 0, 0),
        "red" => (255, 0, 0),
        "green" => (0, 255, 0),
        "blue" => (0, 0, 255),
        "yellow" => (255, 255, 0),
        "cyan" => (0, 255, 255),
        "magenta" => (255, 0, 255),
        "orange" => (255, 165, 0),
        "purple" => (160, 32, 240),
        "brown" => (165, 42, 42),
        "darkred" => (139, 0, 0),
        "darkgreen" => (0, 100, 0),
        "darkblue" => (0, 0, 139),
        "navy" => (0, 0, 128),
        "dodgerblue" => (30, 144, 255),
        "lightblue" => (173, 216, 230),
        "skyblue" => (135, 206, 235),
        "steelblue" => (70, 130, 180),
        "royalblue" => (65, 105, 225),
        "tan" => (210, 180, 140),
        "beige" => (245, 245, 220),
        "khaki" => (240, 230, 140),
        "pink" => (255, 192, 203),
        "salmon" => (250, 128, 114),
        "gold" => (255, 215, 0),
        "forestgreen" => (34, 139, 34),
        "lightgreen" => (144, 238, 144),
        "olivedrab" => (107, 142, 35),
        "sienna" => (160, 82, 45),
        "wheat" => (245, 222, 179),
        "ivory" => (255, 255, 240),
        "lightgrey" | "lightgray" => (211, 211, 211),
        "darkgrey" | "darkgray" => (169, 169, 169),
        "slategrey" | "slategray" => (112, 128, 144),
        "aliceblue" => (240, 248, 255),
        "turquoise" => (64, 224, 208),
        "violet" => (238, 130, 238),
        _ => return None,
    };
    Some([rgb.0 as f32 / 255.0, rgb.1 as f32 / 255.0, rgb.2 as f32 / 255.0])
}

pub fn color_to_hex(c: [f32; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", to_u8(c[0]), to_u8(c[1]), to_u8(c[2]))
}

// ---- CIE L*a*b* (used to darken the background for the ground shadow) ----
fn f_lab(t: f32) -> f32 {
    if t > 0.008856 {
        t.cbrt()
    } else {
        7.787 * t + 16.0 / 116.0
    }
}
fn f_lab_inv(t: f32) -> f32 {
    if t > 0.206893 {
        t * t * t
    } else {
        (t - 16.0 / 116.0) / 7.787
    }
}

pub fn srgb_to_lab(c: [f32; 3]) -> [f32; 3] {
    let l = lin3(c);
    let x = 0.4124 * l[0] + 0.3576 * l[1] + 0.1805 * l[2];
    let y = 0.2126 * l[0] + 0.7152 * l[1] + 0.0722 * l[2];
    let z = 0.0193 * l[0] + 0.1192 * l[1] + 0.9505 * l[2];
    let fx = f_lab(x / 0.95047);
    let fy = f_lab(y);
    let fz = f_lab(z / 1.08883);
    [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
}

pub fn lab_to_srgb(lab: [f32; 3]) -> [f32; 3] {
    let fy = (lab[0] + 16.0) / 116.0;
    let fx = fy + lab[1] / 500.0;
    let fz = fy - lab[2] / 200.0;
    let x = f_lab_inv(fx) * 0.95047;
    let y = f_lab_inv(fy);
    let z = f_lab_inv(fz) * 1.08883;
    let r = 3.2406 * x - 1.5372 * y - 0.4986 * z;
    let g = -0.9689 * x + 1.8758 * y + 0.0415 * z;
    let b = 0.0557 * x - 0.2040 * y + 1.0570 * z;
    [linear_to_srgb(r), linear_to_srgb(g), linear_to_srgb(b)]
}

/// rayshader `darken_color`: scale the lightness by `darken`.
pub fn darken_color(c: [f32; 3], darken: f32) -> [f32; 3] {
    let mut lab = srgb_to_lab(c);
    lab[0] *= darken;
    lab_to_srgb(lab)
}

/// HSV (h in 0..1) to sRGB.
pub fn hsv(h: f32, s: f32, v: f32) -> [f32; 3] {
    let h6 = (h.rem_euclid(1.0)) * 6.0;
    let i = h6.floor() as i32;
    let f = h6 - i as f32;
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * f);
    let t = v * (1.0 - s * (1.0 - f));
    match i % 6 {
        0 => [v, t, p],
        1 => [q, v, p],
        2 => [p, v, t],
        3 => [p, q, v],
        4 => [t, p, v],
        _ => [v, p, q],
    }
}

/// How a picture placed on the base should look.
#[derive(Clone, Debug, PartialEq)]
pub struct PictureLook {
    /// 0 = grey, 1 = as is, 2 = twice as colourful
    pub saturation: f32,
    /// 0 = flat grey, 1 = as is, 2 = strong
    pub contrast: f32,
    /// -1 .. 1, added to every colour
    pub brightness: f32,
    pub tint: String,
    /// 0 = no tint, 1 = fully tinted (keeps the picture's light and dark)
    pub tint_strength: f32,
    /// Darken towards the bottom of the base, like rayshader's soil gradient (0 = off).
    pub darken_bottom: f32,
    /// How many times the picture repeats around the base.
    pub repeats: f32,
    /// Keep the picture's own width-to-height shape (otherwise it is stretched to fit).
    pub keep_shape: bool,
    /// With keep_shape: picture height as a share of the base height (1 = as tall as the base).
    pub size: f32,
    /// 0 = the picture as is, 1 = faded away completely into `fade_color`
    pub fade: f32,
    /// what the picture fades into (the base colour)
    pub fade_color: String,
}

impl Default for PictureLook {
    fn default() -> Self {
        PictureLook { saturation: 1.0, contrast: 1.0, brightness: 0.0, tint: "#b39474".into(), tint_strength: 0.0, darken_bottom: 0.0, repeats: 1.0, keep_shape: true, size: 1.0, fade: 0.0, fade_color: "#624924".into() }
    }
}

/// Read a PNG or JPEG as a linear-light image, shrunk to at most `max_side` pixels.
pub fn load_picture(path: &std::path::Path, max_side: u32) -> Result<Img, String> {
    let mut im = crate::vfs::open_image(path).map_err(|e| e.to_string())?;
    if im.width().max(im.height()) > max_side {
        im = im.resize(max_side, max_side, image::imageops::FilterType::Triangle);
    }
    let rgba = im.to_rgba8();
    let (w, h) = rgba.dimensions();
    let data = rgba
        .pixels()
        .map(|p| {
            [
                srgb_to_linear(p.0[0] as f32 / 255.0),
                srgb_to_linear(p.0[1] as f32 / 255.0),
                srgb_to_linear(p.0[2] as f32 / 255.0),
                p.0[3] as f32 / 255.0,
            ]
        })
        .collect();
    Ok(Img { w: w as usize, h: h as usize, data })
}

/// Apply the look settings (worked in display colours, the way photo editors do).
pub fn adjust_picture(src: &Img, look: &PictureLook) -> Img {
    let tint = parse_color(&look.tint).unwrap_or([0.7, 0.58, 0.45]);
    let fade = look.fade.clamp(0.0, 1.0);
    // fade in display colours, so the slider looks even to the eye
    let fc = parse_color(&look.fade_color).unwrap_or([0.2, 0.2, 0.2]);
    let mut out = src.clone();
    for y in 0..src.h {
        let depth = if src.h > 1 { y as f32 / (src.h - 1) as f32 } else { 0.0 };
        let dark = 1.0 - look.darken_bottom.clamp(0.0, 1.0) * depth * depth;
        for x in 0..src.w {
            let p = src.get(x, y);
            let mut c = [linear_to_srgb(p[0]), linear_to_srgb(p[1]), linear_to_srgb(p[2])];
            for k in 0..3 {
                c[k] = (c[k] - 0.5) * look.contrast.max(0.0) + 0.5 + look.brightness;
            }
            let lum = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
            for k in 0..3 {
                c[k] = lum + (c[k] - lum) * look.saturation.max(0.0);
            }
            let t = look.tint_strength.clamp(0.0, 1.0);
            if t > 0.0 {
                // colourise: the tint colour scaled by the picture's lightness
                for k in 0..3 {
                    c[k] = c[k] * (1.0 - t) + (tint[k] * lum * 2.0).min(1.0) * t;
                }
            }
            let mut d = [c[0].clamp(0.0, 1.0) * dark, c[1].clamp(0.0, 1.0) * dark, c[2].clamp(0.0, 1.0) * dark];
            for k in 0..3 {
                d[k] = d[k] * (1.0 - fade) + fc[k] * fade;
            }
            out.set(x, y, [srgb_to_linear(d[0]), srgb_to_linear(d[1]), srgb_to_linear(d[2]), 1.0]);
        }
    }
    out
}
