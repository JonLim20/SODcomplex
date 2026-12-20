//! A tiny 5x7 bitmap font for scale bar labels, drawn straight into images so the text is part
//! of saved maps, snapshots and turntable frames.
use crate::threads::PLock;

fn glyph(c: char) -> Option<[u8; 7]> {
    let g: [u8; 7] = match c {
        '0' => [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
        '1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        '2' => [0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b11111],
        '3' => [0b11111, 0b00010, 0b00100, 0b00010, 0b00001, 0b10001, 0b01110],
        '4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        '5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        '6' => [0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110],
        '7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        '8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        '9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100],
        '.' => [0, 0, 0, 0, 0, 0b01100, 0b01100],
        ',' => [0, 0, 0, 0, 0b01100, 0b00100, 0b01000],
        '-' => [0, 0, 0, 0b11111, 0, 0, 0],
        'k' => [0b10000, 0b10000, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010],
        'm' => [0, 0, 0b11010, 0b10101, 0b10101, 0b10001, 0b10001],
        'i' => [0b00100, 0, 0b01100, 0b00100, 0b00100, 0b00100, 0b01110],
        'f' => [0b00110, 0b01001, 0b01000, 0b11100, 0b01000, 0b01000, 0b01000],
        't' => [0b01000, 0b01000, 0b11100, 0b01000, 0b01000, 0b01001, 0b00110],
        'e' => [0, 0, 0b01110, 0b10001, 0b11111, 0b10000, 0b01110],
        's' => [0, 0, 0b01111, 0b10000, 0b01110, 0b00001, 0b11110],
        'l' => [0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        'n' => [0, 0, 0b10110, 0b11001, 0b10001, 0b10001, 0b10001],
        'a' => [0, 0, 0b01110, 0b00001, 0b01111, 0b10001, 0b01111],
        'r' => [0, 0, 0b10110, 0b11001, 0b10000, 0b10000, 0b10000],
        'o' => [0, 0, 0b01110, 0b10001, 0b10001, 0b10001, 0b01110],
        'u' => [0, 0, 0b10001, 0b10001, 0b10001, 0b10011, 0b01101],
        'd' => [0b00001, 0b00001, 0b01101, 0b10011, 0b10001, 0b10001, 0b01111],
        'y' => [0, 0, 0b10001, 0b10001, 0b01111, 0b00001, 0b01110],
        'c' => [0, 0, 0b01110, 0b10000, 0b10000, 0b10001, 0b01110],
        'h' => [0b10000, 0b10000, 0b10110, 0b11001, 0b10001, 0b10001, 0b10001],
        'g' => [0, 0b01111, 0b10001, 0b10001, 0b01111, 0b00001, 0b01110],
        'p' => [0, 0, 0b11110, 0b10001, 0b11110, 0b10000, 0b10000],
        'v' => [0, 0, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100],
        'w' => [0, 0, 0b10001, 0b10001, 0b10101, 0b10101, 0b01010],
        'x' => [0, 0, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001],
        'b' => [0b10000, 0b10000, 0b10110, 0b11001, 0b10001, 0b10001, 0b11110],
        'N' => [0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001],
        ' ' => [0; 7],
        _ => return None,
    };
    Some(g)
}

/// Width in dots of a text (6 dots per character including the gap).
pub fn text_width(text: &str) -> usize {
    text.chars().count() * 6
}

/// Draw text with its centre-bottom at (cx, by), each font dot `dot` pixels square.
/// `put(x, y)` paints one pixel; a halo of `halo` dots can be painted first with `put_halo`.
pub fn draw(text: &str, cx: f32, by: f32, dot: usize, put: &mut dyn FnMut(isize, isize, bool)) {
    let dot = dot.max(1) as isize;
    let w = text_width(text) as isize * dot;
    let x0 = cx as isize - w / 2;
    let y0 = by as isize - 7 * dot;
    for pass in [true, false] {
        for (ci, ch) in text.chars().enumerate() {
            let Some(g) = glyph(ch).or_else(|| glyph(ch.to_ascii_lowercase())) else { continue };
            for (row, bits) in g.iter().enumerate() {
                for col in 0..5 {
                    if bits & (1 << (4 - col)) == 0 {
                        continue;
                    }
                    let px = x0 + (ci as isize * 6 + col) * dot;
                    let py = y0 + row as isize * dot;
                    if pass {
                        // halo: one dot around each lit dot
                        for dy in -dot..2 * dot {
                            for dx in -dot..2 * dot {
                                put(px + dx, py + dy, true);
                            }
                        }
                    } else {
                        for dy in 0..dot {
                            for dx in 0..dot {
                                put(px + dx, py + dy, false);
                            }
                        }
                    }
                }
            }
        }
    }
}

// ----------------------------------------------------------------- TrueType fonts

/// Label fonts: the built-in pixel font plus five common fonts, read from the computer's font
/// folder (Windows, macOS or Linux equivalents). A missing font falls back to egui's own sans font.
pub const FONT_CHOICES: &[(&str, &[&str])] = &[
    ("Pixel", &[]),
    (
        "Arial",
        &["C:/Windows/Fonts/arial.ttf", "/System/Library/Fonts/Supplemental/Arial.ttf", "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf"],
    ),
    (
        "Verdana",
        &["C:/Windows/Fonts/verdana.ttf", "/System/Library/Fonts/Supplemental/Verdana.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"],
    ),
    ("Calibri", &["C:/Windows/Fonts/calibri.ttf", "/usr/share/fonts/truetype/crosextra/Carlito-Regular.ttf"]),
    (
        "Times New Roman",
        &["C:/Windows/Fonts/times.ttf", "/System/Library/Fonts/Supplemental/Times New Roman.ttf", "/usr/share/fonts/truetype/liberation/LiberationSerif-Regular.ttf"],
    ),
    (
        "Georgia",
        &["C:/Windows/Fonts/georgia.ttf", "/System/Library/Fonts/Supplemental/Georgia.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSerif.ttf"],
    ),
];

/// Bold, italic and bold italic files for each font choice, in the same order of computers as
/// FONT_CHOICES (Windows, macOS, Linux). When none is found the regular font is thickened or
/// slanted instead, so the choice always shows.
const FONT_VARIANTS: &[(&str, [&[&str]; 3])] = &[
    (
        "Arial",
        [
            &["C:/Windows/Fonts/arialbd.ttf", "/System/Library/Fonts/Supplemental/Arial Bold.ttf", "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf"],
            &["C:/Windows/Fonts/ariali.ttf", "/System/Library/Fonts/Supplemental/Arial Italic.ttf", "/usr/share/fonts/truetype/liberation/LiberationSans-Italic.ttf"],
            &["C:/Windows/Fonts/arialbi.ttf", "/System/Library/Fonts/Supplemental/Arial Bold Italic.ttf", "/usr/share/fonts/truetype/liberation/LiberationSans-BoldItalic.ttf"],
        ],
    ),
    (
        "Verdana",
        [
            &["C:/Windows/Fonts/verdanab.ttf", "/System/Library/Fonts/Supplemental/Verdana Bold.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf"],
            &["C:/Windows/Fonts/verdanai.ttf", "/System/Library/Fonts/Supplemental/Verdana Italic.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSans-Oblique.ttf"],
            &["C:/Windows/Fonts/verdanaz.ttf", "/System/Library/Fonts/Supplemental/Verdana Bold Italic.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSans-BoldOblique.ttf"],
        ],
    ),
    (
        "Calibri",
        [
            &["C:/Windows/Fonts/calibrib.ttf", "/usr/share/fonts/truetype/crosextra/Carlito-Bold.ttf"],
            &["C:/Windows/Fonts/calibrii.ttf", "/usr/share/fonts/truetype/crosextra/Carlito-Italic.ttf"],
            &["C:/Windows/Fonts/calibriz.ttf", "/usr/share/fonts/truetype/crosextra/Carlito-BoldItalic.ttf"],
        ],
    ),
    (
        "Times New Roman",
        [
            &["C:/Windows/Fonts/timesbd.ttf", "/System/Library/Fonts/Supplemental/Times New Roman Bold.ttf", "/usr/share/fonts/truetype/liberation/LiberationSerif-Bold.ttf"],
            &["C:/Windows/Fonts/timesi.ttf", "/System/Library/Fonts/Supplemental/Times New Roman Italic.ttf", "/usr/share/fonts/truetype/liberation/LiberationSerif-Italic.ttf"],
            &["C:/Windows/Fonts/timesbi.ttf", "/System/Library/Fonts/Supplemental/Times New Roman Bold Italic.ttf", "/usr/share/fonts/truetype/liberation/LiberationSerif-BoldItalic.ttf"],
        ],
    ),
    (
        "Georgia",
        [
            &["C:/Windows/Fonts/georgiab.ttf", "/System/Library/Fonts/Supplemental/Georgia Bold.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSerif-Bold.ttf"],
            &["C:/Windows/Fonts/georgiai.ttf", "/System/Library/Fonts/Supplemental/Georgia Italic.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSerif-Italic.ttf"],
            &["C:/Windows/Fonts/georgiaz.ttf", "/System/Library/Fonts/Supplemental/Georgia Bold Italic.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSerif-BoldItalic.ttf"],
        ],
    ),
];

/// Bold and italic for label text.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TextStyle {
    pub bold: bool,
    pub italic: bool,
}

impl TextStyle {
    pub fn new(bold: bool, italic: bool) -> Self {
        TextStyle { bold, italic }
    }
    /// rayshader's fonttype: "standard", "bold", "italic" or "bolditalic"
    pub fn fonttype(&self) -> &'static str {
        match (self.bold, self.italic) {
            (false, false) => "standard",
            (true, false) => "bold",
            (false, true) => "italic",
            (true, true) => "bolditalic",
        }
    }
    pub fn from_fonttype(s: &str) -> Option<Self> {
        let s = s.trim().to_ascii_lowercase().replace(['-', '_', ' '], "");
        Some(match s.as_str() {
            "standard" | "plain" | "normal" | "regular" | "" => TextStyle::new(false, false),
            "bold" => TextStyle::new(true, false),
            "italic" | "oblique" => TextStyle::new(false, true),
            "bolditalic" | "italicbold" => TextStyle::new(true, true),
            _ => return None,
        })
    }
}

/// How far italic text leans: sideways pixels per pixel of height.
const SLANT: f32 = 0.21;

fn font_cache() -> &'static std::sync::Mutex<std::collections::HashMap<String, Option<ab_glyph::FontArc>>> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, Option<ab_glyph::FontArc>>>> = std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

fn load_first(paths: &[&str]) -> Option<ab_glyph::FontArc> {
    for p in paths {
        if let Ok(bytes) = crate::vfs::read(p) {
            if let Ok(f) = ab_glyph::FontArc::try_from_vec(bytes) {
                return Some(f);
            }
        }
    }
    None
}

/// The TrueType font for a choice, or None for the pixel font.
pub fn font(name: &str) -> Option<ab_glyph::FontArc> {
    if name == "Pixel" || name.is_empty() {
        return None;
    }
    let mut cache = font_cache().plock();
    if let Some(f) = cache.get(name) {
        return f.clone();
    }
    let paths: &[&str] = FONT_CHOICES.iter().find(|(n, _)| *n == name).map(|(_, p)| *p).unwrap_or(&[]);
    let mut found = load_first(paths);
    if found.is_none() {
        // egui's built-in sans font as a fallback
        let defs = eframe::egui::FontDefinitions::default();
        if let Some(fd) = defs.font_data.get("Ubuntu-Light") {
            found = ab_glyph::FontArc::try_from_vec(fd.font.to_vec()).ok();
        }
    }
    cache.insert(name.to_string(), found.clone());
    found
}

/// The computer's own bold / italic / bold italic file for a font choice, if it has one.
fn variant(name: &str, which: usize) -> Option<ab_glyph::FontArc> {
    let key = format!("{name}\u{1}{which}");
    {
        let cache = font_cache().plock();
        if let Some(f) = cache.get(&key) {
            return f.clone();
        }
    }
    let found = FONT_VARIANTS.iter().find(|(n, _)| *n == name).and_then(|(_, v)| load_first(v[which]));
    font_cache().plock().insert(key, found.clone());
    found
}

/// The font to draw a style with, and whether it still has to be thickened (bold) or slanted
/// (italic) by hand because the computer has no such file.
fn styled_font(name: &str, style: TextStyle) -> Option<(ab_glyph::FontArc, bool, bool)> {
    let regular = font(name)?;
    Some(match (style.bold, style.italic) {
        (false, false) => (regular, false, false),
        (true, false) => variant(name, 0).map(|f| (f, false, false)).unwrap_or((regular, true, false)),
        (false, true) => variant(name, 1).map(|f| (f, false, false)).unwrap_or((regular, false, true)),
        (true, true) => variant(name, 2)
            .map(|f| (f, false, false))
            .or_else(|| variant(name, 0).map(|f| (f, false, true)))
            .or_else(|| variant(name, 1).map(|f| (f, true, false)))
            .unwrap_or((regular, true, true)),
    })
}

/// Draw a label in a chosen font. `dot` is the size in pixel-font dots (text height = 7 dots).
/// `put(x, y, coverage, halo)` paints one pixel; halo pixels come first when `halo` is true.
pub fn draw_label(font_name: &str, text: &str, cx: f32, by: f32, dot: f32, halo: bool, put: &mut dyn FnMut(isize, isize, f32, bool)) {
    draw_label_styled(font_name, text, cx, by, dot, halo, TextStyle::default(), put)
}

/// draw_label in bold and/or italic.
pub fn draw_label_styled(font_name: &str, text: &str, cx: f32, by: f32, dot: f32, halo: bool, style: TextStyle, put: &mut dyn FnMut(isize, isize, f32, bool)) {
    use ab_glyph::{Font, ScaleFont};
    let Some((f, fake_bold, fake_italic)) = styled_font(font_name, style) else {
        draw_pixel_styled(text, cx, by, dot.round().max(1.0) as usize, halo, style, put);
        return;
    };
    let px = (dot * 7.0 * 1.45).max(6.0);
    let sf = f.as_scaled(ab_glyph::PxScale::from(px));
    // lay out
    let mut glyphs = Vec::new();
    let mut x = 0.0f32;
    let mut prev: Option<ab_glyph::GlyphId> = None;
    for ch in text.chars() {
        let id = sf.glyph_id(ch);
        if let Some(p) = prev {
            x += sf.kern(p, id);
        }
        glyphs.push((id, x));
        x += sf.h_advance(id);
        prev = Some(id);
    }
    let embolden = if fake_bold { bold_extra(px) } else { 0.0 };
    let x0 = cx - (x + embolden) / 2.0;
    let baseline = by + sf.descent();
    let hr = (px / 14.0).max(1.0);
    let halo_offsets: Vec<(f32, f32)> = if halo {
        (0..8)
            .map(|i| {
                let a = i as f32 * std::f32::consts::FRAC_PI_4;
                (a.cos() * hr, a.sin() * hr)
            })
            .collect()
    } else {
        Vec::new()
    };
    if !fake_bold && !fake_italic {
        let mut passes: Vec<(f32, f32, bool)> = halo_offsets.iter().map(|&(ox, oy)| (ox, oy, true)).collect();
        passes.push((0.0, 0.0, false));
        for (ox, oy, is_halo) in passes {
            for (id, gx) in &glyphs {
                let g = id.with_scale_and_position(ab_glyph::PxScale::from(px), ab_glyph::point(x0 + gx + ox, baseline + oy));
                if let Some(o) = f.outline_glyph(g) {
                    let b = o.px_bounds();
                    o.draw(|qx, qy, c| {
                        if c > 0.01 {
                            put(b.min.x as isize + qx as isize, b.min.y as isize + qy as isize, c.min(1.0), is_halo);
                        }
                    });
                }
            }
        }
        return;
    }
    // thickened and/or slanted by hand: the letters' coverage is gathered first (the strongest
    // of the overlapping strokes), then painted halo first, like the plain path
    let slant = if fake_italic { SLANT } else { 0.0 };
    let pad = (hr + 3.0).ceil() as isize;
    let left = (x0 - px * 0.3 - slant * px).floor() as isize - pad;
    let right = (x0 + x + embolden + px * 0.3 + slant * px).ceil() as isize + pad;
    let top = (baseline - px * 1.3).floor() as isize - pad;
    let bottom = (baseline + px * 0.6).ceil() as isize + pad;
    let (bw, bh) = ((right - left).max(1) as usize, (bottom - top).max(1) as usize);
    let mut cov = vec![0.0f32; bw * bh];
    // strokes laid side by side, at most 0.6 px apart, to thicken the letters
    let steps = if embolden > 0.0 { (embolden / 0.6).ceil().max(1.0) as usize } else { 0 };
    for s in 0..=steps {
        let dx = if steps == 0 { 0.0 } else { embolden * s as f32 / steps as f32 };
        for (id, gx) in &glyphs {
            let g = id.with_scale_and_position(ab_glyph::PxScale::from(px), ab_glyph::point(x0 + gx + dx, baseline));
            if let Some(o) = f.outline_glyph(g) {
                let b = o.px_bounds();
                o.draw(|qx, qy, c| {
                    if c <= 0.01 {
                        return;
                    }
                    let (cx, cy) = (b.min.x as isize + qx as isize - left, b.min.y as isize + qy as isize - top);
                    if cx < 0 || cy < 0 || cx >= bw as isize || cy >= bh as isize {
                        return;
                    }
                    let k = cy as usize * bw + cx as usize;
                    cov[k] = cov[k].max(c.min(1.0));
                });
            }
        }
    }
    if slant > 0.0 {
        // lean each row by its height above the middle of the letters (shared between two pixels)
        for cy in 0..bh {
            let sh = (baseline - (top + cy as isize) as f32 - 0.5 - px * 0.35) * slant;
            let (whole, fr) = (sh.floor() as isize, sh - sh.floor());
            let row: Vec<f32> = cov[cy * bw..(cy + 1) * bw].to_vec();
            for cx in 0..bw as isize {
                let at = |i: isize| if i >= 0 && i < bw as isize { row[i as usize] } else { 0.0 };
                cov[cy * bw + cx as usize] = (at(cx - whole) * (1.0 - fr) + at(cx - whole - 1) * fr).min(1.0);
            }
        }
    }
    let paint = |ox: f32, oy: f32, is_halo: bool, put: &mut dyn FnMut(isize, isize, f32, bool)| {
        let (dx, dy) = (ox.round() as isize, oy.round() as isize);
        for cy in 0..bh {
            for cx in 0..bw {
                let c = cov[cy * bw + cx];
                if c > 0.01 {
                    put(left + cx as isize + dx, top + cy as isize + dy, c, is_halo);
                }
            }
        }
    };
    for &(ox, oy) in &halo_offsets {
        paint(ox, oy, true, put);
    }
    paint(0.0, 0.0, false, put);
}

/// How much wider hand-thickened bold letters get, in pixels.
fn bold_extra(px: f32) -> f32 {
    (px / 22.0).max(0.8)
}

/// The pixel font in bold (drawn twice, a little apart) and/or italic (each row shifted).
fn draw_pixel_styled(text: &str, cx: f32, by: f32, dot: usize, halo: bool, style: TextStyle, put: &mut dyn FnMut(isize, isize, f32, bool)) {
    if style == TextStyle::default() {
        draw(text, cx, by, dot, &mut |x, y, h| {
            if !h || halo {
                put(x, y, 1.0, h)
            }
        });
        return;
    }
    let shift = if style.bold { (dot as f32 * 0.5).round().max(1.0) as isize } else { 0 };
    let slant = if style.italic { SLANT * 0.8 } else { 0.0 };
    let mut halo_px = std::collections::BTreeSet::new();
    let mut text_px = std::collections::BTreeSet::new();
    for s in 0..=shift.min(1) {
        let off = s * shift;
        draw(text, cx - shift as f32 / 2.0 + off as f32, by, dot, &mut |x, y, h| {
            let xx = x + ((by - y as f32) * slant).round() as isize;
            if h {
                halo_px.insert((y, xx));
            } else {
                text_px.insert((y, xx));
            }
        });
    }
    if halo {
        for &(y, x) in &halo_px {
            put(x, y, 1.0, true);
        }
    }
    for &(y, x) in &text_px {
        put(x, y, 1.0, false);
    }
}

/// Width in pixels of a label drawn with draw_label.
pub fn label_width(font_name: &str, text: &str, dot: f32) -> f32 {
    label_width_styled(font_name, text, dot, TextStyle::default())
}

/// Width in pixels of a label drawn with draw_label_styled.
pub fn label_width_styled(font_name: &str, text: &str, dot: f32, style: TextStyle) -> f32 {
    use ab_glyph::{Font, ScaleFont};
    match styled_font(font_name, style) {
        None => {
            let d = dot.round().max(1.0);
            text_width(text) as f32 * d + if style.bold { (d * 0.5).round().max(1.0) } else { 0.0 }
        }
        Some((f, fake_bold, _)) => {
            let px = (dot * 7.0 * 1.45).max(6.0);
            let sf = f.as_scaled(ab_glyph::PxScale::from(px));
            text.chars().map(|c| sf.h_advance(sf.glyph_id(c))).sum::<f32>() + if fake_bold { bold_extra(px) } else { 0.0 }
        }
    }
}

/// A readable length label, e.g. "500 m", "2.5 km", "3 mi".
pub fn length_label(metres: f32, unit: &str) -> String {
    let (v, u) = match unit {
        "km" => (metres / 1000.0, "km"),
        "mi" => (metres / 1609.344, "mi"),
        "ft" => (metres / 0.3048, "ft"),
        "m" => (metres, "m"),
        _ => {
            if metres >= 1000.0 {
                (metres / 1000.0, "km")
            } else {
                (metres, "m")
            }
        }
    };
    format!("{} {}", fmt_num(v), u)
}

pub fn fmt_num(v: f32) -> String {
    let r = (v * 10.0).round() / 10.0;
    if (r - r.round()).abs() < 1e-4 {
        format!("{}", r.round() as i64)
    } else {
        format!("{:.1}", r)
    }
}

/// A "nice" round length (1, 2 or 5 × 10^n) close to `target`.
pub fn nice_length(target: f32) -> f32 {
    if target <= 0.0 {
        return 1.0;
    }
    let p = 10f32.powf(target.log10().floor());
    let m = target / p;
    let k = if m < 1.5 {
        1.0
    } else if m < 3.5 {
        2.0
    } else if m < 7.5 {
        5.0
    } else {
        10.0
    };
    k * p
}

#[cfg(test)]
mod style_tests {
    use super::*;

    #[test]
    fn fonttype_names_round_trip() {
        for (b, i) in [(false, false), (true, false), (false, true), (true, true)] {
            let t = TextStyle::new(b, i);
            assert_eq!(TextStyle::from_fonttype(t.fonttype()), Some(t));
        }
        assert_eq!(TextStyle::from_fonttype("Bold Italic"), Some(TextStyle::new(true, true)));
        assert_eq!(TextStyle::from_fonttype("heavy"), None);
    }

    #[test]
    fn bold_labels_are_wider_and_darker() {
        let bold = TextStyle::new(true, false);
        for font in ["Pixel", "Arial"] {
            assert!(label_width_styled(font, "Summit", 3.0, bold) > label_width(font, "Summit", 3.0), "{font}");
            let ink = |s: TextStyle| {
                let mut sum = 0.0;
                draw_label_styled(font, "Summit", 100.0, 60.0, 3.0, false, s, &mut |_, _, a, _| sum += a);
                sum
            };
            assert!(ink(bold) > ink(TextStyle::default()) * 1.1, "{font}: bold should put down more ink");
            assert!(ink(TextStyle::new(false, true)) > 0.0);
        }
    }

    #[test]
    #[ignore]
    fn write_style_sample() {
        // cargo test write_style_sample -- --ignored: target/label_styles.png (NoSuchFont falls back to the built-in font and is thickened
        // and slanted by hand where the computer lacks its bold and italic files)
        let mut img = crate::grid::Img::new(520, 260, [1.0, 1.0, 1.0, 1.0]);
        let mut y = 40.0;
        for font in ["Arial", "NoSuchFont", "Pixel"] {
            for (k, (b, i)) in [(false, false), (true, false), (false, true), (true, true)].into_iter().enumerate() {
                draw_label_styled(font, "Peak", 70.0 + k as f32 * 120.0, y, 4.0, true, TextStyle::new(b, i), &mut |x, yy, a, h| {
                    if x >= 0 && yy >= 0 && (x as usize) < img.w && (yy as usize) < img.h {
                        let c = if h { 0.85 } else { 0.0 };
                        let p = img.get(x as usize, yy as usize);
                        let v = p[0] + (c - p[0]) * a;
                        img.set(x as usize, yy as usize, [v, v, v, 1.0]);
                    }
                });
            }
            y += 80.0;
        }
        crate::export::save_png(&img, std::path::Path::new("target/label_styles.png")).unwrap();
    }
}
