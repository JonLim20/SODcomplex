//! The Auto Generate Scene view: a short form about the person's data and the look they want,
//! an info packet made from it for any LLM (a chatbot of their choice, or one on their own
//! computer), and a box for the LLM's answer, which is checked before it runs.
//!
//! SODcomplex never talks to an LLM itself: the person carries the packet over and the answer
//! back, so it works with any of them, needs no accounts or keys, and sends nothing anywhere.

use super::{JApp, Tab};
use crate::script::Issue;
use eframe::egui::{self, Color32, RichText};
use std::path::{Path, PathBuf};

/// The soft violet of the Auto Generate Scene button.
pub const AUTO_VIOLET: Color32 = Color32::from_rgb(208, 196, 245);
const AUTO_INK: Color32 = Color32::from_rgb(55, 30, 110);

const STYLES: &[&str] = &[
    "Let the LLM choose",
    "Natural and realistic",
    "Classic shaded relief map",
    "Soft and painterly",
    "Bold and dramatic",
    "Clean and modern",
    "Old-fashioned (vintage) map",
];
const LIGHTS: &[&str] = &[
    "Let the LLM choose",
    "Morning sun",
    "Midday sun",
    "Late afternoon (golden hour)",
    "Low winter sun, long shadows",
    "Overcast, soft light",
];
const CAMERAS: &[&str] = &[
    "Let the LLM choose",
    "Overview at a gentle angle",
    "Low, dramatic angle",
    "Straight down (like a map)",
    "Along the main valley or ridge",
];
const COLOURINGS: &[&str] = &[
    "Let the LLM choose",
    "From my colour raster (e.g. satellite imagery)",
    "Generated terrain colours (colour layers)",
    "Both: raster colours with generated layers on top",
    "Colour by height (a palette)",
];

/// Things the scene can have, with their tooltips: (name in the packet, tickbox text, tooltip).
const EXTRAS: &[(&str, &str, &str)] = &[
    ("water (lakes, rivers or sea)", "Water", "Ask for lakes, rivers or the sea, with SODcomplex's water shader (waves, glints, reflections). Untick to ask for no water"),
    ("clouds", "Clouds", "Ask for floating 3D cloud layers above the land. Untick to ask for a clear sky"),
    ("forests and trees (scattered 3D trees)", "Forests and trees", "Ask for 3D trees spread over the land where they would grow (scatter_objects). Untick for bare land"),
    ("snow on the high ground", "Snow on high ground", "Ask for snow on the peaks and high slopes (a white colour layer above a height). Untick for no snow"),
    ("extra terrain detail (erosion, rock texture)", "Extra terrain detail", "Ask for SODcomplex's terrain filters (erosion, talus, ridges...) to add natural detail to smooth elevation data"),
    ("labels and points from my vector files", "Labels from my vector files", "Ask for floating 3D labels and points made from your vector files (for example town or peak names). Needs vector files in step 1"),
    ("labels for the main peaks, lakes and places it knows of here (render_label)", "Labels for known places", "Ask the LLM to label the main summits, lakes, valleys or towns it knows of at this place, using the elevation picture to put them in the right spots. Best for well-known places; check the names it gives"),
    ("a key (legend)", "Key (legend)", "Ask for a key that explains the colours, the heights and the symbols"),
    ("a scale bar", "Scale bar", "Ask for a scale bar beside the 3D model, in the unit chosen under Scale bar unit"),
    ("a north arrow", "North arrow", "Ask for a north arrow (compass) beside the 3D model"),
    ("a saved picture at the end (render_snapshot)", "Save a picture at the end", "Ask the LLM to end its code with render_snapshot(), so building the scene also saves a PNG picture of it"),
];
/// The extras ticked at first.
const EXTRAS_ON: [bool; 11] = [true, false, true, false, false, false, false, false, false, false, true];

/// How tall the land should look.
const HEIGHTS: &[&str] = &[
    "Let the LLM choose",
    "True proportions (1x)",
    "A little taller (1.5x)",
    "Twice as tall (2x)",
    "Three times as tall (3x)",
    "Very exaggerated (5x)",
];
const UNITS: &[&str] = &["Kilometres", "Miles", "Metres", "Let the LLM choose"];

/// File name of the packet's prompt, and of its pictures.
const PROMPT_FILE: &str = "sod_scene_prompt.md";
const ELEV_PIC: &str = "sod_scene_elevation.png";
const MAP_PIC: &str = "sod_scene_current_colours.png";
const RASTER_PIC: &str = "sod_scene_colour_raster.png";
/// how many reference photos go in a packet (most chatbots take only a few pictures at once)
const MAX_PHOTOS: usize = 6;

/// A worked example of a scene on downloaded data, for the packet (checked in the tests).
const EXAMPLE_RASTER: &str = r##"# Example 2: downloaded elevation coloured by a satellite picture, with trees, labels and clouds
# (30 m elevation data; zscale = 30 / 1.5, so the land is 1.5 times taller than true)
use_heightmap("C:/maps/sod_15km_57.07N_3.67W_dem_30m.tif", detail = 1)
hm = heightmap

# Layers in the panel: the town names and the satellite picture
add_vector_layer("C:/maps/towns.geojson", color = "#b03020", label_field = "name", point_mode = "3d", label_mode = "3d", label_height = 300)
add_raster_layer("C:/maps/sod_15km_57.07N_3.67W_s2_2024.tif", blend_mode = "normal", alphalayer = 1, color_stretch = "percent", stretch_percent = c(2, 98), before_shadows = TRUE)

# A pine forest on the lower, gentler slopes
scatter_objects(kind = "pine", density = 400, size = 16, size_variance = 0.3, clumping = 0.6, seed = 3,
  max_altitude = 700, max_altitude_fuzzy = 80, max_slope = 30, max_slope_fuzzy = 8, color = "#2f4a25", color2 = "#51673a", clear = TRUE)

# The surface colour: the satellite picture, then shadows from a late afternoon sun in the west
map = hm |>
  sphere_shade(texture = "imhof1", sunangle = 260) |>
  add_overlay(generate_raster_overlay("C:/maps/sod_15km_57.07N_3.67W_s2_2024.tif", heightmap = hm, color_stretch = "percent", stretch_percent = c(2, 98)), alphalayer = 1, blend_mode = "normal") |>
  add_shadow(ray_shade(hm, sunaltitude = 22, sunangle = 260, zscale = 20), 0.45) |>
  add_shadow(ambient_shade(hm, zscale = 20, strength = 2.5), 0.6)
plot_map(map)

plot_3d(map, hm, zscale = 20, solid = TRUE, solidcolor = "#4a3a28", shadow = TRUE, shadow_darkness = 0.5,
  theta = 200, phi = 28, zoom = 0.6, fov = 40, background = "#eef2f6")
render_clouds(hm, zscale = 20, start_altitude = 1500, end_altitude = 1700, cloud_cover = 0.35, taper = 0.5, silver_lining = 0.5, sun_altitude = 22, sun_angle = 260)
render_snapshot("my_scene.png")
"##;

/// The Auto Generate Scene view's state.
pub struct AutoScene {
    /// the form has been filled from the open project once
    filled: bool,
    raster: String,
    vectors: Vec<String>,
    models: Vec<String>,
    photos_dir: String,
    photos: Vec<String>,
    colouring: usize,
    style: usize,
    light: usize,
    camera: usize,
    height: usize,
    unit: usize,
    extras: Vec<bool>,
    describe: String,
    /// the info packet, once made
    packet: String,
    /// a note about the last packet action (text, is it a problem)
    note: (String, bool),
    reply: String,
    /// the code picked out of the reply, what was done to it, and what the check found
    checked_for: String,
    code: String,
    code_note: String,
    issues: Vec<Issue>,
    /// the project as it was before the last Build, and where that run's messages start
    before: Option<String>,
    run_from: usize,
}

impl Default for AutoScene {
    fn default() -> Self {
        AutoScene {
            filled: false,
            raster: String::new(),
            vectors: Vec::new(),
            models: Vec::new(),
            photos_dir: String::new(),
            photos: Vec::new(),
            colouring: 0,
            style: 1,
            light: 0,
            camera: 1,
            height: 0,
            unit: 0,
            extras: EXTRAS_ON.to_vec(),
            describe: String::new(),
            packet: String::new(),
            note: (String::new(), false),
            reply: String::new(),
            checked_for: String::new(),
            code: String::new(),
            code_note: String::new(),
            issues: Vec::new(),
            before: None,
            run_from: 0,
        }
    }
}

/// Pick the code out of an LLM's reply: the longest ``` block (or the whole reply when it has
/// none), with typographic quotes made plain and R-only lines (library(...)) turned into notes.
/// Returns the code and a note on what was done.
pub fn extract_code(reply: &str) -> (String, String) {
    let reply = reply.replace(['\u{201c}', '\u{201d}', '\u{201e}'], "\"").replace(['\u{2018}', '\u{2019}'], "'").replace('\r', "");
    let mut blocks: Vec<String> = Vec::new();
    let mut cur: Option<String> = None;
    for line in reply.lines() {
        if line.trim_start().starts_with("```") {
            match cur.take() {
                Some(b) => blocks.push(b),
                None => cur = Some(String::new()),
            }
        } else if let Some(b) = cur.as_mut() {
            b.push_str(line);
            b.push('\n');
        }
    }
    // a reply cut off before its closing ```
    if let Some(b) = cur {
        blocks.push(b);
    }
    let n = blocks.len();
    let (mut code, mut note) = match blocks.into_iter().max_by_key(|b| b.len()) {
        Some(b) if n > 1 => (b, format!("Took the longest of the {n} code blocks in the reply")),
        Some(b) => (b, "Took the code block from the reply".to_string()),
        None => (reply.trim().to_string() + "\n", "No ``` code block found: using the whole reply as code".to_string()),
    };
    let mut dropped = 0;
    code = code
        .lines()
        .map(|l| {
            let t = l.trim_start();
            if ["library(", "require(", "requireNamespace(", "rgl::", "options("].iter().any(|p| t.starts_with(p)) {
                dropped += 1;
                format!("# (R only, not needed in SODcomplex) {t}")
            } else {
                l.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    if dropped > 0 {
        note += &format!("; turned {dropped} R-only line{} (library...) into notes", if dropped == 1 { "" } else { "s" });
    }
    (code, note)
}

fn is_photo(p: &Path) -> bool {
    matches!(p.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref(), Some("jpg" | "jpeg" | "png" | "webp" | "gif" | "bmp" | "tif" | "tiff"))
}

fn file_name(p: &str) -> String {
    Path::new(p).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| p.to_string())
}

/// A file list in the form: each file with a remove button.
fn file_list(ui: &mut egui::Ui, files: &mut Vec<String>, what: &str) {
    let mut remove = None;
    for (i, f) in files.iter().enumerate() {
        ui.horizontal(|ui| {
            if ui.small_button("✖").on_hover_text(format!("Leave this {what} out of the packet (the file itself is not touched)")).clicked() {
                remove = Some(i);
            }
            ui.label(RichText::new(file_name(f)).monospace().size(12.0)).on_hover_text(f.as_str());
        });
    }
    if let Some(i) = remove {
        files.remove(i);
    }
}

/// A hypsometric colour for a height share (0 low .. 1 high), as sRGB 0-1.
fn height_colour(t: f32) -> [f32; 3] {
    const STOPS: [(f32, [f32; 3]); 5] = [
        (0.0, [0.27, 0.45, 0.30]),
        (0.3, [0.55, 0.65, 0.38]),
        (0.6, [0.78, 0.70, 0.50]),
        (0.85, [0.66, 0.55, 0.45]),
        (1.0, [0.97, 0.97, 0.97]),
    ];
    let t = t.clamp(0.0, 1.0);
    for w in STOPS.windows(2) {
        let ((a, ca), (b, cb)) = (w[0], w[1]);
        if t <= b {
            let k = (t - a) / (b - a).max(1e-6);
            return [ca[0] + (cb[0] - ca[0]) * k, ca[1] + (cb[1] - ca[1]) * k, ca[2] + (cb[2] - ca[2]) * k];
        }
    }
    STOPS[4].1
}

/// The elevation preview: height colours with hill shading, north up, grid lines every tenth
/// labelled 0.1 to 0.9 across (from the west edge) and down (from the north edge), the
/// positions add_object uses. Returns (width, height, RGBA bytes).
pub fn elevation_preview(hm: &crate::grid::Grid, max_side: usize) -> (usize, usize, Vec<u8>) {
    let s = (max_side as f32 / hm.w.max(hm.h) as f32).min(4.0);
    let (w, h) = (((hm.w as f32 * s).round() as usize).max(2), ((hm.h as f32 * s).round() as usize).max(2));
    let g = hm.filled().resized(w, h);
    let (lo, hi) = g.min_max();
    let span = (hi - lo).max(1e-6);
    let mut px = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let v = g.get(x, y);
            // light from the north-west, slopes in picture pixels (exaggerated to read well)
            let dx = (g.get((x + 1).min(w - 1), y) - g.get(x.saturating_sub(1), y)) / span * w as f32 * 0.6;
            let dy = (g.get(x, (y + 1).min(h - 1)) - g.get(x, y.saturating_sub(1))) / span * h as f32 * 0.6;
            let n = (dx * dx + dy * dy + 1.0).sqrt();
            let shade = ((-dx * -0.6 + -dy * -0.6 + 0.55) / n).clamp(0.0, 1.0) * 0.55 + 0.5;
            let c = height_colour((v - lo) / span);
            let i = (y * w + x) * 4;
            for k in 0..3 {
                px[i + k] = ((c[k] * shade).clamp(0.0, 1.0) * 255.0) as u8;
            }
            px[i + 3] = 255;
        }
    }
    // grid lines every tenth
    let blend = |px: &mut Vec<u8>, x: isize, y: isize, c: [u8; 3], a: f32| {
        if x < 0 || y < 0 || x >= w as isize || y >= h as isize {
            return;
        }
        let i = (y as usize * w + x as usize) * 4;
        for k in 0..3 {
            px[i + k] = (px[i + k] as f32 * (1.0 - a) + c[k] as f32 * a) as u8;
        }
    };
    for t in 1..10 {
        let gx = (w as f32 * t as f32 / 10.0) as isize;
        let gy = (h as f32 * t as f32 / 10.0) as isize;
        for y in 0..h as isize {
            blend(&mut px, gx, y, [255, 255, 255], 0.55);
        }
        for x in 0..w as isize {
            blend(&mut px, x, gy, [255, 255, 255], 0.55);
        }
    }
    // labels: across the top (x) and down the left side (y), and N in the top right corner
    let dot = if w.max(h) >= 500 { 2 } else { 1 };
    let label = |px: &mut Vec<u8>, text: &str, cx: f32, by: f32| {
        crate::text::draw(text, cx, by, dot, &mut |x, y, halo| {
            if halo {
                blend(px, x, y, [255, 255, 255], 0.9);
            } else {
                blend(px, x, y, [20, 20, 20], 1.0);
            }
        });
    };
    let lh = (7 * dot + 3) as f32;
    for t in 1..10 {
        let txt = format!("0.{t}");
        label(&mut px, &txt, w as f32 * t as f32 / 10.0, lh);
        label(&mut px, &txt, (crate::text::text_width(&txt) * dot) as f32 / 2.0 + 3.0, h as f32 * t as f32 / 10.0 + lh / 2.0);
    }
    label(&mut px, "N", w as f32 - 8.0 * dot as f32, lh * 2.2);
    (w, h, px)
}

/// A colour picture of an Img (the current map), at most `max_side` across.
fn img_preview(img: &crate::grid::Img, max_side: usize) -> (usize, usize, Vec<u8>) {
    let s = (max_side as f32 / img.w.max(img.h) as f32).min(1.0);
    let (w, h) = (((img.w as f32 * s) as usize).max(1), ((img.h as f32 * s) as usize).max(1));
    let r = img.resized(w, h);
    (w, h, r.to_srgba8())
}

/// A picture of a raster's colours (stretched 2-98 % like satellite pictures usually need), at
/// most `max_side` across.
fn raster_preview(r: &crate::raster::Raster, max_side: usize) -> (usize, usize, Vec<u8>) {
    let s = (max_side as f32 / r.w.max(r.h) as f32).min(1.0);
    let (w, h) = (((r.w as f32 * s) as usize).max(1), ((r.h as f32 * s) as usize).max(1));
    let mut px = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let sx = ((x as f32 + 0.5) / s) as usize;
            let sy = ((y as f32 + 0.5) / s) as usize;
            let j = sy.min(r.h - 1) * r.w + sx.min(r.w - 1);
            let i = (y * w + x) * 4;
            let mut c = [0.0f32; 3];
            if r.colour && r.bands.len() >= 3 {
                for (k, ck) in c.iter_mut().enumerate() {
                    let (lo, hi) = (r.band_lo.get(k).copied().unwrap_or(0.0), r.band_hi.get(k).copied().unwrap_or(r.full_scale));
                    *ck = (r.bands[k][j] - lo) / (hi - lo).max(1e-6);
                }
            } else if let Some(b) = r.bands.first() {
                let v = (b[j] - r.min) / (r.max - r.min).max(1e-6);
                c = [v, v, v];
            }
            let missing = c.iter().any(|v| !v.is_finite());
            for k in 0..3 {
                px[i + k] = if missing { 0 } else { (c[k].clamp(0.0, 1.0) * 255.0) as u8 };
            }
            px[i + 3] = if missing { 0 } else { 255 };
        }
    }
    (w, h, px)
}

fn fmt(v: f64) -> String {
    let r = (v * 100.0).round() / 100.0;
    if r == r.trunc() {
        format!("{}", r as i64)
    } else {
        format!("{r}")
    }
}

impl JApp {
    /// Fill the form from what the open project uses: its raster, vector files and models.
    fn auto_fill(&mut self) {
        let a = &mut self.autoscene;
        a.filled = true;
        if let Some(r) = &self.map.raster {
            a.raster = r.data.path.clone();
        }
        for l in &self.map.vectors {
            if !l.data.path.is_empty() && !a.vectors.contains(&l.data.path) {
                a.vectors.push(l.data.path.clone());
            }
        }
        let files = self.objects.iter().filter(|o| !o.file.is_empty()).map(|o| o.file.clone()).chain(self.scatters.iter().filter(|s| !s.file.is_empty()).map(|s| s.file.clone()));
        for f in files {
            if !a.models.contains(&f) {
                a.models.push(f);
            }
        }
    }

    /// Files chosen with the view's dialogs (in the browser they arrive later).
    pub(super) fn auto_picked(&mut self, key: &str, paths: Vec<PathBuf>) -> bool {
        let a = &mut self.autoscene;
        let list: Vec<String> = paths.iter().map(|p| p.display().to_string()).collect();
        match key {
            "Auto scene: colour raster" => {
                if let Some(p) = list.first() {
                    a.raster = p.clone();
                }
            }
            "Auto scene: vector files" => {
                for p in list {
                    if !a.vectors.contains(&p) {
                        a.vectors.push(p);
                    }
                }
            }
            "Auto scene: 3D models" => {
                for p in list {
                    if !a.models.contains(&p) {
                        a.models.push(p);
                    }
                }
            }
            "Auto scene: reference photos" => {
                for p in list {
                    if !a.photos.contains(&p) {
                        a.photos.push(p);
                    }
                }
            }
            _ => return false,
        }
        true
    }

    /// The photos the packet uses: the chosen ones, then those in the chosen folder.
    fn auto_photo_list(&self) -> Vec<String> {
        let a = &self.autoscene;
        let mut v = a.photos.clone();
        if !a.photos_dir.is_empty() {
            if let Ok(rd) = crate::vfs::read_dir(&a.photos_dir) {
                let mut got: Vec<String> = rd.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| is_photo(p)).map(|p| p.display().to_string()).collect();
                got.sort();
                v.extend(got);
            }
        }
        v
    }

    /// The info packet's text.
    fn auto_packet_text(&self, rasters: &Option<crate::raster::Raster>, have_map_pic: bool) -> String {
        let a = &self.autoscene;
        let hm = &self.hm_base;
        let (lo, hi) = hm.min_max();
        let cell = self.map.cell_size.max(1e-6) as f64;
        let mut p = String::new();
        p += "# SODcomplex scene request\n\n";
        p += "You are helping someone make a 3D terrain scene in SODcomplex, a free program that makes shaded 2D maps and 3D \
              terrain models from elevation data. SODcomplex is driven by a small code language that looks like R and uses the \
              function names of R's rayshader package. Please write the code that builds the scene described below.\n\n";
        p += "## How to answer\n";
        p += "- Reply with ONE code block (```r ... ```) that holds the complete scene, then at most three short sentences about it.\n";
        p += "- Use only the commands and settings in the reference at the end. It is not full R: no library(), loops, if, function(), $ or [ ].\n";
        p += "- Keep every file path exactly as written in this packet, and don't make up files.\n";
        p += "- Start with the use_heightmap(...) line under \"The data\", then hm = heightmap.\n";
        p += "- Put the panel layers (add_colour_layer(name = ...), add_raster_layer, add_vector_layer, add_object, scatter_objects) first, \
              then build the colours as map = hm |> ..., show them with plot_map(map), and build the 3D model with plot_3d(map, hm, ...). \
              Follow the examples: a colour layer is written once with name = ... (so it shows in the panel) and again in the map recipe.\n";
        p += &format!(
            "- zscale is metres per cell divided by how much taller than real the land should look. This data has {} m cells, so \
             zscale = {} is true proportions and zscale = {} makes it 1.5 times taller. Use the same zscale in ray_shade, \
             ambient_shade, plot_3d, render_clouds and the rest.\n",
            fmt(cell),
            fmt(cell),
            fmt(cell / 1.5)
        );
        p += "- Heights are in the data's units (metres); slopes are in degrees; compass directions are degrees clockwise from north.\n";
        p += "- Add short # comments so the person can learn from the code and change it.\n";
        p += "- Don't use render_highquality, render_movie or render_depth unless the person asks: they take minutes.\n";
        p += "- If something you'd need is missing, make a sensible choice and say so in your sentences.\n\n";

        p += "## What the person wants\n";
        let pick = |list: &[&str], i: usize| list.get(i).copied().unwrap_or(list[0]).to_string();
        p += &format!("- Style: {}\n", pick(STYLES, a.style));
        p += &format!("- Light: {}\n", pick(LIGHTS, a.light));
        p += &format!("- Camera: {}\n", pick(CAMERAS, a.camera));
        p += &format!("- Surface colours: {}\n", pick(COLOURINGS, a.colouring));
        p += &format!("- How tall the land looks (vertical exaggeration, sets zscale): {}\n", pick(HEIGHTS, a.height));
        if a.extras.get(8).copied().unwrap_or(false) {
            p += &format!("- Scale bar unit: {} (render_scalebar label_unit)\n", pick(UNITS, a.unit));
        }
        let (want, not): (Vec<_>, Vec<_>) = EXTRAS.iter().zip(&a.extras).partition(|(_, on)| **on);
        if !want.is_empty() {
            p += &format!("- Include: {}\n", want.iter().map(|(e, _)| e.0).collect::<Vec<_>>().join("; "));
        }
        if !not.is_empty() {
            p += &format!("- Leave out: {}\n", not.iter().map(|(e, _)| e.0).collect::<Vec<_>>().join("; "));
        }
        if !a.describe.trim().is_empty() {
            p += &format!("- In their own words: \"{}\"\n", a.describe.trim().replace('\n', " "));
        }
        p += "\n## The data\n### Elevation\n";
        p += &format!("- {}\n", self.data_name);
        if !self.data_info.trim().is_empty() {
            p += &format!("- About it: {}\n", self.data_info.trim().replace('\n', " "));
        }
        p += &format!("- Load it with this line, exactly: {}\n", self.data_code().lines().find(|l| l.starts_with("use_heightmap")).unwrap_or("use_heightmap(...)"));
        p += &format!(
            "- Grid: {} columns (west to east) x {} rows (north to south), {} m per cell{}, so the area is about {} x {} km\n",
            hm.w,
            hm.h,
            fmt(cell),
            if self.cell_known { "" } else { " (a guess: the file doesn't say)" },
            fmt(hm.w as f64 * cell / 1000.0),
            fmt(hm.h as f64 * cell / 1000.0)
        );
        p += &format!("- Heights: lowest {} m, highest {} m, average {} m{}\n", fmt(lo as f64), fmt(hi as f64), fmt(hm.mean() as f64), if lo < 0.0 { " (below 0 is sea or lake floor)" } else { "" });
        if let Some(g) = &self.geo {
            let c = crate::vector::reproject([g.x0 + g.dx * g.w as f64 / 2.0, g.y0 - g.dy * g.h as f64 / 2.0], g.crs, crate::vector::Crs::Geographic);
            if c[0].is_finite() && c[1].is_finite() && c[1].abs() <= 90.0 && g.crs != crate::vector::Crs::Unknown {
                p += &format!("- Centre: latitude {:.4}, longitude {:.4} (use what you know about this place)\n", c[1], c[0]);
            }
            p += &format!("- Map position: {}\n", g.describe());
        }
        p += &format!("- The view now: zscale {} (vertical exaggeration {})\n", fmt(self.map.zscale as f64), fmt(self.exag as f64));

        p += "\n### Colour raster\n";
        match rasters {
            Some(r) => {
                p += &format!(
                    "- {} : {} x {} pixels, {} band{}{}; {}\n",
                    r.path,
                    r.w,
                    r.h,
                    r.bands.len(),
                    if r.bands.len() == 1 { "" } else { "s" },
                    if r.colour { " (a colour picture, e.g. satellite imagery)" } else { &"" },
                    r.info
                );
                if !r.colour {
                    p += &format!("- Values from {} to {} (give it a palette and range)\n", fmt(r.min as f64), fmt(r.max as f64));
                }
                p += &format!("- {}\n", if r.geo.is_some() { "It has a map position, so it lines up with the elevation by itself" } else { "It has no map position: it is stretched over the whole elevation" });
            }
            None if !a.raster.is_empty() => p += &format!("- {} (could not be read: leave it out)\n", a.raster),
            None => p += "- None\n",
        }
        p += "\n### Vector layers\n";
        if a.vectors.is_empty() {
            p += "- None\n";
        }
        for v in &a.vectors {
            match crate::vector::load(Path::new(v)) {
                Ok(d) => {
                    let (np, nl, npg) = d.counts();
                    p += &format!("- {} : {np} points, {nl} lines, {npg} areas ({})\n", v, d.crs.name());
                    for f in d.fields.iter().take(12) {
                        let vals: Vec<String> = d.unique_values(f).into_iter().filter(|s| !s.trim().is_empty()).take(4).map(|s| format!("\"{}\"", s.chars().take(30).collect::<String>())).collect();
                        p += &format!("  - field {f}: e.g. {}\n", if vals.is_empty() { "(empty)".to_string() } else { vals.join(", ") });
                    }
                }
                Err(e) => p += &format!("- {v} (could not be read: {e}; leave it out)\n"),
            }
        }
        p += "\n### 3D models (OBJ files, for add_object(file = ...) or scatter_objects(file = ...))\n";
        if a.models.is_empty() {
            p += "- None (the built-in kinds are still there: tree, pine, house, barn, turbine, lighthouse, mast, rock)\n";
        }
        for m in &a.models {
            p += &format!("- {m}\n");
        }
        let photos = self.auto_photo_list();
        p += "\n### Reference photos\n";
        if photos.is_empty() {
            p += "- None\n";
        } else {
            p += "- Real photos of the place or the look the person wants are attached (sod_scene_photo_*.jpg). Match their colours, \
                  vegetation, snow, water and light as closely as SODcomplex allows.\n";
        }
        p += "\n## Pictures attached with this packet\n";
        p += &format!(
            "- {ELEV_PIC}: the elevation, north up, low green to high white, with hill shading. Grid lines every tenth are labelled \
             0.1-0.9 across from the west edge (x) and down from the north edge (y): the x, y that add_object uses. render_label and \
             render_points use cells from 1 instead: x = share across x {}, y = share down x {}.\n",
            hm.w, hm.h
        );
        if have_map_pic {
            p += &format!("- {MAP_PIC}: the surface colours of the scene as it is now.\n");
        }
        if rasters.is_some() {
            p += &format!("- {RASTER_PIC}: the colour raster.\n");
        }
        p += "\n## The scene as it is now (working code you may build on or replace)\n```r\n";
        p += &self.make_code();
        p += "```\n\n## Example 1: a sample landscape with generated colours (colour layers that also raise the ground for woods)\n```r\n";
        let kayira = crate::terrain::PRESETS.iter().find(|(k, ..)| *k == "kayira").map(|(_, _, c)| *c).unwrap_or("");
        p += kayira;
        p += "```\n\n## Example 2: satellite colours, trees, labels and clouds\n```r\n";
        p += EXAMPLE_RASTER;
        p += "```\n\n## Command reference\n```\n";
        p += crate::script::HELP;
        p += "```\n";
        p
    }

    /// Make the packet; with `dir`, also save it there with its pictures and photos.
    fn auto_make_packet(&mut self, dir: Option<PathBuf>) {
        let raster = if self.autoscene.raster.is_empty() { None } else { crate::raster::load(Path::new(&self.autoscene.raster)).ok() };
        let have_map = self.map_img.is_some();
        let text = self.auto_packet_text(&raster, have_map);
        self.autoscene.packet = text.clone();
        let Some(dir) = dir else {
            self.autoscene.note = ("Packet made: copy it, or save it with its pictures.".into(), false);
            return;
        };
        let _ = crate::vfs::create_dir_all(&dir);
        let mut saved = Vec::new();
        let mut failed = Vec::new();
        let mut put = |name: &str, r: Result<(), String>| match r {
            Ok(()) => saved.push(name.to_string()),
            Err(e) => failed.push(format!("{name}: {e}")),
        };
        put(PROMPT_FILE, crate::vfs::write(dir.join(PROMPT_FILE), &text).map_err(|e| e.to_string()));
        let png = |path: PathBuf, (w, h, px): (usize, usize, Vec<u8>)| crate::vfs::save_image_buffer(path, &px, w as u32, h as u32, image::ColorType::Rgba8).map_err(|e| e.to_string());
        put(ELEV_PIC, png(dir.join(ELEV_PIC), elevation_preview(&self.hm_base, 640)));
        if let Some(img) = &self.map_img {
            put(MAP_PIC, png(dir.join(MAP_PIC), img_preview(img, 800)));
        }
        if let Some(r) = &raster {
            put(RASTER_PIC, png(dir.join(RASTER_PIC), raster_preview(r, 800)));
        }
        for (i, ph) in self.auto_photo_list().iter().take(MAX_PHOTOS).enumerate() {
            let name = format!("sod_scene_photo_{}.jpg", i + 1);
            let r = crate::vfs::open_image(ph).map_err(|e| e.to_string()).and_then(|img| {
                let t = img.thumbnail(1024, 1024).to_rgb8();
                crate::vfs::save_image_buffer(dir.join(&name), t.as_raw(), t.width(), t.height(), image::ColorType::Rgb8).map_err(|e| e.to_string())
            });
            put(&name, r);
        }
        let n = saved.len();
        self.output.push((format!("Saved the scene info packet ({n} files) in {}", dir.display()), false));
        for f in &failed {
            self.output.push((format!("Could not save {f}"), true));
        }
        self.autoscene.note = if failed.is_empty() {
            (format!("Saved {n} files in {}. Attach the pictures to your chat along with the prompt.", dir.display()), false)
        } else {
            (format!("Saved {n} files; {} could not be saved (see the messages below).", failed.len()), true)
        };
        #[cfg(not(target_arch = "wasm32"))]
        self.show_saved(&dir);
    }

    /// The view has been opened (the form is filled on first opening).
    pub(super) fn autoscene_seen(&self) -> bool {
        self.autoscene.filled
    }

    /// For checks: paste a reply from a file and make the packet (JT_AUTO_REPLY).
    pub(super) fn autoscene_test_reply(&mut self, file: &str) {
        self.autoscene.reply = crate::vfs::read_to_string(file).unwrap_or_default();
        self.autoscene.describe = "A misty autumn morning, warm orange hills, the summit labelled".into();
        let dir = std::env::var("JT_AUTO_PACKET").ok().map(PathBuf::from);
        self.auto_make_packet(dir);
        self.auto_check();
        if std::env::var("JT_AUTO_BUILD").is_ok() {
            self.auto_build();
        }
    }

    /// Re-check the reply when it has changed.
    fn auto_check(&mut self) {
        let a = &mut self.autoscene;
        if a.reply == a.checked_for {
            return;
        }
        a.checked_for = a.reply.clone();
        if a.reply.trim().is_empty() {
            a.code.clear();
            a.code_note.clear();
            a.issues.clear();
            return;
        }
        let (code, note) = extract_code(&a.reply);
        a.issues = crate::script::check(&code, &|p| crate::vfs::metadata(p).is_ok());
        a.code = code;
        a.code_note = note;
    }

    /// Build the scene from the checked code: a fresh project, as when a project is opened.
    fn auto_build(&mut self) {
        let code = self.autoscene.code.clone();
        self.autoscene.before = Some(self.make_code());
        self.reset_project();
        self.code = code;
        self.code_snapshot.clear();
        self.output.push(("Building the scene from the LLM's code…".into(), false));
        self.autoscene.run_from = self.output.len();
        self.run_code();
        self.tab = Tab::View3D;
    }

    /// A message for the LLM about what went wrong, to paste back into the chat.
    fn auto_fix_message(&self) -> String {
        let a = &self.autoscene;
        let mut m = String::from("SODcomplex found these problems with your code. Please fix them and send the whole corrected code block again.\n\n");
        for i in a.issues.iter().filter(|i| i.level >= 1) {
            if i.line > 0 {
                m += &format!("- Line {}: {}\n", i.line, i.msg);
            } else {
                m += &format!("- {}\n", i.msg);
            }
        }
        let run_errors: Vec<&String> = self.output.iter().skip(a.run_from).filter(|(_, e)| *e).map(|(t, _)| t).collect();
        for e in run_errors {
            m += &format!("- When it ran: {e}\n");
        }
        m
    }

    /// The Auto Generate Scene view.
    pub(super) fn autoscene_view(&mut self, ui: &mut egui::Ui) {
        if !self.autoscene.filled {
            self.auto_fill();
        }
        self.auto_check();
        egui::ScrollArea::vertical().id_salt("autoscene").show(ui, |ui| {
            // the short explanation, first thing seen
            egui::Frame::none().fill(Color32::from_rgb(243, 239, 255)).stroke(egui::Stroke::new(1.0_f32, AUTO_VIOLET)).rounding(6.0).inner_margin(10.0).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("✨ Auto Generate Scene: let an AI build your scene").size(18.0).strong().color(AUTO_INK));
                ui.label(
                    "Tell SODcomplex what data you have and the look you want. It packs everything into an info packet that any AI \
                     chatbot can read: ChatGPT, Claude, Gemini, Copilot, or one running on your own computer. Paste the packet in, \
                     paste the code it sends back here, and SODcomplex checks it and builds your scene.",
                );
                ui.label(RichText::new("No accounts, no keys, and SODcomplex itself sends nothing anywhere: you choose what to share with which AI.").small().italics());
            });
            ui.add_space(6.0);
            let wide = ui.available_width() > 900.0;
            if wide {
                ui.columns(2, |cols| {
                    self.auto_form(&mut cols[0]);
                    self.auto_answer(&mut cols[1]);
                });
            } else {
                self.auto_form(ui);
                ui.separator();
                self.auto_answer(ui);
            }
        });
    }

    fn auto_step(&self, ui: &mut egui::Ui, n: u8, title: &str) {
        ui.add_space(4.0);
        ui.label(RichText::new(format!("{n}  {title}")).size(16.0).strong().color(AUTO_INK));
    }

    /// Steps 1-3: the data, the look, and the packet.
    fn auto_form(&mut self, ui: &mut egui::Ui) {
        self.auto_step(ui, 1, "Your data");
        ui.horizontal_wrapped(|ui| {
            ui.label("Elevation:");
            ui.label(RichText::new(&self.data_name).strong()).on_hover_text(
                "The elevation data open now is the one the packet describes. To use other data, get it with Get data \
                 or open it with File → Open elevation data, then come back here",
            );
        });
        // colour raster
        ui.horizontal(|ui| {
            ui.label("Colour raster:").on_hover_text(
                "A picture that colours the land, such as the satellite imagery from Get data or your own land cover GeoTIFF. Optional",
            );
            let name = if self.autoscene.raster.is_empty() { "none".to_string() } else { file_name(&self.autoscene.raster) };
            ui.label(RichText::new(name).monospace().size(12.0)).on_hover_text(if self.autoscene.raster.is_empty() { "No raster chosen" } else { self.autoscene.raster.as_str() });
            if ui.small_button("Choose…").on_hover_text("Choose a raster (GeoTIFF, PNG or JPEG) to colour the land with").clicked() {
                if let Some(p) = crate::dialog::FileDialog::new().set_title("Auto scene: colour raster").add_filter("Raster", &["tif", "tiff", "png", "jpg", "jpeg"]).pick_file() {
                    self.autoscene.raster = p.display().to_string();
                }
            }
            if !self.autoscene.raster.is_empty() && ui.small_button("✖").on_hover_text("Leave the raster out of the packet").clicked() {
                self.autoscene.raster.clear();
            }
        });
        // vector files
        ui.horizontal(|ui| {
            ui.label("Vector files:").on_hover_text("Points, lines or areas (Shapefile, GeoJSON, KML, GPX) such as towns, peaks, trails or rivers. The packet lists their fields so the LLM can label and colour by them. Optional");
            if ui.small_button("Add…").on_hover_text("Add one or more vector files").clicked() {
                if let Some(v) = crate::dialog::FileDialog::new().set_title("Auto scene: vector files").add_filter("Vector data", &["shp", "geojson", "json", "kml", "gpx"]).pick_files() {
                    self.auto_picked("Auto scene: vector files", v);
                }
            }
        });
        file_list(ui, &mut self.autoscene.vectors, "file");
        // 3D models
        ui.horizontal(|ui| {
            ui.label("3D models:").on_hover_text("Your own 3D models (OBJ files), such as buildings or landmarks, for the LLM to place on the land. The built-in trees, houses and so on are always offered. Optional");
            if ui.small_button("Add…").on_hover_text("Add one or more OBJ models").clicked() {
                if let Some(v) = crate::dialog::FileDialog::new().set_title("Auto scene: 3D models").add_filter("OBJ model", &["obj"]).pick_files() {
                    self.auto_picked("Auto scene: 3D models", v);
                }
            }
        });
        file_list(ui, &mut self.autoscene.models, "model");
        // reference photos
        ui.horizontal(|ui| {
            ui.label("Reference photos:").on_hover_text(
                "Real photos of the place, or of the look you want. Small copies go in the packet for you to attach to the chat, \
                 so the LLM can match their colours, plants, snow and light. Up to 6 are used",
            );
            #[cfg(not(target_arch = "wasm32"))]
            if ui.small_button("Folder…").on_hover_text("Choose a folder of photos (JPEG or PNG); the first 6 are used").clicked() {
                if let Some(p) = crate::dialog::FileDialog::new().set_title("Auto scene: reference photo folder").pick_folder() {
                    self.autoscene.photos_dir = p.display().to_string();
                }
            }
            if ui.small_button("Photos…").on_hover_text("Choose one or more photos (JPEG or PNG)").clicked() {
                if let Some(v) = crate::dialog::FileDialog::new().set_title("Auto scene: reference photos").add_filter("Photos", &["jpg", "jpeg", "png", "webp"]).pick_files() {
                    self.auto_picked("Auto scene: reference photos", v);
                }
            }
        });
        if !self.autoscene.photos_dir.is_empty() {
            ui.horizontal(|ui| {
                if ui.small_button("✖").on_hover_text("Stop using this folder (the photos themselves are not touched)").clicked() {
                    self.autoscene.photos_dir.clear();
                }
                ui.label(RichText::new(format!("📁 {}", self.autoscene.photos_dir)).monospace().size(12.0));
            });
        }
        file_list(ui, &mut self.autoscene.photos, "photo");
        let np = self.auto_photo_list().len();
        if np > MAX_PHOTOS {
            ui.small(format!("{np} photos found: the first {MAX_PHOTOS} go in the packet."));
        }
        ui.label(RichText::new("📷 Only use photos you took yourself or have permission to use.").small().color(Color32::from_rgb(120, 80, 20)))
            .on_hover_text("Photos you share with an AI service may be kept by it. Use your own photos, or ones whose owner lets you use them");
        if ui.small_button("↻ Use what's open now").on_hover_text("Fill in the raster, vector files and 3D models from the project that is open now (keeps what you added)").clicked() {
            self.auto_fill();
        }

        self.auto_step(ui, 2, "The look you want");
        let combo = |ui: &mut egui::Ui, id: &str, label: &str, tip: &str, list: &[&str], v: &mut usize| {
            ui.horizontal(|ui| {
                ui.label(label).on_hover_text(tip);
                egui::ComboBox::from_id_salt(id).width(260.0).selected_text(list[(*v).min(list.len() - 1)]).show_ui(ui, |ui| {
                    for (i, s) in list.iter().enumerate() {
                        ui.selectable_value(v, i, *s);
                    }
                }).response.on_hover_text(tip);
            });
        };
        let a = &mut self.autoscene;
        combo(ui, "auto_colour", "Colours:", "How the land is coloured: by your raster (such as satellite imagery), by SODcomplex's generated colour layers (grass, rock, snow... placed by height and slope), both, or by height with a palette", COLOURINGS, &mut a.colouring);
        combo(ui, "auto_style", "Style:", "The overall feel of the scene", STYLES, &mut a.style);
        combo(ui, "auto_light", "Light:", "Where the sun is and how strong the shadows are", LIGHTS, &mut a.light);
        combo(ui, "auto_camera", "Camera:", "Where the 3D view looks from", CAMERAS, &mut a.camera);
        combo(ui, "auto_height", "Height:", "How much taller than real the land should look (vertical exaggeration). True proportions suit mountains; flat land often needs 2x to 5x to show its shape", HEIGHTS, &mut a.height);
        ui.horizontal_wrapped(|ui| {
            for (i, (_, label, tip)) in EXTRAS.iter().enumerate() {
                if let Some(on) = a.extras.get_mut(i) {
                    ui.checkbox(on, *label).on_hover_text(format!("{tip}."));
                }
            }
        });
        if a.extras.get(8).copied().unwrap_or(false) {
            combo(ui, "auto_unit", "Scale bar unit:", "The unit the scale bar is marked in", UNITS, &mut a.unit);
        }
        ui.label("Describe the scene in your own words:").on_hover_text("Anything the choices above don't cover: the mood, the season, colours, what to point out. Optional, but it helps a lot");
        ui.add(
            egui::TextEdit::multiline(&mut a.describe)
                .desired_rows(3)
                .desired_width(f32::INFINITY)
                .hint_text("e.g. A misty autumn morning over the loch, warm orange hills, the summit labelled, seen from the south-east"),
        )
        .on_hover_text("Write it as you would to a person. Any language the LLM understands works");

        self.auto_step(ui, 3, "Make the info packet");
        ui.small("The packet describes your data, your wishes and how SODcomplex's code works, with pictures of your data. It never holds the data itself.");
        ui.horizontal_wrapped(|ui| {
            let b = egui::Button::new(RichText::new("📋 Make packet and copy it").color(AUTO_INK)).fill(AUTO_VIOLET);
            if ui
                .add(b)
                .on_hover_text("Make the packet's text and copy it, ready to paste into your chatbot. To attach the pictures too, use Save packet with pictures")
                .clicked()
            {
                self.auto_make_packet(None);
                ui.ctx().copy_text(self.autoscene.packet.clone());
                self.autoscene.note = ("Copied! Paste it into your chatbot. For pictures, use Save packet with pictures.".into(), false);
            }
            let tip = if cfg!(target_arch = "wasm32") {
                "Make the packet and download it: its text (sod_scene_prompt.md), a picture of the elevation with a position grid, the current colours, the raster and your photos. Attach the pictures to the chat and paste in the text"
            } else {
                "Make the packet and save it in a folder you choose: its text (sod_scene_prompt.md), a picture of the elevation with a position grid, the current colours, the raster and your photos. Attach the pictures to the chat and paste in the text"
            };
            if ui.button("💾 Save packet with pictures…").on_hover_text(tip).clicked() {
                if let Some(d) = crate::dialog::FileDialog::new().set_title("Folder for the scene info packet").pick_folder() {
                    #[cfg(not(target_arch = "wasm32"))]
                    let d = d.join("sodcomplex_scene_packet");
                    self.auto_make_packet(Some(d));
                }
            }
        });
        if !self.autoscene.note.0.is_empty() {
            let (t, bad) = &self.autoscene.note;
            ui.label(RichText::new(t).color(if *bad { Color32::from_rgb(200, 40, 30) } else { Color32::from_rgb(40, 120, 50) }));
        }
        if !self.autoscene.packet.is_empty() {
            let chars = self.autoscene.packet.chars().count();
            ui.small(format!("Packet: {} characters (about {} thousand tokens).", chars, (chars / 4 + 500) / 1000))
                .on_hover_text("Most chatbots take this easily. If yours says the message is too long, try another chatbot or a paid plan with a bigger limit");
            egui::CollapsingHeader::new("Show the packet").id_salt("auto_packet_show").show(ui, |ui| {
                let mut t = self.autoscene.packet.as_str();
                egui::ScrollArea::vertical().id_salt("auto_packet_scroll").max_height(260.0).show(ui, |ui| {
                    ui.add(egui::TextEdit::multiline(&mut t).font(egui::TextStyle::Monospace).desired_width(f32::INFINITY));
                });
            })
            .header_response
            .on_hover_text("See exactly what the packet says (it can't be edited here; edit it in the chat if you like)");
        }
    }

    /// Step 4: the LLM's answer, checked, and built.
    fn auto_answer(&mut self, ui: &mut egui::Ui) {
        self.auto_step(ui, 4, "Paste the LLM's answer");
        ui.small("Paste its whole reply: the code block is picked out and checked for you before anything runs.");
        ui.add(
            egui::TextEdit::multiline(&mut self.autoscene.reply)
                .desired_rows(12)
                .desired_width(f32::INFINITY)
                .font(egui::TextStyle::Monospace)
                .hint_text("Paste the LLM's reply here…"),
        )
        .on_hover_text("Paste with Ctrl+V. The check below updates as soon as anything here changes");
        self.auto_check();
        let a = &self.autoscene;
        let errors = a.issues.iter().filter(|i| i.level == 2).count();
        let warnings = a.issues.iter().filter(|i| i.level == 1).count();
        if !a.code.is_empty() {
            ui.small(&a.code_note);
            let lines = a.code.lines().filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#')).count();
            let (t, c) = if errors > 0 {
                (format!("✖ {errors} problem{} to fix before it can run", if errors == 1 { "" } else { "s" }), Color32::from_rgb(200, 40, 30))
            } else if warnings > 0 {
                (format!("⚠ Ready to build ({lines} lines), with {warnings} thing{} to know", if warnings == 1 { "" } else { "s" }), Color32::from_rgb(190, 120, 0))
            } else {
                (format!("✔ Looks good: {lines} lines of code, ready to build"), Color32::from_rgb(40, 120, 50))
            };
            ui.label(RichText::new(t).strong().color(c));
            for i in &a.issues {
                let (mark, c) = match i.level {
                    2 => ("✖", Color32::from_rgb(200, 40, 30)),
                    1 => ("⚠", Color32::from_rgb(190, 120, 0)),
                    _ => ("•", Color32::from_rgb(90, 90, 90)),
                };
                let where_ = if i.line > 0 { format!("Line {}: ", i.line) } else { String::new() };
                ui.label(RichText::new(format!("{mark} {where_}{}", i.msg)).color(c).size(12.5));
            }
        }
        let has_code = !self.autoscene.code.trim().is_empty();
        ui.horizontal_wrapped(|ui| {
            let b = egui::Button::new(RichText::new("▶ Build the scene").strong().color(AUTO_INK)).fill(AUTO_VIOLET);
            if ui
                .add_enabled(has_code && errors == 0, b)
                .on_hover_text("Start a fresh project and run the code, then show the 3D view. Your scene before is kept: \"Back to my scene before\" brings it back")
                .on_disabled_hover_text(if has_code { "Fix the problems listed above first (or ask the LLM to, with \"Copy a fix-it message\")" } else { "Paste the LLM's answer first" })
                .clicked()
            {
                self.auto_build();
            }
            if errors > 0
                && ui
                    .button("Build anyway")
                    .on_hover_text("Run the code even though the check found problems: it stops at the first line that fails, and the steps before it still apply")
                    .clicked()
            {
                self.auto_build();
            }
            if ui
                .add_enabled(has_code, egui::Button::new("Put in the code box"))
                .on_hover_text("Put the code in the code box at the bottom without running it, to read or change it first; press Run there when ready")
                .on_disabled_hover_text("Paste the LLM's answer first")
                .clicked()
            {
                self.code = self.autoscene.code.clone();
            }
        });
        let run_errors = self.output.iter().skip(self.autoscene.run_from).any(|(_, e)| *e) && self.autoscene.before.is_some();
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(errors + warnings > 0 || run_errors, egui::Button::new("📋 Copy a fix-it message for the LLM"))
                .on_hover_text("Copy a message listing the problems (from the check and from running it) to paste back into the chat, so the LLM can fix its code")
                .on_disabled_hover_text("Nothing to fix yet")
                .clicked()
            {
                ui.ctx().copy_text(self.auto_fix_message());
                self.autoscene.note = ("Fix-it message copied: paste it into the chat.".into(), false);
            }
            if let Some(before) = self.autoscene.before.clone() {
                if ui.button("↩ Back to my scene before").on_hover_text("Bring back the project as it was before the last Build").clicked() {
                    self.autoscene.before = None;
                    self.reset_project();
                    self.code = before;
                    self.code_snapshot.clear();
                    self.run_code();
                    self.tab = Tab::View3D;
                }
            }
        });
        if run_errors {
            ui.label(RichText::new("The last build stopped with an error (see the messages below). Copy the fix-it message and paste it into the chat.").color(Color32::from_rgb(200, 40, 30)));
        }
        ui.add_space(8.0);
        egui::CollapsingHeader::new("How to use it").id_salt("auto_howto").default_open(true).show(ui, |ui| {
            ui.label("1. Fill in steps 1 and 2 (everything is optional).");
            ui.label("2. Press Save packet with pictures (or Make packet and copy it).");
            ui.label("3. Open your chatbot, paste the packet's text, and attach the pictures from the packet.");
            ui.label("4. Copy its whole reply and paste it in the box above, then press Build the scene.");
            ui.label("5. Not quite right? Tell the chatbot what to change, or copy the fix-it message, and paste the new reply.");
        })
        .header_response
        .on_hover_text("The steps from your data to a finished scene");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_code_out_of_a_reply() {
        let reply = "Here you go:\n```r\nlibrary(rayshader)\nhm = heightmap\nmap = hm |> sphere_shade(texture = \u{201c}desert\u{201d})\nplot_3d(map, hm)\n```\nEnjoy!\n```\nx\n```";
        let (code, note) = extract_code(reply);
        assert!(code.starts_with("# (R only"), "{code}");
        assert!(code.contains("\"desert\""), "{code}");
        assert!(note.contains("longest"), "{note}");
        let bad: Vec<_> = crate::script::check(&code, &|_| true).into_iter().filter(|i| i.level == 2).collect();
        assert!(bad.is_empty(), "{bad:?}");
        let (whole, note) = extract_code("hm = heightmap\nplot_3d(sphere_shade(hm), hm)");
        assert!(whole.contains("plot_3d") && note.contains("No ```"));
    }

    #[test]
    fn the_raster_example_checks_and_runs() {
        let bad: Vec<_> = crate::script::check(EXAMPLE_RASTER, &|_| true).into_iter().filter(|i| i.level == 2).collect();
        assert!(bad.is_empty(), "{bad:?}");
        // run it on a sample, with a small picture standing in for the satellite file
        let dir = std::env::temp_dir().join(format!("sod_auto_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let sat = dir.join("sat.png");
        let px: Vec<u8> = (0..32 * 32).flat_map(|i| [(i % 256) as u8, 120, 60]).collect();
        image::save_buffer(&sat, &px, 32, 32, image::ColorType::Rgb8).unwrap();
        let towns = dir.join("towns.geojson");
        std::fs::write(&towns, r#"{"type":"FeatureCollection","features":[{"type":"Feature","properties":{"name":"A"},"geometry":{"type":"Point","coordinates":[0.5,0.5]}}]}"#).unwrap();
        let code = EXAMPLE_RASTER
            .replace("C:/maps/sod_15km_57.07N_3.67W_s2_2024.tif", &sat.display().to_string().replace('\\', "/"))
            .replace("C:/maps/towns.geojson", &towns.display().to_string().replace('\\', "/"))
            .replace("use_heightmap(\"C:/maps/sod_15km_57.07N_3.67W_dem_30m.tif\", detail = 1)", "use_heightmap(sample = \"benmacdhui\")")
            .replace("render_snapshot(\"my_scene.png\")", "");
        let (g, _) = crate::terrain::sample("benmacdhui", 200, 1);
        let stage = |_: &str| {};
        let out = crate::script::Interp::new(std::sync::Arc::new(g), crate::render3d::View3D::default(), crate::render3d::Camera::default(), &stage).run(&code);
        assert!(!out.log.iter().any(|(_, e)| *e), "{:?}", out.log);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn elevation_preview_has_its_grid() {
        let (g, _) = crate::terrain::sample("kayira", 120, 1);
        let (w, h, px) = elevation_preview(&g, 300);
        assert_eq!(px.len(), w * h * 4);
        assert!(w.max(h) <= 300 && w.max(h) >= 290);
    }
}
