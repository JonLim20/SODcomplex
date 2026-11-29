//! Scale bars: the 2D map bar (rayshader generate_scalebar_overlay) and the settings for the
//! 3D bar beside the model (rayshader render_scalebar, built in render3d).

use crate::grid::{lin3, parse_color, Img};
use crate::text;

/// rayshader generate_scalebar_overlay defaults: x = y = 0.05 from the bottom-left corner,
/// thickness = length / 20, colours white/black, black text, black border and ticks, text size 1.
#[derive(Clone, Debug, PartialEq)]
pub struct ScaleBar2D {
    pub show: bool,
    /// metres; 0 = automatic (a round length about a quarter of the map width)
    pub length: f32,
    pub x: f32,
    pub y: f32,
    /// "auto", "m", "km", "mi" or "ft"
    pub unit: String,
    /// bar thickness as a share of its length (rayshader: 1/20)
    pub thickness: f32,
    pub color1: String,
    pub color2: String,
    pub text_color: String,
    pub border_color: String,
    pub text_size: f32,
    pub segments: usize,
    /// white outline around the text for readability
    pub halo: bool,
    /// label font (see text::FONT_CHOICES)
    pub font: String,
}

impl Default for ScaleBar2D {
    fn default() -> Self {
        ScaleBar2D {
            show: false,
            length: 0.0,
            x: 0.05,
            y: 0.05,
            unit: "auto".into(),
            thickness: 0.05,
            color1: "white".into(),
            color2: "black".into(),
            text_color: "black".into(),
            border_color: "black".into(),
            text_size: 1.0,
            segments: 4,
            halo: true,
            font: "Arial".into(),
        }
    }
}

/// rayshader generate_compass_overlay ("classic" style): x = 0.85, y = 0.15 from the bottom-left,
/// size 0.05 of the map, bearing 0, black border.
#[derive(Clone, Debug, PartialEq)]
pub struct Compass2D {
    pub show: bool,
    pub x: f32,
    pub y: f32,
    pub size: f32,
    pub text_size: f32,
    /// degrees the arrow is turned clockwise from straight up
    pub bearing: f32,
    pub color1: String,
    pub color2: String,
    pub text_color: String,
    pub border_color: String,
    pub ring: bool,
    pub font: String,
}

impl Default for Compass2D {
    fn default() -> Self {
        Compass2D {
            show: false,
            x: 0.85,
            y: 0.15,
            size: 0.05,
            text_size: 1.0,
            bearing: 0.0,
            color1: "white".into(),
            color2: "black".into(),
            text_color: "black".into(),
            border_color: "black".into(),
            ring: true,
            font: "Arial".into(),
        }
    }
}

/// Draw a north arrow: a split diamond (dark and light halves) in an optional ring, "N" above.
pub fn draw_compass_2d(img: &mut Img, c: &Compass2D) {
    let (w, h) = (img.w as isize, img.h as isize);
    let r = (c.size * img.w.max(img.h) as f32).max(4.0);
    let cx = c.x * img.w as f32;
    let cy = (1.0 - c.y) * img.h as f32;
    let c1 = col(&c.color1);
    let c2 = col(&c.color2);
    let bc = col(&c.border_color);
    let tc = col(&c.text_color);
    let b = c.bearing.to_radians();
    let (sb, cb) = b.sin_cos();
    let (hw, hl) = (r * 0.32, r * 0.9);
    let edge = (1.6 / r.min(hw)).max(0.04);
    let x0 = (cx - r * 1.1).floor() as isize;
    let x1 = (cx + r * 1.1).ceil() as isize;
    let y0 = (cy - r * 1.1).floor() as isize;
    let y1 = (cy + r * 1.1).ceil() as isize;
    for py in y0..=y1 {
        for px in x0..=x1 {
            if px < 0 || py < 0 || px >= w || py >= h {
                continue;
            }
            let dx = px as f32 + 0.5 - cx;
            let dy = py as f32 + 0.5 - cy;
            // into the arrow's own frame: e to the right, n up the arrow
            let e = dx * cb + dy * sb;
            let n = dx * sb - dy * cb;
            let dist = (dx * dx + dy * dy).sqrt();
            let mut paint: Option<[f32; 3]> = None;
            if c.ring && dist <= r && dist >= r - (r * 0.08).max(1.0) {
                paint = Some(bc);
            }
            let t = e.abs() / hw + n.abs() / hl;
            if t <= 1.0 {
                let dark_left = n >= 0.0;
                let left = e < 0.0;
                paint = Some(if t >= 1.0 - edge { bc } else if left == dark_left { c2 } else { c1 });
            }
            if let Some(p) = paint {
                img.set(px as usize, py as usize, [p[0], p[1], p[2], 1.0]);
            }
        }
    }
    let dot = (c.text_size * img.w.max(img.h) as f32 / 300.0).max(1.0);
    let tx = cx + sb * (r + 2.0);
    let ty = cy - cb * (r + 2.0);
    text::draw_label(&c.font, "N", tx, ty - 1.0, dot, true, &mut |x, y, a, halo| {
        blend(img, x, y, if halo { c1 } else { tc }, a);
    });
}

/// Mix a colour into one pixel by  (text edge smoothing).
fn blend(img: &mut Img, x: isize, y: isize, c: [f32; 3], a: f32) {
    if x < 0 || y < 0 || x >= img.w as isize || y >= img.h as isize {
        return;
    }
    let p = img.get(x as usize, y as usize);
    let na = p[3] + (1.0 - p[3]) * a;
    img.set(x as usize, y as usize, [p[0] + (c[0] - p[0]) * a, p[1] + (c[1] - p[1]) * a, p[2] + (c[2] - p[2]) * a, na]);
}

fn col(s: &str) -> [f32; 3] {
    lin3(parse_color(s).unwrap_or([0.0, 0.0, 0.0]))
}

pub fn auto_length_m(map_width_cells: usize, cell_size: f32) -> f32 {
    text::nice_length(map_width_cells as f32 * cell_size.abs() * 0.25)
}

/// Draw a 2D scale bar onto an image whose pixels are map cells of `cell_size` metres.
pub fn draw_2d(img: &mut Img, cell_size: f32, sb: &ScaleBar2D) {
    let cell = cell_size.abs().max(1e-6);
    let len_m = if sb.length > 0.0 { sb.length } else { auto_length_m(img.w, cell) };
    let bar = (len_m / cell).max(4.0);
    let thick = (bar * sb.thickness).max(2.0);
    let x0 = sb.x * img.w as f32;
    let ybot = (1.0 - sb.y) * img.h as f32;
    let ytop = ybot - thick;
    let segs = sb.segments.max(1);
    let c1 = col(&sb.color1);
    let c2 = col(&sb.color2);
    let tc = col(&sb.text_color);
    let bc = col(&sb.border_color);
    let (w, h) = (img.w as isize, img.h as isize);
    let set = |x: isize, y: isize, c: [f32; 3], img: &mut Img| {
        if x >= 0 && y >= 0 && x < w && y < h {
            img.set(x as usize, y as usize, [c[0], c[1], c[2], 1.0]);
        }
    };
    // alternating segments
    for px in (x0.floor() as isize)..=((x0 + bar).ceil() as isize) {
        let t = ((px as f32 - x0) / bar).clamp(0.0, 0.9999);
        let k = (t * segs as f32) as usize;
        let c = if k % 2 == 0 { c1 } else { c2 };
        for py in (ytop.floor() as isize)..=(ybot.ceil() as isize) {
            set(px, py, c, img);
        }
    }
    // border
    for px in (x0.floor() as isize)..=((x0 + bar).ceil() as isize) {
        set(px, ytop.floor() as isize, bc, img);
        set(px, ybot.ceil() as isize, bc, img);
    }
    for py in (ytop.floor() as isize)..=(ybot.ceil() as isize) {
        set(x0.floor() as isize, py, bc, img);
        set((x0 + bar).ceil() as isize, py, bc, img);
    }
    // ticks and labels at 0, half and full length
    let dot = (sb.text_size * img.h.max(img.w) as f32 / 300.0).max(1.0);
    let halo_c = {
        // a halo that contrasts with the text colour
        let l = tc[0] * 0.2126 + tc[1] * 0.7152 + tc[2] * 0.0722;
        if l > 0.4 {
            [0.0, 0.0, 0.0]
        } else {
            [1.0, 1.0, 1.0]
        }
    };
    for (i, frac) in [0.0f32, 0.5, 1.0].iter().enumerate() {
        let tx = x0 + bar * frac;
        for py in ((ytop - thick * 0.6).floor() as isize)..=(ytop.floor() as isize) {
            set(tx.round() as isize, py, bc, img);
        }
        let label = if i == 2 { text::length_label(len_m, &sb.unit) } else if i == 0 { "0".to_string() } else { half_label(len_m * 0.5, len_m, &sb.unit) };
        let by = ytop - thick * 0.6 - dot as f32;
        let halo = sb.halo;
        text::draw_label(&sb.font, &label, tx, by, dot, halo, &mut |x, y, a, is_halo| {
            blend(img, x, y, if is_halo { halo_c } else { tc }, a);
        });
    }
}

/// The middle label in the same unit as the end label, without the unit text.
fn half_label(half_m: f32, full_m: f32, unit: &str) -> String {
    let full = text::length_label(full_m, unit);
    let u = full.rsplit(' ').next().unwrap_or("m");
    let v = match u {
        "km" => half_m / 1000.0,
        "mi" => half_m / 1609.344,
        "ft" => half_m / 0.3048,
        _ => half_m,
    };
    text::fmt_num(v)
}
