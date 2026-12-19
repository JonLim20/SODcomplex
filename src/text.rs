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

fn font_cache() -> &'static std::sync::Mutex<std::collections::HashMap<String, Option<ab_glyph::FontArc>>> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, Option<ab_glyph::FontArc>>>> = std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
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
    let mut found = None;
    for p in paths {
        if let Ok(bytes) = crate::vfs::read(p) {
            if let Ok(f) = ab_glyph::FontArc::try_from_vec(bytes) {
                found = Some(f);
                break;
            }
        }
    }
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

/// Draw a label in a chosen font. `dot` is the size in pixel-font dots (text height = 7 dots).
/// `put(x, y, coverage, halo)` paints one pixel; halo pixels come first when `halo` is true.
pub fn draw_label(font_name: &str, text: &str, cx: f32, by: f32, dot: f32, halo: bool, put: &mut dyn FnMut(isize, isize, f32, bool)) {
    use ab_glyph::{Font, ScaleFont};
    let Some(f) = font(font_name) else {
        draw(text, cx, by, dot.round().max(1.0) as usize, &mut |x, y, h| {
            if !h || halo {
                put(x, y, 1.0, h)
            }
        });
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
    let x0 = cx - x / 2.0;
    let baseline = by + sf.descent();
    let hr = (px / 14.0).max(1.0);
    let passes: Vec<(f32, f32, bool)> = if halo {
        let mut v: Vec<(f32, f32, bool)> = (0..8)
            .map(|i| {
                let a = i as f32 * std::f32::consts::FRAC_PI_4;
                (a.cos() * hr, a.sin() * hr, true)
            })
            .collect();
        v.push((0.0, 0.0, false));
        v
    } else {
        vec![(0.0, 0.0, false)]
    };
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
}

/// Width in pixels of a label drawn with draw_label.
pub fn label_width(font_name: &str, text: &str, dot: f32) -> f32 {
    use ab_glyph::{Font, ScaleFont};
    match font(font_name) {
        None => text_width(text) as f32 * dot.round().max(1.0),
        Some(f) => {
            let sf = f.as_scaled(ab_glyph::PxScale::from((dot * 7.0 * 1.45).max(6.0)));
            text.chars().map(|c| sf.h_advance(sf.glyph_id(c))).sum()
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
