//! The start page and Wizard Mode: a simple guided view of the same project. Its five steps
//! (Place; Colour and Light; Water, Clouds, and Ground; Labels; Final Scene) press the full
//! program's own settings, so the two modes always show the same scene and can be swapped at any
//! time.
//!
//! How wizard buttons leave hand-made settings alone:
//! - a choice changes only the settings of its own group (`Group`), never the others;
//! - swapping into Wizard Mode looks at each group: settings that match none of the wizard's
//!   choices are kept as an extra "Yours" choice (`Kept`), which stays there and brings them back
//!   exactly (a sample's own settings are kept the same way, as "Example's own");
//! - Undo takes back every change made in Wizard Mode, a new place included.

use super::{JApp, Tab};
use crate::strata::Strata;
use crate::fetch::{self, Source, Square};
use crate::grid::{Grid, Img};
use crate::layers::ColourLayer;
use crate::objects::{Object3D, Scatter};
use crate::pipeline::{self, MapSettings, Surface, Worker};
use crate::raster::{RasterLayer, RasterStyle};
use crate::render3d::{self, Camera, View3D};
use eframe::egui::{self, Color32, RichText, Stroke, Vec2};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    /// the start page, asking which of the two to open
    Splash,
    Full,
    Wizard,
}

const BLUE: Color32 = Color32::from_rgb(23, 94, 133);
const DEEP_BLUE: Color32 = Color32::from_rgb(14, 74, 107);
const INK: Color32 = Color32::from_rgb(20, 34, 43);
const SOFT: Color32 = Color32::from_rgb(59, 76, 86);
const LINE: Color32 = Color32::from_rgb(207, 216, 220);
const CHOSEN: Color32 = Color32::from_rgb(227, 239, 245);
const NOTE_BG: Color32 = Color32::from_rgb(255, 243, 217);
const NOTE_INK: Color32 = Color32::from_rgb(74, 47, 0);

/// (tab, heading, what it is for, tooltip)
const TABS: [(&str, &str, &str, &str); 5] = [
    ("Place", "Where on earth?", "Find your place and pick how much land to show.", "Choose anywhere on earth"),
    ("Colour and Light", "Colour and Light", "Pick a look. You can change your mind at any time.", "How the land is coloured and lit"),
    ("Water, Clouds, and Ground", "Water, Clouds, and Ground", "Bring the landscape to life.", "Lakes and sea, sky, mist, and the texture of the land"),
    ("Labels", "Labels", "Tell people what they are looking at.", "A title, place names, a scale bar and more"),
    ("Final Scene", "Final Scene", "Drag the diorama to the view you like, then save it.", "Every way to save and share your diorama"),
];

/// The settings one row of choices is in charge of.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Group {
    Tall,
    Colour,
    Light,
    Water,
    Cloud,
    Air,
    Ground,
    Base,
    Thick,
}
const GROUPS: [Group; 9] = [Group::Tall, Group::Colour, Group::Light, Group::Water, Group::Cloud, Group::Air, Group::Ground, Group::Base, Group::Thick];
/// `selected`'s answer for the kept settings ("Yours")
const KEPT: usize = usize::MAX;
/// Water: the choice with its own slider
const SET_LEVEL: usize = 2;

impl Group {
    /// (name, tooltip) of each choice
    fn choices(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Group::Tall => &[
                ("True to life", "Real proportions: heights drawn at the same scale as distances"),
                ("A bit taller", "One and a half times as tall: easier to read"),
                ("Dramatic", "Three times as tall: good for gentle country"),
            ],
            Group::Colour => &[
                ("Satellite photo", "The real colours from space (Sentinel-2, free for any use with credit)"),
                ("Classic map", "Coloured by the way each slope faces the sun, like an old atlas. Press it to choose from eight sets of colours"),
                ("By height", "One colour for low ground, changing up to the summits. Press it to choose from eight sets of colours"),
                ("Plain model", "One colour all over, like an architect's model. Press it to choose from eight colours"),
                ("Rainforest", "Deep green forest down to the shore. From the Tasik Kenyir example"),
                ("Highland heather", "Grass, grey rock and purple heather. From the Ben MacDhui example"),
                ("Dry savanna", "Warm earth with scattered woodland. From the Kayira example"),
                ("Snowy peaks", "Forest below, bare rock, then snow on the tops. From the Red Lake example"),
            ],
            Group::Light => &[
                ("Morning", "Low sun from the east with long, soft shadows"),
                ("Midday", "High sun, clear colours and short shadows"),
                ("Golden hour", "Very low sun from the west and a warm sky"),
            ],
            Group::Water => &[
                ("None", "No water"),
                ("Automatic", "Finds the sea or the biggest lake for you"),
                ("Set level", "Shows a slider to raise or lower the water yourself"),
            ],
            Group::Cloud => &[
                ("Clear sky", "No clouds"),
                ("Puffy", "Fair-weather clouds with rounded tops (cumulus). Press again for a new pattern"),
                ("Wispy", "High, thin streaks (cirrus). Press again for a new pattern"),
                ("Overcast", "A low, lumpy sheet of cloud (stratocumulus). Press again for a new pattern"),
            ],
            Group::Air => &[
                ("Clear air", "No mist or haze: everything is crisp"),
                ("Valley mist", "Low mist lying in the valleys and over water, with the hills standing clear above it"),
                ("Soft haze", "Far land fades gently into the sky. Strongest when you look across the land from low down"),
                ("Both", "Mist in the valleys, and far land fading into the sky"),
            ],
            Group::Ground => &[
                ("As it is", "The land as it was measured"),
                ("Mountains", "Adds branching river valleys and scree"),
                ("Alpine", "Adds sharp ridges and crisp detail"),
                ("Canyons", "Adds terraces and flat-topped mesas"),
                ("Dunes", "Adds rows of desert dunes on the flatter ground"),
                ("Soft hills", "Smooths the land into folded hills"),
            ],
            Group::Base => &[
                ("Earth", "Dark brown soil, with a warm brown edge line"),
                ("Stone", "Mid grey rock, with a slightly darker edge line"),
                ("Sand", "Pale and warm, with a sandy edge line"),
                ("White", "Clean, like a museum model, with a faint edge line"),
                ("Brown layers", "Layers of brown and grey rock that follow the land. Press again for a new pattern"),
                ("Red canyon", "Level layers of orange and rust-red sandstone. Press again for a new pattern"),
                ("Limestone", "Layers of cream and soft grey rock. Press again for a new pattern"),
                ("Dark slate", "Thin, leaning layers of blue-grey rock. Press again for a new pattern"),
            ],
            Group::Thick => &[
                ("Thin", "A slim slab under the land"),
                ("Medium", "Chosen for you to suit the land"),
                ("Thick", "A chunky block under the land"),
            ],
        }
    }
}

/// Base colours and their edge lines: a shade of the same colour, so the edge shows without
/// standing out.
const BASES: [(&str, &str); 4] = [("#312005", "#5b452c"), ("#74746f", "#5c5c57"), ("#cdb88f", "#b19b72"), ("#efece4", "#d2cdc0")];
/// Sun direction, sun height and sky colour of each light.
const LIGHTS: [(f32, f32, &str); 3] = [(75.0, 18.0, "#f1e6de"), (330.0, 58.0, "#dcebf0"), (290.0, 11.0, "#f7dcb9")];
const GROUND: [&str; 6] = ["", "Eroded mountains", "Alpine", "Canyon mesas", "Desert dunes", "Rolling hills"];
const TALL: [f32; 3] = [1.0, 1.5, 3.0];

/// The colours of the Classic map, By height and Plain model looks (`Group::Colour` choices 1 to
/// 3), the usual one first: (name, palette). A palette is a built-in name or colours with commas
/// between them (for the Classic map: sunlit, shaded, left, right and level ground).
const SHADES: [[(&str, &str); 8]; 3] = [
    [
        ("Atlas green", "imhof1"),
        ("Meadow", "verdant"),
        ("Stone", "imhof4"),
        ("Desert", "desert"),
        ("Rust and slate", "imhof3"),
        ("Copper and teal", "imhof2"),
        ("Ice blue", "#f4fbff,#3f6d8e,#a9cde0,#6f9dbb,#cfe4ee"),
        ("Black and white", "bw"),
    ],
    [
        ("Green hills", "default"),
        ("Bright atlas", "terrain"),
        ("Autumn", "#3d5a40,#a3a847,#e0a83e,#b4532a,#f4e3d0"),
        ("Sand", "sand"),
        ("Sunset", "#2e1a47,#8a2f62,#e0604c,#f7b267,#fff1d0"),
        ("Violet to yellow", "viridis"),
        ("Ocean blue", "bathymetry"),
        ("Black to white", "grey"),
    ],
    [
        ("Ivory", "#efe9dd"),
        ("White", "#ffffff"),
        ("Gold", "#d9b56d"),
        ("Terracotta", "#c8775a"),
        ("Rose", "#dcb0ac"),
        ("Sage", "#a9b999"),
        ("Slate blue", "#8fa9bd"),
        ("Charcoal", "#55585c"),
    ],
];

/// (name, what it makes, the save button's words, the export)
const EXPORTS: [(&str, &str, &str, super::ExportKind); 7] = [
    ("3D picture", "The view as you see it now, as a PNG picture. Ready in a moment", "Save my picture…", super::ExportKind::Snapshot),
    ("Best quality picture", "Ray-traced sun and sky light with soft shadows. Takes a little while", "Make my best quality picture…", super::ExportKind::HighQuality),
    ("Turning film", "The camera circles your diorama, saved as an MP4 video", "Make my film…", super::ExportKind::Turntable),
    ("Web page", "A page anyone can turn and zoom in a browser (HTML)", "Save my web page…", super::ExportKind::Html),
    ("Flat map", "The shaded map from straight above, as a PNG picture", "Save my flat map…", super::ExportKind::Map),
    ("3D print", "A closed solid, ready for a 3D printer (STL)", "Save my 3D print file…", super::ExportKind::Stl),
    ("3D model", "For Blender and other 3D programs (OBJ with its colours as a picture)", "Save my 3D model…", super::ExportKind::Obj),
];
/// (name, tooltip, width in pixels, shape)
const SIZES: [(&str, &str, usize, &str); 3] = [
    ("Screen", "1920 pixels wide, in the shape of the view: for slides and social media", 1920, "view"),
    ("A4 print", "Sharp on a printed A4 page, landscape (3508 pixels wide)", 3508, "a4l"),
    ("Poster", "Sharp on a large A2 print, landscape (7016 pixels wide). Takes longer", 7016, "a4l"),
];

/// (preset key, picture)
const EXAMPLES: [(&str, &[u8]); 5] = [
    ("redlake", include_bytes!("../assets/wizard/redlake.jpg")),
    ("tasikkenyir", include_bytes!("../assets/wizard/tasikkenyir.jpg")),
    ("kayira", include_bytes!("../assets/wizard/kayira.jpg")),
    ("benmacdhui", include_bytes!("../assets/wizard/benmacdhui.jpg")),
    ("suungaaciq", include_bytes!("../assets/wizard/suungaaciq.jpg")),
];
const SPLASH: [&[u8]; 2] = [include_bytes!("../assets/wizard/splash_full.jpg"), include_bytes!("../assets/wizard/splash_wizard.jpg")];

/// Name of the wizard's own point layer files (place names).
const NAMES_FILE: &str = "place_names";

/// Settings kept as an extra choice.
#[derive(Clone)]
struct KeptOne {
    /// they came with a finished example, rather than being set by hand
    example: bool,
    from: Arc<Snap>,
}
type Kept = [Option<KeptOne>; GROUPS.len()];

macro_rules! snap {
    ($($f:ident: $t:ty),* $(,)?) => {
        /// The whole project at one moment (the large parts are shared, not copied): what Undo and
        /// the kept choices go back to.
        #[derive(Clone)]
        pub(super) struct Snap {
            $($f: $t,)*
            kept: Kept,
            picking: bool,
        }
        impl JApp {
            fn snap(&self) -> Snap {
                Snap { $($f: self.$f.clone(),)* kept: self.wiz.kept.clone(), picking: self.wiz.picking }
            }
            fn set_snap(&mut self, s: Snap) {
                $(self.$f = s.$f;)*
                self.wiz.kept = s.kept;
                self.wiz.picking = s.picking;
            }
        }
    };
}
snap! {
    original: Arc<Grid>, data_name: String, data_info: String, resolution: f32, flip: bool, swap: bool,
    is_sample: bool, base_cell: f32, cell_known: bool, default_zscale: f32, exag: f32,
    geo: Option<crate::vector::GeoRef>, data_path: Option<String>, data_sample: Option<(String, usize, u32)>,
    map: MapSettings, view: View3D, cam: Camera, clouds3d: bool, smooth: usize, terrain: crate::detail::TerrainDetail,
    objects: Vec<Object3D>, scatters: Vec<Scatter>, extras: crate::hq::SnapshotExtras,
    legend: crate::vector::LegendSettings, base_src: Option<(String, Arc<Img>)>, base_look: crate::grid::PictureLook,
    notes: String, custom_tex: Option<Arc<Img>>, custom_hm: Option<Arc<Grid>>, map_override: Option<Arc<Img>>,
    project_path: Option<PathBuf>, last_saved_code: String, preset_kind: String, sample_kind: String,
    code: String, code_snapshot: String,
}

fn same_arc<T>(a: &Option<Arc<T>>, b: &Option<Arc<T>>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        _ => false,
    }
}

/// What the choices need to know about the place: its heights, water level and size.
#[derive(Clone)]
struct Land {
    key: usize,
    lo: f32,
    hi: f32,
    /// where the sea or the biggest lake stands (None: no water found)
    level: Option<f32>,
    cell: f32,
    side: usize,
    /// the satellite picture of this place, once it is here
    sat: Option<RasterLayer>,
}

impl Land {
    fn of(g: &Arc<Grid>, cell: f32) -> Land {
        let (lo, hi) = g.min_max();
        Land { key: Arc::as_ptr(g) as usize, lo, hi, level: water_level(g), cell, side: g.w.max(g.h), sat: None }
    }
    fn span(&self) -> f32 {
        (self.hi - self.lo).max(1.0)
    }
}

/// A satellite picture as the wizard shows it: a little brighter than it comes, because the
/// diorama's shadows are laid over it.
/// `sharpen`: how crisp it was made before.
fn photo(data: Arc<crate::raster::Raster>, sharpen: f32) -> RasterLayer {
    let style = RasterStyle { gamma: 1.5, sharpen, ..RasterStyle::for_raster(&data) };
    RasterLayer { data, style }
}

/// The level of the sea, or of the largest lake: large areas of elevation data that are exactly
/// flat are water. None when there is no such area.
fn water_level(g: &Grid) -> Option<f32> {
    let n = g.w * g.h;
    if n < 9 {
        return None;
    }
    // ground at or below zero over a fair share of the map, with land above: the sea
    let (lo, hi) = g.min_max();
    if lo <= 0.0 && hi > 0.0 {
        let sea = g.data.iter().filter(|v| v.is_finite() && **v <= 0.0).count();
        if sea * 50 > n {
            return Some(0.0);
        }
    }
    // cells level with their neighbours, counted by height (to 0.1)
    let mut bins: std::collections::HashMap<i32, usize> = Default::default();
    for y in 1..g.h {
        for x in 1..g.w {
            let v = g.data[y * g.w + x];
            if v.is_finite() && (v - g.data[y * g.w + x - 1]).abs() < 0.05 && (v - g.data[(y - 1) * g.w + x]).abs() < 0.05 {
                *bins.entry((v * 10.0).round() as i32).or_default() += 1;
            }
        }
    }
    let count = |k: i32| (-5..=5).map(|d| bins.get(&(k + d)).copied().unwrap_or(0)).sum::<usize>();
    let (best, cells) = bins.keys().map(|&k| (k, count(k))).max_by_key(|&(k, c)| (c, -k))?;
    // (a little above the flat cells, so the whole lake is covered)
    (cells * 200 > n).then_some(best as f32 / 10.0 + 0.5)
}

/// The colour of an edge line that goes with a base colour: the same hue, a step lighter on dark
/// bases and a step darker on light ones.
fn edge_for(base: &str) -> String {
    let c = crate::grid::parse_color(base).unwrap_or([0.2, 0.13, 0.02]);
    let lum = 0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2];
    let f = |v: f32| ((if lum < 0.4 { v + (0.75 - v) * 0.24 } else { v * 0.86 }) * 255.0).round().clamp(0.0, 255.0) as u8;
    format!("#{:02x}{:02x}{:02x}", f(c[0]), f(c[1]), f(c[2]))
}

/// The four painted looks: the samples' own colour layers, with their altitudes moved from the
/// sample's heights (water level to top) to this place's.
fn painted(i: usize, land: &Land) -> (Surface, &'static str, Vec<ColourLayer>) {
    // the sample's water level and highest point
    let (from_lo, from_hi) = match i {
        4 => (200.0, 1196.2),
        5 => (409.1, 1306.0),
        6 => (360.0, 1349.1),
        _ => (77.0, 759.0),
    };
    let to_lo = land.level.unwrap_or(land.lo).clamp(land.lo, land.hi);
    let k = (land.hi - to_lo).max(1.0) / (from_hi - from_lo);
    let alt = |v: f32| to_lo + (v - from_lo) * k;
    // how much the layers raise the ground suits 30 m cells; other sizes in proportion
    let up = (land.cell / 30.0).clamp(0.2, 4.0);
    let base = |name: &str, color: &str, coverage: f32| ColourLayer { name: name.into(), color: color.into(), coverage, ..Default::default() };
    match i {
        4 => {
            let mut a = base("Sand", "#fbeace", 0.19);
            (a.opacity, a.seed) = (0.47, 18);
            let mut b = base("Forest", "#376205", 0.8);
            (b.color2, b.color_scale, b.roughness, b.contrast) = ("#5a9525".into(), 60.0, 0.35, 0.2);
            (b.limit_min_alt, b.min_alt, b.min_alt_fuzzy) = (true, alt(200.0), 55.0 * k);
            (b.displace, b.displace_roughness, b.displace_size) = (20.0 * up, 0.83, 1.15);
            (Surface::Sphere, "desert", vec![a, b])
        }
        5 => {
            let mut rock = base("Rock", "#aea79c", 0.55);
            (rock.color2, rock.color_scale, rock.breakup, rock.seed) = ("#8d8579".into(), 22.0, 0.33, 35);
            let mut gravel = base("Gravel", "#8a8378", 0.43);
            (gravel.opacity, gravel.favour, gravel.breakup, gravel.seed) = (0.75, -1.0, 0.0, 52);
            let gentle = |mut l: ColourLayer, slope: f32| {
                (l.limit_max_slope, l.max_slope, l.max_slope_fuzzy, l.favour) = (true, slope, 10.0, -0.15);
                (l.breakup, l.feature_scale, l.roughness, l.contrast, l.warp) = (0.5, 120.0, 0.77, 0.2, 0.64);
                l.seed = 18;
                l
            };
            let mut dirt = gentle(base("Dirt", "#987c37", 1.0), 24.5);
            (dirt.color2, dirt.color_scale) = ("#987c37".into(), 95.0);
            let mut grass = gentle(base("Grass", "#cff2a0", 0.61), 24.5);
            (grass.color2, grass.color_scale) = ("#b7e484".into(), 95.0);
            let mut heather = gentle(base("Heather", "#de35f3", 0.3), 15.0);
            (heather.opacity, heather.breakup, heather.feature_scale, heather.contrast, heather.seed, heather.variation) = (0.68, 0.96, 220.0, 0.41, 96, 0.41);
            let mut trees = gentle(base("Trees", "#34480c", 0.31), 24.5);
            (trees.color2, trees.color_scale, trees.favour, trees.breakup, trees.feature_scale) = ("#495f26".into(), 120.0, -0.3, 0.6, 280.0);
            (trees.roughness, trees.contrast, trees.seed, trees.variation) = (0.62, 0.8, 40, 0.43);
            (trees.displace, trees.displace_roughness, trees.displace_size) = (40.0 * up, 1.0, 2.0);
            (Surface::Constant, "#c8bfbf", vec![rock, gravel, dirt, grass, heather, trees])
        }
        6 => {
            let mut wood = base("Woodland", "#4f6b2a", 0.75);
            (wood.opacity, wood.color2, wood.color_scale, wood.color_contrast) = (0.85, "#6f7f3a".into(), 80.0, 1.4);
            (wood.limit_min_alt, wood.min_alt, wood.min_alt_fuzzy) = (true, alt(372.0), 12.0 * k);
            (wood.limit_max_alt, wood.max_alt, wood.max_alt_fuzzy) = (true, alt(1150.0), 120.0 * k);
            (wood.limit_max_slope, wood.max_slope, wood.max_slope_fuzzy) = (true, 32.0, 10.0);
            (wood.breakup, wood.feature_scale, wood.roughness, wood.contrast, wood.seed, wood.variation, wood.warp) = (0.6, 60.0, 0.6, 0.6, 7, 0.25, 0.4);
            (wood.displace, wood.displace_roughness, wood.displace_size) = (12.0 * up, 0.9, 1.5);
            let mut trees = base("Trees", "#0b622c", 0.13);
            (trees.limit_max_alt, trees.max_alt, trees.max_alt_fuzzy, trees.seed) = (true, alt(566.0), 81.0 * k, 18);
            (trees.displace, trees.displace_roughness, trees.displace_size) = (30.0 * up, 0.7, 2.0);
            (Surface::Sphere, "desert", vec![wood, trees])
        }
        _ => {
            let mut rock = base("Rock", "#8a8378", 1.0);
            (rock.color2, rock.color_scale, rock.color_contrast) = ("#61584a".into(), 70.0, 1.25);
            (rock.limit_min_alt, rock.min_alt, rock.min_alt_fuzzy) = (true, alt(248.6), 145.0 * k);
            (rock.breakup, rock.feature_scale, rock.contrast, rock.warp) = (0.3, 22.0, 0.2, 0.36);
            let mut snow = base("Snow", "#f1f0ee", 1.0);
            (snow.limit_min_alt, snow.min_alt, snow.min_alt_fuzzy, snow.favour) = (true, alt(430.0), 100.0 * k, -0.3);
            (snow.breakup, snow.feature_scale, snow.roughness, snow.contrast, snow.seed) = (0.65, 35.0, 0.78, 0.2, 41);
            let mut forest = base("Forest", "#1f5a1a", 0.95);
            (forest.opacity, forest.color2, forest.color_scale, forest.color_contrast) = (0.85, "#427b3e".into(), 60.0, 1.8);
            (forest.limit_min_alt, forest.min_alt, forest.min_alt_fuzzy) = (true, alt(68.0), 83.0 * k);
            (forest.limit_max_alt, forest.max_alt, forest.max_alt_fuzzy) = (true, alt(373.0), 85.0 * k);
            (forest.breakup, forest.feature_scale, forest.roughness, forest.contrast, forest.seed) = (0.63, 35.0, 0.65, 0.2, 35);
            (forest.displace, forest.displace_roughness, forest.displace_size) = (30.0 * up, 0.7, 2.0);
            (Surface::Sphere, "verdant", vec![rock, snow, forest])
        }
    }
}

impl Snap {
    fn raster_shown(&self) -> Option<&RasterLayer> {
        self.map.raster.as_ref().filter(|r| r.style.show)
    }

    /// Whether two projects have the same settings in a group.
    fn same(&self, o: &Snap, g: Group) -> bool {
        let (a, b) = (&self.map, &o.map);
        match g {
            Group::Tall => (self.exag - o.exag).abs() < 1e-3,
            Group::Colour => {
                a.surface == b.surface
                    && match a.surface {
                        Surface::Sphere => a.palette == b.palette && a.custom == b.custom && a.colorintensity == b.colorintensity,
                        Surface::Height => a.height_palette == b.height_palette,
                        Surface::Constant => a.constant_color == b.constant_color,
                    }
                    && a.colour_layers == b.colour_layers
                    && self.raster_shown() == o.raster_shown()
            }
            Group::Light => (a.sun_angle - b.sun_angle).abs() < 0.01 && (a.sun_altitude - b.sun_altitude).abs() < 0.01 && self.view.background == o.view.background,
            Group::Water => {
                let on = |s: &Snap| (s.view.water, s.map.water2d);
                on(self) == on(o) && (on(self) == (false, false) || (a.water_by_level == b.water_by_level && a.water_level == b.water_level))
            }
            Group::Cloud => {
                // (the clouds' own sun belongs to the light)
                let strip = |s: &Snap| crate::clouds::CloudParams { sun_altitude: 0.0, sun_angle: 0.0, ..s.map.clouds.clone() };
                self.clouds3d == o.clouds3d && a.cloud_shadows == b.cloud_shadows && (!(self.clouds3d || a.cloud_shadows) || strip(self) == strip(o))
            }
            Group::Air => {
                let (a, b) = (&self.view, &o.view);
                a.mist.on == b.mist.on && (!a.mist.on || a.mist == b.mist) && a.haze.on == b.haze.on && (!a.haze.on || a.haze == b.haze)
            }
            Group::Ground => {
                let (a, b) = (&self.terrain, &o.terrain);
                a.beta == b.beta && (a.beta.is_empty() || a.beta_refine == b.beta_refine)
            }
            Group::Base => {
                self.view.solid == o.view.solid
                    && self.view.solidcolor == o.view.solidcolor
                    && self.view.solidlinecolor == o.view.solidlinecolor
                    && self.view.strata.same(&o.view.strata)
                    && self.base_src.as_ref().map(|b| &b.0) == o.base_src.as_ref().map(|b| &b.0)
                    && (self.base_src.is_none() || self.base_look == o.base_look)
            }
            Group::Thick => self.view.soliddepth == o.view.soliddepth,
        }
    }

    /// Whether the colours are the same but for how crisp the picture is: that is the slider's.
    fn same_colours(&self, o: &Snap) -> bool {
        let mut t = self.clone();
        if let (Some(a), Some(b)) = (&mut t.map.raster, &o.map.raster) {
            (a.style.sharpen, a.style.sharpen_radius) = (b.style.sharpen, b.style.sharpen_radius);
        }
        t.same(o, Group::Colour)
    }

    /// Take a group's settings from another project.
    fn take(&mut self, o: &Snap, g: Group) {
        let (a, b) = (&mut self.map, &o.map);
        match g {
            Group::Tall => self.exag = o.exag,
            Group::Colour => {
                a.surface = b.surface;
                a.palette = b.palette.clone();
                a.custom = b.custom.clone();
                a.colorintensity = b.colorintensity;
                a.height_palette = b.height_palette.clone();
                a.constant_color = b.constant_color.clone();
                a.colour_layers = b.colour_layers.clone();
                a.raster = b.raster.clone();
                // a picture made by hand-written code comes back too
                self.custom_tex = o.custom_tex.clone();
                self.custom_hm = o.custom_hm.clone();
                self.map_override = o.map_override.clone();
            }
            Group::Light => {
                a.sun_angle = b.sun_angle;
                a.sun_altitude = b.sun_altitude;
                a.clouds.sun_angle = b.clouds.sun_angle;
                a.clouds.sun_altitude = b.clouds.sun_altitude;
                self.view.background = o.view.background.clone();
            }
            Group::Water => {
                self.view.water = o.view.water;
                a.water2d = b.water2d;
                a.water_by_level = b.water_by_level;
                a.water_level = b.water_level;
            }
            Group::Cloud => {
                self.clouds3d = o.clouds3d;
                a.cloud_shadows = b.cloud_shadows;
                a.clouds = crate::clouds::CloudParams { sun_angle: a.clouds.sun_angle, sun_altitude: a.clouds.sun_altitude, ..b.clouds.clone() };
            }
            Group::Air => {
                self.view.mist = o.view.mist.clone();
                self.view.haze = o.view.haze.clone();
            }
            Group::Ground => {
                self.terrain.beta = o.terrain.beta.clone();
                self.terrain.beta_refine = o.terrain.beta_refine;
            }
            Group::Base => {
                self.view.solid = o.view.solid;
                self.view.solidcolor = o.view.solidcolor.clone();
                self.view.solidlinecolor = o.view.solidlinecolor.clone();
                self.view.strata = o.view.strata.clone();
                self.base_src = o.base_src.clone();
                self.base_look = o.base_look.clone();
            }
            Group::Thick => self.view.soliddepth = o.view.soliddepth,
        }
    }

    /// Make a choice: change this group's settings, and only them.
    fn choose(&mut self, g: Group, i: usize, land: &Land) {
        let m = &mut self.map;
        match g {
            Group::Tall => self.exag = TALL[i],
            Group::Colour => {
                if let Some(r) = &mut m.raster {
                    r.style.show = false;
                }
                m.colour_layers.clear();
                match i {
                    0 => {
                        m.surface = Surface::Constant;
                        m.constant_color = "#ffffff".into();
                        if let Some(s) = &land.sat {
                            let mut s = s.clone();
                            // (how crisp it is stays as it was set)
                            if let Some(r) = m.raster.as_ref().filter(|r| Arc::ptr_eq(&r.data, &s.data)) {
                                (s.style.sharpen, s.style.sharpen_radius) = (r.style.sharpen, r.style.sharpen_radius);
                            }
                            m.raster = Some(s);
                        }
                    }
                    1..=3 => self.shade(i, 0),
                    _ => {
                        let (s, colour, layers) = painted(i, land);
                        m.surface = s;
                        if s == Surface::Constant {
                            m.constant_color = colour.into();
                        } else {
                            (m.palette, m.colorintensity) = (colour.into(), 1.0);
                        }
                        m.colour_layers = layers;
                    }
                }
            }
            Group::Light => {
                let (angle, height, sky) = LIGHTS[i];
                self.set_sun(angle, height);
                self.view.background = sky.into();
            }
            Group::Water => {
                let on = i > 0 && (i == SET_LEVEL || land.level.is_some());
                self.view.water = on;
                m.water2d = on;
                m.water_by_level = true;
                if let (1, Some(l)) = (i, land.level) {
                    m.water_level = l;
                }
            }
            Group::Cloud => {
                self.clouds3d = i > 0;
                m.cloud_shadows = i > 0;
                if i > 0 {
                    m.cloud_shadow_darken = 0.3;
                    let c = &m.clouds;
                    let (over, span) = (land.hi, land.span());
                    let keep = crate::clouds::CloudParams { sun_angle: c.sun_angle, sun_altitude: c.sun_altitude, seed: 7, fractal_levels: 12, ..Default::default() };
                    m.clouds = match i {
                        1 => crate::clouds::CloudParams {
                            start_altitude: over + span * 0.02, end_altitude: over + span * 0.35, cloud_cover: 0.42, layers: 14, frequency: 0.005,
                            taper: 0.7, edge_sharpness: 0.5, warp: 0.5, wisps: 0.3, light_propagation: 0.6, silver_lining: 0.5, sky_light: 0.4, ..keep
                        },
                        2 => crate::clouds::CloudParams {
                            start_altitude: over + span * 0.9, end_altitude: over + span * 0.95, cloud_cover: 0.5, layers: 3, frequency: 0.02,
                            warp: 0.5, wisps: 0.6, light_propagation: 0.9, silver_lining: 0.7, sky_light: 0.3, streak: 0.85, density: 0.7, attenuation_coef: 0.3, ..keep
                        },
                        _ => crate::clouds::CloudParams {
                            start_altitude: over + span * 0.1, end_altitude: over + span * 0.25, cloud_cover: 0.65, layers: 10, frequency: 0.006,
                            taper: 0.3, edge_sharpness: 0.3, warp: 0.7, wisps: 0.2, light_propagation: 0.4, silver_lining: 0.3, sky_light: 0.5, ..keep
                        },
                    };
                }
            }
            Group::Air => {
                self.view.mist = crate::mist::Mist { on: i == 1 || i == 3, ..Default::default() };
                self.view.haze = crate::mist::Haze { on: i >= 2, ..Default::default() };
            }
            Group::Ground => {
                self.terrain.beta = crate::beta::preset(GROUND[i]);
                if i > 0 {
                    // a finer grid shows the texture better, on places small enough to stay quick
                    self.terrain.beta_refine = if land.side <= 520 { 2 } else { 1 };
                }
            }
            Group::Base => {
                self.view.solid = true;
                let strata = &mut self.view.strata;
                match i.checked_sub(BASES.len()) {
                    // rock layers, in front of a base in the colour of the deep rock
                    Some(rock) => {
                        // (a transparency, a sharpness and a natural detail set with the sliders stay)
                        let detail = strata.on.then(|| (0..crate::strata::PRESETS.len()).find(|&i| strata.spot == Strata::preset(i, 1).spot).and_then(|i| strata.detail(i))).flatten();
                        *strata = strata.restyled(rock);
                        if let Some(d) = detail {
                            strata.set_detail(rock, d);
                        }
                        self.view.solidcolor = strata.colors[3].clone();
                        self.view.solidlinecolor = Some(edge_for(&strata.colors[2]));
                    }
                    None => {
                        strata.on = false;
                        self.view.solidcolor = BASES[i].0.into();
                        self.view.solidlinecolor = Some(BASES[i].1.into());
                    }
                }
                self.base_src = None;
            }
            Group::Thick => {
                self.view.soliddepth = match i {
                    0 => Some(land.lo - land.span() * 0.15),
                    1 => None,
                    _ => Some(land.lo - land.span() * 0.9),
                }
            }
        }
    }

    /// Colour the Classic map, By height or Plain model look (1 to 3) with one of its `SHADES`.
    fn shade(&mut self, look: usize, i: usize) {
        let (m, colours) = (&mut self.map, SHADES[look - 1][i].1);
        match look {
            1 => {
                (m.surface, m.colorintensity) = (Surface::Sphere, 1.0);
                let own: Vec<String> = colours.split(',').map(|c| c.to_string()).collect();
                match <[String; 5]>::try_from(own) {
                    Ok(c) => (m.palette, m.custom) = ("custom".into(), c),
                    Err(_) => m.palette = colours.into(),
                }
            }
            2 => (m.surface, m.height_palette) = (Surface::Height, colours.into()),
            _ => (m.surface, m.constant_color) = (Surface::Constant, colours.into()),
        }
    }

    /// Which of a look's `SHADES` the colours are now.
    fn shade_now(&self, look: usize, land: &Land) -> Option<usize> {
        (0..SHADES[look - 1].len()).find(|&i| {
            let mut t = self.clone();
            t.choose(Group::Colour, look, land);
            t.shade(look, i);
            self.same(&t, Group::Colour)
        })
    }

    /// Move the sun (for the land and the clouds alike).
    fn set_sun(&mut self, angle: f32, height: f32) {
        self.map.sun_angle = angle;
        self.map.sun_altitude = height;
        self.map.clouds.sun_angle = angle;
        self.map.clouds.sun_altitude = height.max(30.0);
    }

    /// The cloud coverage that comes with one of the wizard's clouds.
    fn usual_cover(&self, i: usize, land: &Land) -> f32 {
        let mut t = self.clone();
        t.choose(Group::Cloud, i, land);
        t.map.clouds.cloud_cover
    }

    /// Put one of the wizard's clouds in the sky, with a new pattern each time. A coverage that
    /// was set with the slider stays, also after a clear sky.
    fn new_clouds(&mut self, i: usize, land: &Land) {
        let (pattern, cover) = (self.map.clouds.seed, self.map.clouds.cloud_cover);
        let mut t = self.clone();
        t.kept = Default::default();
        (t.clouds3d, t.map.cloud_shadows) = (true, true);
        let was = t.selected(Group::Cloud, land).filter(|&w| w != KEPT);
        let set = was.is_some_and(|w| self.usual_cover(w, land) != cover);
        self.choose(Group::Cloud, i, land);
        if i > 0 {
            // (the numbers run through all of 0 to 1000)
            self.map.clouds.seed = (pattern + 379) % 1001;
            if set {
                self.map.clouds.cloud_cover = cover;
            }
        }
    }

    /// Which choice a group's settings are: one of the wizard's, the kept ones, or neither.
    fn selected(&self, g: Group, land: &Land) -> Option<usize> {
        let kept = || self.kept[g as usize].as_ref().is_some_and(|k| if g == Group::Colour { self.same_colours(&k.from) } else { self.same(&k.from, g) });
        // (a cloud pattern set by hand is worth keeping, though any pattern counts as "Puffy")
        if g == Group::Cloud && kept() {
            return Some(KEPT);
        }
        for i in 0..g.choices().len() {
            if (g == Group::Water && i == SET_LEVEL) || (g == Group::Colour && i == 0 && land.sat.is_none()) {
                continue;
            }
            if g == Group::Colour && (1..=3).contains(&i) {
                if self.shade_now(i, land).is_some() {
                    return Some(i);
                }
                continue;
            }
            let mut t = self.clone();
            t.choose(g, i, land);
            if g == Group::Colour && i == 0 {
                if self.same_colours(&t) {
                    return Some(0);
                }
                continue;
            }
            if g == Group::Cloud {
                // (any pattern, and any amount: that is the slider's)
                t.map.clouds.seed = self.map.clouds.seed;
                t.map.clouds.cloud_cover = self.map.clouds.cloud_cover;
            }
            if g == Group::Base {
                // (any pattern of the layers, and any transparency: that is the slider's)
                let own = &self.view.strata;
                let s = &mut t.view.strata;
                (s.seed, s.fade) = (own.seed, own.fade);
                if let Some(rock) = i.checked_sub(BASES.len()) {
                    s.set_detail(rock, 0.5);
                    if own.detail(rock).is_some() {
                        (s.grain, s.veins, s.inclusions) = (own.grain, own.veins, own.inclusions);
                    }
                }
            }
            if self.same(&t, g) {
                return Some(i);
            }
        }
        if kept() {
            return Some(KEPT);
        }
        // clouds of their own with another amount are still their own
        if g == Group::Cloud && self.clouds3d {
            if let Some(k) = &self.kept[g as usize] {
                let mut t = self.clone();
                t.map.clouds.cloud_cover = k.from.map.clouds.cloud_cover;
                if t.same(&k.from, g) {
                    return Some(KEPT);
                }
            }
        }
        // any other level is the slider's
        (g == Group::Water && self.view.water && self.map.water2d && self.map.water_by_level).then_some(SET_LEVEL)
    }

    /// Keep every group's settings that aren't one of the wizard's choices as a choice of their own
    /// (only the groups that changed since `since`, when given).
    fn keep_own(&mut self, land: &Land, example: bool, since: Option<&Snap>) {
        let from = Arc::new(Snap { kept: Default::default(), ..self.clone() });
        for g in GROUPS {
            // a picture made by code counts as colours of the person's own
            let by_code = g == Group::Colour && !example && self.custom_tex.is_some() && since.map(|s| !same_arc(&s.custom_tex, &self.custom_tex)).unwrap_or(true);
            if since.is_some_and(|s| self.same(s, g)) && !by_code {
                continue;
            }
            // (a coverage of their own needs no keeping on the way in: it stays whichever cloud is pressed)
            let by_hand = since.is_some()
                && (g == Group::Cloud && self.clouds3d
                    // (their own colours, with the picture made crisper or softer since)
                    || g == Group::Colour && self.selected(g, land) == Some(KEPT));
            if by_code || by_hand || self.selected(g, land).is_none() {
                self.kept[g as usize] = Some(KeptOne { example, from: from.clone() });
            }
        }
    }

    /// Whether anything Wizard Mode can change differs (the camera and open step don't count).
    fn differs(&self, o: &Snap) -> bool {
        GROUPS.iter().any(|&g| !self.same(o, g))
            || !Arc::ptr_eq(&self.original, &o.original)
            || self.scatters != o.scatters
            || self.extras != o.extras
            || self.legend != o.legend
            || self.map.vectors != o.map.vectors
            || self.view.scalebar != o.view.scalebar
            || self.view.compass != o.view.compass
            || !same_arc(&self.custom_tex, &o.custom_tex)
    }

    /// Stand the north arrow at the edge opposite the scale bar, unless it was moved by hand
    /// (it starts at the south-east corner). It never stays on the scale bar's own edge.
    fn arrow_opposite(&mut self) {
        let v = &mut self.view;
        if v.compass_position == "SE" || v.compass_position == v.sb_position {
            v.compass_position = match v.sb_position.as_str() {
                "N" => "S",
                "E" => "W",
                "S" => "N",
                _ => "E",
            }
            .into();
        }
    }

    fn names_layer(&self) -> Option<usize> {
        self.map.vectors.iter().position(|l| Path::new(&l.data.path).file_name().is_some_and(|f| f.to_string_lossy().starts_with(NAMES_FILE)))
    }
}

/// The full program's Wizard Mode button, flashing after a swap from there.
#[derive(Clone, Copy, PartialEq)]
enum Flash {
    Off,
    /// from the next time the button is drawn
    Due,
    Since(f64),
}
const FLASH_SECONDS: f64 = 2.0;

/// How strongly the button glows, 0 to 1: four soft flashes (two a second, gentle on the eyes),
/// starting and ending at its usual colour.
fn flash_glow(t: f64) -> f32 {
    (0.5 - 0.5 * (t * 4.0 * std::f64::consts::PI).cos()) as f32
}

struct ThumbJob {
    key: ThumbKey,
    which: usize,
    hm: Arc<Grid>,
    map: MapSettings,
    view: View3D,
}
/// What the little pictures are drawn from: data, height, water, base colour, satellite picture.
type ThumbKey = (usize, u32, bool, u32, String, usize);

/// What Wizard Mode is doing with a place.
enum Making {
    /// fetching the heights (true = tried GMRT, the 30 m source is next if it fails)
    Heights { gmrt: bool, name: String },
    /// fetching the satellite picture: use it when it is here, unless other colours were chosen
    /// meanwhile (`asked`: the person pressed Satellite photo, so always)
    Photo { asked: bool },
}

pub struct Wizard {
    pub mode: Mode,
    tab: usize,
    /// choosing a place on the map (instead of looking at the diorama)
    picking: bool,
    kept: Kept,
    undo: Vec<Snap>,
    /// a drag or some typing is going on: one step for Undo
    gesture: bool,
    /// the project as Wizard Mode left it, to see what the full program changed
    left: Option<Snap>,
    land: Option<Land>,
    making: Option<Making>,
    /// a finished example is loading, or (`example` false) a project that was dropped in
    opening: bool,
    example: bool,
    level: Option<f32>,
    /// the colours last used for each of the three looks that have a choice of them
    shades: [usize; 3],
    title: String,
    /// projects saved last, newest first
    saved: Vec<PathBuf>,
    /// the name of the place in the project being opened
    opening_name: Option<String>,
    place: String,
    place_at: Option<(f64, f64)>,
    export: usize,
    size: usize,
    note: (String, bool),
    seen_output: usize,
    remember: bool,
    flash: Flash,
    /// the full program's Lock view and Pause, put back when leaving
    paused: (bool, bool),
    /// the starting scene's code: while the project still matches it, there is nothing to keep
    start_code: Option<String>,
    /// open in Wizard Mode straight away (the remembered choice)
    go_wizard: bool,
    worker: Worker<ThumbJob, (ThumbKey, usize, egui::ColorImage)>,
    thumb_key: Option<ThumbKey>,
    thumb_todo: Vec<usize>,
    /// how crisp the satellite photo was last made, for the next place's photo
    sharpen: f32,
    thumbs: Vec<Option<egui::TextureHandle>>,
    pictures: Vec<egui::TextureHandle>,
    /// steps for automatic checks (JT_WIZARD)
    script: Vec<String>,
}

/// A place without a name, such as "45.98° N, 7.66° E".
fn coordinates(lat: f64, lon: f64) -> String {
    format!("{:.2}° {}, {:.2}° {}", lat.abs(), if lat < 0.0 { "S" } else { "N" }, lon.abs(), if lon < 0.0 { "W" } else { "E" })
}

/// Where Wizard Mode keeps the places it downloads and the names typed on them.
fn places_dir() -> PathBuf {
    if cfg!(target_arch = "wasm32") {
        PathBuf::from("/local/places")
    } else {
        JApp::autosave_file().with_file_name("places")
    }
}
/// The remembered answer of the start page.
fn start_file() -> PathBuf {
    if cfg!(target_arch = "wasm32") {
        PathBuf::from("/local/start_mode.txt")
    } else {
        JApp::autosave_file().with_file_name("start_mode.txt")
    }
}

/// How many saved projects are remembered (the first few are shown).
const SAVED_KEPT: usize = 12;
/// Before a path in `preset_ask`: the question is about a saved project.
pub(super) const SAVED_PROJECT: &str = "project:";

/// The list of projects saved last, newest first, one path a line.
fn saved_list() -> PathBuf {
    if cfg!(target_arch = "wasm32") {
        PathBuf::from("/local/saved_projects.txt")
    } else {
        JApp::autosave_file().with_file_name("saved_projects.txt")
    }
}
/// A saved project's name as people read it ("Red_Lake_sodcomplex.R" is "Red Lake").
pub(super) fn project_label(p: &Path) -> String {
    let s = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    s.trim_end_matches("_sodcomplex").replace('_', " ").trim().to_string()
}
/// A name that can be a file's on any system.
fn file_words(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_control() || "\\/:*?\"<>|.".contains(c) { ' ' } else { c }).collect();
    let s = s.split_whitespace().collect::<Vec<_>>().join("_");
    if s.is_empty() { "project".into() } else { s.chars().take(60).collect() }
}
/// The elevation file a project's code opens, if it opens one.
fn project_data(code: &str) -> Option<&str> {
    let rest = code.lines().find_map(|l| l.trim_start().strip_prefix("use_heightmap(\""))?;
    rest.split_once('"').map(|(p, _)| p)
}
/// The place's name in the first line of a project's code.
fn project_place(code: &str) -> Option<&str> {
    let (_, n) = code.lines().next()?.split_once("made from the panel settings (")?;
    n.strip_suffix(')').filter(|n| !n.is_empty())
}

impl Wizard {
    /// `quiet`: opened with a file, a script or for an automatic check, so no start page.
    pub fn new(ctx: &egui::Context, quiet: bool) -> Wizard {
        let saved = crate::vfs::read_to_string(start_file()).unwrap_or_default();
        let script: Vec<String> = std::env::var("JT_WIZARD").map(|s| s.split(';').rev().map(|x| x.trim().to_string()).collect()).unwrap_or_default();
        let mode = if !script.is_empty() {
            Mode::Splash
        } else if quiet {
            Mode::Full
        } else {
            match saved.trim() {
                "full" => Mode::Full,
                _ => Mode::Splash,
            }
        };
        let worker = Worker::new(ctx.clone(), |j: ThumbJob, _: &dyn Fn(&str)| {
            let tex = Arc::new(pipeline::compute(&j.hm, 1, &j.map, &mut pipeline::Cache::default(), &|_| {}));
            let scene = render3d::build_scene(&j.hm, tex, &j.view, &[], None, None, 180);
            let cam = Camera { theta: 40.0, phi: 34.0, zoom: 0.5, fov: 33.6, pan: [0.0, 0.0] };
            let img = render3d::render(&scene, &cam, 176, 112, 2);
            (j.key, j.which, egui::ColorImage::from_rgba_unmultiplied([img.w, img.h], &render3d::to_srgb_bytes(&img)))
        });
        Wizard {
            mode,
            tab: 0,
            picking: true,
            kept: Default::default(),
            undo: Vec::new(),
            gesture: false,
            left: None,
            land: None,
            making: None,
            opening: false,
            example: false,
            level: None,
            shades: [0; 3],
            title: String::new(),
            saved: crate::vfs::read_to_string(saved_list()).unwrap_or_default().lines().map(PathBuf::from).filter(|p| crate::vfs::metadata(p).is_ok()).take(SAVED_KEPT).collect(),
            opening_name: None,
            place: String::new(),
            place_at: None,
            export: 0,
            size: 0,
            note: (String::new(), false),
            seen_output: 0,
            remember: !saved.trim().is_empty(),
            flash: Flash::Off,
            paused: (false, false),
            // (a project opened with the program is somebody's work, not the starting scene)
            start_code: (quiet && script.is_empty()).then(String::new),
            go_wizard: !quiet && script.is_empty() && saved.trim() == "wizard",
            worker,
            thumb_key: None,
            thumb_todo: Vec::new(),
            sharpen: 0.0,
            thumbs: vec![None; Group::Colour.choices().len()],
            pictures: Vec::new(),
            script,
        }
    }
}

// ------------------------------------------------------------------ the project and the modes

impl JApp {
    pub(super) fn wizard_on(&self) -> bool {
        self.wiz.mode == Mode::Wizard
    }

    fn land(&mut self) -> Land {
        let key = Arc::as_ptr(&self.original) as usize;
        if self.wiz.land.as_ref().map(|l| l.key) != Some(key) {
            self.wiz.land = Some(Land::of(&self.original, self.base_cell));
        }
        let land = self.wiz.land.as_mut().unwrap();
        // a satellite picture that is already on this place (from the full program, or a saved project)
        if land.sat.is_none() {
            if let Some(r) = self.map.raster.as_ref().filter(|r| r.data.path.contains("cloudless")) {
                land.sat = Some(photo(r.data.clone(), r.style.sharpen));
            }
        }
        land.clone()
    }

    /// Put a project (or a changed copy of this one) on the screen.
    fn put(&mut self, mut s: Snap) {
        let new_ground = !Arc::ptr_eq(&s.original, &self.original)
            || s.terrain != self.terrain
            || (s.resolution, s.flip, s.swap) != (self.resolution, self.flip, self.swap)
            || (s.exag < 0.0) != (self.exag < 0.0);
        let taller = s.exag != self.exag;
        if !new_ground {
            // (what the ground on the screen was built with)
            s.map.layer_base = self.map.layer_base.clone();
        }
        let code_made = (s.custom_tex.clone(), s.custom_hm.clone(), s.map_override.clone());
        self.set_snap(s);
        if new_ground {
            self.rederive();
        } else if taller {
            self.apply_scale();
        }
        (self.custom_tex, self.custom_hm, self.map_override) = code_made;
        self.credit_sources();
    }

    /// The credits follow what the scene uses now.
    fn credit_sources(&mut self) {
        use crate::credits::{note_file, note_sample, set, Role};
        match (&self.data_path, &self.data_sample) {
            (Some(p), _) => note_file(Path::new(p), Role::Elevation),
            (None, Some((k, ..))) => note_sample(k),
            _ => set(Role::Elevation, None),
        }
        match self.map.raster.as_ref().filter(|r| r.style.show) {
            Some(r) => note_file(Path::new(&r.data.path), Role::Imagery),
            None => set(Role::Imagery, None),
        }
    }

    pub(super) fn wiz_push(&mut self, s: Snap) {
        self.wiz.undo.push(s);
        if self.wiz.undo.len() > 60 {
            self.wiz.undo.remove(0);
        }
    }

    /// A change is about to be made to the project from outside the wizard's own rows.
    pub(super) fn wiz_mark(&mut self) {
        if self.wizard_on() {
            let s = self.snap();
            self.wiz_push(s);
        }
    }

    fn wiz_undo(&mut self) {
        let Some(mut s) = self.wiz.undo.pop() else { return };
        if Arc::ptr_eq(&s.original, &self.original) {
            // the view stays as it is turned now
            s.cam = self.cam;
        }
        // names added since are taken out of their file as well
        if let Some(i) = s.names_layer() {
            let d = s.map.vectors[i].data.clone();
            if !self.map.vectors.iter().any(|l| Arc::ptr_eq(&l.data, &d)) {
                let _ = crate::vector::write_points_geojson(&d, Path::new(&d.path));
            }
        }
        self.wiz.title = s.extras.title.clone();
        self.point_edit = None;
        self.put(s);
        self.wiz.note = (String::new(), false);
    }

    /// Swap to Wizard Mode: the same project, with what was set by hand kept as "Yours".
    pub(super) fn enter_wizard(&mut self) {
        if self.wizard_on() {
            return;
        }
        let first = self.wiz.left.is_none();
        self.wiz.mode = Mode::Wizard;
        self.wiz.paused = (self.view_locked, self.live_paused);
        self.view_locked = false;
        self.live_paused = false;
        self.update_once = true;
        self.tab = Tab::View3D;
        self.obj_mode = 0;
        self.paint_layer = None;
        self.point_edit = None;
        self.export_dialog = None;
        self.wiz.seen_output = self.output.len();
        self.wiz.note = (String::new(), false);
        self.wiz.title = self.extras.title.clone();
        if first {
            // nothing made yet: start by choosing a place
            let untouched = self.wiz_untouched();
            self.wiz.picking = untouched;
            if untouched {
                return;
            }
        }
        let land = self.land();
        let mut s = self.snap();
        let left = self.wiz.left.take();
        if left.as_ref().map(|l| s.differs(l)).unwrap_or(true) {
            // Undo goes back over the wizard's own steps only, never over hand-made changes
            self.wiz.undo.clear();
            if left.as_ref().is_some_and(|l| !Arc::ptr_eq(&l.original, &s.original)) {
                s.kept = Default::default();
                s.picking = false;
                s.keep_own(&land, false, None);
            } else {
                s.keep_own(&land, false, left.as_ref());
                if left.is_some() {
                    s.picking = false;
                }
            }
            self.wiz.kept = s.kept;
            self.wiz.picking = s.picking;
        }
    }

    /// Swap to the full program: the same project, with every setting.
    pub(super) fn enter_full(&mut self) {
        if self.wizard_on() {
            self.wiz.left = Some(self.snap());
            (self.view_locked, self.live_paused) = self.wiz.paused;
            self.point_edit = None;
            self.obj_mode = 0;
            self.tab = Tab::View3D;
            self.wiz.flash = Flash::Due;
        }
        self.wiz.mode = Mode::Full;
    }

    /// The full program's button to Wizard Mode. It flashes for two seconds after swapping from
    /// there, to show the way back.
    pub(super) fn wiz_button(&mut self, ui: &mut egui::Ui) {
        let now = ui.input(|i| i.time);
        if self.wiz.flash == Flash::Due {
            self.wiz.flash = Flash::Since(now);
        }
        let mut glow = 0.0;
        if let Flash::Since(t) = self.wiz.flash {
            if now - t < FLASH_SECONDS {
                glow = flash_glow(now - t);
                ui.ctx().request_repaint();
            } else {
                self.wiz.flash = Flash::Off;
            }
        }
        let mix = |a: Color32, b: Color32| Color32::from(egui::Rgba::from(a) * (1.0 - glow) + egui::Rgba::from(b) * glow);
        let b = egui::Button::new(RichText::new("  Wizard Mode  ").color(Color32::from_rgb(74, 47, 0))).fill(mix(Color32::from_rgb(255, 226, 168), Color32::from_rgb(255, 140, 26)));
        let r = ui.add(b).on_hover_text("Swap to Wizard Mode: the same scene, with simple guided steps. Every setting you made here is kept, and you can swap back at any time");
        if glow > 0.0 {
            // (painted over the button, so nothing moves)
            ui.painter().rect_stroke(r.rect.expand(1.0), 4.0, Stroke::new(3.0 * glow, Color32::from_rgb(196, 74, 0)));
        }
        if r.clicked() {
            self.enter_wizard();
        }
    }

    pub(super) fn open_start_page(&mut self) {
        if self.wizard_on() {
            self.enter_full();
            self.wiz.flash = Flash::Off;
        }
        self.wiz.mode = Mode::Splash;
    }

    /// Each frame, whichever mode is on.
    pub(super) fn wiz_tick(&mut self) {
        let settled = !self.script_worker.busy() && self.pending.is_empty();
        if std::mem::take(&mut self.wiz.go_wizard) {
            self.enter_wizard();
        }
        if self.wiz.start_code.is_none() && settled && self.wiz.undo.is_empty() {
            self.wiz.start_code = Some(self.make_code());
        }
        if self.wizard_on() && self.script_worker.busy() && !self.wiz.opening && self.wiz.start_code.is_some() {
            // a project dropped on the window: all of it is new
            (self.wiz.opening, self.wiz.example) = (true, false);
            self.wiz.picking = false;
            self.wiz.undo.clear();
        }
        if self.wiz.opening && settled {
            self.wiz.opening = false;
            if let Some(n) = self.wiz.opening_name.take() {
                // (its data goes by the name of the file, the project knows the place)
                self.data_name = n;
                self.last_saved_code = self.make_code();
            }
            // the example's edge line in a shade that goes with its base
            if self.wiz.example && self.view.solidlinecolor.as_deref() == Some("grey30") {
                self.view.solidlinecolor = Some(edge_for(&self.view.solidcolor));
            }
            let land = self.land();
            let mut s = self.snap();
            s.kept = Default::default();
            // a saved project that the panel's settings make up in full has no picture made by
            // hand-written code to keep
            if self.code.trim() == self.make_code().trim() {
                s.custom_tex = None;
            }
            s.keep_own(&land, self.wiz.example, None);
            self.wiz.title = self.extras.title.clone();
            self.wiz.kept = s.kept;
            self.credit_sources();
        }
        if self.wizard_on() {
            // what the full program would say in its Output panel
            self.wiz.seen_output = self.wiz.seen_output.min(self.output.len());
            for (t, err) in &self.output[self.wiz.seen_output..] {
                if t.starts_with("Saved the project") {
                    self.wiz.note = ("Your project is saved. To carry on with it another day, open it from the Place step.".into(), false);
                } else if *err || t.starts_with("Saved") {
                    self.wiz.note = (t.clone(), *err);
                }
            }
            self.wiz.seen_output = self.output.len();
        }
        self.wiz_script(settled);
    }

    // -------------------------------------------------------------- places

    /// The project before new data opens, and what was chosen for it.
    pub(super) fn wiz_before(&mut self) -> Option<(Snap, Vec<Option<usize>>)> {
        if !self.wizard_on() {
            return None;
        }
        let land = self.land();
        let s = self.snap();
        let fresh = self.wiz_untouched();
        let chosen = GROUPS.iter().map(|&g| if fresh { None } else { s.selected(g, &land) }).collect();
        Some((s, chosen))
    }

    /// New elevation data was opened in Wizard Mode: dress it as the wizard does, with the
    /// choices made before.
    pub(super) fn wiz_opened(&mut self, (before, chosen): (Snap, Vec<Option<usize>>)) {
        if Arc::ptr_eq(&before.original, &self.original) {
            // it couldn't be opened: everything as it was
            self.put(before);
            return;
        }
        let land = self.land();
        let mut s = self.snap();
        s.kept = Default::default();
        s.picking = false;
        let m = &mut s.map;
        (m.ray, m.ray_darken, m.lamb, m.lamb_darken) = (true, 0.32, true, 0.55);
        m.water_color = "#fff4dd".into();
        let v = &mut s.view;
        (v.watercolor, v.wateralpha, v.waterlinecolor, v.water_shader, v.water_deep_color, v.water_deep_sim) = ("#175e85".into(), 0.5, None, true, "#1375a0".into(), true);
        s.cam = Camera { theta: 40.0, phi: 28.0, zoom: 0.68, fov: 33.6, pan: [0.0, 0.0] };
        for (g, c) in GROUPS.into_iter().zip(&chosen) {
            let usual = match g {
                Group::Cloud | Group::Air | Group::Ground | Group::Base => 0,
                _ => 1,
            };
            let i = match c {
                Some(i) if *i != KEPT && !(g == Group::Water && *i == SET_LEVEL) && !(g == Group::Colour && *i == 0) => *i,
                _ => usual,
            };
            s.choose(g, i, &land);
            if g == Group::Colour && *c == Some(i) && (1..=3).contains(&i) {
                s.shade(i, self.wiz.shades[i - 1]);
            }
        }
        // a sun and a base set by hand suit any place
        for g in [Group::Light, Group::Base] {
            if let (Some(k), false) = (&before.kept[g as usize], before.kept[g as usize].as_ref().is_some_and(|k| k.example)) {
                s.kept[g as usize] = Some(k.clone());
                if chosen[g as usize] == Some(KEPT) {
                    let from = k.from.clone();
                    s.take(&from, g);
                }
            }
        }
        s.extras = before.extras.clone();
        if chosen[Group::Light as usize].is_none() && !before.picking {
            s.set_sun(before.map.sun_angle, before.map.sun_altitude);
            s.view.background = before.view.background.clone();
        }
        self.wiz.level = None;
        self.wiz_push(before);
        self.put(s);
        self.tab = Tab::View3D;
    }

    /// Make my diorama: the square's heights, then its satellite picture.
    fn wiz_make(&mut self) {
        let Some(sq) = self.fetch.square() else { return };
        if self.fetch.running.is_some() {
            self.wiz.note = ("Another download is still running. Please wait for it to finish.".into(), true);
            return;
        }
        let gmrt = sq.km >= 60.0;
        let name = if self.wiz.place.is_empty() { coordinates(sq.lat, sq.lon) } else { self.wiz.place.clone() };
        self.wiz_heights(sq, gmrt, name);
    }

    fn wiz_heights(&mut self, sq: Square, gmrt: bool, name: String) {
        let path = places_dir().join(format!("{}_{}.tif", sq.slug(), if gmrt { "gmrt" } else { "dem" }));
        let src = if gmrt { Source::Gmrt } else { Source::Terrarium };
        self.wiz.note = (String::new(), false);
        self.wiz.making = Some(Making::Heights { gmrt, name });
        self.wiz_start(fetch::Job::Elevation { sq, src, path });
    }

    fn wiz_photo(&mut self, sq: Square, asked: bool) {
        let path = places_dir().join(format!("{}_s2cloudless2016.tif", sq.slug()));
        self.wiz.making = Some(Making::Photo { asked });
        self.wiz_start(fetch::Job::Imagery { sq, src: Source::S2_2016, path });
    }

    fn wiz_start(&mut self, job: fetch::Job) {
        let _ = crate::vfs::create_dir_all(places_dir());
        self.fetch.running = Some(fetch::start(job, true, self.fetch_ctx.clone()));
    }

    /// Satellite photo pressed where there is no satellite picture yet.
    fn wiz_get_photo(&mut self) {
        if self.fetch.running.is_some() {
            return;
        }
        match self.data_square() {
            Some(sq) => {
                self.wiz.note = (String::new(), false);
                self.wiz_photo(sq, true);
            }
            None => self.wiz.note = ("This elevation file doesn't say where on earth it is, so there is no satellite photo for it.".into(), true),
        }
    }

    /// The square of the earth the elevation data covers (a touch more, to reach its edges).
    fn data_square(&self) -> Option<Square> {
        let g = self.geo.as_ref().filter(|g| g.crs != crate::vector::Crs::Unknown && g.crs != crate::vector::Crs::Cells)?;
        let ll = |u: f64, v: f64| crate::vector::reproject([g.x0 + u * g.dx * g.w as f64, g.y0 - v * g.dy * g.h as f64], g.crs, crate::vector::Crs::Geographic);
        let (c, w, e, n, s) = (ll(0.5, 0.5), ll(0.0, 0.5), ll(1.0, 0.5), ll(0.5, 0.0), ll(0.5, 1.0));
        let km = ((e[0] - w[0]).abs() * 111.32 * c[1].to_radians().cos()).max((n[1] - s[1]).abs() * 111.0);
        (c[0].is_finite() && c[1].abs() < 80.0 && km > 0.1 && km <= fetch::MAX_KM).then(|| Square::new(c[1], c[0], (km * 1.04).min(fetch::MAX_KM)))
    }

    /// A download Wizard Mode asked for is done. (false: it wasn't the wizard's)
    pub(super) fn wiz_fetched(&mut self, result: &Result<PathBuf, String>) -> bool {
        let Some(making) = self.wiz.making.take() else { return false };
        let stopped = matches!(result, Err(e) if e.to_lowercase().contains("cancel") || e.to_lowercase().contains("stopped"));
        match (making, result) {
            (Making::Heights { name, .. }, Ok(path)) => {
                let before = self.original.clone();
                let chosen = self.wiz_before();
                let photo = chosen.as_ref().map(|c| matches!(c.1[Group::Colour as usize], None | Some(0) | Some(KEPT))).unwrap_or(false);
                self.open_new_data(path);
                if Arc::ptr_eq(&before, &self.original) {
                    return true;
                }
                if !name.is_empty() {
                    self.data_name = name;
                }
                if photo {
                    if let Some(sq) = self.fetch.square() {
                        self.wiz_photo(sq, false);
                    }
                }
            }
            (Making::Heights { gmrt: true, name }, Err(_)) if !stopped => {
                // GMRT is one small server: the 30 m tiles cover the same ground
                if let Some(sq) = self.fetch.square() {
                    self.wiz_heights(sq, false, name);
                }
            }
            (Making::Heights { .. }, Err(e)) => {
                self.wiz.note = if stopped { ("Stopped. Nothing was changed.".into(), false) } else { (format!("The heights couldn't be fetched, so nothing was changed. Check the internet connection and try again. ({e})"), true) };
            }
            (Making::Photo { asked }, Ok(path)) => match crate::raster::load(path) {
                Ok(r) => {
                    self.land();
                    if let Some(l) = &mut self.wiz.land {
                        l.sat = Some(photo(Arc::new(r), self.wiz.sharpen));
                    }
                    let land = self.land();
                    let mut s = self.snap();
                    // (the classic map stood in for it)
                    if asked || s.shade_now(1, &land) == Some(0) {
                        if asked {
                            let before = s.clone();
                            self.wiz_push(before);
                        }
                        s.choose(Group::Colour, 0, &land);
                        (s.custom_tex, s.custom_hm, s.map_override) = (None, None, None);
                        self.put(s);
                    }
                }
                Err(e) => self.wiz.note = (format!("The satellite photo couldn't be opened: {e}"), true),
            },
            (Making::Photo { .. }, Err(e)) => {
                self.wiz.note = if stopped { ("The satellite photo was stopped. Press Satellite photo to fetch it again.".into(), false) } else { (format!("The satellite photo couldn't be fetched. Press Satellite photo under Colour and Light to try again. ({e})"), true) };
            }
        }
        true
    }

    /// An example is opening in Wizard Mode (its project runs like any other, then `wiz_tick`
    /// sees to the rest).
    pub(super) fn wiz_example(&mut self) {
        if self.wizard_on() {
            (self.wiz.opening, self.wiz.example) = (true, true);
            self.wiz.picking = false;
            self.wiz.level = None;
            self.wiz.place.clear();
        }
    }

    // -------------------------------------------------------------- saved projects

    /// The file name to suggest for the project: its title, or else its place. (In the browser
    /// there is no dialog to choose another, so an earlier project's name isn't used again.)
    pub(super) fn project_file_name(&self) -> String {
        let t = self.extras.title.trim();
        let name = if t.is_empty() { self.html_title() } else { t.to_string() };
        let name = name.strip_suffix(".tif").or_else(|| name.strip_suffix(".tiff")).unwrap_or(&name);
        let name = file_words(name);
        if cfg!(target_arch = "wasm32") {
            let taken = |n: &str| crate::vfs::metadata(format!("/local/projects/{n}_sodcomplex.R")).is_ok();
            if taken(&name) {
                if let Some(n) = (2..1000).map(|i| format!("{name}_{i}")).find(|n| !taken(n)) {
                    return format!("{n}_sodcomplex.R");
                }
            }
        }
        format!("{name}_sodcomplex.R")
    }

    /// A project was saved: Wizard Mode offers it again. The browser keeps a copy of its own, as
    /// the program can't read what was downloaded.
    pub(super) fn remember_project(&mut self, p: &Path) {
        let p = if cfg!(target_arch = "wasm32") {
            let kept = PathBuf::from("/local/projects").join(p.file_name().unwrap_or_default());
            if crate::vfs::write(&kept, &self.last_saved_code).is_err() {
                return;
            }
            kept
        } else {
            p.to_path_buf()
        };
        self.wiz.saved.retain(|q| *q != p && crate::vfs::metadata(q).is_ok());
        self.wiz.saved.insert(0, p);
        self.wiz.saved.truncate(SAVED_KEPT);
        let f = saved_list();
        if let Some(d) = f.parent() {
            let _ = crate::vfs::create_dir_all(d);
        }
        let _ = crate::vfs::write(f, self.wiz.saved.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("\n"));
    }

    /// Open a saved project in Wizard Mode, asking first when there are changes not saved yet.
    pub(super) fn wiz_open_project(&mut self, p: &Path) {
        if !self.wiz_untouched() && self.make_code() != self.last_saved_code {
            self.preset_ask = Some(format!("{SAVED_PROJECT}{}", p.display()));
        } else {
            self.wiz_load_project(p);
        }
    }

    pub(super) fn wiz_load_project(&mut self, p: &Path) {
        let code = match crate::vfs::read_to_string(p) {
            Ok(c) => c,
            Err(e) => {
                self.wiz.note = (format!("\"{}\" couldn't be opened, so nothing was changed. ({e})", project_label(p)), true);
                self.wiz.saved.retain(|q| q != p);
                return;
            }
        };
        if let Some(d) = project_data(&code).filter(|d| crate::vfs::metadata(d).is_err()) {
            self.wiz.note = (format!("\"{}\" needs its elevation file, {d}, which isn't here any more. Nothing was changed.", project_label(p)), true);
            return;
        }
        self.wiz_mark();
        self.reset_project();
        // saving again goes to the same file (in the browser, a download of the same name)
        self.project_path = Some(if cfg!(target_arch = "wasm32") { PathBuf::from("/downloads").join(p.file_name().unwrap_or_default()) } else { p.to_path_buf() });
        self.wiz_example();
        self.wiz.example = false;
        self.wiz.tab = 0;
        self.wiz.note = (String::new(), false);
        self.wiz.opening_name = Some(project_place(&code).map(|n| n.to_string()).unwrap_or_else(|| project_label(p)));
        self.code = code;
        self.run_code();
    }

    // -------------------------------------------------------------- the little pictures

    fn wiz_thumbs(&mut self, ctx: &egui::Context, s: &Snap, land: &Land) {
        if let Some((key, i, img)) = self.wiz.worker.try_recv() {
            if self.wiz.thumb_key.as_ref() == Some(&key) {
                self.wiz.thumbs[i] = Some(ctx.load_texture(format!("look_{i}"), img, egui::TextureOptions::LINEAR));
            }
        }
        let sat = land.sat.as_ref().map(|r| Arc::as_ptr(&r.data) as usize).unwrap_or(0);
        let key: ThumbKey = (land.key, s.exag.to_bits(), s.view.water, s.map.water_level.to_bits(), format!("{} {:?}", s.view.solidcolor, s.view.strata), sat);
        if ctx.input(|i| i.pointer.any_down()) {
            return;
        }
        if self.wiz.thumb_key.as_ref() != Some(&key) {
            // another place: the old pictures would mislead
            if self.wiz.thumb_key.as_ref().map(|k| k.0) != Some(key.0) {
                self.wiz.thumbs.iter_mut().for_each(|t| *t = None);
            }
            self.wiz.thumb_key = Some(key.clone());
            self.wiz.thumb_todo = (0..self.wiz.thumbs.len()).rev().filter(|&i| i > 0 || land.sat.is_some()).collect();
            if land.sat.is_none() {
                self.wiz.thumbs[0] = None;
            }
        }
        if self.wiz.worker.busy() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
            return;
        }
        let Some(i) = self.wiz.thumb_todo.pop() else { return };
        let k = (self.original.w.max(self.original.h) as f32 / 170.0).max(1.0);
        let mut hm = self.original.scale(1.0 / k);
        if s.swap {
            hm = hm.transposed();
        }
        if s.flip {
            hm = hm.flip_vertical();
        }
        let mut t = s.clone();
        t.choose(Group::Colour, i, land);
        if (1..=3).contains(&i) {
            t.shade(i, self.wiz.shades[i - 1]);
        }
        if let Some(r) = &mut t.map.raster {
            r.style.sharpen = 0.0;
        }
        t.choose(Group::Light, 1, land);
        let (mut map, mut view) = (t.map, t.view);
        map.cell_size = s.base_cell * k;
        map.zscale = map.cell_size / s.exag.abs().max(0.01);
        (map.layer_base, map.legend, map.contours, map.ambient, map.cloud_shadows) = (None, None, false, false, false);
        map.vectors.clear();
        map.scalebar.show = false;
        map.compass.show = false;
        map.water_min_area = (map.water_min_area / (k * k)).max(4.0);
        for l in &mut map.colour_layers {
            // the patterns are measured in cells, and these cells are bigger
            for v in [&mut l.feature_scale, &mut l.color_scale, &mut l.favour_zone] {
                *v = (*v / k).max(1.0);
            }
            l.displace = 0.0;
        }
        (view.zscale, view.cell_size, view.waterdepth) = (map.zscale, map.cell_size, map.water_level);
        (view.markers, view.code_markers, view.objects, view.legend) = Default::default();
        (view.scalebar, view.compass) = (false, false);
        self.wiz.worker.submit(ThumbJob { key, which: i, hm: Arc::new(hm), map, view });
        ctx.request_repaint_after(std::time::Duration::from_millis(50));
    }

    fn picture(&mut self, ctx: &egui::Context, i: usize) -> egui::TextureHandle {
        if self.wiz.pictures.is_empty() {
            for (n, bytes) in SPLASH.iter().copied().chain(EXAMPLES.iter().map(|e| e.1)).enumerate() {
                let img = image::load_from_memory(bytes).map(|i| i.to_rgba8()).unwrap_or_else(|_| image::RgbaImage::new(1, 1));
                let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
                self.wiz.pictures.push(ctx.load_texture(format!("wizard_{n}"), ci, egui::TextureOptions::LINEAR));
            }
        }
        self.wiz.pictures[i].clone()
    }
}

// ------------------------------------------------------------------ what it looks like

/// The picture on a choice's button.
enum Pic {
    None,
    Image(egui::TextureHandle),
    /// a block of land on a base of this colour, with this edge line
    Block(&'static str, &'static str),
    /// a block of land on rock layers, one of `strata::PRESETS`
    Rock(usize),
    /// not here yet (words to show)
    Wait(&'static str),
}

fn hex(c: &str) -> Color32 {
    let c = crate::grid::parse_color(c).unwrap_or([0.5; 3]);
    Color32::from_rgb((c[0] * 255.0) as u8, (c[1] * 255.0) as u8, (c[2] * 255.0) as u8)
}

/// One choice: a button with a name, a picture if it has one, and a tooltip.
fn tile(ui: &mut egui::Ui, w: f32, tall: f32, name: &str, tip: &str, on: bool, enabled: bool, pic: &Pic) -> bool {
    let pic_h = if matches!(pic, Pic::None) { 0.0 } else { (w * 0.62).min(76.0) };
    let ink = if !enabled { Color32::from_rgb(120, 132, 140) } else if on { DEEP_BLUE } else { INK };
    let galley = {
        let mut job = egui::text::LayoutJob::simple(name.into(), egui::FontId::proportional(if pic_h > 0.0 { 13.5 } else { 14.5 }), ink, w - 8.0);
        job.halign = egui::Align::Center;
        ui.painter().layout_job(job)
    };
    let h = (tall + if pic_h > 0.0 { 10.0 } else { 16.0 }).max(if pic_h > 0.0 { 30.0 } else { 42.0 }) + pic_h;
    let (r, resp) = ui.allocate_exact_size(Vec2::new(w, h), if enabled { egui::Sense::click() } else { egui::Sense::hover() });
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, enabled, on, name));
    let hot = enabled && (resp.hovered() || resp.has_focus());
    let p = ui.painter();
    p.rect_filled(r, 8.0, if on { CHOSEN } else { Color32::WHITE });
    let top = egui::Rect::from_min_size(r.min, Vec2::new(w, pic_h)).shrink(1.0);
    let round = egui::Rounding { nw: 7.0, ne: 7.0, sw: 0.0, se: 0.0 };
    match pic {
        Pic::None => {}
        Pic::Image(t) => {
            // fill the space, cutting what sticks out
            let (ts, a) = (t.size_vec2(), top.width() / top.height());
            let cut = if ts.x / ts.y > a { Vec2::new(ts.y * a / ts.x, 1.0) } else { Vec2::new(1.0, ts.x / a / ts.y) };
            let uv = egui::Rect::from_center_size(egui::pos2(0.5, 0.5), cut);
            p.add(egui::epaint::RectShape { rect: top, rounding: round, fill: Color32::WHITE, stroke: Stroke::NONE, blur_width: 0.0, fill_texture_id: t.id(), uv });
        }
        Pic::Wait(words) => {
            p.rect_filled(top, round, Color32::from_rgb(222, 233, 238));
            p.text(top.center(), egui::Align2::CENTER_CENTER, words, egui::FontId::proportional(12.0), SOFT);
        }
        Pic::Block(..) | Pic::Rock(_) => {
            let (base, edge, rock) = match pic {
                Pic::Rock(i) => (crate::strata::PRESETS[*i].1[3], crate::strata::PRESETS[*i].1[2], Some(crate::strata::PRESETS[*i].1)),
                Pic::Block(b, e) => (*b, *e, None),
                _ => unreachable!(),
            };
            p.rect_filled(top, round, Color32::from_rgb(220, 235, 240));
            let c = top.center() + Vec2::new(0.0, -4.0);
            let (a, b, d) = (w * 0.33, w * 0.13, pic_h * 0.24);
            let (l, f, rt, bk) = (c + Vec2::new(-a, 0.0), c + Vec2::new(0.0, b), c + Vec2::new(a, 0.0), c + Vec2::new(0.0, -b));
            let down = Vec2::new(0.0, d);
            let line = Stroke::new(1.2f32, hex(edge));
            p.add(egui::Shape::convex_polygon(vec![l, f, f + down, l + down], hex(base), line));
            p.add(egui::Shape::convex_polygon(vec![f, rt, rt + down, f + down], hex(base).gamma_multiply(1.0), line));
            if let Some(c) = rock {
                // its layers, from the ground down
                let (mut y, bands) = (0.0, [(0.16, c[0]), (0.18, c[2]), (0.22, c[1]), (0.18, c[2])]);
                for (part, colour) in bands {
                    let (a, b) = (down * y, down * (y + part));
                    for (from, to) in [(l, f), (f, rt)] {
                        p.add(egui::Shape::convex_polygon(vec![from + a, to + a, to + b, from + b], hex(colour), Stroke::NONE));
                    }
                    y += part;
                }
            }
            p.add(egui::Shape::convex_polygon(vec![l, bk, rt, f], Color32::from_rgb(93, 138, 74), line));
        }
    }
    p.rect_stroke(r.shrink(0.75), 8.0, Stroke::new(if on { 2.0f32 } else { 1.5 }, if on || hot { BLUE } else { LINE }));
    let y = r.min.y + pic_h + (h - pic_h - galley.size().y) / 2.0;
    p.galley(egui::pos2(r.center().x, y), galley, ink);
    if on {
        // the chosen one is marked by more than its colour
        let c = r.right_top() + Vec2::new(-11.0, 11.0);
        p.circle_filled(c, 7.5, BLUE);
        p.add(egui::Shape::line(vec![c + Vec2::new(-3.5, 0.2), c + Vec2::new(-1.0, 2.8), c + Vec2::new(3.6, -2.6)], Stroke::new(1.8f32, Color32::WHITE)));
    }
    let resp = resp.on_hover_text(tip);
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
    } else {
        false
    }
}

/// The stripes on a colour's button: lit to shaded, high to low, or the one colour.
fn shade_stripes(look: usize, colours: &str) -> Vec<Color32> {
    match look {
        1 => {
            let c = crate::shade::palette_colors(colours).map(|c| c.to_vec()).unwrap_or_else(|| colours.split(',').map(|c| c.to_string()).collect());
            [0, 4, 2, 3, 1].iter().map(|&k| hex(&c[k])).collect()
        }
        2 => {
            let p = crate::shade::height_palette(colours);
            let f = |v: f32| (v.max(0.0).powf(1.0 / 2.2) * 255.0).round() as u8;
            (0..14).rev().map(|k| p[k * (p.len() - 1) / 13]).map(|c| Color32::from_rgb(f(c[0]), f(c[1]), f(c[2]))).collect()
        }
        _ => vec![hex(colours)],
    }
}

/// A small button showing colours.
fn swatch(ui: &mut egui::Ui, w: f32, name: &str, stripes: &[Color32], on: bool) -> bool {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(w, 34.0), egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, on, name));
    let p = ui.painter();
    let inner = r.shrink(3.0);
    let h = inner.height() / stripes.len() as f32;
    for (k, c) in stripes.iter().enumerate() {
        let y = inner.top() + h * k as f32;
        p.rect_filled(egui::Rect::from_min_max(egui::pos2(inner.left(), y), egui::pos2(inner.right(), (y + h + 0.5).min(inner.bottom()))), 0.0, *c);
    }
    let hot = resp.hovered() || resp.has_focus();
    p.rect_stroke(r.shrink(1.0), 5.0, Stroke::new(if on { 2.5f32 } else { 1.5 }, if on || hot { BLUE } else { LINE }));
    if on {
        let c = r.right_top() + Vec2::new(-5.0, 5.0);
        p.circle_filled(c, 6.5, BLUE);
        p.add(egui::Shape::line(vec![c + Vec2::new(-3.0, 0.2), c + Vec2::new(-0.9, 2.4), c + Vec2::new(3.1, -2.2)], Stroke::new(1.6f32, Color32::WHITE)));
    }
    resp.on_hover_text(format!("{name}. Colours this look with these; the look's little picture changes to match")).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// Lay tiles out in a grid; the index of the one pressed.
fn tiles(ui: &mut egui::Ui, cols: usize, items: &[(&str, String, bool, bool, Pic)]) -> Option<usize> {
    let gap = 8.0;
    let w = ((ui.available_width() - gap * (cols - 1) as f32) / cols as f32).floor();
    let mut hit = None;
    ui.spacing_mut().item_spacing = Vec2::splat(gap);
    for (r, row) in items.chunks(cols).enumerate() {
        // (names on two lines make their whole row taller)
        let tall = row.iter().map(|t| ui.painter().layout(t.0.into(), egui::FontId::proportional(if matches!(t.4, Pic::None) { 14.5 } else { 13.5 }), INK, w - 8.0).size().y).fold(0.0, f32::max);
        ui.horizontal_top(|ui| {
            for (c, (name, tip, on, enabled, pic)) in row.iter().enumerate() {
                if tile(ui, w, tall, name, tip, *on, *enabled, pic) {
                    hit = Some(r * cols + c);
                }
            }
        });
    }
    hit
}

fn big_button(ui: &mut egui::Ui, text: &str, tip: &str, enabled: bool) -> bool {
    let b = egui::Button::new(RichText::new(text).size(17.0).strong().color(Color32::from_rgb(15, 55, 20))).fill(Color32::from_rgb(144, 220, 148)).rounding(9.0);
    ui.add_enabled_ui(enabled, |ui| ui.add_sized([ui.available_width(), 50.0], b))
        .inner
        .on_hover_text(tip)
        .on_disabled_hover_text(tip)
        .clicked()
}

fn title(ui: &mut egui::Ui, text: &str) {
    ui.add_space(10.0);
    ui.label(RichText::new(text).size(15.5).strong().color(INK));
}

/// The sun on a round pad seen from above, turned as the view is: the rim is the horizon and the
/// middle is straight overhead. The arrow keys move it too.
fn sun_pad(ui: &mut egui::Ui, turn: f32, angle: &mut f32, height: &mut f32) -> egui::Response {
    let size = 136.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::click_and_drag());
    let (c, reach) = (rect.center(), size * 0.43);
    if resp.dragged() || resp.clicked() || resp.drag_started() {
        resp.request_focus();
        if let Some(p) = resp.interact_pointer_pos() {
            let d = p - c;
            if d.length() > 1.5 {
                *angle = (d.x.atan2(-d.y).to_degrees() - turn).rem_euclid(360.0).round() % 360.0;
            }
            *height = (90.0 * (1.0 - (d.length() / reach).min(1.0))).round().clamp(4.0, 90.0);
        }
    }
    if resp.has_focus() {
        ui.memory_mut(|m| m.set_focus_lock_filter(resp.id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() }));
        let n = |k| ui.input(|i| i.num_presses(k)) as f32;
        use egui::Key::*;
        *angle = (*angle + 10.0 * (n(ArrowRight) - n(ArrowLeft))).rem_euclid(360.0);
        *height = (*height + 5.0 * (n(ArrowUp) - n(ArrowDown))).clamp(4.0, 90.0);
    }
    let p = ui.painter();
    p.circle_filled(c, size * 0.48, Color32::from_rgb(246, 207, 152));
    p.circle_filled(c, size * 0.35, Color32::from_rgb(211, 226, 230));
    p.circle_filled(c, size * 0.19, Color32::from_rgb(180, 213, 228));
    if resp.hovered() || resp.has_focus() {
        p.circle_stroke(c, size * 0.48, Stroke::new(2.0f32, BLUE));
    }
    // the block of land in the middle
    let (a, b, d) = (16.0, 8.0, Vec2::new(0.0, 9.0));
    let (l, f, r, k) = (c + Vec2::new(-a, -3.0), c + Vec2::new(0.0, b - 3.0), c + Vec2::new(a, -3.0), c + Vec2::new(0.0, -b - 3.0));
    p.add(egui::Shape::convex_polygon(vec![l, f, r, r + d, f + d, l + d], Color32::from_rgb(74, 54, 32), Stroke::NONE));
    p.add(egui::Shape::convex_polygon(vec![l, k, r, f], Color32::from_rgb(93, 138, 74), Stroke::NONE));
    let s = (*angle + turn).to_radians();
    let at = c + Vec2::new(s.sin(), -s.cos()) * reach * (1.0 - *height / 90.0);
    p.add(egui::Shape::dashed_line(&[c, at], Stroke::new(1.5f32, Color32::from_rgb(166, 91, 0)), 3.0, 4.0));
    p.circle_filled(at, 14.0, Color32::from_rgba_unmultiplied(255, 207, 74, 110));
    p.circle(at, 10.0, Color32::from_rgb(255, 184, 31), Stroke::new(1.5f32, Color32::from_rgb(166, 91, 0)));
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Slider, true, "Sun position"));
    resp.on_hover_cursor(egui::CursorIcon::Grab)
}

fn sun_words(turn: f32, angle: f32, height: f32) -> String {
    if height > 75.0 {
        return "Sun almost overhead".into();
    }
    let side = ["behind", "behind, on the right", "the right", "the front right", "the front", "the front left", "the left", "behind, on the left"][((angle + turn).rem_euclid(360.0) / 45.0).round() as usize % 8];
    let up = if height < 20.0 { "Low sun" } else if height < 48.0 { "Sun halfway up" } else { "High sun" };
    format!("{up}, from {side}")
}

impl JApp {
    /// The start page.
    pub(super) fn splash_view(&mut self, ctx: &egui::Context) {
        let pics = [self.picture(ctx, 0), self.picture(ctx, 1)];
        let mut go: Option<Mode> = None;
        egui::CentralPanel::default().frame(egui::Frame::none().fill(Color32::from_rgb(247, 248, 248))).show(ctx, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                let full = ui.available_size();
                let w = ((full.x - 28.0 - 60.0) / 2.0).clamp(240.0, 500.0);
                let h = w * 9.0 / 16.0 + 128.0;
                ui.add_space(((full.y - h - 260.0) / 2.0).max(14.0));
                ui.vertical_centered(|ui| {
                    if let Some(t) = &self.logo {
                        ui.add(egui::Image::new((t.id(), Vec2::splat(120.0))));
                    }
                    ui.label(RichText::new("How would you like to start?").size(28.0).color(INK));
                });
                ui.add_space(26.0);
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 28.0;
                    ui.add_space(((full.x - w * 2.0 - 28.0) / 2.0).max(0.0));
                    let cards = [
                        (Mode::Full, "SODcomplex", "The full SODcomplex experience, for geospatial veterans and unrepentant nerds.", "Open the full program: every panel, slider and the code box. You can swap to Wizard Mode at any time.\nPicture: Red Lake, Qikertaq (a built-in sample)"),
                        (Mode::Wizard, "Wizard Mode", "An easy guided experience: Rapidly make a 3D diorama of anywhere on earth.", "Five short steps from a place on the map to a finished picture. You can swap to the full SODcomplex at any time.\nPicture: Suungaaciq, Alaska (a built-in sample). Heights: Global Multi-Resolution Topography (GMRT) synthesis, Ryan et al. (2009), CC BY 4.0"),
                    ];
                    for ((mode, name, caption, tip), pic) in cards.into_iter().zip(&pics) {
                        let (r, resp) = ui.allocate_exact_size(Vec2::new(w, h), egui::Sense::click());
                        resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name));
                        let hot = resp.hovered() || resp.has_focus();
                        let p = ui.painter();
                        p.rect_filled(r, 14.0, Color32::WHITE);
                        let top = egui::Rect::from_min_size(r.min, Vec2::new(w, w * 9.0 / 16.0));
                        p.add(egui::epaint::RectShape {
                            rect: top, rounding: egui::Rounding { nw: 13.0, ne: 13.0, sw: 0.0, se: 0.0 }, fill: Color32::WHITE, stroke: Stroke::NONE, blur_width: 0.0,
                            fill_texture_id: pic.id(), uv: egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        });
                        p.rect_stroke(r, 14.0, Stroke::new(2.0f32, if hot { BLUE } else { LINE }));
                        let at = top.left_bottom() + Vec2::new(22.0, 16.0);
                        p.text(at, egui::Align2::LEFT_TOP, name, egui::FontId::proportional(25.0), INK);
                        let g = p.layout(caption.into(), egui::FontId::proportional(16.0), SOFT, w - 44.0);
                        p.galley(at + Vec2::new(0.0, 38.0), g, SOFT);
                        if resp.on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            go = Some(mode);
                        }
                    }
                });
                ui.add_space(18.0);
                ui.vertical_centered(|ui| {
                    let r = ui.checkbox(&mut self.wiz.remember, RichText::new("Remember my choice next time").size(15.0).color(SOFT)).on_hover_text(
                        "Skip this page next time and open straight into the mode you pick now. To see it again: View → Start page in the full SODcomplex, or the logo in Wizard Mode",
                    );
                    if r.changed() && !self.wiz.remember {
                        let _ = crate::vfs::remove_file(start_file());
                    }
                });
            });
        });
        if let Some(m) = go {
            if self.wiz.remember {
                if let Some(d) = start_file().parent() {
                    let _ = crate::vfs::create_dir_all(d);
                }
                let _ = crate::vfs::write(start_file(), if m == Mode::Wizard { "wizard" } else { "full" });
            }
            if m == Mode::Wizard { self.enter_wizard() } else { self.enter_full() }
        }
    }

    /// Wizard Mode's whole window.
    pub(super) fn wizard_view(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("wizard_top").frame(egui::Frame::none().fill(Color32::WHITE).inner_margin(egui::Margin::symmetric(16.0, 9.0))).show(ctx, |ui| self.wiz_header(ui));
        let picking = self.wiz.picking && self.wiz.tab == 0;
        egui::SidePanel::left("wizard_steps").resizable(false).exact_width(396.0).frame(egui::Frame::none().fill(Color32::WHITE).inner_margin(egui::Margin { left: 18.0, right: 10.0, top: 14.0, bottom: 14.0 })).show(ctx, |ui| {
            ui.visuals_mut().override_text_color = Some(INK);
            // (boxes and buttons a size up from the full program's)
            for (style, size) in [(egui::TextStyle::Body, 15.0), (egui::TextStyle::Button, 14.5), (egui::TextStyle::Small, 11.5)] {
                ui.style_mut().text_styles.insert(style, egui::FontId::proportional(size));
            }
            ui.visuals_mut().extreme_bg_color = Color32::from_rgb(236, 241, 244);
            ui.spacing_mut().interact_size.y = 28.0;
            ui.spacing_mut().button_padding = Vec2::new(10.0, 5.0);
            egui::TopBottomPanel::bottom("wizard_foot").frame(egui::Frame::none().inner_margin(1.0)).show_separator_line(false).show_inside(ui, |ui| self.wiz_foot(ui));
            egui::ScrollArea::vertical().id_salt(("wizard_scroll", self.wiz.tab, picking)).auto_shrink([false, false]).show(ui, |ui| {
                ui.set_width(ui.available_width() - 8.0);
                self.wiz_step(ui, picking);
            });
        });
        self.refresh_markers();
        egui::CentralPanel::default().frame(egui::Frame::none().fill(Color32::WHITE)).show(ctx, |ui| {
            if picking {
                self.fetch_prepare(ctx, false);
                self.fetch_map(ui);
            } else {
                let rect = ui.max_rect();
                self.view3d(ui);
                // the title goes on saved pictures; show it where it will be
                let x = &self.extras;
                if self.wiz.tab >= 3 && !x.title.trim().is_empty() {
                    let k = rect.width() / 600.0;
                    let (align, px) = match x.title_just.as_str() {
                        "center" => (egui::Align2::CENTER_TOP, rect.center().x),
                        "right" => (egui::Align2::RIGHT_TOP, rect.right() - x.title_offset[0] * k),
                        _ => (egui::Align2::LEFT_TOP, rect.left() + x.title_offset[0] * k),
                    };
                    ui.painter_at(rect).text(egui::pos2(px, rect.top() + x.title_offset[1] * k), align, &x.title, egui::FontId::proportional(x.title_size * k * 0.8), hex(&x.title_color));
                }
            }
        });
        self.wiz_status(ctx);
    }

    fn wiz_header(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.spacing_mut().button_padding = Vec2::new(12.0, 8.0);
            let logo = self.logo.as_ref().map(|t| egui::Image::new((t.id(), Vec2::splat(30.0))));
            let name = RichText::new("Wizard Mode").size(16.5).strong().color(INK);
            let b = match logo {
                Some(i) => egui::Button::image_and_text(i, name),
                None => egui::Button::new(name),
            };
            if ui.add(b.frame(false)).on_hover_text("Back to the start page. Your scene is kept").clicked() {
                self.open_start_page();
            }
            ui.add_space(14.0);
            for (i, (name, _, _, tip)) in TABS.iter().enumerate() {
                let on = self.wiz.tab == i;
                let ready = i == 0 || !self.wiz.picking;
                let b = egui::Button::new(RichText::new(*name).size(15.0).color(if on { Color32::WHITE } else if ready { INK } else { Color32::from_rgb(106, 122, 131) })).fill(if on { BLUE } else { Color32::TRANSPARENT }).rounding(8.0);
                if ui.add_enabled(ready, b).on_hover_text(*tip).on_disabled_hover_text(format!("{tip}. Make your diorama first")).clicked() {
                    self.wiz_go(i);
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let b = egui::Button::new(RichText::new("Swap to SODcomplex").size(14.5).color(BLUE)).fill(Color32::WHITE).stroke(Stroke::new(1.5f32, BLUE)).rounding(8.0);
                if ui.add(b).on_hover_text("Open this same scene in the full SODcomplex, with every setting. Nothing is lost, and you can swap back at any time").clicked() {
                    self.enter_full();
                }
                let can = !self.wiz.undo.is_empty() && self.wiz.making.is_none() && !self.wiz.opening;
                let b = egui::Button::new(RichText::new("Undo").size(14.5)).fill(Color32::WHITE).stroke(Stroke::new(1.5f32, Color32::from_rgb(143, 161, 171))).rounding(8.0);
                let key = !ui.ctx().wants_keyboard_input() && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Z));
                if (ui.add_enabled(can, b).on_hover_text("Take back the last thing you changed here (Ctrl+Z). Press it again to go further back").on_disabled_hover_text("Takes back the last thing you changed here. There is nothing to take back yet").clicked() || key) && can {
                    self.wiz_undo();
                }
            });
        });
    }

    fn wiz_go(&mut self, tab: usize) {
        self.wiz.tab = tab;
        self.point_edit = None;
        self.wiz.note = (String::new(), false);
        self.wiz_names_ready();
    }

    /// On the Labels step with place names shown, a click on the diorama adds one.
    fn wiz_names_ready(&mut self) {
        let layer = self.map.vectors.iter().find(|l| Path::new(&l.data.path).file_name().is_some_and(|f| f.to_string_lossy().starts_with(NAMES_FILE)) && l.style.visible);
        let want = layer.filter(|_| self.wiz.tab == 3).map(|l| PathBuf::from(&l.data.path));
        match want {
            Some(path) => {
                if self.point_edit.as_ref().map(|p| &p.path) != Some(&path) {
                    self.point_edit = Some(super::points::PointEdit { path, pending: None, name: String::new(), class: String::new(), focus: false });
                }
            }
            None => self.point_edit = None,
        }
    }

    /// The note about the full program, and Back and Next.
    fn wiz_foot(&mut self, ui: &mut egui::Ui) {
        ui.add_space(8.0);
        egui::Frame::none().fill(NOTE_BG).rounding(8.0).inner_margin(egui::Margin::symmetric(12.0, 8.0)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.label(RichText::new("Want finer control? ").size(14.0).color(NOTE_INK));
                if ui.link(RichText::new("Swap to SODcomplex").size(14.0).color(DEEP_BLUE).underline()).on_hover_text("Open this same scene in the full program. Come back whenever you like: your changes are kept").clicked() {
                    self.enter_full();
                }
                ui.label(RichText::new(" at any time. Your scene comes with you.").size(14.0).color(NOTE_INK));
            });
        });
        if self.wiz.picking {
            return;
        }
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().button_padding = Vec2::new(16.0, 11.0);
            let b = egui::Button::new(RichText::new("Back").size(15.0)).fill(Color32::WHITE).stroke(Stroke::new(1.5f32, Color32::from_rgb(143, 161, 171))).rounding(9.0);
            if ui.add_enabled(self.wiz.tab > 0, b).on_hover_text("Go to the step before. Nothing is lost").on_disabled_hover_text("This is the first step").clicked() {
                self.wiz_go(self.wiz.tab - 1);
            }
            if self.wiz.tab + 1 < TABS.len() {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let b = egui::Button::new(RichText::new(format!("Next: {}", TABS[self.wiz.tab + 1].0)).size(15.0).color(Color32::WHITE)).fill(BLUE).rounding(9.0);
                    if ui.add(b).on_hover_text("Go to the next step").clicked() {
                        self.wiz_go(self.wiz.tab + 1);
                    }
                });
            } else {
                // the last step: keep it all for another day
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let again = self.project_path.is_some();
                    let mut tip = String::from("Keeps the whole scene, with every choice you made, so you can open it another day from the Place step, or in the full SODcomplex. ");
                    tip += match (cfg!(target_arch = "wasm32"), again) {
                        (true, _) => "It is kept in this browser, and a copy is saved as a file. Open it in this same browser, which also keeps the map data it needs",
                        (false, false) => "You choose where the file goes. Open it on this same computer, which also keeps the map data it needs",
                        (false, true) => "It goes to the same file as last time",
                    };
                    let b = egui::Button::new(RichText::new(if again { "Save project again" } else { "Save project for later…" }).size(15.0).color(BLUE)).fill(Color32::WHITE).stroke(Stroke::new(1.5f32, BLUE)).rounding(9.0);
                    if ui.add_enabled(!self.wiz.opening && self.wiz.making.is_none(), b).on_hover_text(tip).on_disabled_hover_text("Your diorama is on its way. This is ready in a moment").clicked() {
                        self.wiz.note = (String::new(), false);
                        self.save_project();
                    }
                });
            }
        });
    }

    /// One step's choices. They work on a copy of the project; what changed is put on the screen
    /// at the end, with the project as it was kept for Undo.
    fn wiz_step(&mut self, ui: &mut egui::Ui, picking: bool) {
        let (_, heading, intro, _) = TABS[self.wiz.tab];
        let ready = self.wiz.tab == 0 && !picking;
        ui.label(RichText::new(if ready { "Your place is ready" } else { heading }).size(23.0).strong());
        ui.label(RichText::new(if ready { "Drag to turn it, scroll to zoom." } else { intro }).size(15.0).color(SOFT));
        if !self.wiz.note.0.is_empty() {
            ui.add_space(6.0);
            let (bg, ink) = if self.wiz.note.1 { (Color32::from_rgb(253, 232, 226), Color32::from_rgb(130, 34, 16)) } else { (Color32::from_rgb(228, 244, 229), Color32::from_rgb(20, 74, 30)) };
            egui::Frame::none().fill(bg).rounding(8.0).inner_margin(egui::Margin::symmetric(12.0, 8.0)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(&self.wiz.note.0).size(14.0).color(ink));
            });
        }
        if picking {
            self.wiz_pick(ui);
            return;
        }
        if self.wiz.opening {
            ui.add_space(20.0);
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Opening…");
            });
            return;
        }
        let land = self.land();
        let before = self.snap();
        let mut s = before.clone();
        match self.wiz.tab {
            0 => {
                self.group(ui, &mut s, &land, Group::Tall, "How tall should the hills look?", 3);
                title(ui, &format!("Your place: {}", self.html_title()));
                if tiles(ui, 1, &[("Choose somewhere else", "Go back to the map. Your colours, light and other choices are used for the new place too".into(), false, true, Pic::None)]).is_some() {
                    self.wiz.picking = true;
                    s.picking = true;
                }
            }
            1 => {
                self.wiz_thumbs(ui.ctx(), &s, &land);
                self.group(ui, &mut s, &land, Group::Colour, "Colours", 4);
                self.light_row(ui, &mut s, &land);
            }
            2 => {
                self.group(ui, &mut s, &land, Group::Water, "Water", 3);
                if s.selected(Group::Water, &land) == Some(SET_LEVEL) || self.wiz.level.is_some_and(|l| s.view.water && l == s.map.water_level) {
                    ui.spacing_mut().slider_width = 220.0;
                    let mut l = s.map.water_level;
                    let r = ui.add(egui::Slider::new(&mut l, land.lo..=land.hi).fixed_decimals(0).suffix(" m")).on_hover_text("The height of the water's surface. Left is the lowest ground, right is the highest. Lakes and the sea both stand at this level");
                    if r.changed() {
                        s.map.water_level = l;
                        self.wiz.level = Some(l);
                    }
                }
                self.group(ui, &mut s, &land, Group::Cloud, "Clouds", 4);
                if s.clouds3d {
                    let tip = "How much of the sky the clouds fill. Left is a clear sky, right is cloud everywhere, hiding much of the land. Your amount stays when you press another kind of cloud";
                    ui.horizontal(|ui| {
                        ui.label("Cloud coverage").on_hover_text(tip);
                        ui.spacing_mut().slider_width = 160.0;
                        let mut c = s.map.clouds.cloud_cover * 100.0;
                        if ui.add(egui::Slider::new(&mut c, 0.0..=100.0).step_by(1.0).fixed_decimals(0).suffix("%")).on_hover_text(tip).changed() {
                            s.map.clouds.cloud_cover = c / 100.0;
                        }
                    });
                }
                self.group(ui, &mut s, &land, Group::Air, "Mist and haze", 4);
                self.group(ui, &mut s, &land, Group::Ground, "Ground texture", 3);
                self.group(ui, &mut s, &land, Group::Base, "Base", 4);
                if s.view.strata.on && s.view.solid && s.base_src.is_none() {
                    let tip = "How see-through the rock layers are. Left is solid rock, right shows only the plain colour behind them. Your amount stays when you press another kind of rock";
                    ui.horizontal(|ui| {
                        ui.label("Layer transparency").on_hover_text(tip);
                        ui.spacing_mut().slider_width = 160.0;
                        let mut c = s.view.strata.fade * 100.0;
                        if ui.add(egui::Slider::new(&mut c, 0.0..=100.0).step_by(1.0).fixed_decimals(0).suffix("%")).on_hover_text(tip).changed() {
                            s.view.strata.fade = c / 100.0;
                        }
                    });
                    let tip = "Makes the rock layers, streaks and stones crisper. Left is as painted, 100% is clear, 200% is strong, and 400% is harsh, with bright and dark edges. Your amount stays when you press another kind of rock";
                    ui.horizontal(|ui| {
                        ui.label("Rock sharpness").on_hover_text(tip);
                        ui.spacing_mut().slider_width = 160.0;
                        let mut c = s.view.strata.sharpen * 100.0;
                        if ui.add(egui::Slider::new(&mut c, 0.0..=crate::raster::SHARPEN_MAX * 100.0).step_by(1.0).fixed_decimals(0).suffix("%")).on_hover_text(tip).changed() {
                            s.view.strata.sharpen = c / 100.0;
                        }
                    });
                    // (for the wizard's own rocks: the numbers behind it differ from rock to rock)
                    let rock = s.selected(Group::Base, &land).filter(|&i| i != KEPT).and_then(|i| i.checked_sub(BASES.len()));
                    if let Some((rock, d)) = rock.and_then(|r| s.view.strata.detail(r).map(|d| (r, d))) {
                        let tip = "Streaks, mineral veins and stones in the rock. Left is clean, plain layers, the middle suits the rock you chose, right is rugged and full of stones. Your amount stays when you press another kind of rock";
                        ui.horizontal(|ui| {
                            ui.label("Natural detail").on_hover_text(tip);
                            ui.spacing_mut().slider_width = 160.0;
                            let mut c = (d * 100.0).round();
                            if ui.add(egui::Slider::new(&mut c, 0.0..=100.0).step_by(1.0).fixed_decimals(0).suffix("%")).on_hover_text(tip).changed() {
                                s.view.strata.set_detail(rock, c / 100.0);
                            }
                        });
                    }
                }
                self.group(ui, &mut s, &land, Group::Thick, "Base thickness", 3);
            }
            3 => self.labels_step(ui, &mut s, &land),
            _ => self.final_step(ui),
        }
        ui.add_space(8.0);
        // the panel's rule: a changed recipe shows the panel's picture, not one made by code
        if s.map != before.map && same_arc(&s.custom_tex, &before.custom_tex) || s.exag != before.exag {
            (s.custom_tex, s.custom_hm, s.map_override) = (None, None, None);
        }
        let going = ui.ctx().input(|i| i.pointer.any_down()) || ui.ctx().wants_keyboard_input();
        if s.differs(&before) {
            if !(going && self.wiz.gesture) {
                self.wiz_push(before);
            }
            self.wiz.gesture = going;
            self.put(s);
            ui.ctx().request_repaint();
        } else if !going {
            self.wiz.gesture = false;
        }
    }

    /// A group's choices, with "Yours" when settings of the person's own are kept.
    fn group(&mut self, ui: &mut egui::Ui, s: &mut Snap, land: &Land, g: Group, name: &str, cols: usize) {
        title(ui, name);
        let sel = s.selected(g, land);
        let pic = |app: &JApp, i: usize| match g {
            Group::Colour => match &app.wiz.thumbs[i] {
                Some(t) => Pic::Image(t.clone()),
                None if i == 0 && land.sat.is_none() => Pic::Wait(if matches!(app.wiz.making, Some(Making::Photo { .. })) { "Fetching…" } else { "Get it" }),
                None => Pic::Wait("…"),
            },
            Group::Base => BASES.get(i).map(|b| Pic::Block(b.0, b.1)).unwrap_or_else(|| Pic::Rock(i - BASES.len())),
            _ => Pic::None,
        };
        let item = |app: &JApp, i: usize| {
            let (n, tip) = g.choices()[i];
            let mut tip = tip.to_string();
            let mut enabled = true;
            if g == Group::Colour && i == 0 && land.sat.is_none() {
                enabled = app.data_square().is_some() && app.fetch.running.is_none();
                tip += if app.fetch.running.is_some() { ". On its way" } else if enabled { ". Press to fetch it (needs the internet)" } else { ". This elevation data doesn't say where on earth it is, so there is no photo for it" };
            }
            if g == Group::Water && i == 1 && land.level.is_none() {
                enabled = false;
                tip += ". None was found here: use Set level to add water";
            }
            (n, tip, sel == Some(i), enabled, pic(app, i))
        };
        let mut hit = None;
        if g == Group::Colour {
            let a: Vec<_> = (0..4).map(|i| item(self, i)).collect();
            hit = tiles(ui, cols, &a);
            if let Some(look @ 1..=3) = sel {
                self.shade_row(ui, s, land, look);
            }
            self.sharpness_row(ui, s);
            title(ui, "Or paint it like somewhere else");
            let b: Vec<_> = (4..8).map(|i| item(self, i)).collect();
            hit = tiles(ui, cols, &b).map(|i| i + 4).or(hit);
            ui.label(RichText::new("These little pictures show your own place, not the examples.").size(13.5).color(DEEP_BLUE));
        } else {
            let a: Vec<_> = (0..g.choices().len()).map(|i| item(self, i)).collect();
            // (a kept choice joins the row when there is room)
            let mut a = a;
            let joined = s.kept[g as usize].is_some() && a.len() % cols != 0;
            if joined {
                a.push(kept_item(s, g, sel));
            }
            hit = tiles(ui, cols, &a).map(|i| if joined && i == g.choices().len() { KEPT } else { i }).or(hit);
            if joined {
                self.press(s, land, g, hit);
                return;
            }
        }
        if s.kept[g as usize].is_some() && tiles(ui, 1, &[kept_item(s, g, sel)]).is_some() {
            hit = Some(KEPT);
        }
        self.press(s, land, g, hit);
    }

    /// The colours to choose from for the Classic map, By height and Plain model looks.
    fn shade_row(&mut self, ui: &mut egui::Ui, s: &mut Snap, land: &Land, look: usize) {
        let now = s.shade_now(look, land).unwrap_or(0);
        if self.wiz.shades[look - 1] != now {
            self.wiz.shades[look - 1] = now;
            // its little picture follows
            self.wiz.thumb_todo.push(look);
        }
        let all = &SHADES[look - 1];
        ui.label(RichText::new(format!("{} colours: {}", Group::Colour.choices()[look].0, all[now].0)).size(14.0).color(SOFT));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let w = ((ui.available_width() - 8.0 * 7.0) / 8.0).floor();
            for (i, (name, colours)) in all.iter().enumerate() {
                if swatch(ui, w, name, &shade_stripes(look, colours), i == now) {
                    s.shade(look, i);
                }
            }
        });
    }

    /// How crisp the satellite photo is, while a photo colours the land.
    fn sharpness_row(&mut self, ui: &mut egui::Ui, s: &mut Snap) {
        if let Some(r) = s.map.raster.as_mut().filter(|r| r.style.show && crate::raster::can_sharpen(&r.data)) {
            let tip = "Makes ridges, rivers and field edges in the photo stand out more crisply. Left is the photo as it came, 50% suits most places and 100% is very crisp. Above 100% is an extra boost for a bold, etched look, which can turn grainy over forest. Your amount stays when you try other colours or another place";
            ui.horizontal(|ui| {
                ui.label("Photo sharpness").on_hover_text(tip);
                ui.spacing_mut().slider_width = 160.0;
                let mut c = r.style.sharpen * 100.0;
                if ui.add(egui::Slider::new(&mut c, 0.0..=crate::raster::SHARPEN_MAX * 100.0).step_by(1.0).fixed_decimals(0).suffix("%")).on_hover_text(tip).changed() {
                    r.style.sharpen = c / 100.0;
                }
                self.wiz.sharpen = r.style.sharpen;
            });
        }
    }

    /// A choice was pressed.
    fn press(&mut self, s: &mut Snap, land: &Land, g: Group, hit: Option<usize>) {
        let Some(i) = hit else { return };
        if i == KEPT {
            if let Some(k) = s.kept[g as usize].clone() {
                s.take(&k.from, g);
            }
            return;
        }
        if g == Group::Colour && i == 0 && land.sat.is_none() {
            self.wiz_get_photo();
            return;
        }
        if g == Group::Cloud {
            s.new_clouds(i, land);
            return;
        }
        if g == Group::Base && i >= BASES.len() && s.selected(g, land) == Some(i) {
            s.view.strata.seed = (s.view.strata.seed + 1) % 10000;
        }
        s.choose(g, i, land);
        if g == Group::Colour && (1..=3).contains(&i) {
            s.shade(i, self.wiz.shades[i - 1]);
        }
        if g == Group::Water && i == SET_LEVEL {
            // the level set last time, or one to start from
            let l = self.wiz.level.unwrap_or_else(|| land.level.map(|l| l + land.span() * 0.02).unwrap_or(land.lo + land.span() * 0.1));
            s.map.water_level = l;
            self.wiz.level = Some(l);
        }
    }

    /// Light: the sun to drag, and three ready-made lights.
    fn light_row(&mut self, ui: &mut egui::Ui, s: &mut Snap, land: &Land) {
        title(ui, "Light");
        let turn = s.cam.theta;
        let sel = s.selected(Group::Light, land);
        let mut hit = None;
        ui.horizontal(|ui| {
            let (mut a, mut h) = (s.map.sun_angle, s.map.sun_altitude);
            sun_pad(ui, turn, &mut a, &mut h).on_hover_text(
                "Drag the sun. The side you put it on is the side the light comes from. Near the rim is a low sun with long shadows, the middle is straight overhead. The arrow keys work too",
            );
            if (a, h) != (s.map.sun_angle, s.map.sun_altitude) {
                s.set_sun(a, h);
                // the wizard's own sky warms as the sun goes down; a sky chosen by hand stays
                if LIGHTS.iter().any(|l| l.2 == s.view.background) {
                    s.view.background = LIGHTS[if h < 15.0 { 2 } else if h < 35.0 { 0 } else { 1 }].2.into();
                }
            }
            ui.add_space(4.0);
            ui.vertical(|ui| {
                let mut items: Vec<_> = Group::Light.choices().iter().enumerate().map(|(i, (n, t))| (*n, t.to_string(), sel == Some(i), true, Pic::None)).collect();
                if s.kept[Group::Light as usize].is_some() {
                    items.push(kept_item(s, Group::Light, sel));
                }
                hit = tiles(ui, 2, &items).map(|i| if i == 3 { KEPT } else { i });
                ui.label(RichText::new(sun_words(turn, s.map.sun_angle, s.map.sun_altitude)).size(13.5).color(SOFT));
            });
        });
        self.press(s, land, Group::Light, hit);
    }

    fn labels_step(&mut self, ui: &mut egui::Ui, s: &mut Snap, land: &Land) {
        title(ui, "Show");
        let names = s.names_layer();
        let names_on = names.is_some_and(|i| s.map.vectors[i].style.visible);
        let title_on = !s.extras.title.is_empty();
        let by_height = s.map.surface == Surface::Height;
        let key_on = by_height && s.legend.elevation && s.legend.on_3d;
        let items = [
            ("Title", "A heading across the top of your saved pictures".to_string(), title_on, true, Pic::None),
            ("Place names", "Floating names with a line down to the spot".to_string(), names_on, true, Pic::None),
            ("Scale bar", "Shows how far a kilometre is, beside the diorama".to_string(), s.view.scalebar, true, Pic::None),
            ("North arrow", "Shows which way is north. It stands on the opposite side of the diorama from the scale bar".to_string(), s.view.compass, true, Pic::None),
            ("Height key", if by_height { "A small key of the heights and their colours".into() } else { "A small key of the heights and their colours. It goes with the By height colours: choose those under Colour and Light first".to_string() }, key_on, by_height, Pic::None),
        ];
        match tiles(ui, 2, &items) {
            Some(0) if title_on => s.extras.title.clear(),
            Some(0) => {
                let t = if self.wiz.title.trim().is_empty() { self.html_title() } else { self.wiz.title.clone() };
                self.wiz.title = t.clone();
                s.extras.title = t;
            }
            Some(1) => match names {
                Some(i) => {
                    s.map.vectors[i].style.visible = !names_on;
                    if names_on {
                        self.point_edit = None;
                    }
                }
                None => self.wiz_new_names(s, land),
            },
            Some(2) => {
                s.view.scalebar = !s.view.scalebar;
                s.arrow_opposite();
            }
            Some(3) => {
                s.view.compass = !s.view.compass;
                s.arrow_opposite();
                if s.view.compass {
                    // room for it in front of the diorama
                    s.cam.zoom = s.cam.zoom.max(0.82);
                }
            }
            Some(4) => {
                s.legend.elevation = !key_on;
                if s.legend.elevation {
                    s.legend.on_3d = true;
                    if s.legend.elevation_unit.is_empty() {
                        s.legend.elevation_unit = "m".into();
                    }
                }
            }
            _ => {}
        }
        if !s.extras.title.is_empty() || title_on && self.wiz.gesture {
            title(ui, "Title");
            let r = ui.add(egui::TextEdit::singleline(&mut s.extras.title).desired_width(f32::INFINITY).margin(egui::Margin::symmetric(8.0, 7.0)).font(egui::FontId::proportional(15.0))).on_hover_text("The words across the top of your saved pictures");
            if r.changed() {
                self.wiz.title = s.extras.title.clone();
            }
        }
        if let Some(i) = s.names_layer().filter(|&i| s.map.vectors[i].style.visible) {
            title(ui, "Place names");
            let d = s.map.vectors[i].data.clone();
            let mut gone = None;
            for (n, f) in d.features.iter().enumerate() {
                egui::Frame::none().fill(Color32::from_rgb(238, 243, 245)).rounding(8.0).inner_margin(egui::Margin::symmetric(12.0, 6.0)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new(d.field_index("name").and_then(|k| f.attrs.get(k)).map(|s| s.as_str()).unwrap_or("")).size(15.0));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Remove").on_hover_text("Take this name off the diorama (Undo brings it back)").clicked() {
                                gone = Some(n);
                            }
                        });
                    });
                });
            }
            ui.label(RichText::new(if d.features.is_empty() { "Click a spot on the diorama, then type its name." } else { "Click the diorama to add another, then type its name." }).size(14.0).color(SOFT));
            if let Some(n) = gone {
                let mut d2 = (*d).clone();
                d2.features.remove(n);
                let _ = crate::vector::write_points_geojson(&d2, Path::new(&d2.path));
                s.map.vectors[i].placed = self.place_layer(&d2);
                s.map.vectors[i].data = Arc::new(d2);
            }
        }
        // (once the change is on the screen)
        self.wiz_names_ready();
        if s.names_layer().is_some_and(|i| s.map.vectors[i].style.visible) && self.point_edit.is_none() {
            ui.ctx().request_repaint();
        }
    }

    /// A new, empty layer for place names, kept in a file of its own.
    fn wiz_new_names(&mut self, s: &mut Snap, land: &Land) {
        let dir = places_dir();
        let _ = crate::vfs::create_dir_all(&dir);
        let path = (1..10_000).map(|k| dir.join(format!("{NAMES_FILE}_{k}.geojson"))).find(|p| crate::vfs::metadata(p).is_err()).unwrap_or_else(|| dir.join(format!("{NAMES_FILE}.geojson")));
        let d = crate::vector::VectorData { name: "Place names".into(), path: crate::vector::full_path(&path), fields: vec!["name".into(), "class".into()], features: Vec::new(), crs: self.point_crs() };
        if let Err(e) = crate::vector::write_points_geojson(&d, &path) {
            self.wiz.note = (format!("Could not keep the place names: {e}"), true);
            return;
        }
        let style = crate::vector::VectorStyle {
            label_field: Some("name".into()),
            label_mode: "3d".into(),
            label_height: (land.span() * 0.14).round().max(1.0),
            label_box: true,
            legend_show: false,
            color: "#ffffff".into(),
            ..Default::default()
        };
        // (named after its file, as a layer opened from it would be)
        let d = crate::vector::VectorData { path: crate::vector::full_path(&path), name: path.file_stem().map(|f| f.to_string_lossy().to_string()).unwrap_or_default(), ..d };
        let placed = self.place_layer(&d);
        s.map.vectors.push(crate::vector::VectorLayer { data: Arc::new(d), placed, style });
    }

    fn final_step(&mut self, ui: &mut egui::Ui) {
        title(ui, "What would you like to make?");
        let items: Vec<_> = EXPORTS.iter().enumerate().map(|(i, e)| (e.0, e.1.to_string(), self.wiz.export == i, true, Pic::None)).collect();
        if let Some(i) = tiles(ui, 2, &items) {
            self.wiz.export = i;
        }
        let (_, about, words, kind) = EXPORTS[self.wiz.export];
        ui.label(RichText::new(format!("{about}.")).size(14.0).color(SOFT));
        let sized = matches!(kind, super::ExportKind::Snapshot | super::ExportKind::HighQuality);
        if sized {
            title(ui, "How big?");
            let items: Vec<_> = SIZES.iter().enumerate().map(|(i, z)| (z.0, z.1.to_string(), self.wiz.size == i, true, Pic::None)).collect();
            if let Some(i) = tiles(ui, 3, &items) {
                self.wiz.size = i;
            }
        }
        ui.add_space(10.0);
        // in the browser: where it will be saved
        #[cfg(target_arch = "wasm32")]
        crate::web::save_folder_ui(ui);
        let busy = self.export_rx.is_some() || self.ground_asked.is_some() || self.map_worker.busy() || self.cloud_worker.busy();
        let tip = if self.export_rx.is_some() { "One is being made now. Please wait for it to finish" } else if busy { "The diorama is still being drawn. This is ready in a moment" } else { "Choose where to save it, then make it. The credits for the map data are saved beside it" };
        if big_button(ui, words, tip, !busy) {
            self.wiz.note = (String::new(), false);
            // the full program's own export settings are used, and are as they were afterwards
            let keep = (self.snap_width, self.snap_shape.clone(), self.hq_settings.print_width_in);
            if sized {
                let (_, _, w, shape) = SIZES[self.wiz.size];
                self.snap_width = w;
                self.snap_shape = shape.into();
                self.hq_settings.print_width_in = 0.0;
            }
            self.run_export(kind);
            (self.snap_width, self.snap_shape, self.hq_settings.print_width_in) = keep;
        }
        let credit = crate::credits::lines();
        if !credit.is_empty() {
            ui.label(RichText::new(format!("Data credit: {}", credit.join("; "))).size(12.0).color(SOFT)).on_hover_text("This diorama uses downloaded data whose makers ask to be credited. Give this credit wherever you show it");
        }
    }

    /// Where on earth: search, square size, the button, and the finished examples.
    fn wiz_pick(&mut self, ui: &mut egui::Ui) {
        title(ui, "Find a place");
        if let Some(name) = self.fetch_find(ui, 250.0) {
            self.wiz.place = name;
        } else if self.fetch.centre() != self.wiz.place_at {
            // (a search goes to its first result by itself; a click on the map has no name)
            self.wiz.place = self.fetch.found_here().unwrap_or_default();
        }
        self.wiz.place_at = self.fetch.centre();
        ui.label(RichText::new("Or click the map. Drag it to move around, scroll to zoom.").size(13.5).color(SOFT));
        title(ui, "How much land?");
        let sizes = [(5.0, "5 km", "A 5 km square: a single hill, valley or town"), (15.0, "15 km", "A 15 km square: a group of mountains, a lake or a city"), (100.0, "100 km", "A 100 km square: a whole region")];
        let items: Vec<_> = sizes.iter().map(|z| (z.1, z.2.to_string(), (self.fetch.km() - z.0).abs() < 1e-6, true, Pic::None)).collect();
        if let Some(i) = tiles(ui, 3, &items) {
            self.fetch.set_km(sizes[i].0);
        }
        ui.add_space(8.0);
        let have = self.fetch.square().is_some();
        let tip = if self.fetch.running.is_some() { "Your diorama is on its way" } else if have { "Fetches the heights and the satellite colours for the square, then builds the 3D diorama. No files to choose" } else { "Choose a place first: search for it, or click the map" };
        if big_button(ui, "Make my diorama", tip, have && self.fetch.running.is_none()) {
            self.wiz_make();
        }
        if !self.wiz.saved.is_empty() {
            title(ui, "Or carry on with a saved project");
            let free = self.fetch.running.is_none();
            let names: Vec<(String, PathBuf)> = self.wiz.saved.iter().take(3).map(|p| (project_label(p), p.clone())).collect();
            let items: Vec<_> = names.iter().map(|(n, p)| (n.as_str(), format!("Open this project as you saved it{}", if cfg!(target_arch = "wasm32") { String::new() } else { format!(": {}", p.display()) }), false, free, Pic::None)).collect();
            if let Some(i) = tiles(ui, 3, &items) {
                self.wiz_open_project(&names[i].1);
            }
        }
        title(ui, "Or open a finished example");
        let own = "Open an elevation file of your own: GeoTIFF, .asc, CSV or greyscale PNG";
        let ctx = ui.ctx().clone();
        let free = self.fetch.running.is_none();
        let mut items: Vec<(&str, String, bool, bool, Pic)> = Vec::new();
        for (i, (key, _)) in EXAMPLES.iter().enumerate() {
            let name = crate::terrain::PRESETS.iter().find(|p| p.0 == *key).map(|p| p.1).unwrap_or(key);
            items.push((name, "A finished diorama, ready to explore and change. If you already have a scene, it asks before replacing it".into(), false, free, Pic::Image(self.picture(&ctx, 2 + i))));
        }
        items.push(("My own file…", own.into(), false, free, Pic::Wait("Open")));
        match tiles(ui, 3, &items) {
            Some(5) => {
                if let Some(p) = crate::dialog::FileDialog::new().add_filter("Elevation data", &["tif", "tiff", "asc", "csv", "txt", "png", "jpg", "jpeg"]).pick_file() {
                    self.open_new_data(&p);
                }
            }
            Some(i) => {
                let key = EXAMPLES[i].0;
                if self.wiz_untouched() {
                    self.wiz_mark();
                    self.reset_project();
                    self.open_preset(key);
                } else {
                    self.ask_preset(key);
                }
            }
            None => {}
        }
        ui.add_space(4.0);
        if tiles(ui, 1, &[("Open a saved project…", "Choose a project you saved before, here or in the full SODcomplex (a file ending in .R)".into(), false, free, Pic::None)]).is_some() {
            self.open_project_dialog();
        }
        if !self.wiz_untouched() {
            ui.add_space(8.0);
            if tiles(ui, 1, &[("Back to the scene I have", "Leave the map and go on with the diorama that is open now".into(), false, true, Pic::None)]).is_some() {
                self.wiz.picking = false;
            }
        }
    }

    /// Still the scene the program opened with.
    fn wiz_untouched(&self) -> bool {
        self.wiz.undo.is_empty() && self.wiz.start_code.as_ref().map(|c| *c == self.make_code()).unwrap_or(true)
    }

    /// Downloads, drawing and exports in progress, at the bottom of the view.
    fn wiz_status(&mut self, ctx: &egui::Context) {
        let export = crate::threads::PLock::plock(&*self.export_status).clone();
        let drawing = self.map_worker.busy() || self.cloud_worker.busy() || self.script_worker.busy() || self.ground_asked.is_some() || self.wiz.opening;
        let words = match &self.wiz.making {
            Some(Making::Heights { .. }) => "Fetching the heights…",
            Some(Making::Photo { .. }) => "Fetching the satellite colours. You can carry on meanwhile…",
            None if !export.is_empty() => export.as_str(),
            None if drawing && !(self.wiz.picking && self.wiz.tab == 0) => "Drawing your diorama…",
            None => return,
        };
        let mut stop = false;
        egui::Area::new(egui::Id::new("wizard_status")).anchor(egui::Align2::CENTER_BOTTOM, [198.0, -40.0]).show(ctx, |ui| {
            egui::Frame::none().fill(Color32::WHITE).rounding(10.0).stroke(Stroke::new(1.0f32, LINE)).inner_margin(egui::Margin::symmetric(16.0, 10.0)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new(words).size(15.0).color(INK));
                    if let (Some(r), Some(_)) = (&self.fetch.running, &self.wiz.making) {
                        use std::sync::atomic::Ordering::Relaxed;
                        let (d, t) = (r.prog.done.load(Relaxed), r.prog.total.load(Relaxed).max(1));
                        ui.add(egui::ProgressBar::new(d as f32 / t as f32).desired_width(130.0));
                        stop = ui.button("Stop").on_hover_text("Stop fetching. The scene stays as it is").clicked();
                    }
                });
            });
        });
        if stop {
            if let Some(r) = &self.fetch.running {
                r.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(120));
    }

    // -------------------------------------------------------------- automatic checks

    /// JT_WIZARD="wizard;example redlake;tab 1;Colour 3;sun 120 20;full;wizard;undo": steps to take
    /// one at a time, each once the last has settled (with --screenshot, for checks).
    fn wiz_script(&mut self, settled: bool) {
        let quiet = settled && !self.wiz.opening && self.wiz.making.is_none() && !self.map_worker.busy() && !self.cloud_worker.busy() && self.ground_asked.is_none() && !self.wiz.worker.busy() && self.map_img.is_some();
        if !quiet {
            return;
        }
        let Some(step) = self.wiz.script.pop() else { return };
        let mut w = step.split_whitespace();
        let (what, rest) = (w.next().unwrap_or(""), w.collect::<Vec<_>>());
        let num = |i: usize| rest.get(i).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
        match what {
            "wizard" => self.enter_wizard(),
            "full" => self.enter_full(),
            "splash" => self.open_start_page(),
            "tab" => self.wiz_go(num(0) as usize),
            "undo" => self.wiz_undo(),
            "example" => {
                self.wiz_mark();
                self.reset_project();
                self.open_preset(rest[0]);
            }
            "make" => {
                self.fetch.set_km(num(2));
                self.fetch_go_to(num(0), num(1));
                self.wiz.place = rest[3..].join(" ");
                self.wiz_make();
            }
            "cover" => {
                let mut s = self.snap();
                let before = s.clone();
                s.map.clouds.cloud_cover = num(0) as f32 / 100.0;
                self.wiz_push(before);
                self.put(s);
            }
            "sharp" => {
                let mut s = self.snap();
                let before = s.clone();
                if let Some(r) = &mut s.map.raster {
                    r.style.sharpen = num(0) as f32 / 100.0;
                }
                self.wiz_push(before);
                self.put(s);
            }
            "rocksharp" => {
                let mut s = self.snap();
                let before = s.clone();
                s.view.strata.sharpen = num(0) as f32 / 100.0;
                self.wiz_push(before);
                self.put(s);
            }
            "sun" => (self.map.sun_angle, self.map.sun_altitude) = (num(0) as f32, num(1) as f32),
            "shade" => {
                let land = self.land();
                let mut s = self.snap();
                if let Some(look @ 1..=3) = s.selected(Group::Colour, &land) {
                    let before = s.clone();
                    s.shade(look, num(0) as usize);
                    self.wiz_push(before);
                    self.put(s);
                }
            }
            "labels" => {
                // the scale bar and the north arrow
                let mut s = self.snap();
                (s.view.scalebar, s.view.compass) = (true, true);
                s.arrow_opposite();
                s.cam.zoom = s.cam.zoom.max(0.82);
                self.put(s);
            }
            // save the project to a file, and open one
            "save" => {
                let p = PathBuf::from(rest.join(" "));
                self.project_path = Some(p.clone());
                self.save_project_to(&p, false);
            }
            "open" => self.wiz_load_project(Path::new(&rest.join(" "))),
            "title" => {
                self.extras.title = rest.join(" ");
                self.wiz.title = self.extras.title.clone();
            }
            "export" => self.wiz.export = num(0) as usize,
            _ => {
                if let Some(g) = GROUPS.into_iter().find(|g| format!("{g:?}") == what) {
                    let land = self.land();
                    let mut s = self.snap();
                    let before = s.clone();
                    let i = if rest.first() == Some(&"yours") { KEPT } else { num(0) as usize };
                    self.press(&mut s, &land, g, Some(i));
                    if s.differs(&before) {
                        (s.custom_tex, s.custom_hm, s.map_override) = if i == KEPT { (s.custom_tex, s.custom_hm, s.map_override) } else { (None, None, None) };
                        self.wiz_push(before);
                        self.put(s);
                    }
                }
            }
        }
    }

    pub(super) fn wiz_script_done(&self) -> bool {
        self.wiz.script.is_empty() && !self.wiz.opening && self.wiz.making.is_none() && self.wiz.thumb_todo.is_empty()
    }
}

fn kept_item(s: &Snap, g: Group, sel: Option<usize>) -> (&'static str, String, bool, bool, Pic) {
    let example = s.kept[g as usize].as_ref().is_some_and(|k| k.example);
    let on = sel == Some(KEPT);
    if example {
        ("Example's own", "As the finished example came. It stays here, so you can always come back to it".into(), on, true, Pic::None)
    } else {
        ("Yours", "As you set it by hand in the full SODcomplex. It stays here, so you can always come back to it".into(), on, true, Pic::None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valley() -> Arc<Grid> {
        // a slope with a flat lake at 100 along one side
        let (w, h) = (40, 40);
        Arc::new(Grid { w, h, data: (0..w * h).map(|i| if i % w < 10 { 100.0 } else { 100.0 + ((i % w) * 7 + i / w) as f32 }).collect() })
    }

    fn project() -> Snap {
        let g = valley();
        Snap {
            original: g, data_name: String::new(), data_info: String::new(), resolution: 1.0, flip: false, swap: false, is_sample: false, base_cell: 30.0,
            cell_known: true, default_zscale: 30.0, exag: 1.0, geo: None, data_path: None, data_sample: None, map: MapSettings::default(), view: View3D::default(),
            cam: Camera::default(), clouds3d: false, smooth: 0, terrain: Default::default(), objects: vec![], scatters: vec![], extras: Default::default(),
            legend: Default::default(), base_src: None, base_look: Default::default(), notes: String::new(), custom_tex: None, custom_hm: None, map_override: None,
            project_path: None, last_saved_code: String::new(), preset_kind: String::new(), sample_kind: String::new(), code: String::new(), code_snapshot: String::new(),
            kept: Default::default(), picking: false,
        }
    }

    #[test]
    fn every_choice_shows_as_chosen_and_leaves_the_other_groups_alone() {
        let s = project();
        let land = Land::of(&s.original, 30.0);
        for g in GROUPS {
            for i in 0..g.choices().len() {
                if (g, i) == (Group::Water, SET_LEVEL) || (g, i) == (Group::Colour, 0) {
                    continue;
                }
                let mut t = s.clone();
                t.choose(g, i, &land);
                assert_eq!(t.selected(g, &land), Some(i), "{g:?} {i}");
                for o in GROUPS.into_iter().filter(|o| *o != g) {
                    assert!(t.same(&s, o), "{g:?} {i} changed {o:?}");
                }
            }
        }
    }

    #[test]
    fn every_colour_belongs_to_its_look() {
        let mut s = project();
        let land = Land::of(&s.original, 30.0);
        for look in 1..=3 {
            for i in 0..SHADES[look - 1].len() {
                s.choose(Group::Colour, look, &land);
                s.shade(look, i);
                assert_eq!((s.selected(Group::Colour, &land), s.shade_now(look, &land)), (Some(look), Some(i)));
                assert!(shade_stripes(look, SHADES[look - 1][i].1).len() > 0);
            }
        }
        // colours of the person's own are none of them
        s.map.constant_color = "#123456".into();
        assert_eq!(s.selected(Group::Colour, &land), None);
    }

    #[test]
    fn any_cloud_pattern_counts_but_one_set_by_hand_is_kept() {
        let mut s = project();
        let land = Land::of(&s.original, 30.0);
        s.choose(Group::Cloud, 1, &land);
        s.map.clouds.seed = 386;
        assert_eq!(s.selected(Group::Cloud, &land), Some(1));
        let left = s.clone();
        s.map.clouds.seed = 42;
        s.keep_own(&land, false, Some(&left));
        assert_eq!(s.selected(Group::Cloud, &land), Some(KEPT));
        s.map.clouds.seed = 43;
        assert_eq!(s.selected(Group::Cloud, &land), Some(1));
    }

    #[test]
    fn natural_detail_stays_between_rocks_and_rock_set_by_hand_is_kept() {
        let mut s = project();
        let land = Land::of(&s.original, 30.0);
        s.choose(Group::Base, 4, &land);
        s.view.strata.set_detail(0, 0.8);
        s.view.strata.sharpen = 1.5;
        assert_eq!(s.selected(Group::Base, &land), Some(4));
        s.choose(Group::Base, 6, &land);
        assert!((s.view.strata.detail(2).unwrap() - 0.8).abs() < 1e-3);
        assert_eq!(s.selected(Group::Base, &land), Some(6));
        assert_eq!(s.view.strata.sharpen, 1.5);
        // stones without grain: nobody's preset
        (s.view.strata.grain, s.view.strata.inclusions) = (0.1, 0.9);
        assert_eq!(s.selected(Group::Base, &land), None);
    }

    #[test]
    fn cloud_coverage_is_the_sliders_and_stays_between_clouds() {
        let mut s = project();
        let land = Land::of(&s.original, 30.0);
        // until it is set, each kind of cloud brings its own amount
        s.new_clouds(1, &land);
        assert_eq!(s.map.clouds.cloud_cover, 0.42);
        s.new_clouds(3, &land);
        assert_eq!(s.map.clouds.cloud_cover, 0.65);
        // once set it stays: pressed again, another kind, and after a clear sky
        s.map.clouds.cloud_cover = 0.2;
        assert_eq!(s.selected(Group::Cloud, &land), Some(3));
        for i in [3, 2, 0, 1] {
            s.new_clouds(i, &land);
            assert_eq!(s.selected(Group::Cloud, &land), Some(i));
            assert_eq!(s.map.clouds.cloud_cover, 0.2);
        }
    }

    #[test]
    fn a_coverage_set_by_hand_is_kept() {
        let mut s = project();
        let land = Land::of(&s.original, 30.0);
        s.choose(Group::Cloud, 1, &land);
        s.keep_own(&land, false, None);
        assert!(s.kept[Group::Cloud as usize].is_none());
        // the amount, and clouds unlike any of the wizard's, on first entering Wizard Mode
        s.map.clouds.cloud_cover = 0.9;
        s.map.clouds.density = 0.123;
        s.keep_own(&land, false, None);
        assert_eq!(s.selected(Group::Cloud, &land), Some(KEPT));
        s.map.clouds.cloud_cover = 0.3;
        assert_eq!(s.selected(Group::Cloud, &land), Some(KEPT));
        let kept = s.kept[Group::Cloud as usize].clone().unwrap();
        s.take(&kept.from, Group::Cloud);
        assert_eq!(s.map.clouds.cloud_cover, 0.9);
        // one of the wizard's clouds with another amount is still that cloud, as in a saved project
        let mut s = project();
        s.choose(Group::Cloud, 1, &land);
        s.map.clouds.cloud_cover = 0.9;
        s.keep_own(&land, false, None);
        assert_eq!(s.selected(Group::Cloud, &land), Some(1));
    }

    fn satellite() -> RasterLayer {
        let band: Vec<f32> = (0..1600).map(|i| (i % 251) as f32).collect();
        let r = crate::raster::Raster {
            name: String::new(), path: "s2cloudless.tif".into(), w: 40, h: 40, bands: vec![band; 3], colour: true, geo: None, min: 0.0, max: 1.0, info: String::new(),
            full_scale: 255.0, band_min: vec![], band_max: vec![], band_lo: vec![], band_hi: vec![], stats: vec![], classes: None,
        };
        photo(Arc::new(r), 0.0)
    }

    #[test]
    fn photo_sharpness_is_the_sliders_and_stays_between_colours() {
        let mut s = project();
        let land = Land { sat: Some(satellite()), ..Land::of(&s.original, 30.0) };
        s.choose(Group::Colour, 0, &land);
        s.map.raster.as_mut().unwrap().style.sharpen = 0.6;
        assert_eq!(s.selected(Group::Colour, &land), Some(0));
        for i in [1, 4, 0] {
            s.choose(Group::Colour, i, &land);
            assert_eq!(s.selected(Group::Colour, &land), Some(i));
        }
        assert_eq!(s.raster_shown().unwrap().style.sharpen, 0.6);
    }

    #[test]
    fn own_photo_colours_stay_kept_when_sharpened() {
        let mut s = project();
        let land = Land { sat: Some(satellite()), ..Land::of(&s.original, 30.0) };
        s.choose(Group::Colour, 0, &land);
        s.map.raster.as_mut().unwrap().style.contrast = 1.4;
        s.keep_own(&land, false, None);
        let left = s.clone();
        s.map.raster.as_mut().unwrap().style.sharpen = 0.5;
        assert_eq!(s.selected(Group::Colour, &land), Some(KEPT));
        // sharpened in the full program: "Yours" comes back that crisp
        s.keep_own(&land, false, Some(&left));
        let kept = s.kept[Group::Colour as usize].clone().unwrap();
        s.choose(Group::Colour, 1, &land);
        s.take(&kept.from, Group::Colour);
        assert_eq!(s.raster_shown().unwrap().style.sharpen, 0.5);
    }

    #[test]
    fn the_flash_starts_and_ends_at_the_usual_colour() {
        for t in [0.0, 0.5, 1.0, 1.5, FLASH_SECONDS] {
            assert!(flash_glow(t) < 1e-3);
            assert!(flash_glow(t + 0.25) > 0.999);
        }
    }

    #[test]
    fn saved_projects_have_readable_names() {
        assert_eq!(file_words("Red Lake, Qikertaq"), "Red_Lake,_Qikertaq");
        assert_eq!(file_words("45.98° N / 7.66° E"), "45_98°_N_7_66°_E");
        assert_eq!(file_words(" ?"), "project");
        assert_eq!(project_label(Path::new("/a/b/Red_Lake,_Qikertaq_sodcomplex.R")), "Red Lake, Qikertaq");
        let code = "# SODcomplex script made from the panel settings (Matterhorn (CH))\n# Edit\n# Elevation data\nuse_heightmap(\"C:/x y/a.tif\", detail = 1)\n";
        assert_eq!(project_place(code), Some("Matterhorn (CH)"));
        assert_eq!(project_data(code), Some("C:/x y/a.tif"));
        assert_eq!(project_data("use_heightmap(sample = \"kayira\")"), None);
    }

    #[test]
    fn hand_made_settings_come_back_exactly() {
        let mut s = project();
        let land = Land::of(&s.original, 30.0);
        for g in GROUPS {
            s.choose(g, 1, &land);
        }
        // set by hand in the full program
        s.set_sun(201.0, 33.0);
        s.map.surface = Surface::Constant;
        s.map.constant_color = "#123456".into();
        s.map.colour_layers = vec![ColourLayer { name: "Mine".into(), ..Default::default() }];
        s.view.solidcolor = "#abcdef".into();
        s.exag = 2.2;
        s.keep_own(&land, false, None);
        for g in GROUPS {
            let mine = matches!(g, Group::Colour | Group::Light | Group::Base | Group::Tall);
            assert_eq!(s.kept[g as usize].is_some(), mine, "{g:?}");
            assert_eq!(s.selected(g, &land), Some(if mine { KEPT } else { 1 }), "{g:?}");
        }
        let hand = s.clone();
        for g in GROUPS {
            for i in 0..g.choices().len() {
                s.choose(g, i, &land);
            }
        }
        assert!(s.differs(&hand));
        for g in GROUPS {
            if let Some(k) = s.kept[g as usize].clone() {
                s.take(&k.from, g);
                assert!(s.same(&hand, g), "{g:?}");
            }
        }
        // only what changed since the last visit replaces a kept choice
        let left = s.clone();
        s.exag = 2.7;
        s.keep_own(&land, false, Some(&left));
        assert_eq!(s.kept[Group::Tall as usize].as_ref().unwrap().from.exag, 2.7);
        assert_eq!(s.kept[Group::Light as usize].as_ref().unwrap().from.map.sun_angle, 201.0);
    }

    #[test]
    fn water_is_found_where_there_is_some() {
        assert!((water_level(&valley()).unwrap() - 100.5).abs() < 0.11);
        let slope = Grid { w: 30, h: 30, data: (0..900).map(|i| 50.0 + i as f32).collect() };
        assert_eq!(water_level(&slope), None);
        let coast = Grid { w: 30, h: 30, data: (0..900).map(|i| i as f32 - 300.0).collect() };
        assert_eq!(water_level(&coast), Some(0.0));
    }

    #[test]
    fn painted_looks_fit_the_heights_of_the_place() {
        let mut land = Land::of(&valley(), 30.0);
        (land.lo, land.hi, land.level) = (1000.0, 3000.0, Some(1000.0));
        let snow = painted(7, &land).2.into_iter().find(|l| l.name == "Snow").unwrap();
        assert!((snow.min_alt - (1000.0 + (430.0 - 77.0) / 682.0 * 2000.0)).abs() < 1.0);
    }

    #[test]
    fn edges_are_a_shade_of_their_base() {
        for b in ["#312005", "#efece4", "#0a0502"] {
            let (b, e) = (crate::grid::parse_color(b).unwrap(), crate::grid::parse_color(&edge_for(b)).unwrap());
            let d: f32 = (0..3).map(|k| (b[k] - e[k]).abs()).sum();
            assert!(d > 0.15 && d < 0.75, "{d}");
        }
    }

    #[test]
    fn north_arrow_stands_opposite_the_scale_bar() {
        let mut s = project();
        s.arrow_opposite();
        assert_eq!((s.view.sb_position.as_str(), s.view.compass_position.as_str()), ("W", "E"));
        s.view.sb_position = "E".into();
        s.arrow_opposite();
        assert_eq!(s.view.compass_position, "W");
        s.view.compass_position = "N".into();
        s.arrow_opposite();
        assert_eq!(s.view.compass_position, "N");
    }
}
