//! The SODcomplex window: side panel controls, 2D map and 3D view, and the code box.

use crate::clouds::{cloud_field, CloudParams};
use crate::grid::{color_to_hex, parse_color, Grid, Img};
use crate::pipeline::{self, MapSettings, Surface, Worker};
use crate::render3d::{self, Camera, CloudLayer, Scene, View3D};
use crate::script::{Effect, Interp, Output};
use crate::shade;
use eframe::egui::{self, Color32, RichText, Vec2};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use web_time::Instant;

#[path = "export_ui.rs"]
mod export_ui;
use export_ui::ExportKind;
#[path = "points.rs"]
mod points;
#[path = "objects_ui.rs"]
mod objects_ui;
#[path = "fetch_ui.rs"]
mod fetch_ui;
#[path = "autoscene.rs"]
mod autoscene;
#[path = "wizard.rs"]
mod wizard;

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Map,
    View3D,
    /// Get data: browse the earth and download elevation and imagery
    Fetch,
    /// Auto Generate Scene: an info packet for an LLM, and its answer checked and built
    AutoScene,
}

struct MapJob {
    hm: Arc<Grid>,
    id: u64,
    s: MapSettings,
}
struct MapResult {
    id: u64,
    s: MapSettings,
    img: Arc<Img>,
    ms: u128,
}
struct CloudJob {
    hm: Arc<Grid>,
    key: CloudKey,
}
type CloudKey = (usize, CloudParams, f32);
struct CloudResult {
    key: CloudKey,
    layers: Vec<(f32, Arc<Img>)>,
}
/// The terrain to make: from the data (Err), or from the finished ground (Ok), which only the
/// colour layers raise again.
struct GroundJob {
    nr: u64,
    base: Result<Arc<Grid>, Arc<Grid>>,
    resolution: f32,
    terrain: crate::detail::TerrainDetail,
    base_cell: f32,
    /// how many times finer the given ground is than the data
    refine: usize,
    /// rows and columns swapped, upside down on the map, relief turned over
    turn: (bool, bool, bool),
    /// the colour layers that raise the ground, and those under them
    layers: Vec<crate::layers::ColourLayer>,
}
struct GroundResult {
    nr: u64,
    base: Arc<Grid>,
    /// how many times finer the terrain details made the grid (None: the ground was given)
    refine: Option<usize>,
    /// the ground with the colour layers' heights, when they have any
    raised: Option<Arc<Grid>>,
    layers: Vec<crate::layers::ColourLayer>,
    ms: u128,
}

/// The terrain shown: the ground, raised where colour layers ask for it (not for relief turned
/// upside down). Where the layers lie is decided on the ground before raising.
fn make_ground(j: GroundJob) -> GroundResult {
    let t = Instant::now();
    let (swap, flip, over) = j.turn;
    let (base, refine) = match j.base {
        Ok(base) => (base, None),
        Err(data) => {
            let mut g = if (j.resolution - 1.0).abs() > 1e-3 { data.scale(j.resolution) } else { (*data).clone() };
            // terrain detail (erosion, rock texture...), on the data before turning it
            let refine = j.terrain.total_refine(g.w, g.h);
            if !j.terrain.is_off() {
                g = crate::detail::apply_cell(&g, &j.terrain, j.base_cell / j.resolution.max(0.01));
            }
            if swap {
                g = g.transposed();
            }
            if flip {
                g = g.flip_vertical();
            }
            if over {
                // negative exaggeration turns the relief upside down
                g = g.map(|v| -v);
            }
            (Arc::new(g), Some(refine))
        }
    };
    let raised = (!j.layers.is_empty() && !over).then(|| {
        let mut g = (*base).clone();
        let cell = j.base_cell / (j.resolution.max(0.01) * refine.unwrap_or(j.refine) as f32);
        crate::layers::displace(&mut g, &base, &j.layers, cell);
        Arc::new(g)
    });
    GroundResult { nr: j.nr, base, refine, raised, layers: j.layers, ms: t.elapsed().as_millis() }
}

struct SceneJob {
    nr: u64,
    key: SceneKey,
    hm: Arc<Grid>,
    tex: Arc<Img>,
    view: View3D,
    clouds: Vec<CloudLayer>,
    base_pic: Option<render3d::BasePicture>,
}
/// A built 3D scene: in full, and the light one shown while the view moves.
struct SceneResult {
    nr: u64,
    key: SceneKey,
    fine: Arc<Scene>,
    light: Scene,
    /// (kept with the scene, so the addresses in `key` stay theirs)
    made_of: (Arc<Grid>, Arc<Img>),
}

fn make_scene(j: SceneJob) -> SceneResult {
    let fine = Arc::new(render3d::build_scene(&j.hm, j.tex.clone(), &j.view, &j.clouds, j.base_pic.as_ref(), None, 700));
    let light = render3d::build_light_scene(&j.hm, j.tex.clone(), &j.view, &j.clouds, j.base_pic.as_ref());
    SceneResult { nr: j.nr, key: j.key, fine, light, made_of: (j.hm, j.tex) }
}

struct ScriptJob {
    code: String,
    data_key: Option<String>,
    hm: Arc<Grid>,
    view: View3D,
    cam: Camera,
    geo: Option<crate::vector::GeoRef>,
    geo_grid: (usize, usize),
    swap: bool,
    flip: bool,
}

struct Shot {
    path: PathBuf,
    frames: u32,
    requested: bool,
    idle_frames: u32,
    start: Instant,
}

#[derive(PartialEq, Clone)]
struct SceneKey {
    tex: usize,
    hm: usize,
    view: View3D,
    cloud_gen: u64,
    base_pic: usize,
    base_repeats: u32,
}

pub struct JApp {
    original: Arc<Grid>,
    data_name: String,
    data_info: String,
    resolution: f32,
    flip: bool,
    hm: Arc<Grid>,
    /// the ground before colour layers raise it (the same grid when none does); code runs on it
    hm_base: Arc<Grid>,
    /// the raising layers the terrain was last built with
    disp_key: Vec<crate::layers::ColourLayer>,
    /// the colour layer being painted on the 2D map, the brush, and the stroke in progress
    paint_layer: Option<usize>,
    brush_size: f32,
    brush_strength: f32,
    brush_soft: f32,
    paint_stroke: bool,
    paint_last: Option<(f32, f32)>,
    /// where the project is saved, and autosaving
    project_path: Option<PathBuf>,
    autosave: bool,
    autosave_minutes: f32,
    last_autosave: Instant,
    last_saved_code: String,
    save_note: String,
    /// in the browser: the project as it was when the page opened, and when the "Leave site?"
    /// question was last brought up to date
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    unsaved_base: Option<String>,
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    unsaved_checked: Instant,
    /// the 3D view's camera can't be moved with the mouse (or the camera sliders)
    view_locked: bool,
    /// when someone last tried to move the locked 3D view: a short "Scene locked!" note
    locked_nudge: Option<Instant>,
    /// in the browser: "Delete kept files…" was pressed, waiting for yes or no
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    clear_kept_ask: bool,
    hm_id: u64,
    next_id: u64,
    map: MapSettings,
    view: View3D,
    cam: Camera,
    clouds3d: bool,
    /// edge smoothing: 1 = off, up to 4x4 samples per pixel
    smooth: usize,
    default_zscale: f32,
    /// metres per cell of the original data
    base_cell: f32,
    cell_known: bool,
    /// vertical exaggeration (1 = true proportions; negative = upside down)
    exag: f32,
    swap: bool,
    /// the data is one of the built-in sample landscapes (not the person's own file)
    is_sample: bool,
    notes: String,
    show_notes_tab: bool,
    show_side: bool,
    reset_ask: Option<&'static str>,
    code_snapshot: String,
    tab: Tab,

    map_img: Option<Arc<Img>>,
    map_override: Option<Arc<Img>>,
    map_tex: Option<(usize, egui::TextureHandle)>,
    map_ms: u128,
    submitted_map: Option<(u64, MapSettings)>,
    map_worker: Worker<MapJob, MapResult>,

    custom_tex: Option<Arc<Img>>,
    custom_hm: Option<Arc<Grid>>,
    shaped: Option<(usize, String, Arc<Grid>)>,

    cloud_worker: Worker<CloudJob, CloudResult>,
    submitted_clouds: Option<CloudKey>,
    cloud_layers: Vec<CloudLayer>,
    cloud_gen: u64,

    scene_key: Option<SceneKey>,
    /// a mouse button is held down (a slider may be moving)
    held: bool,
    scene_fine: Option<Arc<Scene>>,
    scene_coarse: Option<Scene>,
    scene_made_of: Option<(Arc<Grid>, Arc<Img>)>,
    scene_gen: u64,
    /// scenes are built in the background: the last one asked for, and its number
    scene_worker: Worker<SceneJob, SceneResult>,
    /// the terrain too: the last one asked for (whether from the data, and the layers raising it),
    /// and its number
    ground_worker: Worker<GroundJob, GroundResult>,
    ground_asked: Option<(bool, Vec<crate::layers::ColourLayer>)>,
    ground_nr: u64,
    scene_asked: Option<SceneKey>,
    scene_nr: u64,
    /// the picture of the 3D view, and whether the 3D view is on screen this frame
    live: crate::liveview::LiveView<u64>,
    live_on: bool,
    dragging: bool,

    script_worker: Worker<ScriptJob, Output>,
    code: String,
    output: Vec<(String, bool)>,
    pending: Vec<Effect>,

    sample_kind: String,
    /// the sample preset chosen in the panel
    preset_kind: String,
    /// a point layer being added to by clicking (Vector layers → New point layer)
    point_edit: Option<points::PointEdit>,
    /// the colour layer and the terrain filter whose settings are shown (chosen in their boxes)
    colour_sel: Option<usize>,
    /// the raster's row is the one chosen in the colour layers' box
    raster_row_sel: bool,
    beta_sel: Option<usize>,
    /// 3D objects on the terrain, the one chosen in the list, what clicks in the 3D view do
    /// (0 = turn the view, 1 = place obj_kind, 2 = move objects), and the one being dragged
    objects: Vec<crate::objects::Object3D>,
    /// forests and other spreads of one model, placed procedurally (3D objects → Forests),
    /// their placed objects for the ground they were placed on (key: ground, cell size,
    /// settings), and how many each placed
    scatters: Vec<crate::objects::Scatter>,
    scatter_cache: Option<((usize, u32, Vec<crate::objects::Scatter>), Arc<Vec<crate::objects::Object3D>>, Vec<usize>)>,
    obj_selected: Option<usize>,
    obj_mode: u8,
    obj_kind: String,
    obj_drag: Option<usize>,
    /// the quick scene's key, while an object is dragged (only that scene is rebuilt then)
    coarse_key: Option<SceneKey>,
    /// a sample preset waiting for the "this resets the project" answer
    preset_ask: Option<String>,
    /// the About window is open
    about_open: bool,
    /// JT_POINT_TEST: a point layer to make once the start-up project has run (checks only)
    point_test: Option<PathBuf>,
    /// the Get data view (web map, sampling square, downloads)
    fetch: fetch_ui::FetchUi,
    fetch_ctx: egui::Context,
    /// the Auto Generate Scene view
    autoscene: autoscene::AutoScene,
    /// JT_FETCH_TEST: a download to run once the start-up project has run (checks only)
    fetch_test: Option<PathBuf>,
    sample_seed: u32,
    sample_size: usize,
    shot: Option<Shot>,
    toast: Option<(String, Instant)>,
    snap_width: usize,
    snap_vignette: bool,
    movie_frames: usize,
    movie_fps: f32,
    movie_kind: String,
    movie_oscillate: bool,
    /// how far Cloud time moves over a whole turntable film (clouds evolve and drift; 0 = still)
    movie_cloud_time: f32,
    /// open each saved picture or video in the computer's viewer (never during automatic checks)
    open_after_save: bool,
    /// the Export menu's options window, while one is open
    export_dialog: Option<ExportKind>,
    /// the saved picture's shape: "view" (as the 3D view), a ratio such as "16:9", "a4p" /
    /// "a4l" (ISO paper), or "custom" (snap_height)
    snap_shape: String,
    snap_height: usize,
    /// the Export preview window: open, its picture and what it was made from
    preview_open: bool,
    preview: Option<crate::liveview::LiveView<(u64, crate::hq::SnapshotExtras, crate::hq::DofSettings, Option<crate::hq::TiltShiftSettings>)>>,
    /// 3D print width (mm), 2D map DPI and snapshot edge smoothing (export options)
    stl_width_mm: f32,
    /// Export as HTML: the page's detail, picture size, title
    html_settings: crate::export_html::HtmlSettings,
    map_dpi: f32,
    snap_smooth: usize,
    hq_settings: crate::hq::HqSettings,
    dof: crate::hq::DofSettings,
    /// tilt-shift (miniature) look for the high-quality render
    tilt_shift: crate::hq::TiltShiftSettings,
    extras: crate::hq::SnapshotExtras,
    export_status: Arc<std::sync::Mutex<String>>,
    export_rx: Option<std::sync::mpsc::Receiver<(String, bool)>>,
    pending_wait: u32,
    bold_font: bool,
    /// the logo beside the program's name in the menu bar
    logo: Option<egui::TextureHandle>,
    /// how long the last Terrain details update took (ms)
    beta_ms: u128,
    /// picture for the base sides: (file path, original pixels)
    base_src: Option<(String, Arc<Img>)>,
    base_look: crate::grid::PictureLook,
    base_adjusted: Option<(crate::grid::PictureLook, usize, Arc<Img>)>,
    /// where the elevation data sits on the map (from the file)
    geo: Option<crate::vector::GeoRef>,
    /// how layers without matching coordinates were fitted to the map
    fit_frame: Option<crate::vector::FitFrame>,
    /// open the vector section once (after layers were added)
    tab_vectors_open: bool,
    /// 3D points and floating labels made from the vector layers, and what they were made from
    markers_key: Option<(Vec<crate::vector::VectorLayer>, usize, usize, bool, bool)>,
    markers_arc: Arc<Vec<render3d::Marker3D>>,
    /// the vector layers' legend (ggplot2-style)
    legend: crate::vector::LegendSettings,
    /// where the elevation data came from (a file, or a sample's kind, size and seed), so the
    /// project's code can load it again
    data_path: Option<String>,
    data_sample: Option<(String, usize, u32)>,
    /// live view paused: panel changes wait until Run is pressed
    live_paused: bool,
    /// Run was pressed while paused: bring the view up to date once
    update_once: bool,
    /// quiet frames since that update's work finished
    update_settle: u32,
    /// erosion and natural texture added to the elevation data (Terrain detail)
    terrain: crate::detail::TerrainDetail,
    /// how many times finer the terrain detail made the grid (1 = not at all)
    refine_eff: usize,
    /// the start page and Wizard Mode
    wiz: wizard::Wizard,
}


/// What the About window shows.
const ABOUT_NAME: &str = "Dr. Jonathan S. Lim";
const ABOUT_AFFILIATION: &str = "University of Cambridge";
const GITHUB_URL: &str = "https://github.com/JonLim20/SODcomplex";

/// The SODcomplex logo (the person's sodsymbol picture, cropped square, 256 px, transparent
/// around it).
pub const LOGO_PNG: &[u8] = include_bytes!("../assets/sodsymbol.png");

/// The logo as RGBA pixels (width, height, bytes).
pub fn logo_rgba() -> (u32, u32, Vec<u8>) {
    match image::load_from_memory(LOGO_PNG) {
        Ok(img) => {
            let rgba = img.to_rgba8();
            (rgba.width(), rgba.height(), rgba.into_raw())
        }
        Err(_) => (1, 1, vec![0, 0, 0, 0]),
    }
}

/// The window and taskbar icon.
pub fn logo_icon() -> egui::IconData {
    let (width, height, rgba) = logo_rgba();
    egui::IconData { rgba, width, height }
}

impl JApp {
    pub fn new(cc: &eframe::CreationContext<'_>, screenshot: Option<PathBuf>, open: Vec<PathBuf>, script: Option<PathBuf>) -> Self {
        let quiet = screenshot.is_some() || !open.is_empty() || script.is_some();
        let ctx = cc.egui_ctx.clone();
        let mut style = (*ctx.style()).clone();
        style.spacing.slider_width = 150.0;
        ctx.set_style(style);
        ctx.options_mut(|o| o.theme_preference = egui::ThemePreference::Light);
        ctx.set_visuals(egui::Visuals::light());
        // a real bold font for the panel section names (egui has no bold weight of its own)
        let mut bold_font = false;
        {
            let mut fonts = egui::FontDefinitions::default();
            for p in [
                "C:/Windows/Fonts/segoeuib.ttf",
                "C:/Windows/Fonts/arialbd.ttf",
                "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
                "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
            ] {
                if let Ok(bytes) = crate::vfs::read(p) {
                    fonts.font_data.insert("bold".into(), egui::FontData::from_owned(bytes));
                    fonts.families.insert(egui::FontFamily::Name("bold".into()), vec!["bold".into(), "Ubuntu-Light".into()]);
                    bold_font = true;
                    break;
                }
            }
            if bold_font {
                ctx.set_fonts(fonts);
            }
        }

        let mut cache = pipeline::Cache::default();
        let map_worker = Worker::new(ctx.clone(), move |j: MapJob, stage: &dyn Fn(&str)| {
            let t = Instant::now();
            let img = pipeline::compute(&j.hm, j.id, &j.s, &mut cache, stage);
            stage("");
            MapResult { id: j.id, s: j.s, img: Arc::new(img), ms: t.elapsed().as_millis() }
        });
        let cloud_worker = Worker::new(ctx.clone(), |j: CloudJob, stage: &dyn Fn(&str)| {
            stage("Building cloud layers");
            let p = &j.key.1;
            let f = cloud_field(j.hm.w, j.hm.h, p, 256);
            let mut imgs = f.layer_images(p, j.key.2, Some(&j.hm));
            if p.fill_between {
                imgs = crate::clouds::fill_between(imgs);
            }
            let layers = imgs.into_iter().map(|(a, i)| (a, Arc::new(i))).collect();
            stage("");
            CloudResult { key: j.key, layers }
        });
        let script_worker = Worker::new(ctx.clone(), |j: ScriptJob, stage: &dyn Fn(&str)| {
            let mut it = Interp::new(j.hm, j.view, j.cam, stage);
            it.geo = j.geo;
            it.geo_grid = Some(j.geo_grid);
            it.grid_swap = j.swap;
            it.grid_flip = j.flip;
            it.data_key = j.data_key;
            let out = it.run(&j.code);
            stage("");
            out
        });

        // the app opens on the Kayira (Starting Scene) template (its data now; its project runs below)
        let (g, zs) = crate::terrain::sample("kayira", 400, 1);
        let g = Arc::new(g);
        let mut map = MapSettings::default();
        map.zscale = zs;
        // the starting data's own cell size (the scale bar and colour-layer slopes use it)
        map.cell_size = zs;
        let view = default_view();
        let mut app = JApp {
            original: g.clone(),
            data_name: "Sample: kayira, zambia".into(),
            data_info: crate::terrain::sample_info("kayira"),
            resolution: 1.0,
            flip: false,
            hm: g.clone(),
            hm_base: g,
            disp_key: Vec::new(),
            paint_layer: None,
            brush_size: 12.0,
            brush_strength: 0.6,
            brush_soft: 0.6,
            paint_stroke: false,
            paint_last: None,
            project_path: None,
            // autosave is off until the person ticks it (desktop and browser alike)
            autosave: false,
            autosave_minutes: if cfg!(target_arch = "wasm32") { 1.0 } else { 2.0 },
            last_autosave: Instant::now(),
            last_saved_code: String::new(),
            save_note: String::new(),
            unsaved_base: None,
            unsaved_checked: Instant::now(),
            view_locked: false,
            locked_nudge: None,
            clear_kept_ask: false,
            hm_id: 1,
            next_id: 2,
            map,
            view,
            cam: Camera::default(),
            clouds3d: false,
            smooth: 1,
            default_zscale: 50.0,
            base_cell: zs,
            cell_known: true,
            exag: 1.0,
            swap: false,
            is_sample: true,
            notes: String::new(),
            show_notes_tab: false,
            show_side: true,
            reset_ask: None,
            code_snapshot: String::new(),
            tab: Tab::View3D,
            map_img: None,
            map_override: None,
            map_tex: None,
            map_ms: 0,
            submitted_map: None,
            map_worker,
            custom_tex: None,
            custom_hm: None,
            shaped: None,
            cloud_worker,
            submitted_clouds: None,
            cloud_layers: Vec::new(),
            cloud_gen: 0,
            scene_key: None,
            held: false,
            scene_fine: None,
            scene_coarse: None,
            scene_made_of: None,
            scene_gen: 0,
            scene_worker: Worker::new(ctx.clone(), |j: SceneJob, _: &dyn Fn(&str)| make_scene(j)),
            scene_asked: None,
            ground_worker: Worker::new(ctx.clone(), |j: GroundJob, _: &dyn Fn(&str)| make_ground(j)),
            ground_asked: None,
            ground_nr: 0,
            scene_nr: 0,
            live: crate::liveview::LiveView::new("view3d", ctx.clone()),
            live_on: false,
            dragging: false,
            script_worker,
            code: String::new(),
            output: vec![("Welcome to SODcomplex. Use the panel on the left, or write commands here and press Run (Ctrl+Enter). Type help() to list them.".into(), false)],
            pending: Vec::new(),
            sample_kind: "kayira".into(),
            preset_kind: "kayira_start".into(),
            point_edit: None,
            colour_sel: None,
            raster_row_sel: false,
            beta_sel: None,
            objects: Vec::new(),
            scatters: Vec::new(),
            scatter_cache: None,
            obj_selected: None,
            obj_mode: 0,
            obj_kind: "tree".into(),
            obj_drag: None,
            coarse_key: None,
            preset_ask: None,
            // (JT_ABOUT=1 opens it, for automatic checks)
            about_open: std::env::var("JT_ABOUT").is_ok(),
            point_test: std::env::var("JT_POINT_TEST").ok().map(PathBuf::from),
            fetch: fetch_ui::FetchUi::default(),
            autoscene: autoscene::AutoScene::default(),
            fetch_ctx: ctx.clone(),
            fetch_test: std::env::var("JT_FETCH_TEST").ok().map(PathBuf::from),
            sample_seed: 1,
            sample_size: 540,
            shot: screenshot.map(|path| Shot { path, frames: 0, requested: false, idle_frames: 0, start: Instant::now() }),
            toast: None,
            snap_width: 1600,
            snap_shape: "view".into(),
            snap_height: 1200,
            // (JT_PREVIEW=1 opens the Export preview, for automatic checks)
            preview_open: std::env::var("JT_PREVIEW").is_ok(),
            preview: None,
            snap_vignette: false,
            movie_frames: 360,
            movie_fps: 30.0,
            movie_kind: "MP4 video".into(),
            movie_oscillate: false,
            movie_cloud_time: 20.0,
            open_after_save: true,
            // (for checking the export windows in automatic screenshots)
            export_dialog: std::env::var("JT_EXPORT_WINDOW").ok().and_then(|k| ExportKind::ALL.into_iter().find(|e| format!("{e:?}") == k)),
            stl_width_mm: 125.0,
            html_settings: crate::export_html::HtmlSettings::default(),
            map_dpi: 300.0,
            snap_smooth: 3,
            hq_settings: crate::hq::HqSettings::default(),
            dof: crate::hq::DofSettings::default(),
            tilt_shift: crate::hq::TiltShiftSettings::default(),
            extras: crate::hq::SnapshotExtras::default(),
            export_status: Arc::new(std::sync::Mutex::new(String::new())),
            export_rx: None,
            pending_wait: 0,
            bold_font,
            beta_ms: 0,
            logo: {
                let (w, h, rgba) = logo_rgba();
                let img = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
                Some(cc.egui_ctx.load_texture("sodcomplex_logo", img, egui::TextureOptions::LINEAR))
            },
            base_src: None,
            base_look: crate::grid::PictureLook::default(),
            base_adjusted: None,
            geo: crate::terrain::sample_geo("kayira"),
            fit_frame: None,
            tab_vectors_open: false,
            markers_key: None,
            markers_arc: Arc::new(Vec::new()),
            legend: crate::vector::LegendSettings::default(),
            data_path: None,
            data_sample: Some(("kayira".into(), 400, 1)),
            live_paused: false,
            update_once: false,
            update_settle: 0,
            terrain: crate::detail::TerrainDetail::default(),
            refine_eff: 1,
            wiz: wizard::Wizard::new(&ctx, quiet),
        };
        app.code = app.make_code();
        app.code_snapshot = app.code.clone();
        if !open.is_empty() {
            app.open_many(&open);
        } else if script.is_none() {
            // the default view: the Kayira (Starting Scene) template
            app.open_preset("kayira_start");
        }
        if let Some(s) = script {
            match crate::vfs::read_to_string(&s) {
                Ok(code) => {
                    app.code = code;
                    app.run_code();
                }
                Err(e) => app.output.push((format!("Could not read script: {e}"), true)),
            }
        }
        // in the browser: the last session's work is kept, say where to find it
        if cfg!(target_arch = "wasm32") && crate::vfs::metadata(Self::autosave_file()).map(|m| m.len() > 0).unwrap_or(false) {
            app.output.push(("Your last autosave is kept in this browser: File → Open the last autosave brings it back.".into(), false));
            app.toast = Some(("Last autosave kept: File → Open the last autosave".into(), Instant::now()));
        }
        app
    }

    fn make_code(&self) -> String {
        let mut v = self.view.clone();
        v.zscale = self.map.zscale;
        v.waterdepth = self.map.water_level;
        let mut code = pipeline::to_code(&self.map, &v, &self.cam, self.clouds3d, &self.data_name, &self.project_head());
        if !self.notes.trim().is_empty() {
            let mut block = String::from("# Notes:\n");
            for line in self.notes.lines() {
                block.push_str(&format!("#   {}\n", line));
            }
            block.push('\n');
            // after the two header comment lines
            let mut parts = code.splitn(3, '\n');
            let (a, b, rest) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""), parts.next().unwrap_or(""));
            code = format!("{a}\n{b}\n{block}{rest}");
        }
        if let Some((path, _)) = &self.base_src {
            let l = &self.base_look;
            code.push_str(&format!(
                "\nrender_base_picture(\"{}\", saturation = {}, contrast = {}, brightness = {}, tint = \"{}\", tint_strength = {}, darken = {}, fade = {}, {})\n",
                path.replace('\\', "/"),
                l.saturation,
                l.contrast,
                l.brightness,
                l.tint,
                l.tint_strength,
                l.darken_bottom,
                l.fade,
                if l.keep_shape { format!("keep_shape = TRUE, size = {}", l.size) } else { format!("keep_shape = FALSE, repeats = {}", l.repeats) }
            ));
        }
        let lg = &self.legend;
        if lg.on_3d || lg.on_map || lg.on_ground {
            code.push_str(&format!("\n{}\n", crate::vector::legend_to_code(lg)));
        }
        if let Some(x) = self.extras.to_code() {
            code.push_str(&format!("\n{x}\n"));
        }
        code
    }

    fn load_base_picture(&mut self, path: &Path) {
        match crate::grid::load_picture(path, 1024) {
            Ok(img) => {
                self.base_src = Some((path.display().to_string(), Arc::new(img)));
                self.base_adjusted = None;
                self.output.push((format!("Base picture: {}", path.display()), false));
            }
            Err(e) => self.output.push((format!("Could not open the picture {}: {e}", path.display()), true)),
        }
    }

    /// The base picture with the look settings applied (recomputed only when they change).
    fn base_picture(&mut self) -> Option<render3d::BasePicture> {
        let (_, src) = self.base_src.as_ref()?;
        let sp = Arc::as_ptr(src) as usize;
        let mut look = self.base_look.clone();
        // tiling settings don't change the pixels
        look.repeats = 1.0;
        look.keep_shape = true;
        look.size = 1.0;
        // fading goes towards the base colour, so it follows that setting
        look.fade_color = self.view.solidcolor.clone();
        let fresh = match &self.base_adjusted {
            Some((l, p, _)) => *l == look && *p == sp,
            None => false,
        };
        if !fresh {
            let img = Arc::new(crate::grid::adjust_picture(src, &look));
            self.base_adjusted = Some((look, sp, img));
        }
        let img = self.base_adjusted.as_ref().unwrap().2.clone();
        Some(render3d::BasePicture { img, repeats: self.base_look.repeats, keep_shape: self.base_look.keep_shape, size: self.base_look.size })
    }

    fn set_data(&mut self, g: Grid, name: String, info: String, zscale: Option<f32>, geo: Option<crate::vector::GeoRef>) {
        let (full_w, full_h) = (g.w, g.h);
        let (g, zscale) = crate::script::working_grid(g, zscale);
        self.geo = geo;
        // the caller says where it came from (a file or a sample); code-made data has no source
        self.data_path = None;
        self.data_sample = None;
        let mut note = String::new();
        if (g.w, g.h) != (full_w, full_h) {
            note = format!(" Reduced from {full_w} x {full_h} to keep things quick.");
            if let Some(c) = zscale {
                note += &format!(" Each cell now covers {} m.", crate::text::fmt_num(((c * 100.0).round() / 100.0) as _));
            }
        }
        self.original = Arc::new(g);
        self.data_name = name;
        // a sample sets this back to true right after; files and code-made data are not samples
        self.is_sample = false;
        self.data_info = format!("{info}{note}");
        self.resolution = 1.0;
        self.flip = false;
        // the file's cell size (metres per cell) drives "actual" vertical scale (exaggeration 1)
        self.cell_known = zscale.is_some();
        self.base_cell = zscale.unwrap_or(1.0).abs().max(1e-6);
        self.exag = 1.0;
        self.default_zscale = self.base_cell;
        let (lo, hi) = crate::grid::range_of(&self.original);
        if self.map.water_level < lo || self.map.water_level > hi {
            self.map.water_level = lo;
        }
        self.custom_hm = None;
        self.custom_tex = None;
        self.map_override = None;
        self.rederive();
        self.replace_layers();
    }

    /// What the terrain is to be made from now: all of it (`from_data`), or only how the colour
    /// layers raise it.
    fn ground_job(&self, from_data: bool) -> GroundJob {
        GroundJob {
            nr: self.ground_nr + 1,
            base: if from_data { Err(self.original.clone()) } else { Ok(self.hm_base.clone()) },
            resolution: self.resolution,
            terrain: self.terrain.clone(),
            base_cell: self.base_cell,
            refine: self.refine_eff,
            turn: (self.swap, self.flip, self.exag < 0.0),
            layers: crate::layers::displacing(&self.map.colour_layers),
        }
    }

    /// Make the terrain anew from the data, now.
    fn rederive(&mut self) {
        let job = self.ground_job(true);
        let made = crate::threads::blocking(|| make_ground(job));
        self.take_ground(made);
    }

    /// The same in the background, for a change made in the panel: the view keeps showing the
    /// terrain as it was until the new one is ready.
    fn rederive_soon(&mut self, from_data: bool) {
        // (a change to the layers while the whole terrain is being made starts all of it again)
        let from_data = from_data || self.ground_asked.as_ref().is_some_and(|a| a.0);
        let job = self.ground_job(from_data);
        self.ground_nr = job.nr;
        self.ground_asked = Some((from_data, job.layers.clone()));
        self.ground_worker.submit(job);
    }

    /// Take over terrain that was finished in the background.
    fn pick_up_ground(&mut self) {
        if let Some(r) = self.ground_worker.try_recv() {
            if self.ground_asked.is_some() && r.nr == self.ground_nr {
                self.beta_ms = r.ms;
                self.take_ground(r);
            }
        }
    }

    fn take_ground(&mut self, r: GroundResult) {
        if let Some(refine) = r.refine {
            self.refine_eff = refine;
            self.hm_base = r.base;
            (self.map.grid_swap, self.map.grid_flip) = (self.swap, self.flip);
            let grid = match &self.geo {
                Some(g) => (g.w, g.h),
                None => (self.original.w, self.original.h),
            };
            self.map.placement = crate::raster::Placement { geo: self.geo.clone(), grid, swap: self.swap, flip: self.flip };
            self.apply_scale();
            self.custom_hm = None;
            self.custom_tex = None;
        }
        self.map.layer_base = r.raised.is_some().then(|| crate::layers::GridRef(self.hm_base.clone()));
        self.hm = r.raised.unwrap_or_else(|| self.hm_base.clone());
        self.disp_key = r.layers;
        self.ground_asked = None;
        self.hm_id = self.next_id;
        self.next_id += 1;
    }

    /// Whether the colour layers now raise the ground otherwise than it is (or is being) made.
    /// While a paint stroke is going on, the terrain waits until the mouse is let go.
    fn raise_layers(&mut self) {
        if self.paint_stroke {
            return;
        }
        let now = crate::layers::displacing(&self.map.colour_layers);
        let made = self.ground_asked.as_ref().map_or(&self.disp_key, |a| &a.1);
        if now != *made {
            self.rederive_soon(false);
        }
    }

    /// Vertical exaggeration → rayshader's zscale: zscale = (metres per cell at the current detail)
    /// ÷ |exaggeration|, so 1 = true proportions, 2 = twice as tall.
    fn apply_scale(&mut self) {
        self.map.cell_size = self.base_cell / (self.resolution.max(0.01) * self.refine_eff as f32);
        let e = if self.exag.abs() < 0.01 { 0.01 } else { self.exag.abs() };
        self.map.zscale = self.map.cell_size / e;
    }

    /// A bold section name for the left panel.
    fn hdr(&self, text: &str) -> RichText {
        let t = RichText::new(text).strong().size(15.0);
        if self.bold_font {
            t.family(egui::FontFamily::Name("bold".into()))
        } else {
            t
        }
    }

    /// Several files at once (dropped on the window or given when starting): elevation data
    /// first, then vector layers on top of it.
    /// New elevation data the person chose (opened, dropped or downloaded): the project starts
    /// afresh around it, every setting back to its start. (A project opening its own data keeps
    /// its settings; that goes through open_file directly.)
    /// Files the browser's file chooser handed over: do what the button that asked would have.
    fn picked(&mut self, key: &str, paths: Vec<PathBuf>) {
        if key.starts_with("Auto scene") && self.auto_picked(key, paths.clone()) {
            return;
        }
        let Some(first) = paths.first().cloned() else { return };
        match key {
            "Elevation data" => self.open_new_data(&first),
            "SODcomplex / R script" => {
                if let Ok(s) = crate::vfs::read_to_string(&first) {
                    self.code = s;
                }
            }
            "SODcomplex project" => self.open_project_path(&first),
            "Raster" => self.load_raster(&first),
            "Picture on the sides" => self.load_base_picture(&first),
            "Picture on top" => self.extras.overlay_path = Some(first.display().to_string()),
            "New point layer" => self.start_point_layer(first),
            "Vector data" => {
                for p in &paths {
                    self.add_vector_file(p);
                }
            }
            "OBJ model" => self.load_obj_file(&first),
            _ => self.open_many(&paths),
        }
    }

    fn open_new_data(&mut self, p: &Path) {
        let before = self.wiz_before();
        self.reset_project();
        self.code_snapshot.clear();
        self.output.push(("New elevation data: the project's settings were reset.".into(), false));
        self.open_file(p);
        if let Some(b) = before {
            self.wiz_opened(b);
        }
    }

    fn open_many(&mut self, paths: &[PathBuf]) {
        let mut dems = Vec::new();
        let mut vectors = Vec::new();
        for p in paths {
            if crate::vector::is_vector_file(p) {
                vectors.push(p.clone());
            } else if crate::vector::is_shapefile_part(p) {
                // read with its .shp (or, for a .prj, with the elevation file of the same name);
                // on its own it is not a layer
                let has_main = paths.iter().any(|q| q != p && q.with_extension("").eq(&p.with_extension("")) && !crate::vector::is_shapefile_part(q));
                if !has_main {
                    self.output.push((format!("{}: drop the shapefile's .shp file (its .dbf and .prj are read with it).", p.display()), true));
                }
            } else {
                dems.push(p.clone());
            }
        }
        if dems.len() > 1 {
            self.output.push(("Several elevation files were given: only the first is used.".into(), true));
        }
        if let Some(p) = dems.first() {
            self.open_new_data(p);
        }
        for p in &vectors {
            self.add_vector_file(p);
        }
        if !vectors.is_empty() {
            self.tab_vectors_open = true;
        }
    }

    /// "Drop files here" while files are dragged over the window.
    fn drop_hint(&self, ctx: &egui::Context) {
        let hovering = ctx.input(|i| !i.raw.hovered_files.is_empty());
        if !hovering {
            return;
        }
        let rect = ctx.screen_rect();
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("drop_hint")));
        painter.rect_filled(rect, 0.0, Color32::from_rgba_unmultiplied(20, 40, 70, 150));
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            "Drop elevation data (GeoTIFF, .asc, CSV, PNG)\nor vector layers (GeoJSON, shapefile .shp, KML, GPX)",
            egui::FontId::proportional(24.0),
            Color32::WHITE,
        );
    }

    /// Clean up stripes (in Elevation data).
    fn terrain_detail_controls(&mut self, ui: &mut egui::Ui) {
        let r = ui
            .add(egui::Slider::new(&mut self.terrain.clean, 0.0..=1.0).text("Clean up stripes"))
            .on_hover_text(
                "Remove thin straight stripes and whole-metre steps that some elevation files carry (from how the data was made or \
                 reprojected), while keeping real cliffs and ridges. 0 = the data as it is.",
            );
        if (r.changed() && !r.dragged()) || r.drag_stopped() {
            self.rederive_soon(true);
        }
    }

    /// Terrain details: a stack of quick filters (erosion, talus, sediment, terraces, ridges,
    /// distort, noise, dunes, smooth, sharpen, height curve, plateaus), each with a strength and
    /// limits on where it works, applied top to bottom.
    fn terrain_beta_controls(&mut self, ui: &mut egui::Ui) {
        use crate::beta::{self, Filter, KINDS};
        let n = self.terrain.beta.len();
        // the height range, for the altitude limits
        let (alo, ahi) = crate::grid::range_of(&self.hm_base);
        let span = (ahi - alo).abs().max(1.0);
        let fz_speed = (span / 300.0).max(0.1);
        let title = if n == 0 { "Terrain details".to_string() } else { format!("Terrain details ({n})") };
        // (open when a project uses it; JT_OPEN=beta opens it for automatic checks)
        let mut header = egui::CollapsingHeader::new(self.hdr(&title)).id_salt("terrain_beta").default_open(n > 0);
        if self.shot.is_some() && std::env::var("JT_OPEN").as_deref() == Ok("beta") {
            header = header.open(Some(true));
        }
        header.show(ui, |ui| {
            reset_button(ui, &mut self.reset_ask, "Terrain details");
            ui.small(
                "A stack of quick terrain filters, applied from the bottom of the list up: each filter works on the result of the ones below it, \
                 so the top one is applied last. Each has a strength, and can be limited to an altitude band, a range of slopes and the way the \
                 ground faces, each fading in over a fuzzy zone (as colour layers are).",
            );
            let mut redo = false;
            // ready-made stacks
            ui.horizontal_wrapped(|ui| {
                ui.label("Start from:");
                for (name, about) in beta::PRESETS {
                    if ui.small_button(name).on_hover_text(format!("{about}. Replaces the filters below.")).clicked() {
                        self.terrain.beta = beta::preset(name);
                        self.beta_sel = None;
                        redo = true;
                    }
                }
            });
            // add a filter
            ui.horizontal(|ui| {
                let mut pick: Option<beta::Kind> = None;
                egui::ComboBox::from_id_salt("beta_add").selected_text("Add a filter…").width(170.0).show_ui(ui, |ui| {
                    for k in KINDS {
                        if ui.selectable_label(false, k.label()).on_hover_text(k.about()).clicked() {
                            pick = Some(k);
                        }
                    }
                });
                if let Some(k) = pick {
                    // a new filter goes on top of the stack (it is applied last, over the others), and is chosen
                    self.terrain.beta.push(Filter::new(k));
                    self.beta_sel = Some(self.terrain.beta.len() - 1);
                    redo = true;
                }
                if !self.terrain.beta.is_empty() && ui.small_button("Clear").on_hover_text("Take every filter out").clicked() {
                    self.terrain.beta.clear();
                    redo = true;
                }
            });
            // the finer working grid
            {
                let (dw, dh) = (((self.original.w as f32 * self.resolution).round() as usize).max(2), ((self.original.h as f32 * self.resolution).round() as usize).max(2));
                let kmax = crate::detail::TerrainDetail::max_refine(dw, dh);
                let mut k = self.terrain.beta_refine.clamp(1, kmax);
                let text = if k <= 1 { "Finer grid: off".to_string() } else { format!("Finer grid ×{k}") };
                let r = ui
                    .add_enabled(kmax > 1, egui::Slider::new(&mut k, 1..=kmax).text(text))
                    .on_hover_text("Work on a finer grid so the filters can draw finer channels and dunes (smoothly in-between the data's cells); up to about 1600 cells a side.");
                if k != self.terrain.beta_refine.clamp(1, kmax) {
                    self.terrain.beta_refine = k;
                }
                redo |= (r.changed() && !r.dragged()) || r.drag_stopped();
            }
            // the stack, top of the stack first: the filters are applied in the list's order (the
            // first in `beta` first), so the box shows it upside down: the bottom row is applied
            // first and the top row last, over the others. Each row's number is its step.
            let count = self.terrain.beta.len();
            if count > 0 {
                ui.small(RichText::new("Applied from the bottom up: the top filter is applied last, over the ones below it.").color(Color32::from_rgb(90, 110, 130)));
            }
            let rows: Vec<(String, bool)> = (0..count).rev().map(|k| (format!("{}. {}", k + 1, self.terrain.beta[k].kind.label()), self.terrain.beta[k].on)).collect();
            // (until one is chosen, the top filter's settings show)
            let chosen = self.beta_sel.filter(|&k| k < count);
            let mut sel_d = chosen.map(|k| count - 1 - k).or((count > 0).then_some(0));
            let shown_before = sel_d;
            if let Some((from, to)) = reorder_box(
                ui,
                "terrain_filters_box",
                &rows,
                &mut sel_d,
                "Drag a filter up or down to change the order: they are applied from the bottom of the list up, so a filter works on the result of the ones below it. The number is its step. Click one to show its settings below",
            ) {
                let f = self.terrain.beta.remove(count - 1 - from);
                self.terrain.beta.insert(count - 1 - to, f);
                sel_d = Some(to);
                redo = true;
            }
            if chosen.is_some() || sel_d != shown_before {
                self.beta_sel = sel_d.map(|d| count - 1 - d);
            }
            let mut action: Option<(usize, i32)> = None;
            if let Some(i) = sel_d.map(|d| count - 1 - d) {
                let f = &mut self.terrain.beta[i];
                let [pa, pb] = f.kind.params();
                egui::Frame::group(ui.style()).inner_margin(egui::Margin::same(6.0)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let step = match (i, count) {
                            (0, 1) => "the only step".to_string(),
                            (0, _) => "applied first".to_string(),
                            (k, c) if k + 1 == c => "applied last".to_string(),
                            (k, _) => format!("step {}", k + 1),
                        };
                        redo |= ui.checkbox(&mut f.on, RichText::new(format!("{}. {} ({step})", i + 1, f.kind.label())).strong()).on_hover_text(f.kind.about()).changed();
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("Remove").on_hover_text("Remove this filter").clicked() {
                                action = Some((i, 0));
                            }
                            // the box shows the top of the stack first: Up = applied later, over more of the others
                            if i > 0 && ui.small_button("Down").on_hover_text("Move down the list: applied earlier, under the filter that was below it").clicked() {
                                action = Some((i, -1));
                            }
                            if i + 1 < count && ui.small_button("Up").on_hover_text("Move up the list: applied later, over the filter that was above it").clicked() {
                                action = Some((i, 1));
                            }
                        });
                    });
                    ui.add_enabled_ui(f.on, |ui| {
                        let mut sl = |ui: &mut egui::Ui, v: &mut f32, lo: f32, hi: f32, text: &str, tip: &str| {
                            let r = ui.add(egui::Slider::new(v, lo..=hi).text(text)).on_hover_text(tip);
                            (r.changed() && !r.dragged()) || r.drag_stopped()
                        };
                        redo |= sl(ui, &mut f.strength, 0.0, 1.5, "Strength", "How much of the filter's change is used: 0 = none, 1 = all of it");
                        redo |= sl(ui, &mut f.a, pa.min, pa.max, pa.label, pa.tip);
                        redo |= sl(ui, &mut f.b, pb.min, pb.max, pb.label, pb.tip);
                        if f.kind.seeded() {
                            ui.horizontal(|ui| {
                                ui.label("Seed");
                                let r = ui.add(egui::DragValue::new(&mut f.seed).range(0..=1000)).on_hover_text("Each number gives a different pattern");
                                redo |= (r.changed() && !r.dragged()) || r.drag_stopped();
                            });
                        }
                        // where it works: altitude, slope and facing limits with fuzzy zones
                        redo |= limits_editor(ui, &mut f.limits, alo, span, fz_speed, ("beta_where", i), "the filter");
                    });
                });
            }
            if let Some((i, d)) = action {
                match d {
                    0 => {
                        self.terrain.beta.remove(i);
                        self.beta_sel = if self.terrain.beta.is_empty() { None } else { Some(i.min(self.terrain.beta.len() - 1)) };
                    }
                    1 => {
                        self.terrain.beta.swap(i, i + 1);
                        self.beta_sel = Some(i + 1);
                    }
                    _ => {
                        self.terrain.beta.swap(i, i - 1);
                        self.beta_sel = Some(i - 1);
                    }
                }
                redo = true;
            }
            if self.terrain.beta_active() {
                ui.small(format!("Working grid: {} x {} cells", self.hm.w, self.hm.h));
            }
            if redo {
                self.rederive_soon(true);
            }
            if self.terrain.beta_active() && self.beta_ms > 0 {
                ui.small(format!("Last update: {} ms", self.beta_ms));
            }
        });
    }

    /// Export graphics and save project → Save project as: choose a file, then save there.
    fn save_project_dialog(&mut self) {
        let name = self.project_file_name();
        if let Some(p) = crate::dialog::FileDialog::new()
            .add_filter("SODcomplex project (R-style code)", &["R"])
            .add_filter("Text", &["txt"])
            .set_file_name(name)
            .save_file()
        {
            self.project_path = Some(p.clone());
            self.save_project_to(&p, false);
        }
    }

    /// Save project: to its file, or ask where the first time.
    fn save_project(&mut self) {
        match self.project_path.clone() {
            Some(p) => self.save_project_to(&p, false),
            None => self.save_project_dialog(),
        }
    }

    /// Where unsaved work is autosaved: Documents\SODcomplex\autosave_sodcomplex.R.
    fn autosave_file() -> PathBuf {
        // the browser keeps it in its local storage
        #[cfg(target_arch = "wasm32")]
        return PathBuf::from("/local/autosave_sodcomplex.R");
        #[allow(unreachable_code)]
        let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_else(crate::vfs::temp_dir);
        home.join("Documents").join("SODcomplex").join("autosave_sodcomplex.R")
    }

    /// Where a painted area is kept: beside the project when it has a file, else in SODcomplex's
    /// own folder. (In the browser always in the program's own kept folder, so painting never
    /// starts a download; saving the project downloads a copy.)
    fn paint_file(&self, layer: usize) -> PathBuf {
        #[cfg(target_arch = "wasm32")]
        {
            let stem = self.project_path.as_ref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "autosave".into());
            return PathBuf::from(format!("/local/{stem}_paint_{}.png", layer + 1));
        }
        #[allow(unreachable_code)]
        match &self.project_path {
            Some(p) => {
                let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "project".into());
                p.with_file_name(format!("{stem}_paint_{}.png", layer + 1))
            }
            None => Self::autosave_file().with_file_name(format!("paint_{}_{}.png", crate::vfs::pid(), layer + 1)),
        }
    }

    /// Write the paintings and the project's code to a file (`auto` = an autosave).
    fn save_project_to(&mut self, p: &Path, auto: bool) {
        // paintings go beside the project, so the project file finds them
        for i in 0..self.map.colour_layers.len() {
            if self.map.colour_layers[i].paint.is_none() {
                continue;
            }
            let file = self.paint_file(i);
            if let Some(pm) = &mut self.map.colour_layers[i].paint {
                match pm.save_png(&file) {
                    Ok(()) => {
                        pm.path = file.display().to_string();
                        // in the browser: a copy of the painting comes down with the project
                        #[cfg(target_arch = "wasm32")]
                        if !auto {
                            if let (Ok(b), Some(name)) = (crate::vfs::read(&file), file.file_name()) {
                                let name = name.to_string_lossy();
                                if !crate::web::write_to_save_folder(&name, &b) {
                                    crate::web::download(&name, &b);
                                }
                            }
                        }
                    }
                    Err(e) => self.output.push((format!("Could not save the painting of layer {}: {e}", i + 1), true)),
                }
            }
        }
        let code = self.make_code();
        if let Some(dir) = p.parent() {
            let _ = crate::vfs::create_dir_all(dir);
        }
        match crate::vfs::write(p, &code) {
            Ok(()) => {
                self.last_saved_code = code;
                self.last_autosave = Instant::now();
                self.save_note = format!("{} {}", if auto { "Autosaved to" } else { "Saved to" }, p.display());
                if !auto {
                    self.output.push((format!("Saved the project: {} (open it with Open project, or paste it into the code box)", p.display()), false));
                    self.toast = Some(("Project saved".into(), Instant::now()));
                    self.remember_project(p);
                }
            }
            Err(e) => self.output.push((format!("Could not save the project: {e}"), true)),
        }
    }

    /// Autosave every few minutes when something changed (never during automatic checks).
    fn autosave_tick(&mut self) {
        if !self.autosave || self.shot.is_some() || self.paint_stroke {
            return;
        }
        if self.last_autosave.elapsed().as_secs_f32() < self.autosave_minutes.max(0.5) * 60.0 {
            return;
        }
        self.last_autosave = Instant::now();
        let code = self.make_code();
        if code == self.last_saved_code {
            return;
        }
        // in the browser the autosave is always kept in the browser (writing the project's own
        // file there would download it again every few minutes)
        let p = if cfg!(target_arch = "wasm32") { Self::autosave_file() } else { self.project_path.clone().unwrap_or_else(Self::autosave_file) };
        self.save_project_to(&p, true);
    }

    /// In the browser: keep the "Leave site?" question up to date (asked when the project has
    /// changed since it was last saved or autosaved), checked every two seconds.
    fn unsaved_tick(&mut self) {
        #[cfg(target_arch = "wasm32")]
        {
            if self.unsaved_checked.elapsed().as_secs_f32() < 2.0 || self.shot.is_some() {
                return;
            }
            self.unsaved_checked = Instant::now();
            let code = self.make_code();
            let base = self.unsaved_base.get_or_insert_with(|| code.clone());
            crate::web::set_unsaved(code != *base && code != self.last_saved_code);
        }
    }

    /// Which data the window shows, in use_heightmap's terms (None for data made by code).
    fn current_data_key(&self) -> Option<String> {
        if self.data_path.is_none() && self.data_sample.is_none() {
            return None;
        }
        Some(crate::script::data_key(
            self.data_path.as_deref(),
            self.data_sample.as_ref().map(|(k, s, d)| (k.as_str(), *s, *d)),
            self.resolution,
            self.swap,
            self.flip,
            self.exag < 0.0,
            &self.terrain,
        ))
    }

    /// The start of the project's code: its elevation data, then the layers kept in the panel (the
    /// vector layers with their legend, 3D points and labels, and the surface raster).
    fn project_head(&self) -> String {
        let mut o = self.data_code();
        if !self.map.vectors.is_empty() || self.map.raster.is_some() {
            o += "# Layers in the panel (they also draw the legend, 3D points and floating labels)\n";
            for l in &self.map.vectors {
                o += &crate::vector::to_code_layer(l);
                o += "\n";
            }
            if let Some(r) = &self.map.raster {
                o += &crate::raster::to_code_layer(r);
                o += "\n";
            }
            o += "\n";
        }
        if !self.objects.is_empty() {
            o += "# 3D objects on the terrain (x, y: 0-1 across the map from the west and north edges; size: height in metres)\n";
            for (i, ob) in self.objects.iter().enumerate() {
                o += &ob.to_code(i == 0);
                o += "\n";
            }
            o += "\n";
        }
        if !self.scatters.is_empty() {
            o += "# Forests and scattered objects (density: per km² where the ground suits them; size: average height in metres)\n";
            for (i, s) in self.scatters.iter().enumerate() {
                o += &s.to_code(i == 0);
                o += "\n";
            }
            o += "\n";
        }
        if !self.map.colour_layers.is_empty() {
            o += "# Colour layers in the panel (Surface colour), bottom first
";
            for (i, l) in self.map.colour_layers.iter().enumerate() {
                o += &format!("add_colour_layer({}{})\n", crate::layers::code_args(l), if i == 0 { ", clear = TRUE" } else { "" });
            }
            o += "\n";
        }
        o
    }

    /// The first lines of the project's code: the elevation data it uses.
    fn data_code(&self) -> String {
        let n = |v: f32| {
            let r = (v * 1000.0).round() / 1000.0;
            if r == r.trunc() {
                format!("{}", r as i64)
            } else {
                format!("{r}")
            }
        };
        let b = |v: bool| if v { "TRUE" } else { "FALSE" };
        let src = match (&self.data_path, &self.data_sample) {
            (Some(p), _) => format!("\"{}\"", p.replace('"', "'")),
            // the real sample datasets have no size or seed (only older made-up landscapes do)
            (None, Some((k, _, _))) if crate::terrain::SAMPLES.iter().any(|(s, _)| s == k) => format!("sample = \"{k}\""),
            (None, Some((k, s, d))) => format!("sample = \"{k}\", size = {s}, seed = {d}"),
            _ => return "# The elevation data was made by code: put the lines that made it here.\nhm = heightmap\n\n".into(),
        };
        let mut o = String::from("# Elevation data (loaded only if the window shows something else)\n");
        o += &format!("use_heightmap({src}, detail = {}, swap = {}, flip = {}", n(self.resolution), b(self.swap), b(self.flip));
        if self.exag < 0.0 {
            o += ", upside_down = TRUE";
        }
        if !self.terrain.is_off() {
            o += &format!(",
  {}", self.terrain.code_args());
        }
        o += ")\nhm = heightmap\n\n";
        o
    }

    /// Keep the 3D points and floating labels of the vector layers in the 3D view.
    fn refresh_markers(&mut self) {
        let key = (self.map.vectors.clone(), self.hm.w, self.hm.h, self.swap, self.flip);
        if self.markers_key.as_ref() != Some(&key) {
            let fr = crate::vector::Frame { gw: self.hm.w, gh: self.hm.h, detail: 1.0, swap: self.swap, flip: self.flip, keep_alpha: true };
            self.markers_arc = Arc::new(crate::vector::markers(&self.map.vectors, fr));
            self.markers_key = Some(key);
        }
        // code that shows its own elevation matrix gets no panel markers (they belong to this data)
        let want = if self.custom_hm.is_some() { Arc::new(Vec::new()) } else { self.markers_arc.clone() };
        if *self.view.markers != *want {
            self.view.markers = want;
        }
        // the 3D objects of the panel's list and its forests (not on a code-made elevation matrix)
        if self.custom_hm.is_some() {
            if !self.view.objects.is_empty() {
                self.view.objects = Arc::new(Vec::new());
            }
        } else {
            let scattered = self.scattered_objects();
            let n = self.objects.len();
            let same = self.view.objects.len() == n + scattered.len()
                && self.view.objects[..n] == self.objects[..]
                && (scattered.is_empty() || self.view.objects[n..] == scattered[..]);
            if !same {
                let mut all = self.objects.clone();
                all.extend(scattered.iter().cloned());
                self.view.objects = Arc::new(all);
            }
        }
        // the water's ripples are lit from the sun in Sun and shadows
        let sun = [self.map.sun_angle, self.map.sun_altitude];
        if self.view.water_shader && self.view.water_sun != sun {
            self.view.water_sun = sun;
        }
        // the legend follows the layers and the legend settings
        if self.map.surface == Surface::Height && self.custom_tex.is_none() && self.legend.elevation_palette != self.map.height_palette {
            self.legend.elevation_palette = self.map.height_palette.clone();
        }
        let spec = crate::vector::legend_spec(&self.map.vectors, &self.legend, self.surface_guides()).map(Arc::new);
        let on3d = spec.clone().filter(|_| self.legend.on_3d || self.legend.on_ground);
        if self.view.legend != on3d {
            self.view.legend = on3d;
        }
        let onmap = spec.filter(|_| self.legend.on_map);
        if self.map.legend != onmap {
            self.map.legend = onmap;
        }
    }

    /// The key's entries for the surface: the elevation colour bar (when coloured by height and
    /// ticked) and the colouring raster's values (when ticked).
    fn surface_guides(&self) -> Vec<crate::vector::LegendGuide> {
        let mut out = Vec::new();
        // the panel's by-height colouring, or code that made its own picture (a saved project)
        let shown = self.map.surface == Surface::Height || self.custom_tex.is_some();
        if self.legend.elevation && shown {
            let (lo, hi) = crate::grid::range_of(self.custom_hm.as_ref().unwrap_or(&self.hm));
            if hi > lo {
                let name = if self.custom_tex.is_none() { &self.map.height_palette } else { &self.legend.elevation_palette };
                let pal = shade::height_palette(name);
                let n = pal.len().max(1);
                let colors: Vec<[f32; 3]> = (0..64).map(|i| pal[((i as f32 / 63.0 * (n - 1) as f32).round() as usize).min(n - 1)]).collect();
                let unit = self.legend.elevation_unit.trim();
                let ticks = crate::vector::nice_ticks(lo, hi)
                    .into_iter()
                    .map(|v| {
                        let l = crate::raster::num_label(v);
                        let l = if unit.is_empty() { l } else { format!("{l} {unit}") };
                        ((v - lo) / (hi - lo), l.clone(), l)
                    })
                    .collect();
                out.push(crate::vector::LegendGuide {
                    title: self.legend.elevation_title.clone(),
                    auto_title: "Elevation".into(),
                    items: Vec::new(),
                    bar: Some(crate::vector::ColorBar { colors, ticks }),
                });
            }
        }
        if let Some(r) = &self.map.raster {
            if r.style.show && r.style.legend {
                if let Some(g) = crate::raster::legend_guide(r) {
                    out.push(g);
                }
            }
        }
        out
    }

    /// A key entry was just switched on: make sure the key shows somewhere.
    fn key_somewhere(&mut self) {
        if !(self.legend.on_3d || self.legend.on_map || self.legend.on_ground) {
            self.legend.on_3d = true;
        }
    }

    /// A raster to colour the surface with (Surface colour section).
    fn load_raster(&mut self, p: &Path) {
        match crate::raster::load(p) {
            Ok(r) => {
                let note = match (&r.geo, &self.geo) {
                    (Some(_), Some(_)) => "lined up by its map position",
                    _ => "stretched over the whole map (one of the two files has no map position)",
                };
                self.output.push((format!("Raster {}: {}; {note}.", r.name, r.info), false));
                let style = crate::raster::RasterStyle::for_raster(&r);
                crate::credits::note_file(p, crate::credits::Role::Imagery);
                self.map.raster = Some(crate::raster::RasterLayer { data: Arc::new(r), style });
            }
            Err(e) => {
                self.output.push((format!("Could not open the raster {}: {e}", p.display()), true));
                self.toast = Some((format!("Could not open the raster: {e}"), Instant::now()));
            }
        }
    }

    /// Line a layer up with the current elevation data.
    fn place_layer(&mut self, data: &crate::vector::VectorData) -> Arc<crate::vector::Placed> {
        let grid = match &self.geo {
            Some(g) => (g.w, g.h),
            None => (self.original.w, self.original.h),
        };
        Arc::new(crate::vector::place(data, self.geo.as_ref(), grid, &mut self.fit_frame))
    }

    fn add_vector_file(&mut self, p: &Path) {
        match crate::vector::load(p) {
            Ok(d) => {
                let placed = self.place_layer(&d);
                let (np, nl, npg) = d.counts();
                self.output.push((
                    format!("Vector layer {}: {np} points, {nl} lines, {npg} polygons; {} ({}).", d.name, d.crs.name(), placed.note),
                    placed.note.contains("nothing in this layer"),
                ));
                let mut style = crate::vector::VectorStyle::default();
                // a different colour for each new layer
                style.color = crate::vector::palette_color("Set1", self.map.vectors.len(), 9);
                if npg == 0 && nl > 0 {
                    style.line_width = 2.0;
                }
                self.map.vectors.push(crate::vector::VectorLayer { data: Arc::new(d), placed, style });
                self.code = self.make_code();
                self.code_snapshot = self.code.clone();
            }
            Err(e) => {
                self.output.push((format!("Could not open the vector file {}: {e}", p.display()), true));
                self.toast = Some((format!("Could not open the vector file: {e}"), Instant::now()));
            }
        }
    }

    /// New elevation data: line every layer up with it again.
    fn replace_layers(&mut self) {
        self.fit_frame = None;
        let layers = std::mem::take(&mut self.map.vectors);
        for mut l in layers {
            l.placed = self.place_layer(&l.data);
            self.map.vectors.push(l);
        }
    }

    fn open_file(&mut self, p: &Path) {
        if crate::vector::is_vector_file(p) {
            self.add_vector_file(p);
            return;
        }
        match crate::terrain::load(p) {
            Ok(l) => {
                let mut msg = format!("Opened {} ({} x {}). {}", l.name, l.grid.w, l.grid.h, l.info);
                if let Some(g) = &l.geo {
                    msg.push_str(&format!(" Map position: {}.", g.describe()));
                }
                self.set_data(l.grid, l.name, l.info, l.suggested_zscale, l.geo);
                crate::credits::note_file(p, crate::credits::Role::Elevation);
                self.data_path = Some(full_path(p));
                self.output.push((msg, false));
                if l.suggested_zscale.is_some() {
                    self.output.push((format!("Vertical scale set to {:.1} from the file's cell size.", self.base_cell), false));
                }
                self.code = self.make_code();
        self.code_snapshot = self.code.clone();
            }
            Err(e) => {
                self.output.push((format!("Could not open {}: {e}", p.display()), true));
                self.toast = Some((format!("Could not open the file: {e}"), Instant::now()));
            }
        }
    }

    fn scene_hm(&mut self) -> Arc<Grid> {
        let base = self.custom_hm.clone().unwrap_or_else(|| self.hm.clone());
        let key = Arc::as_ptr(&base) as usize;
        if let Some((k, s, g)) = &self.shaped {
            if *k == key && *s == self.view.baseshape {
                return g.clone();
            }
        }
        let g = if self.view.baseshape == "rectangle" { base.clone() } else { Arc::new(shade::base_shape(&base, &self.view.baseshape)) };
        self.shaped = Some((key, self.view.baseshape.clone(), g.clone()));
        g
    }

    fn scene_tex(&self) -> Option<Arc<Img>> {
        self.custom_tex.clone().or_else(|| self.map_img.clone())
    }

    fn run_code(&mut self) {
        // Run also brings a paused view up to date
        self.update_once = true;
        // code starts from the ground before colour layers raise it (project code raises it again)
        let hm = self.hm_base.clone();
        self.output.push(("> Running code…".into(), false));
        let geo_grid = match &self.geo {
            Some(g) => (g.w, g.h),
            None => (self.original.w, self.original.h),
        };
        // the code starts from what the panel shows: its vertical scale and water level
        let mut view = self.view.clone();
        view.zscale = self.map.zscale;
        view.waterdepth = self.map.water_level;
        self.script_worker.submit(ScriptJob { code: self.code.clone(), data_key: self.current_data_key(), hm, view, cam: self.cam, geo: self.geo.clone(), geo_grid, swap: self.swap, flip: self.flip });
    }

    /// Effects run in the order the code produced them; saving steps wait until the scene
    /// matches everything before them, so each render_snapshot() shows the state at that line.
    fn apply_effects(&mut self, out: Output) {
        let errors = out.log.iter().any(|(_, e)| *e);
        self.output.extend(out.log);
        self.pending.extend(out.effects);
        if !errors {
            self.output.push(("Done.".into(), false));
        }
    }

    fn apply_state_effect(&mut self, e: Effect) {
        match e {
            Effect::ShowMap(img) => {
                self.map_override = Some(img);
                self.output.push(("Map ready in the 2D Map tab.".into(), false));
            }
            Effect::Plot3D { texture, hm, view, cam } => {
                self.custom_tex = Some(texture);
                self.custom_hm = if Arc::ptr_eq(&hm, &self.hm) || same_grid(&hm, &self.hm) { None } else { Some(hm) };
                self.set_view(view);
                self.cam = cam;
                self.tab = Tab::View3D;
            }
            Effect::Camera(c) => self.cam = c,
            Effect::View(v) => self.set_view(v),
            Effect::Extras(x) => self.extras = x,
            Effect::Clouds(Some(p)) => {
                self.map.clouds = p;
                self.clouds3d = true;
            }
            Effect::Clouds(None) => self.clouds3d = false,
            Effect::SetData(g, name, cell, geo) => {
                self.set_data((*g).clone(), name, "Set from code".into(), cell, geo);
            }
            Effect::SetRaster(spec) => match spec {
                None => self.map.raster = None,
                Some(s) => {
                    let same = self.map.raster.as_ref().map(|r| r.data.path == crate::vector::full_path(Path::new(&s.path))).unwrap_or(false);
                    if !same {
                        self.load_raster(Path::new(&s.path));
                    }
                    if let Some(r) = &mut self.map.raster {
                        let st = &mut r.style;
                        if let Some(p) = s.palette {
                            st.palette = p;
                        }
                        if let Some((a, b)) = s.range {
                            st.min = a;
                            st.max = b;
                        }
                        if let Some(c) = s.color_stretch {
                            st.color_stretch = c;
                        }
                        if let Some((lo, hi)) = s.stretch_percent {
                            st.stretch_low = lo;
                            st.stretch_high = hi;
                        }
                        if let Some(n) = s.stddev {
                            st.stddev_n = n.max(0.05);
                        }
                        if let Some(g) = s.gamma {
                            st.gamma = g.clamp(0.05, 10.0);
                        }
                        if let Some(m) = s.mode {
                            st.mode = m;
                        }
                        st.opacity = s.opacity;
                        st.before_shadows = s.before_shadows;
                        st.stretch = s.stretch;
                        st.smooth = s.smooth;
                        st.show = s.show;
                        st.brightness = s.brightness;
                        st.contrast = s.contrast;
                        st.sharpen = s.sharpen;
                        st.sharpen_radius = s.sharpen_radius;
                        st.legend = s.legend;
                        st.legend_type = s.legend_type;
                        st.legend_title = s.legend_title;
                        st.legend_labels = s.legend_labels;
                    }
                }
            },
            Effect::AddVectorLayer(path, style) => {
                // the same file again (a project run twice): update that layer's look instead
                let norm = crate::vector::full_path(Path::new(&path));
                if let Some(l) = self.map.vectors.iter_mut().find(|l| l.data.path == norm) {
                    l.style = *style;
                    return;
                }
                let n = self.map.vectors.len();
                // the code box keeps the code that is running
                let (code, snap) = (self.code.clone(), self.code_snapshot.clone());
                self.add_vector_file(Path::new(&path));
                self.code = code;
                self.code_snapshot = snap;
                if self.map.vectors.len() > n {
                    if let Some(l) = self.map.vectors.last_mut() {
                        l.style = *style;
                    }
                }
            }
            Effect::Legend(s) => self.legend = *s,
            Effect::ColourLayer(l, clear) => {
                if clear {
                    self.map.colour_layers.clear();
                }
                crate::layers::add(&mut self.map.colour_layers, *l);
            }
            Effect::AddObject(o, clear) => {
                if clear {
                    self.objects.clear();
                    self.obj_selected = None;
                }
                self.objects.push(*o);
            }
            Effect::AddScatter(s, clear) => {
                if clear {
                    self.scatters.clear();
                }
                self.scatters.push(*s);
            }
            Effect::UseData { path, sample, detail, swap, flip, upside_down, terrain } => {
                let want = crate::script::data_key(path.as_deref(), sample.as_ref().map(|(k, s, d)| (k.as_str(), *s, *d)), detail, swap, flip, upside_down, &terrain);
                if self.current_data_key().as_deref() != Some(want.as_str()) {
                    // the code box keeps the project's code while its data loads
                    let (code, snap) = (self.code.clone(), self.code_snapshot.clone());
                    let same_source = match (&path, &sample) {
                        (Some(p), _) => self.data_path.as_deref() == Some(p.as_str()),
                        (None, Some(s)) => self.data_sample.as_ref() == Some(s),
                        _ => true,
                    };
                    if !same_source {
                        match (&path, &sample) {
                            (Some(p), _) => self.open_file(Path::new(p)),
                            (None, Some((k, s, d))) => {
                                self.sample_size = *s;
                                self.sample_seed = *d;
                                let k = k.clone();
                                self.make_sample(&k);
                            }
                            _ => {}
                        }
                    }
                    self.resolution = detail;
                    self.terrain = *terrain;
                    self.swap = swap;
                    self.flip = flip;
                    if upside_down != (self.exag < 0.0) {
                        self.exag = -self.exag;
                    }
                    self.rederive();
                    self.replace_layers();
                    self.code = code;
                    self.code_snapshot = snap;
                }
            }
            Effect::MapLook(look) => {
                // the panel takes on the project's 2D map, so changing one setting later keeps
                // the rest of its look (rather than the panel's defaults)
                let m = &mut self.map;
                if let Some((kind, p, ci)) = look.surface {
                    match kind {
                        "height" => {
                            m.surface = Surface::Height;
                            m.height_palette = p;
                        }
                        "constant" => {
                            m.surface = Surface::Constant;
                            m.constant_color = p;
                        }
                        _ => {
                            m.surface = Surface::Sphere;
                            m.palette = p;
                            m.colorintensity = ci;
                        }
                    }
                }
                if let Some((angle, alt)) = look.sun {
                    m.sun_angle = angle;
                    m.sun_altitude = alt;
                }
                m.ray = look.ray.is_some();
                if let Some((d, lambert)) = look.ray {
                    m.ray_darken = d;
                    m.ray_lambert = lambert;
                }
                m.lamb = look.lamb.is_some();
                if let Some(d) = look.lamb {
                    m.lamb_darken = d;
                }
                m.ambient = look.ambient.is_some();
                if let Some((d, strength)) = look.ambient {
                    m.ambient_darken = d;
                    m.ambient_strength = strength;
                }
                m.water2d = look.water.is_some();
                if let Some((by_level, level, min_area, color)) = look.water {
                    m.water_by_level = by_level;
                    if by_level {
                        m.water_level = level;
                    }
                    if let Some(a) = min_area {
                        m.water_min_area = a;
                    }
                    m.water_color = color;
                }
                m.cloud_shadows = look.cloud_shadow.is_some();
                if let Some((d, p, sun)) = look.cloud_shadow {
                    m.cloud_shadow_darken = d;
                    // (the sun that lights the clouds is render_clouds's own, not the shadows' one)
                    m.clouds = crate::clouds::CloudParams { sun_altitude: m.clouds.sun_altitude, ..p };
                    m.cloud_shadow_sun = sun;
                }
            }
            Effect::OpenFile(f) => self.show_saved(Path::new(&f)),
            Effect::BasePicture(None) => {
                self.base_src = None;
                self.base_adjusted = None;
            }
            Effect::BasePicture(Some((path, look))) => {
                self.base_look = look;
                let same = self.base_src.as_ref().map(|(p, _)| *p == path).unwrap_or(false);
                if !same {
                    self.load_base_picture(Path::new(&path));
                }
            }
            _ => {}
        }
    }
    fn set_view(&mut self, v: View3D) {
        self.map.zscale = v.zscale;
        // keep the exaggeration slider in step with a zscale set from code
        let sign = if self.exag < 0.0 { -1.0 } else { 1.0 };
        // rounded, so true proportions read 1 rather than 1.0000x
        self.exag = sign * ((self.map.cell_size / v.zscale.abs().max(1e-6)) * 1000.0).round() / 1000.0;
        if v.water {
            self.map.water_level = v.waterdepth;
        }
        self.view = v;
    }

    /// render_snapshot (with the panel's or the code's extras and depth of field).
    /// Drawn and saved on a background thread, as a big picture takes a while.
    fn start_snapshot(&mut self, path: PathBuf, extras: Option<crate::hq::SnapshotExtras>, dof: Option<crate::hq::DofSettings>, size: Option<(usize, usize)>) {
        let (w, h) = size.unwrap_or_else(|| self.snapshot_size());
        let Some(scene) = self.scene_fine.clone() else {
            self.output.push(("Snapshot failed: The 3D scene is not ready yet".into(), true));
            return;
        };
        let (cam, ss) = (self.cam, self.snap_smooth.max(self.smooth).clamp(1, 6));
        let extras = extras.unwrap_or_else(|| self.extras.clone());
        let dof = dof.unwrap_or_else(|| self.dof.clone());
        let open_after = self.open_after_save && self.shot.is_none();
        let status = self.export_status.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        self.export_rx = Some(rx);
        *crate::threads::PLock::plock(&*status) = "Saving the 3D picture".into();
        crate::vfs::spawn(move || {
            let (mut img, depth) = render3d::render_with_depth(&scene, &cam, w, h, ss);
            if dof.enabled {
                img = crate::hq::apply_dof(&img, &depth, &dof);
            }
            crate::hq::apply_extras(&mut img, &extras);
            let r = crate::export::save_png(&img, &path);
            crate::threads::PLock::plock(&*status).clear();
            if r.is_ok() && open_after {
                crate::export::open_in_viewer(&path);
            }
            let _ = tx.send(match r {
                Ok(()) => {
                    let credit = crate::credits::after_export(&path, false).map(|c| format!("\n{c}")).unwrap_or_default();
                    (format!("Saved snapshot {}{credit}", path.display()), false)
                }
                Err(e) => (format!("Snapshot failed: {e}"), true),
            });
        });
    }

    /// After an export: give the data credit its sources ask for (and save it beside the file on
    /// the desktop), when the scene uses downloaded data.
    fn credit_note(&mut self, p: &Path, folder: bool) {
        if let Some(m) = crate::credits::after_export(p, folder) {
            self.output.push((m, false));
        }
    }

    /// Open a just-saved picture in the computer's viewer (if that option is on; never during
    /// automatic checks).
    fn show_saved(&self, path: &Path) {
        if self.open_after_save && self.shot.is_none() {
            crate::export::open_in_viewer(path);
        }
    }

    /// render_highquality on a background thread (it takes seconds to minutes).
    fn start_highquality(&mut self, path: PathBuf, extras: Option<crate::hq::SnapshotExtras>, dof: Option<crate::hq::DofSettings>, hq: crate::hq::HqSettings, size: Option<(usize, usize)>) {
        let Some(tex) = self.scene_tex() else { return };
        // the sun comes from "Sun and shadows" unless the code gave its own
        let mut hq = hq;
        if !hq.light_direction.is_finite() {
            hq.light_direction = self.map.sun_angle;
        }
        if !hq.light_altitude.is_finite() {
            hq.light_altitude = self.map.sun_altitude;
        }
        if !hq.light_size.is_finite() {
            hq.light_size = self.map.light_width;
        }
        // like the 3D view: a map that already carries its own sun shading (sun shadows, sunlight
        // on slopes, ambient occlusion, sphere shading, or a picture made by code) only takes a
        // touch of the traced light, so its look stays; a flat-coloured map takes more of it
        if !hq.relight.is_finite() {
            let m = &self.map;
            let own_light = self.custom_tex.is_some() || m.ray || m.lamb || m.ambient || m.surface == crate::pipeline::Surface::Sphere;
            hq.relight = if own_light { 0.25 } else { 0.6 };
        }
        // cloud shadows come from the "Clouds" menu
        let cloud_job = if self.map.cloud_shadows {
            Some((self.map.clouds.clone(), self.map.cloud_shadow_sun, self.map.cloud_shadow_darken, self.view.zscale))
        } else {
            None
        };
        let mut inp = crate::hq::HqInput {
            hm: self.scene_hm(),
            tex,
            view: self.view.clone(),
            clouds: self.cloud_layers.iter().map(|c| CloudLayer { altitude: c.altitude, img: c.img.clone() }).collect(),
            base_pic: self.base_picture(),
            cam: self.cam,
            cloud_shadow: None,
        };
        // size: the code's pixel width, or print width × DPI, or the snapshot width; the shape of
        // the code's width and height (or plot_3d's window), else the export's picture shape
        let (sw, sh) = size.unwrap_or_else(|| self.snapshot_size());
        let w = hq.pixel_width(sw);
        let h = ((sh as f32 * w as f32 / sw.max(1) as f32).round() as usize).max(16);
        // fewer edge-smoothing samples for very large prints so memory stays reasonable
        let ss_max = ((60.0e6 / (w * h) as f64).sqrt().floor() as usize).max(1);
        let ss = self.smooth.max(3).min(ss_max);
        let dpi = hq.dpi;
        let open_after = self.open_after_save && self.shot.is_none();
        let extras = extras.unwrap_or_else(|| self.extras.clone());
        let dof = dof.unwrap_or_else(|| self.dof.clone());
        let tilt = self.tilt_shift.clone();
        let status = self.export_status.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        self.export_rx = Some(rx);
        crate::vfs::spawn(move || {
            let st = |s: &str| *crate::threads::PLock::plock(&*status) = s.to_string();
            if let Some((cp, sun_alt, darken, zs)) = cloud_job {
                st("High quality: cloud shadows");
                let g = crate::clouds::cloud_shade(&inp.hm, &cp, sun_alt, zs);
                inp.cloud_shadow = Some(g.map(|a| darken + a.clamp(0.0, 1.0) * (1.0 - darken)));
            }
            let (mut img, depth) = crate::hq::render_highquality(&inp, w, h, ss, &hq, &st);
            if dof.enabled {
                st("High quality: depth of field");
                img = crate::hq::apply_dof(&img, &depth, &dof);
            }
            if tilt.enabled {
                st("High quality: tilt-shift");
                img = crate::hq::apply_tilt_shift(&img, &tilt);
            }
            crate::hq::apply_extras(&mut img, &extras);
            let r = crate::export::save_png_dpi(&img, &path, dpi);
            crate::threads::PLock::plock(&*status).clear();
            if r.is_ok() && open_after {
                crate::export::open_in_viewer(&path);
            }
            let credit = if r.is_ok() { crate::credits::after_export(&path, false).map(|c| format!("\n{c}")).unwrap_or_default() } else { String::new() };
            let _ = tx.send(match r {
                Ok(()) => (format!("Saved high-quality render {} ({} x {} px at {} dpi){credit}", path.display(), w, h, dpi), false),
                Err(e) => (format!("High-quality render failed: {e}"), true),
            });
        });
    }

    fn process_pending(&mut self, ctx: &egui::Context) {
        if self.pending_wait > 0 {
            self.pending_wait -= 1;
            ctx.request_repaint();
            return;
        }
        while !self.pending.is_empty() {
            let is_output = matches!(self.pending[0], Effect::Snapshot { .. } | Effect::SaveObj(_) | Effect::SaveStl(..) | Effect::SaveHtml(..) | Effect::Movie { .. });
            if !is_output {
                let e = self.pending.remove(0);
                self.apply_state_effect(e);
                // let the background work for this change start before the next save step
                self.pending_wait = 3;
                ctx.request_repaint();
                return;
            }
            if self.ground_asked.is_some() || self.map_worker.busy() || self.cloud_worker.busy() || self.export_rx.is_some() {
                // results land on the next frame; wait two idle frames before saving
                self.pending_wait = 2;
                ctx.request_repaint_after(std::time::Duration::from_millis(50));
                return;
            }
            if !self.want_scene() || self.scene_fine.is_none() {
                ctx.request_repaint_after(std::time::Duration::from_millis(50));
                return;
            }
            match self.pending.remove(0) {
                Effect::Snapshot { path, extras, dof, hq, size } => match (path, hq) {
                    (Some(f), Some(hq)) => self.start_highquality(PathBuf::from(f), extras, dof, hq, size),
                    (Some(f), None) => self.start_snapshot(PathBuf::from(f), extras, dof, size),
                    (None, _) => self.output.push(("Give a file name to save the picture, e.g. render_snapshot(\"view.png\").".into(), false)),
                },
                Effect::SaveObj(f) => self.save_obj(Path::new(&f)),
                Effect::SaveStl(f, wmm) => self.save_stl(Path::new(&f), wmm),
                Effect::SaveHtml(f, set) => {
                    let keep = std::mem::replace(&mut self.html_settings, set);
                    self.save_html(Path::new(&f));
                    self.html_settings = keep;
                }
                Effect::Movie { path, frames, fps, oscillate } => {
                    self.start_movie(PathBuf::from(path), frames, fps, oscillate);
                }
                _ => {}
            }
        }
    }
    fn save_obj(&mut self, p: &Path) {
        let hm = self.scene_hm();
        let Some(tex) = self.scene_tex() else { return };
        let d = render3d::depths(&hm, &self.view);
        match crate::export::save_obj(&hm, &tex, self.view.zscale, d.solid, p) {
            Ok(()) => {
                self.output.push((format!("Saved 3D model {}", p.display()), false));
                self.credit_note(p, false);
            }
            Err(e) => self.output.push((format!("Could not save the model: {e}"), true)),
        }
    }

    /// The page title the HTML export suggests: the data's name without "Sample:".
    fn html_title(&self) -> String {
        let n = self.data_name.trim();
        let n = n.strip_prefix("Sample:").unwrap_or(n).trim();
        if n.is_empty() {
            return "3D scene".into();
        }
        // each word starts with a capital ("kayira, zambia" → "Kayira, Zambia")
        let mut out = String::with_capacity(n.len());
        let mut start = true;
        for ch in n.chars() {
            if start && ch.is_alphabetic() {
                out.extend(ch.to_uppercase());
                start = false;
            } else {
                out.push(ch);
                start = ch.is_whitespace();
            }
        }
        out
    }

    /// Export as HTML: the 3D scene as a web page, starting from the camera as it is now.
    fn save_html(&mut self, p: &Path) {
        self.ensure_scene();
        let (Some(tex), Some((center, radius))) = (self.scene_tex(), self.scene_fine.as_ref().map(|s| (s.center(), s.radius()))) else {
            self.output.push(("The 3D scene isn't ready yet.".into(), true));
            return;
        };
        let hm = self.scene_hm();
        let bp = self.base_picture();
        let mut set = self.html_settings.clone();
        if set.title.trim().is_empty() {
            set.title = self.html_title();
        }
        let inp = crate::export_html::HtmlInput {
            hm: &hm,
            tex,
            view: &self.view,
            clouds: &self.cloud_layers,
            base_pic: bp.as_ref(),
            cam: self.cam,
            center,
            radius,
            sun: [self.map.sun_angle, self.map.sun_altitude],
        };
        let saved = if set.folder { crate::export_html::save_site(&inp, &set, p).map(|b| (b, p.join("index.html"))) } else { crate::export_html::save_html(&inp, &set, p).map(|b| (b, p.to_path_buf())) };
        match saved {
            Ok((bytes, page)) => {
                let what = if set.folder {
                    format!(
                        "Saved website folder {} ({:.1} MB): index.html is the page; upload the folder's files as they are (see HOW_TO_PUT_ONLINE.txt).",
                        p.display(),
                        bytes as f64 / 1.0e6
                    )
                } else {
                    format!("Saved web page {} ({:.1} MB). Double-click it to open it in a browser.", p.display(), bytes as f64 / 1.0e6)
                };
                self.output.push((what, false));
                self.credit_note(p, set.folder);
                if self.open_after_save && self.shot.is_none() {
                    crate::export::open_in_viewer(&page);
                }
            }
            Err(e) => self.output.push((format!("Could not save the web page: {e}"), true)),
        }
    }

    fn save_stl(&mut self, p: &Path, width_mm: f32) {
        let hm = self.scene_hm();
        let d = render3d::depths(&hm, &self.view);
        match crate::export::save_stl(&hm, self.view.zscale, d.solid, width_mm, p) {
            Ok(()) => {
                self.output.push((format!("Saved 3D print file {}", p.display()), false));
                self.credit_note(p, false);
            }
            Err(e) => self.output.push((format!("Could not save the print file: {e}"), true)),
        }
    }

    // ------------------------------------------------------------- background work

    fn pump(&mut self, ctx: &egui::Context) {
        self.pick_up_ground();
        self.held = ctx.input(|i| i.pointer.any_down());
        if let Some(r) = self.map_worker.try_recv() {
            if r.id == self.hm_id {
                self.map_img = Some(r.img);
                self.map_ms = r.ms;
                let _ = r.s;
            }
        }
        let want = (self.hm_id, self.map.clone());
        // (while new terrain is being made, the map waits for it instead of being drawn twice)
        if self.ground_asked.is_none() && self.submitted_map.as_ref() != Some(&want) && (!self.live_paused || self.update_once || self.map_img.is_none()) {
            self.map_worker.submit(MapJob { hm: self.hm.clone(), id: self.hm_id, s: self.map.clone() });
            self.submitted_map = Some(want);
        }
        if let Some(r) = self.cloud_worker.try_recv() {
            if Some(&r.key) == self.submitted_clouds.as_ref() {
                self.cloud_layers = r.layers.into_iter().map(|(altitude, img)| CloudLayer { altitude, img }).collect();
                self.cloud_gen += 1;
            }
        }
        if self.clouds3d {
            let shm = self.scene_hm();
            let key: CloudKey = (Arc::as_ptr(&shm) as usize, self.map.clouds.clone(), self.view.zscale);
            if self.submitted_clouds.as_ref() != Some(&key) && (!self.live_paused || self.update_once) {
                self.cloud_worker.submit(CloudJob { hm: shm, key: key.clone() });
                self.submitted_clouds = Some(key);
            }
        } else if !self.cloud_layers.is_empty() || self.submitted_clouds.is_some() {
            self.cloud_layers.clear();
            self.submitted_clouds = None;
            self.cloud_gen += 1;
        }
        self.pick_up_scene();
        if let Some(rx) = &self.export_rx {
            if let Ok(m) = rx.try_recv() {
                self.output.push(m);
                self.export_rx = None;
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(200));
            }
        }
        if let Some(out) = self.script_worker.try_recv() {
            self.apply_effects(out);
        }
        self.view.zscale = self.map.zscale;
        self.view.cell_size = self.map.cell_size;
        self.view.waterdepth = self.map.water_level;
        self.process_pending(ctx);
        let busy = self.map_worker.busy() || self.cloud_worker.busy() || self.script_worker.busy() || self.scene_worker.busy() || self.ground_asked.is_some();
        if busy {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        // the browser tab's title says when SODcomplex is working
        #[cfg(target_arch = "wasm32")]
        crate::web::show_busy(busy || self.export_rx.is_some() || (self.live_on && !self.live.done()));
    }

    /// What the 3D scene should be built from now.
    fn scene_job(&mut self) -> Option<SceneJob> {
        let tex = self.scene_tex()?;
        let hm = self.scene_hm();
        let base_pic = self.base_picture();
        let key = SceneKey {
            tex: Arc::as_ptr(&tex) as usize,
            hm: Arc::as_ptr(&hm) as usize,
            view: self.view.clone(),
            cloud_gen: self.cloud_gen,
            base_pic: base_pic.as_ref().map(|b| Arc::as_ptr(&b.img) as usize).unwrap_or(0),
            base_repeats: if self.base_look.keep_shape { self.base_look.size.to_bits() ^ 0x8000_0000 } else { self.base_look.repeats.to_bits() },
        };
        Some(SceneJob { nr: self.scene_nr + 1, key, hm, tex, view: self.view.clone(), clouds: self.cloud_layers.clone(), base_pic })
    }

    fn take_scene(&mut self, r: SceneResult) {
        self.scene_fine = Some(r.fine);
        self.scene_coarse = Some(r.light);
        self.scene_made_of = Some(r.made_of);
        self.coarse_key = Some(r.key.clone());
        self.scene_key = Some(r.key);
        self.scene_gen += 1;
    }

    /// Take over a scene that was finished in the background.
    fn pick_up_scene(&mut self) {
        if let Some(r) = self.scene_worker.try_recv() {
            // (one overtaken by `ensure_scene` is dropped, and so is one while an object is
            // dragged: it would jump back)
            if r.nr == self.scene_nr || (self.scene_asked.is_some() && self.obj_drag.is_none()) {
                if r.nr == self.scene_nr {
                    self.scene_asked = None;
                }
                self.take_scene(r);
            }
        }
    }

    /// Have the 3D scene built in the background when something changed; the view keeps showing
    /// the last one meanwhile. True when it is up to date.
    fn want_scene(&mut self) -> bool {
        self.pick_up_scene();
        let Some(mut job) = self.scene_job() else { return false };
        if self.scene_key.as_ref() == Some(&job.key) && self.scene_asked.is_none() {
            return true;
        }
        // while an object is dragged only the light scene is rebuilt (the view shows it while
        // dragging); the full scene follows when the object is let go
        if self.obj_drag.is_some() {
            if self.coarse_key.as_ref() != Some(&job.key) {
                let light = crate::threads::blocking(|| render3d::build_light_scene(&job.hm, job.tex, &job.view, &job.clouds, job.base_pic.as_ref()));
                self.scene_coarse = Some(light);
                self.coarse_key = Some(job.key);
                self.scene_gen += 1;
            }
            return false;
        }
        // paused: keep showing the scene as it was until Run (turning the view still works)
        if self.live_paused && !self.update_once && self.scene_key.is_some() {
            return true;
        }
        if self.scene_asked.as_ref() != Some(&job.key) {
            // while a slider is dragged the rock layers are painted at a quarter of the work; the
            // full picture follows when the mouse button is let go
            if self.held && job.view.strata.on && job.base_pic.is_none() && self.scene_key.is_some() {
                job.key.view.strata.quick = true;
                job.view.strata.quick = true;
                if self.scene_asked.as_ref().or(self.scene_key.as_ref()) == Some(&job.key) {
                    return false;
                }
            }
            self.scene_nr = job.nr;
            self.scene_asked = Some(job.key.clone());
            self.scene_worker.submit(job);
        }
        false
    }

    /// Bring the 3D scene up to date now, for saving it.
    fn ensure_scene(&mut self) {
        if self.want_scene() || self.obj_drag.is_some() {
            return;
        }
        let Some(job) = self.scene_job() else { return };
        self.scene_nr = job.nr;
        self.scene_asked = None;
        let r = crate::threads::blocking(|| make_scene(job));
        self.take_scene(r);
    }

    // ------------------------------------------------------------- UI pieces

    fn menu(&mut self, ui: &mut egui::Ui) {
        egui::menu::bar(ui, |ui| {
            // the logo, small, beside the name (it takes no more height than the menu bar)
            if let Some(t) = &self.logo {
                let h = ui.spacing().interact_size.y.max(18.0);
                ui.add(egui::Image::new((t.id(), egui::vec2(h, h)))).on_hover_text("SODcomplex: Spatial Optical Diorama");
            }
            ui.label(RichText::new("SODcomplex").strong().color(Color32::from_rgb(120, 200, 255)));
            ui.separator();
            ui.menu_button("File", |ui| {
                if ui.button("Open project…").on_hover_text("Load a saved project into the code box and run it").clicked() {
                    ui.close_menu();
                    self.open_project_dialog();
                }
                if ui
                    .button("Save project")
                    .on_hover_text(
                        "Save the whole project state as one code file: the elevation data it uses, every panel setting, the colour layers \
                         (paintings are saved beside it as PNG pictures), vector layers, raster, legend, camera and your notes. \
                         The first time it asks where; after that it saves to the same file.",
                    )
                    .clicked()
                {
                    ui.close_menu();
                    self.save_project();
                }
                // in the browser Save already asks for a name each time (a new download), so
                // "Save as" would do the same thing
                if !cfg!(target_arch = "wasm32") && ui.button("Save project as…").on_hover_text("Save the project to a new file (it becomes the project's file)").clicked() {
                    ui.close_menu();
                    self.save_project_dialog();
                }
                let autosave_tip = if cfg!(target_arch = "wasm32") {
                    "Load the last autosave, kept in this browser (it survives closing or reloading the tab). \
                     Autosave is off at first: tick Autosave every at the top of the panel to turn it on and set how often"
                } else {
                    "Load Documents\\SODcomplex\\autosave_sodcomplex.R (work saved automatically before it had a project file)"
                };
                if ui.button("Open the last autosave").on_hover_text(autosave_tip).clicked() {
                    ui.close_menu();
                    self.open_last_autosave();
                }
                #[cfg(target_arch = "wasm32")]
                {
                    ui.separator();
                    crate::web::save_folder_ui(ui);
                    let (n, bytes) = crate::vfs::kept_size();
                    ui.small(format!("Kept in this browser: {n} files, {:.1} MB", bytes as f64 / 1e6)).on_hover_text(
                        "Every file SODcomplex makes or opens in the browser (downloaded elevation and imagery, files you opened, paintings, \
                         the autosave) is kept in this browser's own storage, so saved projects find them again after the tab is closed. \
                         They stay until you delete them below or clear this site's data in the browser",
                    );
                    if !self.clear_kept_ask {
                        if ui.button("Delete kept files…").on_hover_text("Free up space: delete the downloaded data and opened files kept in this browser (asks first; the autosave stays)").clicked() {
                            self.clear_kept_ask = true;
                        }
                    } else {
                        ui.label(RichText::new("Delete them? Projects that use them will ask for the files again.").color(Color32::from_rgb(220, 120, 60)));
                        ui.horizontal(|ui| {
                            if ui.button("Yes, delete").on_hover_text("Delete every kept file except the autosave. This can't be undone").clicked() {
                                crate::vfs::clear_kept();
                                self.clear_kept_ask = false;
                                self.output.push(("Deleted the files kept in this browser (the autosave stays).".into(), false));
                                ui.close_menu();
                            }
                            if ui.button("Keep them").on_hover_text("Don't delete anything").clicked() {
                                self.clear_kept_ask = false;
                            }
                        });
                    }
                }
                ui.separator();
                if ui.button("Open elevation file…").on_hover_text(tip("Open elevation file…")).clicked() {
                    ui.close_menu();
                    if let Some(p) = crate::dialog::FileDialog::new()
                        .add_filter("Elevation data", &["tif", "tiff", "asc", "csv", "txt", "png", "jpg", "jpeg"])
                        .pick_file()
                    {
                        self.open_new_data(&p);
                    }
                }
                ui.menu_button("Open sample preset", |ui| {
                    for (k, label, _) in crate::terrain::PRESETS {
                        if ui.button(*label).clicked() {
                            ui.close_menu();
                            self.ask_preset(k);
                        }
                    }
                });
                if ui.button("Save elevation data (CSV)…").on_hover_text("The working elevation matrix as numbers").clicked() {
                    ui.close_menu();
                    if let Some(p) = crate::dialog::FileDialog::new().add_filter("CSV", &["csv"]).set_file_name("sodcomplex_elevation.csv").save_file() {
                        match crate::export::save_csv(&self.hm, &p) {
                            Ok(()) => self.output.push((format!("Saved elevation {}", p.display()), false)),
                            Err(e) => self.output.push((format!("Could not save: {e}"), true)),
                        }
                    }
                }
                ui.separator();
                if ui.button("Open code file…").on_hover_text(tip("Open code file…")).clicked() {
                    ui.close_menu();
                    if let Some(p) = crate::dialog::FileDialog::new().add_filter("SODcomplex / R script", &["r", "R", "txt"]).pick_file() {
                        if let Ok(s) = crate::vfs::read_to_string(&p) {
                            self.code = s;
                        }
                    }
                }
                if ui.button("Save code file…").on_hover_text("The code box, to keep or to run again later").clicked() {
                    ui.close_menu();
                    if let Some(p) = crate::dialog::FileDialog::new().add_filter("R script", &["R"]).set_file_name("sodcomplex_script.R").save_file() {
                        match crate::vfs::write(&p, &self.code) {
                            Ok(()) => self.output.push((format!("Saved code {}", p.display()), false)),
                            Err(e) => self.output.push((format!("Could not save: {e}"), true)),
                        }
                    }
                }
            });
            ui.menu_button("Export", |ui| {
                for k in ExportKind::ALL {
                    if ui.button(format!("{}…", k.title())).on_hover_text(k.about()).clicked() {
                        ui.close_menu();
                        self.export_dialog = Some(k);
                    }
                }
            });            ui.menu_button("View", |ui| {
                if ui.selectable_label(self.tab == Tab::View3D, "3D View").clicked() {
                    self.tab = Tab::View3D;
                    ui.close_menu();
                }
                if ui.selectable_label(self.tab == Tab::Map, "2D Map").clicked() {
                    self.tab = Tab::Map;
                    ui.close_menu();
                }
                if ui.button("Reset camera").on_hover_text(tip("Reset camera")).clicked() {
                    self.cam = Camera::default();
                    ui.close_menu();
                }
                ui.separator();
                if ui.button("Start page").on_hover_text("The page that asks how you would like to start: the full SODcomplex or Wizard Mode. Your scene is kept").clicked() {
                    self.open_start_page();
                    ui.close_menu();
                }
            });
            ui.menu_button("Help", |ui| {
                if ui.button("List code commands").on_hover_text(tip("List code commands")).clicked() {
                    self.output.push((crate::script::HELP.into(), false));
                    ui.close_menu();
                }
                ui.label("SODcomplex turns elevation data into shaded\n2D maps and 3D models with water, clouds\nand sunlight.");
            });
            if ui.button("About").on_hover_text("Who made SODcomplex, and a link to its page on GitHub").clicked() {
                self.about_open = true;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                self.wiz_button(ui);
            });
        });
    }

    /// Every setting of the project back to the start (the elevation data stays until the next
    /// project loads its own): surface, sun, water, clouds, scene and camera, vector layers,
    /// colour layers, raster, key, base picture, terrain detail, notes and export options.
    fn reset_project(&mut self) {
        let m = &self.map;
        let keep = (m.zscale, m.cell_size, m.placement.clone(), m.grid_swap, m.grid_flip);
        self.map = MapSettings { zscale: keep.0, cell_size: keep.1, placement: keep.2, grid_swap: keep.3, grid_flip: keep.4, ..MapSettings::default() };
        self.view = View3D { zscale: keep.0, ..default_view() };
        self.cam = Camera::default();
        self.clouds3d = false;
        self.terrain = crate::detail::TerrainDetail::default();
        self.exag = 1.0;
        self.resolution = 1.0;
        self.flip = false;
        self.swap = false;
        self.smooth = 1;
        self.legend = crate::vector::LegendSettings::default();
        self.base_src = None;
        self.base_adjusted = None;
        self.base_look = crate::grid::PictureLook::default();
        self.fit_frame = None;
        self.point_edit = None;
        self.paint_layer = None;
        self.notes.clear();
        self.objects.clear();
        self.scatters.clear();
        self.obj_selected = None;
        self.obj_mode = 0;
        self.obj_drag = None;
        self.project_path = None;
        self.custom_tex = None;
        self.custom_hm = None;
        self.map_override = None;
        self.apply_reset("Export options");
        self.rederive();
    }

    /// The panel / File menu asks for a sample preset: ask first, as it resets the project.
    fn ask_preset(&mut self, key: &str) {
        self.preset_ask = Some(key.to_string());
    }

    /// The About window: who made SODcomplex, and where it lives.
    fn about_window(&mut self, ctx: &egui::Context) {
        if !self.about_open {
            return;
        }
        let (mut open, mut close) = (true, false);
        egui::Window::new(RichText::new("About SODcomplex").strong())
            .id(egui::Id::new("about_window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(300.0)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(6.0);
                    if let Some(t) = &self.logo {
                        ui.add(egui::Image::new((t.id(), egui::vec2(96.0, 96.0)))).on_hover_text("SODcomplex: Spatial Optical Diorama");
                    }
                    ui.add_space(6.0);
                    ui.label(RichText::new(ABOUT_NAME).strong().size(16.0)).on_hover_text("The maker of SODcomplex");
                    ui.label(ABOUT_AFFILIATION).on_hover_text("Where Dr. Lim works");
                    ui.add_space(8.0);
                    ui.add(egui::Hyperlink::from_label_and_url(GITHUB_URL.trim_start_matches("https://"), GITHUB_URL).open_in_new_tab(true))
                        .on_hover_text("Open SODcomplex's page on GitHub in your web browser: the source code, the guide and the Windows downloads");
                    ui.add_space(8.0);
                    if ui.button("Close").on_hover_text("Close this window (or press Esc)").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        close = true;
                    }
                    ui.add_space(4.0);
                });
            });
        self.about_open = open && !close;
    }

    /// The warning before a sample preset loads.
    fn preset_window(&mut self, ctx: &egui::Context) {
        let Some(key) = self.preset_ask.clone() else { return };
        // (Wizard Mode asks the same before a saved project opens)
        let saved = key.strip_prefix(wizard::SAVED_PROJECT).map(PathBuf::from);
        let label = crate::terrain::PRESETS.iter().find(|(k, ..)| *k == key).map(|(_, l, _)| *l).unwrap_or("the sample");
        let (mut go, mut cancel) = (false, false);
        egui::Window::new(RichText::new(if saved.is_some() { "Open a saved project?" } else { "Load a sample preset?" }).strong())
            .id(egui::Id::new("preset_window"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                if let Some(p) = &saved {
                    ui.label(format!("\"{}\" takes the place of the scene you have open.", wizard::project_label(p)));
                } else {
                    ui.label(format!("Loading \"{label}\" resets every setting in the project to the sample's own:"));
                    ui.small("the elevation data, surface colour, colour layers, sun, water, clouds, the 3D scene and camera, vector layers, the key, notes and export options.");
                }
                ui.label(RichText::new("Changes you haven't saved will be lost.").color(Color32::from_rgb(200, 90, 0)));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let (yes, tip) = if saved.is_some() { ("Open it", "Open the saved project without saving this one (Undo brings this one back)") } else { ("Reset and load", "Load the sample without saving the current project") };
                    if ui.button(RichText::new(yes).strong()).on_hover_text(tip).clicked() {
                        go = true;
                    }
                    if ui.button("Save project first…").on_hover_text(if saved.is_some() { "Save the current project, then open the other one" } else { "Save the current project, then load the sample" }).clicked() {
                        self.save_project();
                        go = true;
                    }
                    if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        cancel = true;
                    }
                });
            });
        if go || cancel {
            self.preset_ask = None;
        }
        if let (true, Some(p)) = (go, &saved) {
            self.wiz_load_project(p);
        } else if go {
            self.wiz_mark();
            self.reset_project();
            self.open_preset(&key);
        }
    }

    /// A sample preset: its built-in data and its whole project, run as an opened project is.
    fn open_preset(&mut self, key: &str) {
        let Some((k, label, code)) = crate::terrain::PRESETS.iter().find(|(k, ..)| *k == key).or(crate::terrain::PRESETS.first()) else { return };
        self.wiz_example();
        self.preset_kind = k.to_string();
        self.output.push((format!("Opened the sample preset {label}"), false));
        self.project_path = None;
        self.last_saved_code = String::new();
        self.code = code.to_string();
        self.run_code();
    }

    fn make_sample(&mut self, kind: &str) {
        let (g, zs) = crate::terrain::sample(kind, self.sample_size, self.sample_seed);
        let label = crate::terrain::SAMPLES.iter().find(|(k, _)| *k == kind).map(|(_, l)| *l).unwrap_or(kind);
        self.sample_kind = kind.to_string();
        let info = crate::terrain::sample_info(kind);
        self.set_data(g, format!("Sample: {}", label.to_lowercase()), info, Some(zs), crate::terrain::sample_geo(kind));
        crate::credits::note_sample(kind);
        // real sample datasets are recorded with use_heightmap's defaults, as their code leaves size and seed out
        let real = crate::terrain::SAMPLES.iter().any(|(s, _)| *s == kind);
        self.data_sample = Some((kind.to_string(), if real { 400 } else { self.sample_size }, if real { 1 } else { self.sample_seed }));
        self.is_sample = true;
        self.code = self.make_code();
        self.code_snapshot = self.code.clone();
    }

    fn snapshot_dialog(&mut self) {
        if let Some(p) = crate::dialog::FileDialog::new().add_filter("PNG", &["png"]).set_file_name("sodcomplex_snapshot.png").save_file() {
            self.ensure_scene();
            self.start_snapshot(p, None, None, None);
        }
    }

    fn side_panel(&mut self, ui: &mut egui::Ui) {
        let (lo, hi) = crate::grid::range_of(&self.hm);
        let span = (hi - lo).max(1.0);
        self.autosave_row(ui);
        ui.separator();
        egui::CollapsingHeader::new(self.hdr("Elevation data")).default_open(true).show(ui, |ui| {
            reset_button(ui, &mut self.reset_ask, "Elevation data");
            // opening your own data comes first, as the main thing to do
            let open = egui::Button::new(RichText::new("Open elevation file…").size(17.0).strong()).min_size(Vec2::new(ui.available_width(), 38.0));
            if ui
                .add(open)
                .on_hover_text("Open your own elevation data: GeoTIFF, ESRI ASCII (.asc), CSV/TXT grid, or greyscale PNG. You can also drag files onto the window.")
                .clicked()
            {
                if let Some(p) = crate::dialog::FileDialog::new()
                    .add_filter("Elevation data", &["tif", "tiff", "asc", "csv", "txt", "png", "jpg", "jpeg"])
                    .pick_file()
                {
                    self.open_new_data(&p);
                }
            }
            ui.small("or drag a file onto the window");
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label("Sample presets");
                egui::ComboBox::from_id_salt("preset_kind")
                    .selected_text(crate::terrain::PRESETS.iter().find(|(k, ..)| *k == self.preset_kind).map(|(_, l, _)| *l).unwrap_or("Choose…"))
                    .width(210.0)
                    .show_ui(ui, |ui| {
                        for (k, l, _) in crate::terrain::PRESETS {
                            ui.selectable_value(&mut self.preset_kind, k.to_string(), *l);
                        }
                    })
                    .response
                    .on_hover_text("Real elevation data built into SODcomplex. Kayira (Starting Scene) is the plain Kayira data, a template to build on; the others are finished example projects: Kayira (Zambia), Ben MacDhui (Scotland), Tasik Kenyir (Malaysia) and Red Lake on Qikertaq (Kodiak Island, Alaska). All line up on the map.");
            });
            if ui.button("Open sample preset").on_hover_text("Load the chosen sample's elevation data and its project (every setting, colour, water and camera)").clicked() {
                let k = self.preset_kind.clone();
                self.ask_preset(&k);
            }
            ui.separator();
            ui.label(RichText::new(&self.data_name).color(Color32::from_rgb(220, 220, 160)));
            ui.small(format!("{} x {} cells, elevation {:.0} to {:.0}", self.hm.w, self.hm.h, lo, hi));
            ui.small(&self.data_info);
            if let Some((verse, by, tip)) = self.data_sample.as_ref().filter(|_| self.is_sample).and_then(|(k, ..)| crate::terrain::sample_flavour(k)) {
                ui.add_space(4.0);
                let r = ui.label(RichText::new(verse).italics());
                let r = match by {
                    Some(by) => r | ui.with_layout(egui::Layout::top_down(egui::Align::Max), |ui| ui.small(format!("-{by}"))).inner,
                    None => r,
                };
                r.on_hover_text(tip);
                ui.add_space(4.0);
            }
            match &self.geo {
                Some(g) => ui.small(format!("On the map: {}", g.crs.name())).on_hover_text(format!("Vector layers line up with this data by its map position: {}", g.describe())),
                None => ui.small("No map position (vector layers are stretched to fit)").on_hover_text("Only GeoTIFF and .asc files say where they are on the earth"),
            };
            let mut e = self.exag;
            let r = ui
                .add(egui::Slider::new(&mut e, 1.0..=10.0).clamp_to_range(false).text("Vertical exaggeration ×"))
                .on_hover_text(
                    "1 = true proportions, 2 = twice as tall, and so on. Type any value in the box for more (e.g. 25), \
                     or a negative value to turn the relief upside down.",
                );
            if r.changed() {
                if e.abs() < 0.01 {
                    e = if e < 0.0 { -0.01 } else { 0.01 };
                }
                let flipped = (e < 0.0) != (self.exag < 0.0);
                self.exag = e;
                if flipped {
                    self.rederive();
                } else {
                    self.apply_scale();
                }
            }
            ui.horizontal(|ui| {
                ui.label("Cell size");
                let r = ui
                    .add(egui::DragValue::new(&mut self.base_cell).range(0.000001..=1.0e6).speed(0.5).suffix(" m"))
                    .on_hover_text(
                        "Ground distance between neighbouring cells, in metres. Read from GeoTIFF and .asc files; samples set it themselves. \
                         A file over 1000 cells across is opened with fewer, larger cells, and this is the size of those. \
                         Used for true proportions and scale bars.",
                    );
                if r.changed() {
                    self.cell_known = true;
                    self.apply_scale();
                }
                if !self.cell_known {
                    ui.small(RichText::new("not in the file: please set").color(Color32::from_rgb(200, 120, 0)));
                }
            });
            ui.small(format!("zscale = {:.3}", self.map.zscale)).on_hover_text("The zscale the code uses: metres per cell ÷ exaggeration");
            let r = ui.add(egui::Slider::new(&mut self.resolution, 0.1..=1.0).text("Detail")).on_hover_text(tip("Detail"));
            if r.changed() && !r.dragged() || r.drag_stopped() {
                self.rederive_soon(true);
            }
            if ui.checkbox(&mut self.flip, "Flip north / south").on_hover_text(tip("Flip north / south")).changed() {
                self.rederive();
            }
            if ui
                .checkbox(&mut self.swap, "Swap rows and columns (R matrix layout)")
                .on_hover_text("Tick for a matrix saved from R, whose rows run west to east.")
                .changed()
            {
                self.rederive();
            }
            self.terrain_detail_controls(ui);
        });

        self.terrain_beta_controls(ui);

        // (JT_OPEN=colours opens it, scrolled to the colour layers, for automatic checks)
        let colours_check = self.shot.is_some() && std::env::var("JT_OPEN").as_deref() == Ok("colours");
        egui::CollapsingHeader::new(self.hdr("Surface colour")).default_open(false).open(colours_check.then_some(true)).show(ui, |ui| {
            reset_button(ui, &mut self.reset_ask, "Surface colour");
            ui.horizontal(|ui| {
                ui.radio_value(&mut self.map.surface, Surface::Sphere, "Slope colours").on_hover_text(tip("Slope colours"));
                ui.radio_value(&mut self.map.surface, Surface::Height, "By height").on_hover_text(tip("By height"));
                ui.radio_value(&mut self.map.surface, Surface::Constant, "Plain").on_hover_text(tip("Plain"));
            });
            match self.map.surface {
                Surface::Sphere => {
                    egui::ComboBox::from_label("Palette").selected_text(self.map.palette.clone()).show_ui(ui, |ui| {
                        for (n, _) in shade::PALETTES {
                            ui.selectable_value(&mut self.map.palette, n.to_string(), *n);
                        }
                        ui.selectable_value(&mut self.map.palette, "custom".to_string(), "custom");
                    })
                    .response
                    .on_hover_text("Slope colour palettes (imhof1-4, desert, bw, unicorn), or custom to choose your own five colours");
                    if self.map.palette == "custom" {
                        let labels = ["Sunlit slopes", "Shaded slopes", "Left fill", "Right fill", "Flat ground"];
                        for (i, l) in labels.iter().enumerate() {
                            color_row(ui, l, &mut self.map.custom[i]);
                        }
                    }
                    ui.add(egui::Slider::new(&mut self.map.colorintensity, 0.05..=10.0).logarithmic(true).text("Colour intensity")).on_hover_text(tip("Colour intensity"));
                }
                Surface::Height => {
                    egui::ComboBox::from_label("Height palette").selected_text(self.map.height_palette.clone()).show_ui(ui, |ui| {
                        height_palette_items(ui, &mut self.map.height_palette);
                    })
                    .response
                    .on_hover_text("Colours from the lowest to the highest ground");
                    if ui
                        .checkbox(&mut self.legend.elevation, "Show elevation in the key")
                        .on_hover_text("A colour bar of the heights in the key (title, unit and placing under Scale bar, north arrow, and key)")
                        .changed()
                        && self.legend.elevation
                    {
                        self.key_somewhere();
                    }
                }
                Surface::Constant => color_row(ui, "Colour", &mut self.map.constant_color),
            }
            ui.separator();
            ui.label(RichText::new("Colour from a raster").strong());
            ui.horizontal(|ui| {
                if ui
                    .button("Choose raster…")
                    .on_hover_text("A GeoTIFF or picture that colours the terrain: a satellite image, land cover, vegetation index... Single-band rasters are coloured with a palette.")
                    .clicked()
                {
                    if let Some(p) = crate::dialog::FileDialog::new().add_filter("Raster", crate::raster::RASTER_EXTENSIONS).pick_file() {
                        self.load_raster(&p);
                    }
                }
                if self.map.raster.is_some() && ui.button("Remove").on_hover_text("Stop colouring the terrain from the raster").clicked() {
                    self.map.raster = None;
                }
            });
            let dem_geo = self.geo.is_some();
            let mut key_on = false;
            if let Some(r) = &mut self.map.raster {
                let data = r.data.clone();
                let st = &mut r.style;
                ui.small(format!("{}: {}", data.name, data.info));
                if !(dem_geo && data.geo.is_some()) {
                    ui.small(RichText::new("Stretched over the whole map: the raster or the elevation data has no map position.").color(Color32::from_rgb(200, 120, 0)));
                }
                ui.checkbox(&mut st.show, "Show").on_hover_text("Show or hide the raster's colours");
                egui::ComboBox::from_label("Blend mode")
                    .selected_text(crate::raster::mode_label(&st.mode))
                    .show_ui(ui, |ui| {
                        for (k, l) in crate::raster::BLEND_MODES {
                            ui.selectable_value(&mut st.mode, k.to_string(), *l);
                        }
                    })
                    .response
                    .on_hover_text(
                        "How the raster mixes with the terrain colours, as in image editors: Normal covers them, Multiply darkens, Screen lightens, \
                         Overlay and Soft light add contrast, Colour keeps the terrain's light and dark and takes the raster's colour",
                    );
                ui.add(egui::Slider::new(&mut st.opacity, 0.0..=1.0).text("Alpha (opacity)")).on_hover_text("How strongly the raster shows: 0 = not at all (see-through), 1 = fully");
                ui.add(egui::Slider::new(&mut st.brightness, -1.0..=1.0).text("Brightness")).on_hover_text("Lighten (above 0) or darken (below 0) the raster's colours");
                ui.add(egui::Slider::new(&mut st.contrast, 0.0..=3.0).text("Contrast")).on_hover_text("Spread the raster's colours apart (above 1) or towards mid-grey (below 1); 1 = as it is");
                if (st.brightness != 0.0 || st.contrast != 1.0) && ui.small_button("Reset brightness and contrast").clicked() {
                    st.brightness = 0.0;
                    st.contrast = 1.0;
                }
                let sharp = crate::raster::can_sharpen(&data);
                let why = "Only for photos and satellite pictures. This raster has values or a few flat colours, which sharpening would change";
                ui.add_enabled(sharp, egui::Slider::new(&mut st.sharpen, 0.0..=crate::raster::SHARPEN_MAX).text("Sharpen"))
                    .on_hover_text(
                        "Makes ridges, rivers, tracks and field edges in a satellite picture stand out more crisply. 0 = as it is, around 0.5 suits most places, \
                         1 = very crisp. Above 1 is an extra boost for a bold, etched look: edges get light and dark outlines, \
                         and forest and bare ground can look grainy. 4 is the strongest. Only the light and dark change, not the colours, and no detail is invented",
                    )
                    .on_disabled_hover_text(why);
                if sharp && st.sharpen > 0.0 {
                    ui.add(egui::Slider::new(&mut st.sharpen_radius, 0.5..=5.0).text("Detail size")).on_hover_text(
                        "How big the details are that Sharpen brings out, in cells of the map (or pixels of the picture, when those are larger). \
                         Around 1 picks out the finest lines, such as tracks and streams. 3 to 5 gives more punch to larger shapes, such as ridges and the edges of forests",
                    );
                }
                egui::ComboBox::from_label("Stretch")
                    .selected_text(crate::raster::STRETCHES.iter().find(|(k, _)| *k == st.color_stretch).map(|(_, l)| *l).unwrap_or("None (as stored)"))
                    .show_ui(ui, |ui| {
                        for (k, l) in crate::raster::STRETCHES {
                            ui.selectable_value(&mut st.color_stretch, k.to_string(), *l);
                        }
                    })
                    .response
                    .on_hover_text(
                        "How the raster's values become brightness (or palette colours), as in GIS stretches. None: as stored \
                         (single bands use the value range below). Lowest to highest: the full range. Percent clip: between two percentiles \
                         (2–98 % brightens dark 16-bit satellite images). Standard deviations: the mean ± n spreads. Histogram equalise: \
                         every brightness gets an equal share of the picture. Worked out from each band's own values when it loads.",
                    );
                match st.color_stretch.as_str() {
                    "percent" => {
                        ui.horizontal(|ui| {
                            ui.label("Clip below");
                            ui.add(egui::DragValue::new(&mut st.stretch_low).range(0.0..=49.0).speed(0.1).suffix(" %")).on_hover_text("Values below this percentile become black (or the first colour)");
                            ui.label("above");
                            ui.add(egui::DragValue::new(&mut st.stretch_high).range(51.0..=100.0).speed(0.1).suffix(" %")).on_hover_text("Values above this percentile become white (or the last colour)");
                        });
                    }
                    "stddev" => {
                        ui.add(egui::Slider::new(&mut st.stddev_n, 0.5..=4.0).text("Standard deviations")).on_hover_text("How many standard deviations either side of the mean the stretch covers (ArcGIS uses 2.5)");
                    }
                    _ => {}
                }
                ui.add(egui::Slider::new(&mut st.gamma, 0.2..=4.0).logarithmic(true).text("Gamma")).on_hover_text("Brightness curve after the stretch: above 1 lifts the middle tones, below 1 darkens them");
                histogram_preview(ui, &data, st);
                if !data.colour {
                    egui::ComboBox::from_label("Raster palette")
                        .selected_text(st.palette.clone())
                        .show_ui(ui, |ui| {
                            height_palette_items(ui, &mut st.palette);
                        })
                        .response
                        .on_hover_text("Colours from the lowest to the highest raster value");
                    ui.horizontal(|ui| {
                        ui.label("Values from");
                        let sp = ((data.max - data.min).abs() / 200.0).max(0.001);
                        ui.add(egui::DragValue::new(&mut st.min).speed(sp)).on_hover_text("Raster value that gets the first palette colour");
                        ui.label("to");
                        ui.add(egui::DragValue::new(&mut st.max).speed(sp)).on_hover_text("Raster value that gets the last palette colour");
                        if ui.small_button("Full range").on_hover_text("Use the raster's lowest and highest values").clicked() {
                            st.min = data.min;
                            st.max = data.max;
                        }
                    });
                }
                ui.horizontal(|ui| {
                    ui.radio_value(&mut st.before_shadows, true, "Under the shading").on_hover_text("Blend in first; the sun shadows and slope shading go on top");
                    ui.radio_value(&mut st.before_shadows, false, "On top").on_hover_text("Blend in after the shading, onto the finished map");
                });
                ui.checkbox(&mut st.smooth, "Smooth").on_hover_text("Blend between raster cells; turn off for classes such as land cover so their edges stay crisp");
                if ui.checkbox(&mut st.legend, "Show in the key").on_hover_text("Add the raster's values to the key (titles and labels under Scale bar, north arrow, and key)").changed() && st.legend {
                    key_on = true;
                }
                if st.legend {
                    let has_classes = data.classes.is_some();
                    ui.indent("rkey", |ui| {
                        ui.horizontal(|ui| {
                            ui.label("Key type");
                            if ui
                                .add_enabled(!data.colour, egui::RadioButton::new(st.legend_type == "continuous", "Colour bar"))
                                .on_hover_text("A continuous colour bar with round values along it")
                                .on_disabled_hover_text("A colour picture has colours, not values, so it can't have a colour bar")
                                .clicked()
                            {
                                st.legend_type = "continuous".into();
                            }
                            if ui
                                .add_enabled(has_classes, egui::RadioButton::new(st.legend_type == "discrete", "Separate values"))
                                .on_hover_text("One square per value (or colour), for classes such as land cover")
                                .on_disabled_hover_text("The raster has more than 32 different values or colours, too many to list")
                                .clicked()
                            {
                                st.legend_type = "discrete".into();
                            }
                            if ui.radio(st.legend_type == "auto", "Automatic").on_hover_text("Separate values when there are 32 or fewer, a colour bar otherwise").clicked() {
                                st.legend_type = "auto".into();
                            }
                        });
                        let kind = crate::raster::legend_kind(&data, st);
                        if kind.is_empty() {
                            ui.small(RichText::new("This colour picture has too many colours to list in a key.").color(Color32::from_rgb(200, 120, 0)));
                        }
                    });
                }
                ui.add_enabled(dem_geo && data.geo.is_some(), egui::Checkbox::new(&mut st.stretch, "Ignore the map position"))
                    .on_hover_text("Stretch the raster over the whole map instead of lining it up by its map coordinates")
                    .on_disabled_hover_text("Both files need a map position to be lined up; until then the raster is stretched over the map");
            }
            if key_on {
                self.key_somewhere();
            }
            ui.separator();
            self.colour_layer_controls(ui, lo, hi);
            ui.separator();
            ui.checkbox(&mut self.map.contours, "Contour lines").on_hover_text(tip("Contour lines"));
            if self.map.contours {
                ui.indent("cont", |ui| {
                    let mut by_interval = self.map.contour_interval > 0.0;
                    ui.horizontal(|ui| {
                        if ui.radio_value(&mut by_interval, false, "Number of lines").on_hover_text("Spread a number of lines evenly over the height range").changed()
                            | ui.radio_value(&mut by_interval, true, "Every …").on_hover_text("A line every so many elevation units (e.g. every 50 m), at round heights").changed()
                        {
                            self.map.contour_interval = if by_interval { crate::text::nice_length((hi - lo).abs() / 10.0).max(0.001) } else { 0.0 };
                        }
                    });
                    if by_interval {
                        ui.horizontal(|ui| {
                            ui.label("Interval");
                            ui.add(egui::DragValue::new(&mut self.map.contour_interval).range(0.001..=1.0e6).speed(((hi - lo).abs() / 500.0).max(0.01)))
                                .on_hover_text("Height between contour lines, in the elevation data's units (usually metres). Click and type a value.");
                            ui.small("elevation units");
                        });
                    } else {
                        ui.add(egui::Slider::new(&mut self.map.contour_levels, 2..=60).text("Lines")).on_hover_text(tip("Lines"));
                    }
                    ui.add(egui::Slider::new(&mut self.map.contour_smooth, 0.0..=20.0).text("Smooth lines (cells)"))
                        .on_hover_text("Soften the heights over this many cells before tracing the lines, so they run in smooth curves instead of following every small bump (0 = exact)");
                    ui.add(egui::Slider::new(&mut self.map.contour_alpha, 0.0..=1.0).text("Opacity")).on_hover_text(tip("Opacity"));
                    color_row(ui, "Colour", &mut self.map.contour_color);
                });
            }
        });

        egui::CollapsingHeader::new(self.hdr("Sun and shadows")).default_open(false).show(ui, |ui| {
            reset_button(ui, &mut self.reset_ask, "Sun and shadows");
            ui.horizontal(|ui| {
                sun_widget(ui, &mut self.map.sun_angle, &mut self.map.sun_altitude);
                ui.vertical(|ui| {
                    ui.add(egui::Slider::new(&mut self.map.sun_angle, 0.0..=360.0).text("Direction °")).on_hover_text(tip("Direction °"));
                    ui.add(egui::Slider::new(&mut self.map.sun_altitude, 0.5..=90.0).text("Height °")).on_hover_text(tip("Height °"));
                    ui.small("0° = north, 90° = east");
                });
            });
            ui.separator();
            ui.checkbox(&mut self.map.ray, "Cast shadows (ray traced)").on_hover_text(tip("Cast shadows (ray traced)"));
            if self.map.ray {
                ui.indent("ray", |ui| {
                    ui.add(egui::Slider::new(&mut self.map.ray_darken, 0.0..=1.0).text("Darkest shadow")).on_hover_text("0 = black shadows, 1 = no shadows");
                    ui.add(egui::Slider::new(&mut self.map.light_width, 0.1..=20.0).logarithmic(true).text("Sun size ° (softness)")).on_hover_text(tip("Sun size ° (softness)"));
                    ui.checkbox(&mut self.map.ray_lambert, "Include slope lighting").on_hover_text(tip("Include slope lighting"));
                });
            }
            ui.checkbox(&mut self.map.lamb, "Slope lighting (Lambert)").on_hover_text(tip("Slope lighting (Lambert)"));
            if self.map.lamb {
                ui.indent("lamb", |ui| {
                    ui.add(egui::Slider::new(&mut self.map.lamb_darken, 0.0..=1.0).text("Darkest slope")).on_hover_text(tip("Darkest slope"));
                });
            }
            ui.checkbox(&mut self.map.ambient, "Ambient occlusion (sky shading)").on_hover_text("Darkens valleys and creases. Slow on big maps.");
            if self.map.ambient {
                ui.indent("amb", |ui| {
                    ui.add(egui::Slider::new(&mut self.map.ambient_strength, 1.0..=4.0).text("Strength")).on_hover_text(
                        "How strongly valleys, gullies and hollows darken. 1 = rayshader's own, faint occlusion; 2.5 (the default) takes the most \
                         enclosed ground to about a third of its light; higher is deeper still. Open ground stays lit.",
                    );
                    ui.add(egui::Slider::new(&mut self.map.ambient_darken, 0.0..=1.0).text("Darkest")).on_hover_text(tip("Darkest"));
                    ui.add(egui::Slider::new(&mut self.map.ambient_sunbreaks, 3..=48).text("Directions")).on_hover_text(tip("Directions"));
                    ui.add(egui::Slider::new(&mut self.map.ambient_maxsearch, 5.0..=200.0).text("Search distance")).on_hover_text(tip("Search distance"));
                });
            }
        });

        egui::CollapsingHeader::new(self.hdr("Water")).default_open(false).show(ui, |ui| {
            reset_button(ui, &mut self.reset_ask, "Water");
            ui.add(egui::Slider::new(&mut self.map.water_level, lo..=hi).text("Water level"))
                .on_hover_text("Elevation of the sea or lake surface, used by the map and the 3D water");
            ui.checkbox(&mut self.map.water2d, "Water in 2D").on_hover_text(tip("Water in 2D"));
            if self.map.water2d {
                ui.indent("w2", |ui| {
                    ui.radio_value(&mut self.map.water_by_level, true, "Everything below the water level").on_hover_text(tip("Everything below the water level"));
                    ui.radio_value(&mut self.map.water_by_level, false, "Detect flat areas (lakes)").on_hover_text(tip("Detect flat areas (lakes)"));
                    if !self.map.water_by_level {
                        ui.add(egui::Slider::new(&mut self.map.water_cutoff, 0.95..=0.99999).text("Flatness")).on_hover_text(tip("Flatness"));
                        ui.checkbox(&mut self.map.water_flat_below, "Only at or below the water level").on_hover_text(tip("Only at or below the water level"));
                    }
                    ui.add(egui::Slider::new(&mut self.map.water_min_area, 0.0..=((self.hm.w * self.hm.h) as f32 / 20.0)).text("Smallest area (0 = auto)")).on_hover_text(tip("Smallest area (0 = auto)"));
                    named_or_color(ui, "wc2", "Colour", &mut self.map.water_color, &["imhof1", "imhof2", "imhof3", "imhof4", "desert", "bw", "unicorn"]);
                });
            }
            ui.checkbox(&mut self.view.water, "Water in 3D").on_hover_text(tip("Water in 3D"));
            if self.view.water {
                ui.indent("w3", |ui| {
                    named_or_color(ui, "wc3", "Colour", &mut self.view.watercolor, &["dodgerblue", "lightblue", "imhof1", "imhof2", "imhof3", "imhof4", "desert", "bw"]);
                    ui.add(egui::Slider::new(&mut self.view.wateralpha, 0.0..=1.0).text("Opacity")).on_hover_text(tip("Opacity"));
                    let mut lines = self.view.waterlinecolor.is_some();
                    if ui.checkbox(&mut lines, "Shoreline").on_hover_text(tip("Shoreline")).changed() {
                        self.view.waterlinecolor = if lines { Some("#bfe6e3".into()) } else { None };
                    }
                    if let Some(c) = &mut self.view.waterlinecolor {
                        color_row(ui, "Line colour", c);
                        ui.add(egui::Slider::new(&mut self.view.waterlinealpha, 0.0..=1.0).text("Line opacity")).on_hover_text(tip("Line opacity"));
                        ui.add(egui::Slider::new(&mut self.view.waterline_width, 0.5..=10.0).text("Line thickness"))
                            .on_hover_text("Thickness of the shoreline and water-edge lines, in pixels (the base edge lines have their own Line width)");
                    }
                    ui.checkbox(&mut self.view.water_shader, "Water shader")
                        .on_hover_text(
                            "Water shading after Terragen's water shader: clear in the shallows and darker with depth, light patterns on shallow beds, \
                             foam along the shore, sunlit ripples with glints, calm and windy patches, and the land and sky mirrored in the water \
                             (more strongly the lower you look across it).",
                        );
                    if self.view.water_shader {
                        ui.indent("wshader", |ui| {
                            color_row(ui, "Deep water colour", &mut self.view.water_deep_color);
                            ui.checkbox(&mut self.view.water_deep_sim, "Simulate deep water").on_hover_text(
                                "For lakes and seas in elevation data made from satellites, which show only the flat water surface with no bed, so the \
                                 water looks shallow everywhere: the water is taken to deepen away from the shore, turning to the deep colour a little way out",
                            );
                            let span = (hi - lo).abs().max(1.0);
                            let mut auto = self.view.water_depth_scale <= 0.0;
                            ui.horizontal(|ui| {
                                if ui.checkbox(&mut auto, "Automatic depth").on_hover_text("Reach the deep colour over 8% of the elevation range").changed() {
                                    self.view.water_depth_scale = if auto { 0.0 } else { (span * 0.08).max(1.0).round() };
                                }
                                if !auto {
                                    ui.add(egui::DragValue::new(&mut self.view.water_depth_scale).range(0.01..=1.0e6).speed(span / 300.0))
                                        .on_hover_text("Depth (in elevation units) over which the water turns from the water colour to the deep colour");
                                }
                            });
                            ui.add(egui::Slider::new(&mut self.view.water_foam, 0.0..=1.0).text("Shore foam")).on_hover_text("Foam where the water is shallow along the shore");
                            ui.add(egui::Slider::new(&mut self.view.water_waves, 0.0..=1.0).text("Ripples")).on_hover_text("How strongly small waves catch the light");
                            ui.add(egui::Slider::new(&mut self.view.water_wave_size, 1.0..=40.0).logarithmic(true).text("Ripple size")).on_hover_text("Size of the ripples, in cells");
                            ui.add(egui::Slider::new(&mut self.view.water_glint, 0.0..=1.0).text("Sun glints")).on_hover_text("Bright sparkles where the ripples mirror the sun (direction from Sun and shadows)");
                            ui.add(egui::Slider::new(&mut self.view.water_wind, 0.0..=1.0).text("Wind patches"))
                                .on_hover_text("Calm, glassy stretches of water between rippled ones, as wind gusts leave them; the calm parts mirror the land sharply. 0 = ripples everywhere alike");
                            ui.add(egui::Slider::new(&mut self.view.water_caustics, 0.0..=1.0).text("Caustics"))
                                .on_hover_text("Bright rippling threads of light on the bed of shallow water, fading as it deepens");
                            ui.add(egui::Slider::new(&mut self.view.water_sky, 0.0..=1.0).text("Reflections"))
                                .on_hover_text("The land and sky mirrored in the water: faint when looking straight down, strong when looking across it (as real water does), broken up by the ripples. 0 = none");
                            ui.add_enabled(self.view.water_sky > 0.0, egui::Checkbox::new(&mut self.view.water_cloud_refl, "Reflect the clouds"))
                                .on_hover_text("The 3D cloud layers are mirrored in the water too (with Reflections above 0)");
                        });
                    }
                });
            }
        });

        egui::CollapsingHeader::new(self.hdr("Clouds")).default_open(false).show(ui, |ui| {
            reset_button(ui, &mut self.reset_ask, "Clouds");
            ui.checkbox(&mut self.clouds3d, "Clouds in 3D").on_hover_text(tip("Clouds in 3D"));
            ui.checkbox(&mut self.map.cloud_shadows, "Cloud shadows on the ground").on_hover_text(tip("Cloud shadows on the ground"));
            let c = &mut self.map.clouds;
            let top = (hi * 3.0).max(lo + span * 3.0).max(500.0);
            // --- cloud types: one click sets the look (the plain one is rayshader's)
            ui.label(RichText::new("Cloud type").strong());
            ui.horizontal_wrapped(|ui| {
                // (name, tip, cover, frequency, layers, taper, sharpness, warp, wisps, light, silver, sky, streak, density, darkness, altitude)
                type Preset = (&'static str, &'static str, f32, f32, usize, f32, f32, f32, f32, f32, f32, f32, f32, f32, f32, Option<(f32, f32)>);
                let presets: [Preset; 5] = [
                    ("Plain", "The basic cloud look (all the shape and light extras off)", 0.5, 0.005, 15, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, None),
                    ("Cumulus", "Heaped, cauliflower-topped fair-weather clouds with flat bases", 0.58, 0.004, 20, 0.7, 0.5, 0.5, 0.3, 0.5, 0.5, 0.4, 0.0, 1.0, 1.0, None),
                    ("Stratocumulus", "A low, lumpy sheet of grey and white patches", 0.65, 0.006, 10, 0.3, 0.3, 0.7, 0.2, 0.4, 0.3, 0.5, 0.0, 1.0, 1.0, None),
                    ("Altocumulus", "Mid-level fields of small rounded puffs", 0.5, 0.012, 8, 0.4, 0.7, 0.3, 0.5, 0.6, 0.6, 0.3, 0.0, 1.0, 1.0, None),
                    (
                        "Cirrus",
                        "High, thin, wispy streaks of ice cloud (mares' tails); moves the layer up high",
                        0.55, 0.02, 3, 0.0, 0.0, 0.5, 0.6, 0.9, 0.7, 0.3, 0.85, 0.7, 0.3, Some((top * 1.1, top * 1.14)),
                    ),
                ];
                for (name, tipx, cover, freq, layers, taper, sharp, warp, wisps, light, silver, sky, streak, density, dark, alt) in presets {
                    if ui.small_button(name).on_hover_text(tipx).clicked() {
                        c.cloud_cover = cover;
                        c.frequency = freq;
                        c.layers = layers;
                        c.taper = taper;
                        c.edge_sharpness = sharp;
                        c.warp = warp;
                        c.wisps = wisps;
                        c.light_propagation = light;
                        c.silver_lining = silver;
                        c.sky_light = sky;
                        c.streak = streak;
                        c.density = density;
                        c.attenuation_coef = dark;
                        if let Some((b, t)) = alt {
                            c.start_altitude = b;
                            c.end_altitude = t;
                        }
                    }
                }
            });
            ui.separator();
            // --- where the clouds are
            ui.label(RichText::new("Height and amount").strong());
            // both on the same scale so their handles line up
            ui.add(egui::Slider::new(&mut c.start_altitude, lo..=top * 1.5).text("Cloud base"))
                .on_hover_text("Elevation of the bottom of the cloud layer, in the same units as the map's heights");
            ui.add(egui::Slider::new(&mut c.end_altitude, lo..=top * 1.5).text("Cloud top"))
                .on_hover_text("Elevation of the top of the cloud layer (same scale as Cloud base)");
            ui.add(egui::Slider::new(&mut c.cloud_cover, 0.0..=1.0).text("Cover")).on_hover_text(tip("Cover"));
            ui.add(egui::Slider::new(&mut c.layers, 1..=30).text("Layers")).on_hover_text(tip("Layers"));
            ui.add(egui::Slider::new(&mut c.density, 0.05..=2.0).logarithmic(true).text("Thickness"))
                .on_hover_text("How thick and solid the cloud looks: 1 = normal; lower is thin and see-through (cirrus), higher is dense");
            ui.checkbox(&mut c.fill_between, "Smooth between layers")
                .on_hover_text("Fill the gaps between the cloud layers with blended in-between sheets and fade them at the map's edge, so clouds seen from the side look solid instead of sliced (off = separate sheets, a little faster)");
            ui.separator();
            // --- shape
            ui.label(RichText::new("Shape").strong());
            ui.add(egui::Slider::new(&mut c.frequency, 0.0005..=0.05).logarithmic(true).text("Cloud size (frequency)"))
                .on_hover_text("Lower = larger, smoother clouds");
            ui.add(egui::Slider::new(&mut c.fractal_levels, 1..=32).text("Fluffiness (detail)")).on_hover_text(tip("Fluffiness (detail)"));
            ui.add(egui::Slider::new(&mut c.taper, 0.0..=1.0).text("Taper top and base")).on_hover_text("Thinner, smaller cloud towards the top (rounded crowns like cumulus) and a little at the base");
            ui.add(egui::Slider::new(&mut c.edge_sharpness, 0.0..=1.0).text("Edge sharpness")).on_hover_text("0 = soft hazy fades; 1 = crisp cloud edges");
            ui.add(egui::Slider::new(&mut c.warp, 0.0..=1.0).text("Billow (warp)")).on_hover_text("Swirl the pattern into billowing, cauliflower shapes instead of plain blobs");
            ui.add(egui::Slider::new(&mut c.wisps, 0.0..=1.0).text("Wisps")).on_hover_text("Fine wispy fraying along the thin edges of the clouds");
            ui.add(egui::Slider::new(&mut c.streak, 0.0..=1.0).text("Streaks")).on_hover_text("Draw the clouds out into long fibrous strands, like cirrus mares' tails");
            if c.streak > 0.0 {
                ui.add(egui::Slider::new(&mut c.streak_direction, 0.0..=179.0).text("Streaks run towards °")).on_hover_text("Compass direction the strands run along: 0 north-south, 90 east-west");
            }
            ui.add(egui::Slider::new(&mut c.seed, 0..=1000).text("Cloud seed")).on_hover_text("Each number makes a different cloud pattern");
            ui.separator();
            // --- light
            ui.label(RichText::new("Light").strong());
            ui.add(egui::Slider::new(&mut c.attenuation_coef, 0.0..=10.0).text("Darkness")).on_hover_text(tip("Darkness"));
            ui.add(egui::Slider::new(&mut c.light_propagation, 0.0..=1.0).text("Light propagation")).on_hover_text("How deep sunlight reaches into the cloud: 0 = lower parts go dark, 1 = bright all through");
            ui.add(egui::Slider::new(&mut c.silver_lining, 0.0..=1.0).text("Silver lining")).on_hover_text("Glowing thin edges, as when sunlight shines through the cloud's fringes");
            ui.add(egui::Slider::new(&mut c.sky_light, 0.0..=1.0).text("Sky light")).on_hover_text("Light from the blue sky in the shaded parts of the clouds, instead of plain grey");
            if c.sky_light > 0.0 {
                color_row(ui, "Sky colour", &mut c.sky_tint);
            }
            ui.add(egui::Slider::new(&mut c.sun_altitude, 1.0..=90.0).text("Cloud sun height °")).on_hover_text(tip("Cloud sun height °"));
            ui.add(egui::Slider::new(&mut c.sun_angle, 0.0..=360.0).text("Cloud sun direction °")).on_hover_text(tip("Cloud sun direction °"));
            ui.separator();
            // --- movement
            ui.label(RichText::new("Movement").strong());
            ui.add(egui::Slider::new(&mut c.time, 0.0..=100.0).clamp_to_range(false).text("Cloud time"))
                .on_hover_text("Slide to make the clouds evolve and change shape. Type a bigger number in the box to go further.");
            ui.add(egui::Slider::new(&mut c.drift_speed, 0.0..=20.0).text("Drift speed")).on_hover_text("The clouds travel as Cloud time goes on: cells per unit of time (turntable films with changing time show them drifting)");
            if c.drift_speed > 0.0 {
                ui.add(egui::Slider::new(&mut c.drift_heading, 0.0..=359.0).text("Drift towards °")).on_hover_text("Compass direction the clouds travel towards: 0 north, 90 east");
            }
            ui.horizontal(|ui| {
                ui.label("Move x");
                ui.add(egui::DragValue::new(&mut c.offset_x).speed(2.0)).on_hover_text("Slide the cloud pattern east-west, in cells");
                ui.label("y");
                ui.add(egui::DragValue::new(&mut c.offset_y).speed(2.0)).on_hover_text("Slide the cloud pattern north-south, in cells");
            });
            ui.separator();
            // --- shadows and lines
            ui.label(RichText::new("Shadows and lines").strong());
            ui.add(egui::Slider::new(&mut self.view.shore_through_clouds, 0.0..=1.0).text("Shorelines through clouds"))
                .on_hover_text("0 = clouds hide the shorelines like the ground; 1 = shorelines always show on top");
            ui.add(egui::Slider::new(&mut self.view.edge_through_clouds, 0.0..=1.0).text("Edge lines through clouds"))
                .on_hover_text("0 = clouds hide the base edge lines; 1 = edge lines always show on top");
            if self.map.cloud_shadows {
                ui.add(egui::Slider::new(&mut self.map.cloud_shadow_darken, 0.0..=1.0).text("Shadow: darkest")).on_hover_text(tip("Shadow: darkest"));
                ui.add(egui::Slider::new(&mut self.map.cloud_shadow_sun, 1.0..=90.0).text("Shadow sun height °")).on_hover_text(tip("Shadow sun height °"));
            }
        });

        // (JT_OPEN=mist opens it, scrolled to, for automatic checks)
        let mist_check = self.shot.is_some() && std::env::var("JT_OPEN").as_deref() == Ok("mist");
        egui::CollapsingHeader::new(self.hdr("Mist and haze")).default_open(false).open(mist_check.then_some(true)).show(ui, |ui| {
            if mist_check {
                ui.scroll_to_cursor(Some(egui::Align::TOP));
            }
            reset_button(ui, &mut self.reset_ask, "Mist and haze");
            let m = &mut self.view.mist;
            ui.checkbox(&mut m.on, "Mist in the valleys").on_hover_text(
                "Low mist that pools on valley floors and over water and leaves the hills standing clear. Shown in the 3D view and everything made from it \
                 (pictures, films, web pages), not on the flat 2D map",
            );
            if m.on {
                ui.indent("mist", |ui| {
                    ui.add(egui::Slider::new(&mut m.amount, 0.0..=1.0).text("Mist thickness"))
                        .on_hover_text("How much the mist hides: 0 = clear air, about 0.4 = a thin veil, 1 = the valley floors vanish under it");
                    ui.add(egui::Slider::new(&mut m.depth, 0.02..=1.0).logarithmic(true).text("Mist height")).on_hover_text(
                        "How high the mist stands above the valley floors, as a share of the height from the lowest to the highest ground: 0.05 hugs the ground, \
                         0.2 fills the valleys, 0.5 or more leaves only the summits clear",
                    );
                    ui.add(egui::Slider::new(&mut m.settle, 0.0..=1.0).text("Keep to the valleys")).on_hover_text(
                        "Where the mist lies: 1 = only on low, level ground and over water, 0 = an even blanket over slopes and high ground too",
                    );
                    ui.add(egui::Slider::new(&mut m.patchiness, 0.0..=1.0).text("Mist patches"))
                        .on_hover_text("0 = one unbroken sheet of mist, 1 = separate drifting banks with clear gaps between them");
                    ui.add(egui::Slider::new(&mut m.patch_size, 0.03..=1.0).logarithmic(true).text("Patch size"))
                        .on_hover_text("How large the banks of mist are, as a share of the map's longer side: small = many little wisps, large = a few broad banks");
                    ui.add(egui::Slider::new(&mut m.seed, 0..=1000).text("Mist pattern")).on_hover_text("Each number places the banks and gaps differently. Try a few until the parts you want to show are clear");
                    color_row(ui, "Mist colour", &mut m.color);
                });
            }
            ui.separator();
            let background = self.view.background.clone();
            let h = &mut self.view.haze;
            ui.checkbox(&mut h.on, "Haze in the distance").on_hover_text(
                "Land fades softly the farther it is from you, which gives a sense of great size. It follows the camera as you turn the model. Strongest \
                 when looking across the land from low down, faint when looking straight down. The base, scale bar, north arrow, points and labels stay clear",
            );
            if h.on {
                ui.indent("haze", |ui| {
                    ui.add(egui::Slider::new(&mut h.amount, 0.0..=1.0).text("Haze strength"))
                        .on_hover_text("How much the farthest land fades: 0 = not at all, 0.3 = a clear day, 0.6 = a hazy one, 1 = it disappears");
                    ui.add(egui::Slider::new(&mut h.start, 0.0..=0.95).text("Haze begins at"))
                        .on_hover_text("How far into the land the haze starts: 0 = at the edge nearest to you, 0.5 = halfway across. Raise it to keep the foreground crisp");
                    let mut follow = h.color == crate::mist::BACKGROUND;
                    if ui
                        .checkbox(&mut follow, "Match the background")
                        .on_hover_text("The far land melts into the colour behind the model, and follows it when you change the background. Untick to choose a haze colour of your own")
                        .changed()
                    {
                        h.color = if follow { crate::mist::BACKGROUND.into() } else { background };
                    }
                    if !follow {
                        color_row(ui, "Haze colour", &mut h.color);
                    }
                });
            }
        });

        // (JT_OPEN=scene opens it, scrolled to the base, for automatic checks)
        let scene_check = self.shot.is_some() && std::env::var("JT_OPEN").as_deref() == Ok("scene");
        egui::CollapsingHeader::new(self.hdr("Change 3D scene and camera")).default_open(false).open(scene_check.then_some(true)).show(ui, |ui| {
            reset_button(ui, &mut self.reset_ask, "Change 3D scene and camera");
            if self.view_locked {
                ui.small("The view is locked (Lock view, at the top): untick it to change the camera here")
                    .on_hover_text("Lock view keeps the 3D view where it is, so these camera controls are greyed out until it is unticked");
            }
            ui.add_enabled_ui(!self.view_locked, |ui| {
                ui.add(egui::Slider::new(&mut self.cam.theta, -180.0..=360.0).text("Turn (theta)")).on_hover_text(tip("Turn (theta)"));
                ui.add(egui::Slider::new(&mut self.cam.phi, -89.0..=89.0).text("Tilt (phi)")).on_hover_text(tip("Tilt (phi)"));
                ui.add(egui::Slider::new(&mut self.cam.zoom, 0.05..=4.0).logarithmic(true).text("Zoom")).on_hover_text(tip("Zoom"));
                ui.add(egui::Slider::new(&mut self.cam.fov, 0.0..=120.0).text("Field of view (0 = flat)")).on_hover_text(tip("Field of view (0 = flat)"));
                if ui.button("Reset camera").on_hover_text(tip("Reset camera")).clicked() {
                    self.cam = Camera::default();
                }
            });
            ui.separator();
            color_row(ui, "Background", &mut self.view.background);
            ui.checkbox(&mut self.view.solid, "Solid base").on_hover_text(tip("Solid base"));
            if self.view.solid {
                ui.indent("base", |ui| {
                    if scene_check {
                        ui.scroll_to_cursor(Some(egui::Align::TOP));
                    }
                    color_row(ui, "Base colour", &mut self.view.solidcolor);
                    ui.horizontal(|ui| {
                        if ui.button("Picture on the sides…").on_hover_text("Cover the sides of the base with a PNG or JPEG picture").clicked() {
                            if let Some(p) = crate::dialog::FileDialog::new().set_title("Picture on the sides").add_filter("Picture", &["png", "jpg", "jpeg"]).pick_file() {
                                self.load_base_picture(&p);
                            }
                        }
                        if self.base_src.is_some() && ui.button("Remove").on_hover_text(tip("Remove")).clicked() {
                            self.base_src = None;
                            self.base_adjusted = None;
                        }
                    });
                    if let Some((path, _)) = &self.base_src {
                        let name = Path::new(path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                        ui.small(format!("Picture: {name}"));
                        let l = &mut self.base_look;
                        ui.add(egui::Slider::new(&mut l.saturation, 0.0..=2.0).text("Saturation")).on_hover_text(tip("Saturation"));
                        ui.add(egui::Slider::new(&mut l.contrast, 0.0..=2.0).text("Contrast")).on_hover_text(tip("Contrast"));
                        ui.add(egui::Slider::new(&mut l.brightness, -0.5..=0.5).text("Brightness")).on_hover_text(tip("Brightness"));
                        color_row(ui, "Tint colour", &mut l.tint);
                        ui.add(egui::Slider::new(&mut l.tint_strength, 0.0..=1.0).text("Tint strength")).on_hover_text(tip("Tint strength"));
                        ui.add(egui::Slider::new(&mut l.darken_bottom, 0.0..=1.0).text("Darken towards the bottom")).on_hover_text(tip("Darken towards the bottom"));
                        ui.add(egui::Slider::new(&mut l.fade, 0.0..=1.0).text("Fade"))
                            .on_hover_text("Fade the picture into the base colour: 0 = the picture as is, 1 = only the base colour shows");
                        ui.checkbox(&mut l.keep_shape, "Keep the picture's shape").on_hover_text("On: the picture keeps its proportions and repeats around the base. Off: it is stretched to fit.");
                        if l.keep_shape {
                            ui.add(egui::Slider::new(&mut l.size, 0.1..=3.0).logarithmic(true).text("Picture size"))
                                .on_hover_text("1 = as tall as the base; smaller pictures also repeat downwards");
                        } else {
                            ui.add(egui::Slider::new(&mut l.repeats, 0.25..=12.0).logarithmic(true).text("Repeats around the base")).on_hover_text(tip("Repeats around the base"));
                        }
                        if ui.button("Reset look").on_hover_text(tip("Reset look")).clicked() {
                            *l = crate::grid::PictureLook::default();
                        }
                    }
                    strata_ui(ui, &mut self.view, self.base_src.is_some());
                    let mut edge = self.view.solidlinecolor.is_some();
                    if ui.checkbox(&mut edge, "Edge lines").on_hover_text(tip("Edge lines")).changed() {
                        self.view.solidlinecolor = if edge { Some("grey30".into()) } else { None };
                    }
                    if let Some(c) = &mut self.view.solidlinecolor {
                        ui.indent("edge_lines", |ui| {
                            color_row(ui, "Line colour", c);
                            ui.add(egui::Slider::new(&mut self.view.linewidth, 0.25..=8.0).step_by(0.25).text("Edge line width"))
                                .on_hover_text("Thickness of the lines along the model's edges, in pixels of the 3D view (default 2). Below 1 the line is drawn fainter; saved pictures scale it with their sharpness.");
                        });
                    }
                    // shown as a thickness below the lowest point (bigger = thicker); stored as
                    // rayshader's soliddepth (the elevation of the base bottom)
                    let mut auto = self.view.soliddepth.is_none();
                    if ui
                        .checkbox(&mut auto, "Automatic base thickness")
                        .on_hover_text("On: the base reaches two fifths of the map's height range below its lowest point. Off: set the thickness yourself with the slider below")
                        .changed()
                    {
                        self.view.soliddepth = if auto { None } else { Some(lo - span * 0.4) };
                    }
                    if let Some(d) = self.view.soliddepth {
                        let mut thick = (lo - d).max(0.0);
                        let max_t = (span * 2.0).max(thick).max(1.0);
                        if ui
                            .add(egui::Slider::new(&mut thick, 0.0..=max_t).text("Base thickness"))
                            .on_hover_text("How far the base reaches below the lowest point of the map, in elevation units (e.g. metres)")
                            .changed()
                        {
                            self.view.soliddepth = Some(lo - thick);
                        }
                    }
                });
            }
            egui::ComboBox::from_label("Base shape").selected_text(self.view.baseshape.clone()).show_ui(ui, |ui| {
                for s in ["rectangle", "circle", "hex"] {
                    ui.selectable_value(&mut self.view.baseshape, s.to_string(), s);
                }
            })
            .response
            .on_hover_text("Outline of the 3D model: the whole rectangle, or a circle or hexagon cut from its middle");
            ui.checkbox(&mut self.view.shadow, "Shadow under the model").on_hover_text(tip("Shadow under the model"));
            if self.view.shadow {
                ui.indent("sh", |ui| {
                    ui.add(egui::Slider::new(&mut self.view.shadow_darkness, 0.0..=1.0).text("Shadow lightness")).on_hover_text(tip("Shadow lightness"));
                });
            }
            ui.add(egui::Slider::new(&mut self.smooth, 1..=4).text("Smooth edges"))
                .on_hover_text("1 = off. Higher values take more samples per pixel for smoother edges (slower). Snapshots always use at least 3.");
        });

        self.vector_section(ui);
        self.objects_section(ui);

        egui::CollapsingHeader::new(self.hdr("Scale bar, north arrow, and key")).default_open(false).show(ui, |ui| {
            reset_button(ui, &mut self.reset_ask, "Scale bar, north arrow, and key");
            if !self.cell_known {
                ui.small(RichText::new("Set the cell size under Elevation data so the bar shows real distances.").color(Color32::from_rgb(200, 120, 0)));
            }
            let units = ["auto", "m", "km", "mi", "ft"];
            ui.horizontal(|ui| {
                ui.label("Label font");
                let mut f = self.view.label_font.clone();
                egui::ComboBox::from_id_salt("labelfont").selected_text(f.clone()).width(140.0).show_ui(ui, |ui| {
                    for (name, _) in crate::text::FONT_CHOICES {
                        ui.selectable_value(&mut f, name.to_string(), *name);
                    }
                })
                .response
                .on_hover_text("Font for the scale bar and north arrow labels on the map, the 3D view and saved pictures. Arial, Verdana and Calibri are sans-serif; Times New Roman and Georgia are serif; Pixel is a small blocky font.");
                if f != self.view.label_font {
                    self.view.label_font = f.clone();
                    self.map.scalebar.font = f.clone();
                    self.map.compass.font = f;
                }
            });
            ui.checkbox(&mut self.map.scalebar.show, "Scale bar on the 2D map")
                .on_hover_text("A striped distance bar drawn on the flat map");
            if self.map.scalebar.show {
                ui.indent("sb2", |ui| {
                    let b = &mut self.map.scalebar;
                    ui.horizontal(|ui| {
                        ui.label("Length");
                        ui.add(egui::DragValue::new(&mut b.length).range(0.0..=1.0e7).speed(10.0).suffix(" m"))
                            .on_hover_text("Length of the bar in metres. 0 = automatic: a round distance about a quarter of the map width");
                        egui::ComboBox::from_id_salt("sb2unit").selected_text(b.unit.clone()).width(60.0).show_ui(ui, |ui| {
                            for u in units {
                                ui.selectable_value(&mut b.unit, u.to_string(), u);
                            }
                        })
                        .response
                        .on_hover_text("Unit for the labels: auto picks metres or kilometres");
                    });
                    ui.add(egui::Slider::new(&mut b.x, 0.0..=0.95).text("Across")).on_hover_text("Left end of the bar, as a share of the map width from the left edge");
                    ui.add(egui::Slider::new(&mut b.y, 0.0..=0.95).text("Up")).on_hover_text("Bottom of the bar, as a share of the map height from the bottom edge");
                    ui.add(egui::Slider::new(&mut b.thickness, 0.01..=0.3).text("Thickness")).on_hover_text("Bar thickness as a share of its length (default 1/20)");
                    ui.add(egui::Slider::new(&mut b.segments, 1..=10).text("Stripes")).on_hover_text("Number of alternating coloured stripes in the bar");
                    ui.add(egui::Slider::new(&mut b.text_size, 0.5..=4.0).text("Text size")).on_hover_text("Size of the distance labels");
                    ui.checkbox(&mut b.halo, "Outline the text").on_hover_text("A contrasting outline around the labels so they read on any background");
                    color_row(ui, "First colour", &mut b.color1);
                    color_row(ui, "Second colour", &mut b.color2);
                    color_row(ui, "Text colour", &mut b.text_color);
                    color_row(ui, "Border colour", &mut b.border_color);
                });
            }
            ui.checkbox(&mut self.view.scalebar, "Scale bar beside the 3D model")
                .on_hover_text("A striped bar along one edge of the 3D model with its length written at the end");
            if self.view.scalebar {
                ui.indent("sb3", |ui| {
                    let v = &mut self.view;
                    ui.horizontal(|ui| {
                        ui.label("Side");
                        for p in ["N", "E", "S", "W"] {
                            ui.selectable_value(&mut v.sb_position, p.to_string(), p).on_hover_text(match p {
                                "N" => "Along the north edge",
                                "E" => "Along the east edge",
                                "S" => "Along the south edge",
                                _ => "Along the west edge",
                            });
                        }
                    });
                    ui.add(egui::Slider::new(&mut v.sb_scale_length, 0.05..=1.0).text("Length (share of edge)"))
                        .on_hover_text("How much of the edge the bar covers: 1 = the whole side");
                    ui.add(egui::Slider::new(&mut v.sb_distance, 0.0..=5.0).text("Distance from model"))
                        .on_hover_text("Move the scale bar further from (or closer to) the model: 1 = the default gap of 1/10 of the side");
                    ui.add(egui::Slider::new(&mut v.sb_shift_y, -1.0..=1.0).text("Up / down"))
                        .on_hover_text("Raise (+) or lower (−) the scale bar, as a share of the model's longer side. 0 = level with the highest point");
                    ui.add(egui::Slider::new(&mut v.sb_segments, 1..=30).text("Stripes")).on_hover_text("Number of alternating coloured pieces (default 10)");
                    ui.add(egui::Slider::new(&mut v.sb_text_size, 0.5..=4.0).text("Text size")).on_hover_text("Size of the end labels");
                    ui.horizontal(|ui| {
                        ui.label("Unit");
                        egui::ComboBox::from_id_salt("sb3unit").selected_text(v.sb_unit.clone()).width(60.0).show_ui(ui, |ui| {
                            for u in units {
                                ui.selectable_value(&mut v.sb_unit, u.to_string(), u);
                            }
                        })
                        .response
                        .on_hover_text("Unit for the length label: auto picks metres or kilometres");
                    });
                    let mut custom = v.sb_limits.is_some();
                    if ui
                        .checkbox(&mut custom, "Custom end labels")
                        .on_hover_text("Write your own numbers at the two ends instead of the measured length")
                        .changed()
                    {
                        v.sb_limits = if custom { Some([0.0, 10.0]) } else { None };
                    }
                    if let Some(l) = &mut v.sb_limits {
                        ui.horizontal(|ui| {
                            ui.add(egui::DragValue::new(&mut l[0]).speed(0.5)).on_hover_text("Label at the start of the bar");
                            ui.label("to");
                            ui.add(egui::DragValue::new(&mut l[1]).speed(0.5)).on_hover_text("Label at the end of the bar (the unit is added)");
                        });
                    }
                    color_row(ui, "First colour", &mut v.sb_color_first);
                    color_row(ui, "Second colour", &mut v.sb_color_second);
                    color_row(ui, "Text colour", &mut v.sb_color_text);
                });
            }
            ui.separator();
            ui.checkbox(&mut self.map.compass.show, "North arrow on the 2D map")
                .on_hover_text("A north arrow drawn on the flat map");
            if self.map.compass.show {
                ui.indent("na2", |ui| {
                    let c = &mut self.map.compass;
                    ui.add(egui::Slider::new(&mut c.x, 0.0..=1.0).text("Across")).on_hover_text("Centre of the arrow, as a share of the map width from the left edge");
                    ui.add(egui::Slider::new(&mut c.y, 0.0..=1.0).text("Up")).on_hover_text("Centre of the arrow, as a share of the map height from the bottom edge");
                    ui.add(egui::Slider::new(&mut c.size, 0.01..=0.25).text("Size")).on_hover_text("Radius of the arrow as a share of the map size (default 0.05)");
                    ui.add(egui::Slider::new(&mut c.bearing, -180.0..=180.0).text("Turn °"))
                        .on_hover_text("Turn the arrow if north isn't straight up on your map");
                    ui.add(egui::Slider::new(&mut c.text_size, 0.5..=4.0).text("\"N\" size")).on_hover_text("Size of the N letter");
                    ui.checkbox(&mut c.ring, "Ring").on_hover_text("Draw a circle around the arrow");
                    color_row(ui, "Light half", &mut c.color1);
                    color_row(ui, "Dark half", &mut c.color2);
                    color_row(ui, "Letter colour", &mut c.text_color);
                    color_row(ui, "Outline colour", &mut c.border_color);
                });
            }
            ui.checkbox(&mut self.view.compass, "North arrow beside the 3D model")
                .on_hover_text("A compass disc with a north arrow next to the 3D model");
            if self.view.compass {
                ui.indent("na3", |ui| {
                    let v = &mut self.view;
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Corner");
                        for p in ["NW", "N", "NE", "E", "SE", "S", "SW", "W"] {
                            ui.selectable_value(&mut v.compass_position, p.to_string(), p)
                                .on_hover_text("Where the compass sits around the model (default SE)");
                        }
                    });
                    ui.add(egui::Slider::new(&mut v.compass_scale_distance, 0.5..=4.0).text("Distance from model"))
                        .on_hover_text("Move the compass closer to or further from the model");
                    ui.add(egui::Slider::new(&mut v.compass_shift_x, -1.0..=1.0).text("Left / right"))
                        .on_hover_text("Slide the compass east/right (+) or west/left (−), as a share of the model's longer side. 0 = the chosen corner");
                    let mut auto = v.compass_radius.is_none();
                    if ui.checkbox(&mut auto, "Automatic size").on_hover_text("Default: one tenth of the map width").changed() {
                        v.compass_radius = if auto { None } else { Some(((self.hm.w.max(self.hm.h)) as f32 / 10.0 * 1.5).round()) };
                    }
                    if let Some(rad) = &mut v.compass_radius {
                        ui.add(egui::Slider::new(rad, 2.0..=600.0).logarithmic(true).text("Size (cells)"))
                            .on_hover_text("Size of the compass in map cells");
                    }
                    ui.add(egui::Slider::new(&mut v.compass_angle, -180.0..=180.0).text("Turn °"))
                        .on_hover_text("Turn the arrow if north isn't along the top edge of your map");
                    color_row(ui, "Arrow tip and N", &mut v.compass_color_n);
                    color_row(ui, "Arrow tail", &mut v.compass_color_arrow);
                    color_row(ui, "Disc colour", &mut v.compass_color_background);
                    color_row(ui, "Rim colour", &mut v.compass_color_bevel);
                });
            }
            ui.separator();
            self.legend_controls(ui);
        });
    }

    /// The saved picture's size: the width chosen, and the height from the chosen shape (the 3D
    /// view's own shape by default, a fixed ratio, or a height of its own).
    fn snapshot_size(&self) -> (usize, usize) {
        let w = self.snap_width.max(64);
        let by = |r: f32| ((w as f32 * r).round() as usize).max(64);
        let h = match self.snap_shape.as_str() {
            "custom" => self.snap_height.max(64),
            "16:9" => by(9.0 / 16.0),
            "4:3" => by(3.0 / 4.0),
            "3:2" => by(2.0 / 3.0),
            "1:1" => w,
            "a4p" => by(std::f32::consts::SQRT_2),
            "a4l" => by(1.0 / std::f32::consts::SQRT_2),
            _ => match self.live.pixels() {
                Some(s) if s[0] > 10 => by(s[1] as f32 / s[0] as f32),
                _ => by(0.75),
            },
        };
        (w, h)
    }

    /// render_movie-style turntable: one full turn rendered on a background thread.
    /// render_movie: an orbit (or a back-and-forth swing) saved as an .mp4 (H.264, encoded
    /// in the program), an animated .gif, or a folder of numbered PNG frames. Snapshot extras and depth
    /// of field from the panel apply to every frame.
    fn start_movie(&mut self, target: PathBuf, frames: usize, fps: f32, oscillate: bool) {
        let Some(tex) = self.scene_tex() else { return };
        let hm = self.scene_hm();
        let view = self.view.clone();
        let clouds: Vec<CloudLayer> = self.cloud_layers.iter().map(|c| CloudLayer { altitude: c.altitude, img: c.img.clone() }).collect();
        // moving clouds: Cloud time steps on with each frame, and the clouds are made again
        let moving = (self.clouds3d && self.movie_cloud_time != 0.0).then(|| (self.map.clouds.clone(), self.view.zscale, self.movie_cloud_time));
        let cam = self.cam;
        let bp = self.base_picture();
        let ss = self.smooth.max(2);
        let (mut w, mut h) = self.snapshot_size();
        let ext = target.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        let kind = match ext.as_str() {
            "mp4" => "mp4",
            "gif" => "gif",
            _ => "frames",
        };
        if kind == "gif" && w > 800 {
            h = h * 800 / w;
            w = 800;
        }
        if kind == "mp4" {
            // video encoders want even sizes
            w -= w % 2;
            h -= h % 2;
        }
        let extras = self.extras.clone();
        let dof = self.dof.clone();
        let open_after = self.open_after_save && self.shot.is_none();
        let status = self.export_status.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        self.export_rx = Some(rx);
        crate::vfs::spawn(move || {
            let mut err = None;
            let frame_dir = target.clone();
            if kind == "frames" {
                let _ = crate::vfs::create_dir_all(&frame_dir);
            }
            // MP4 frames go straight into the video encoder (built in: no R, no ffmpeg)
            let mut video = None;
            if kind == "mp4" {
                match crate::mp4::Mp4Writer::new(w, h, fps) {
                    Ok(v) => video = Some(v),
                    Err(e) => err = Some(e),
                }
            }
            let still = render3d::build_scene(&hm, tex.clone(), &view, &clouds, bp.as_ref(), None, 700);
            let mut gif_frames = Vec::new();
            for i in 0..frames {
                if err.is_some() {
                    break;
                }
                *crate::threads::PLock::plock(&*status) = format!("Rendering turntable frame {} of {frames}", i + 1);
                let mut c = cam;
                let t = i as f32 / frames as f32;
                let moved;
                let scene = match &moving {
                    Some((p, zs, span)) => {
                        let mut p = p.clone();
                        p.time += span * t;
                        let f = crate::clouds::cloud_field(hm.w, hm.h, &p, 256);
                        let mut imgs = f.layer_images(&p, *zs, Some(&hm));
                        if p.fill_between {
                            imgs = crate::clouds::fill_between(imgs);
                        }
                        let cl: Vec<CloudLayer> = imgs.into_iter().map(|(altitude, img)| CloudLayer { altitude, img: Arc::new(img) }).collect();
                        moved = render3d::build_scene(&hm, tex.clone(), &view, &cl, bp.as_ref(), None, 700);
                        &moved
                    }
                    None => &still,
                };
                c.theta = if oscillate { cam.theta + 45.0 * (t * std::f32::consts::TAU).sin() } else { cam.theta + 360.0 * t };
                let (mut img, depth) = render3d::render_with_depth(&scene, &c, w, h, ss);
                if dof.enabled {
                    img = crate::hq::apply_dof(&img, &depth, &dof);
                }
                crate::hq::apply_extras(&mut img, &extras);
                if kind == "gif" {
                    gif_frames.push(img);
                } else if let Some(v) = video.as_mut() {
                    if let Err(e) = v.push(&img) {
                        err = Some(e);
                        break;
                    }
                } else if let Err(e) = crate::export::save_png(&img, &frame_dir.join(format!("frame_{:05}.png", i + 1))) {
                    err = Some(e);
                    break;
                }
            }
            if err.is_none() {
                match kind {
                    "gif" => {
                        *crate::threads::PLock::plock(&*status) = "Writing the GIF".into();
                        err = crate::hq::save_gif(&gif_frames, &target, fps).err();
                    }
                    "mp4" => {
                        *crate::threads::PLock::plock(&*status) = "Writing the MP4 video".into();
                        if let Some(v) = video.take() {
                            err = v.save(&target).err();
                        }
                    }
                    _ => {}
                }
            }
            crate::threads::PLock::plock(&*status).clear();
            if err.is_none() && open_after {
                crate::export::open_in_viewer(&target);
            }
            let credit = if err.is_none() { crate::credits::after_export(&target, kind == "frames").map(|c| format!("\n{c}")).unwrap_or_default() } else { String::new() };
            let _ = tx.send(match err {
                None if kind == "frames" => (format!("Saved {frames} turntable frames in {}{credit}", target.display()), false),
                None => (format!("Saved turntable video {}{credit}", target.display()), false),
                Some(e) => (format!("Turntable stopped: {e}"), true),
            });
        });
    }
    fn code_panel(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Code").strong());
            let running = self.script_worker.busy();
            if ui.add_enabled(!running, egui::Button::new("▶ Run")).on_hover_text("Ctrl+Enter").clicked() {
                self.run_code();
            }
            let current = self.make_code();
            let changed = current != self.code_snapshot;
            let label = if changed { "Code from current settings *" } else { "Code from current settings" };
            if ui
                .button(label)
                .on_hover_text("Replace the code with the commands that make the current picture. * = settings changed since you last pressed it.")
                .clicked()
            {
                self.code = current.clone();
                self.code_snapshot = current;
            }
            if ui.button("Clear output").on_hover_text(tip("Clear output")).clicked() {
                self.output.clear();
            }
            if ui.button("help()").on_hover_text(tip("help()")).clicked() {
                self.output.push((crate::script::HELP.into(), false));
            }
            if running {
                ui.spinner();
                let s = self.script_worker.stage_text();
                ui.small(s);
            }
            if self.custom_tex.is_some() || self.map_override.is_some() {
                if ui.button("Back to panel settings").on_hover_text("Show the picture made by the left panel again").clicked() {
                    self.custom_tex = None;
                    self.custom_hm = None;
                    self.map_override = None;
                }
            }
        });
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::Enter)) && !self.script_worker.busy() {
            self.run_code();
        }
        let avail = ui.available_size();
        ui.horizontal_top(|ui| {
            let ew = if self.show_side { (avail.x * 0.58).max(200.0) } else { avail.x - 40.0 };
            egui::ScrollArea::vertical().id_salt("code_scroll").max_height(avail.y).max_width(ew).show(ui, |ui| {
                ui.add_sized(
                    [ew - 12.0, (avail.y - 6.0).max(60.0)],
                    egui::TextEdit::multiline(&mut self.code).code_editor().desired_width(ew - 12.0).font(egui::TextStyle::Monospace),
                );
            });
            ui.separator();
            if !self.show_side {
                if ui.button("◀").on_hover_text("Show the Output and Notes panel").clicked() {
                    self.show_side = true;
                }
                return;
            }
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.show_notes_tab, false, "Output");
                    ui.selectable_value(&mut self.show_notes_tab, true, "Notes");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("▶ Hide").on_hover_text("Hide this panel to make the code box wider").clicked() {
                            self.show_side = false;
                        }
                    });
                });
                let h = (avail.y - 30.0).max(40.0);
                if self.show_notes_tab {
                    ui.small("Notes are added as comments when you press \"Code from current settings\".");
                    egui::ScrollArea::vertical().id_salt("notes_scroll").max_height(h).show(ui, |ui| {
                        ui.add_sized([ui.available_width(), (h - 24.0).max(40.0)], egui::TextEdit::multiline(&mut self.notes).hint_text("Write notes about this map here…"));
                    });
                } else {
                    egui::ScrollArea::vertical().id_salt("out_scroll").stick_to_bottom(true).max_height(h).show(ui, |ui| {
                        ui.vertical(|ui| {
                            ui.set_min_width(ui.available_width());
                            for (t, err) in &self.output {
                                let rt = RichText::new(t).monospace().size(12.0);
                                let rt = if *err { rt.color(Color32::from_rgb(200, 40, 30)) } else { rt.color(Color32::from_rgb(40, 50, 60)) };
                                ui.add(egui::Label::new(rt).wrap());
                            }
                        });
                    });
                }
            });
        });
    }

    fn central(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            // Auto Generate Scene sits at the far right of the toolbar; the rest fills (and wraps in) the space to its left
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // Auto Generate Scene: a soft violet button, outlined while its view is open
                let on = self.tab == Tab::AutoScene;
                let b = egui::Button::new(RichText::new("  ✨ Auto Generate Scene  ").size(15.0).color(Color32::from_rgb(55, 30, 110)))
                    .fill(if on { Color32::from_rgb(222, 213, 250) } else { autoscene::AUTO_VIOLET })
                    .stroke(if on { egui::Stroke::new(1.5, Color32::from_rgb(90, 60, 170)) } else { egui::Stroke::NONE });
                if ui
                    .add(b)
                    .on_hover_text("Let an AI chatbot of your choice (ChatGPT, Claude, Gemini, a local model...) build a scene for you: describe the look you want, give it the info packet, and paste its answer back to build the scene")
                    .clicked()
                {
                    self.tab = Tab::AutoScene;
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true), |ui| {
                    ui.selectable_value(&mut self.tab, Tab::View3D, RichText::new("  3D View  ").size(15.0));
                    ui.selectable_value(&mut self.tab, Tab::Map, RichText::new("  2D Map  ").size(15.0));
                    // Get data: a light green button, outlined while its view is open
                    let on = self.tab == Tab::Fetch;
                    let b = egui::Button::new(RichText::new("  Get data  ").size(15.0).color(Color32::from_rgb(15, 55, 20)))
                        .fill(if on { Color32::from_rgb(110, 200, 115) } else { fetch_ui::GET_GREEN })
                        .stroke(if on { egui::Stroke::new(1.5, Color32::from_rgb(30, 110, 40)) } else { egui::Stroke::NONE });
                    if ui.add(b).on_hover_text("Browse the earth and download 30 m elevation and satellite imagery for a square of it").clicked() {
                        self.tab = Tab::Fetch;
                    }
                    ui.separator();
                    let label = if self.live_paused { RichText::new("⏸ Paused").strong().color(Color32::from_rgb(200, 120, 0)) } else { RichText::new("⏸ Pause live view") };
                    if ui
                        .selectable_label(self.live_paused, label)
                        .on_hover_text("Stop the view from updating after every change; make your changes, then press Run to see them all at once. You can still turn and zoom the view.")
                        .clicked()
                    {
                        self.live_paused = !self.live_paused;
                        if !self.live_paused {
                            self.update_once = true;
                        }
                    }
                    if self.live_paused && ui.button(RichText::new("▶ Run").strong()).on_hover_text("Update the view with every change made since pausing").clicked() {
                        self.update_once = true;
                    }
                    ui.separator();
                    if ui
                        .add_enabled(!self.view_locked, egui::Button::new("⟲ Reset view"))
                        .on_hover_text("Put the camera back to the start: facing north, looking down 30°, zoom 0.619, 50° perspective, centred on the model")
                        .on_disabled_hover_text("The view is locked. Untick Lock view first to reset it")
                        .clicked()
                    {
                        self.cam = Camera::default();
                        self.tab = Tab::View3D;
                    }
                    ui.checkbox(&mut self.view_locked, "Lock view").on_hover_text(
                        "Tick to keep the 3D view exactly where it is: dragging, scrolling and the camera sliders no longer move it, \
                         and Reset view is greyed out. Handy while you change colours or settings, or before rendering, so a stray \
                         click or scroll can't spoil a framing you like. Code (render_camera) can still move it. Untick to move the view again",
                    );
                    ui.separator();
                    if self.ground_asked.is_some() {
                        ui.spinner();
                        ui.label("Shaping the land…");
                    } else if self.map_worker.busy() || self.cloud_worker.busy() {
                        ui.spinner();
                        let mut s = self.map_worker.stage_text();
                        if s.is_empty() {
                            s = self.cloud_worker.stage_text();
                        }
                        ui.label(if s.is_empty() { "Working…".to_string() } else { format!("{s}…") });
                    } else {
                        // how to move the view (in the toolbar, so it never covers the readout at the
                        // bottom of the view); the timings are kept in its hover text
                        let hint = match self.tab {
                            Tab::View3D if self.view_locked => "View locked: untick Lock view to move it",
                            Tab::View3D => "Drag to turn · Scroll to zoom · Right-drag for perspective · Ctrl + right-drag to move",
                            Tab::Map => "Point at the map for the elevation there",
                            Tab::Fetch => "Click to place the square · Drag to move · Scroll to zoom",
                            Tab::AutoScene => "Fill in the form · Make the info packet · Paste the LLM's answer",
                        };
                        ui.small(hint).on_hover_text(format!("Map {} ms · 3D view {:.0} ms while moving, {:.0} ms at rest", self.map_ms, self.live.moving_ms, self.live.still_ms));
                    }
                    // an export running in the background (renders, films)
                    let st = crate::threads::PLock::plock(&*self.export_status).clone();
                    if !st.is_empty() {
                        ui.separator();
                        ui.spinner();
                        ui.label(RichText::new(st).color(Color32::from_rgb(120, 200, 255)));
                    }
                    if self.custom_tex.is_some() || self.map_override.is_some() {
                        ui.label(RichText::new("Showing the result of your code").color(Color32::from_rgb(255, 210, 120)));
                    }
                    if let Some((t, at)) = &self.toast {
                        if at.elapsed().as_secs() < 6 {
                            ui.label(RichText::new(t).color(Color32::from_rgb(255, 140, 120)));
                        }
                    }
                });
            });
        });
        ui.separator();
        match self.tab {
            Tab::Map => self.map_view(ui),
            Tab::View3D => self.view3d(ui),
            Tab::Fetch => self.fetch_view(ui),
            Tab::AutoScene => self.autoscene_view(ui),
        }
    }

    fn map_view(&mut self, ui: &mut egui::Ui) {
        let img = self.map_override.clone().or_else(|| self.map_img.clone());
        let Some(img) = img else {
            ui.centered_and_justified(|ui| ui.spinner());
            return;
        };
        let id = Arc::as_ptr(&img) as usize;
        if self.map_tex.as_ref().map(|(k, _)| *k) != Some(id) {
            let ci = crate::threads::blocking(|| egui::ColorImage::from_rgba_unmultiplied([img.w, img.h], &img.to_srgba8()));
            let t = ui.ctx().load_texture("map", ci, egui::TextureOptions::LINEAR);
            self.map_tex = Some((id, t));
        }
        let (_, tex) = self.map_tex.as_ref().unwrap();
        // like R's plot_map(): the picture fills a white graphics device, keeping its aspect ratio
        let avail = ui.available_size();
        let (rect, _) = ui.allocate_exact_size(avail, egui::Sense::hover());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, Color32::WHITE);
        let s = (rect.width() / img.w as f32).min(rect.height() / img.h as f32);
        let size = Vec2::new(img.w as f32 * s, img.h as f32 * s);
        let r = egui::Rect::from_center_size(rect.center(), size);
        painter.image(tex.id(), r, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
        self.paint_on_map(ui, &painter, r);
        // adding points: a click places one
        if self.point_edit.is_some() && self.paint_layer.is_none() {
            self.point_hint(&painter, r.left_top() + Vec2::new(8.0, 8.0));
            let resp = ui.interact(r, egui::Id::new("point_area"), egui::Sense::click());
            if resp.clicked() {
                if let Some(pos) = resp.interact_pointer_pos() {
                    self.point_clicked((pos.x - r.min.x) / r.width(), (pos.y - r.min.y) / r.height());
                }
            }
        }
        // the elevation under the mouse
        if let Some(pos) = ui.input(|i| i.pointer.hover_pos()).filter(|p| r.contains(*p)) {
            let hm = self.scene_hm();
            let gx = (pos.x - r.min.x) / r.width() * (hm.w.max(2) - 1) as f32;
            let gy = (pos.y - r.min.y) / r.height() * (hm.h.max(2) - 1) as f32;
            let text = self.hover_readout(&hm, gx, gy);
            // bottom right, as in the 3D view
            painter.text(rect.right_bottom() + Vec2::new(-10.0, -10.0), egui::Align2::RIGHT_BOTTOM, text, egui::FontId::monospace(12.0), Color32::from_black_alpha(170));
        }
    }

    /// Painting a colour layer on the 2D map: left-drag paints, right-drag erases. The painting
    /// is kept as a PNG picture when each stroke ends.
    fn paint_on_map(&mut self, ui: &mut egui::Ui, painter: &egui::Painter, r: egui::Rect) {
        let Some(li) = self.paint_layer.filter(|i| *i < self.map.colour_layers.len() && self.map.colour_layers[*i].paint.is_some()) else {
            self.paint_layer = None;
            return;
        };
        let name = self.map.colour_layers[li].name.clone();
        painter.text(
            r.left_top() + Vec2::new(8.0, 8.0),
            egui::Align2::LEFT_TOP,
            format!("Painting \"{name}\": left-drag paints, right-drag erases"),
            egui::FontId::proportional(14.0),
            Color32::from_rgb(200, 90, 0),
        );
        let resp = ui.interact(r, egui::Id::new("paint_area"), egui::Sense::click_and_drag());
        // the mouse wheel over the map sizes the brush
        if resp.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                self.brush_size = (self.brush_size * (scroll * 0.003).exp()).clamp(1.0, 300.0);
            }
        }
        painter.text(
            r.left_top() + Vec2::new(8.0, 28.0),
            egui::Align2::LEFT_TOP,
            format!("Brush {:.0} cells (mouse wheel to change)", self.brush_size),
            egui::FontId::proportional(12.0),
            Color32::from_rgb(200, 90, 0),
        );
        let grid_w = (self.hm_base.w.max(2) - 1) as f32;
        let cell_px = r.width() / grid_w;
        if let Some(p) = resp.hover_pos() {
            painter.circle_stroke(p, (self.brush_size * cell_px).max(2.0), egui::Stroke::new(1.5, Color32::from_rgb(255, 140, 0)));
            painter.circle_stroke(p, (self.brush_size * cell_px * (1.0 - self.brush_soft)).max(1.0), egui::Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 140, 0, 120)));
        }
        let (down_p, down_s) = ui.input(|i| (i.pointer.primary_down(), i.pointer.secondary_down()));
        let active = (resp.dragged() || resp.is_pointer_button_down_on()) && (down_p || down_s);
        if active {
            if let Some(pos) = resp.interact_pointer_pos() {
                let u = ((pos.x - r.min.x) / r.width()).clamp(0.0, 1.0);
                let v = ((pos.y - r.min.y) / r.height()).clamp(0.0, 1.0);
                let erase = down_s;
                if let Some(pm) = &mut self.map.colour_layers[li].paint {
                    let rad = self.brush_size * (pm.w - 1) as f32 / grid_w;
                    // dabs along the path since the last frame, so fast strokes stay unbroken
                    let (u0, v0) = self.paint_last.unwrap_or((u, v));
                    let dist = (((u - u0) * (pm.w - 1) as f32).powi(2) + ((v - v0) * (pm.h - 1) as f32).powi(2)).sqrt();
                    let steps = ((dist / (rad * 0.35).max(0.5)).ceil() as usize).clamp(1, 200);
                    for k in 1..=steps {
                        let t = k as f32 / steps as f32;
                        pm.dab(u0 + (u - u0) * t, v0 + (v - v0) * t, rad, self.brush_strength * 0.5, self.brush_soft, erase);
                    }
                }
                self.paint_last = Some((u, v));
                self.paint_stroke = true;
                self.custom_tex = None;
                self.map_override = None;
            }
        } else if self.paint_stroke {
            // the stroke ended: keep the painting in its picture file
            self.paint_stroke = false;
            self.paint_last = None;
            let file = self.paint_file(li);
            if let Some(pm) = &mut self.map.colour_layers[li].paint {
                if pm.path.is_empty() {
                    pm.path = file.display().to_string();
                }
                if let Err(e) = pm.save_png(Path::new(&pm.path.clone())) {
                    self.output.push((format!("Could not keep the painting: {e}"), true));
                }
            }
        }
    }

    fn view3d(&mut self, ui: &mut egui::Ui) {
        self.live_on = true;
        self.want_scene();
        let avail = ui.available_size();
        let (rect, resp) = ui.allocate_exact_size(avail, egui::Sense::click_and_drag());
        // 3D objects: a click places the chosen kind, a drag moves the object under the mouse
        if self.obj_mode > 0 && self.custom_hm.is_none() {
            self.object_mouse(ui, rect, &resp);
        }
        if resp.dragged() && self.obj_drag.is_none() && !self.view_locked {
            let d = resp.drag_delta();
            let (secondary, ctrl) = ui.input(|i| (i.pointer.secondary_down(), i.modifiers.ctrl || i.modifiers.command));
            if secondary && ctrl {
                // Ctrl + right-drag: slide the view across the ground (the ground follows the mouse)
                let radius = self.scene_fine.as_ref().map(|s| s.radius()).unwrap_or(100.0);
                let k = radius * self.cam.zoom / (rect.width().min(rect.height()) / 2.0).max(1.0);
                let (st, ct) = self.cam.theta.to_radians().sin_cos();
                let sp = self.cam.phi.to_radians().sin().abs().max(0.25);
                // screen right is (cos θ, -sin θ) on the ground; down the screen is (sin θ, cos θ)
                let (mx, my) = (-d.x * k, -d.y * k / sp);
                self.cam.pan[0] += mx * ct + my * st;
                self.cam.pan[1] += -mx * st + my * ct;
            } else if secondary {
                self.cam.fov = (self.cam.fov + d.y * 0.3).clamp(0.0, 120.0);
            } else {
                self.cam.theta = (self.cam.theta - d.x * 0.4).rem_euclid(360.0);
                self.cam.phi = (self.cam.phi + d.y * 0.3).clamp(-89.0, 89.0);
            }
        }
        self.dragging = resp.dragged() && !self.view_locked;
        // trying to turn or zoom a locked view: show a short "Scene locked!" note
        if self.view_locked && self.obj_drag.is_none() {
            let scrolled = resp.hovered() && ui.input(|i| i.smooth_scroll_delta.y != 0.0 || i.raw_scroll_delta.y != 0.0);
            if resp.drag_started() || resp.dragged() || scrolled {
                self.locked_nudge = Some(Instant::now());
            }
        }
        if resp.hovered() && !self.view_locked {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                self.cam.zoom = (self.cam.zoom * (-scroll * 0.002).exp()).clamp(0.05, 4.0);
            }
        }
        let ppp = ui.ctx().pixels_per_point();
        let mut w = (rect.width() * ppp) as usize;
        let mut h = (rect.height() * ppp) as usize;
        let cap = 1800;
        if w > cap {
            h = h * cap / w;
            w = cap;
        }
        if w < 16 || h < 16 {
            return;
        }
        let interacting = self.dragging || ui.input(|i| i.smooth_scroll_delta.y != 0.0);
        if let (Some(full), Some(light)) = (&self.scene_fine, &self.scene_coarse) {
            // (after dragging an object only the light scene is up to date at first)
            let full = (self.scene_key == self.coarse_key).then_some(full);
            self.live.update(ui.ctx(), self.cam, [w, h], self.smooth.clamp(1, 4), self.scene_gen, interacting, full, light, None);
        }
        let painter = ui.painter_at(rect);
        if let Some(t) = &self.live.tex {
            painter.image(t.id(), rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
        } else {
            painter.rect_filled(rect, 0.0, Color32::from_gray(30));
            painter.text(rect.center(), egui::Align2::CENTER_CENTER, "Preparing the map…", egui::FontId::proportional(18.0), Color32::LIGHT_GRAY);
        }
        let bg = parse_color(&self.view.background).unwrap_or([1.0; 3]);
        let dark = bg[0] * 0.3 + bg[1] * 0.59 + bg[2] * 0.11 > 0.5;
        let hint_col = if dark { Color32::from_black_alpha(150) } else { Color32::from_white_alpha(170) };
        if self.custom_hm.is_none() {
            self.object_overlay(&painter, rect, hint_col);
        }
        // the elevation under the mouse (not while turning or zooming the view), shown in the
        // bottom-right line beside the camera settings
        let mut hover = String::new();
        // adding points: a click on the model places one where it lands on the ground
        if self.point_edit.is_some() {
            self.point_hint(&painter, rect.left_top() + Vec2::new(10.0, 10.0));
            if resp.clicked() {
                let hm = self.scene_hm();
                if let (Some(pos), Some(scene)) = (resp.interact_pointer_pos(), self.scene_fine.as_ref()) {
                    let (sx, sy) = ((pos.x - rect.min.x) * w as f32 / rect.width(), (pos.y - rect.min.y) * h as f32 / rect.height());
                    if let Some((gx, gy)) = render3d::pick_ground(scene, &self.cam, w, h, sx, sy, &hm, self.view.zscale) {
                        self.point_clicked((gx + 0.5) / hm.w.max(1) as f32, (gy + 0.5) / hm.h.max(1) as f32);
                    }
                }
            }
        }
        if !self.dragging {
            let hm = self.scene_hm();
            if let (Some(pos), Some(scene)) = (resp.hover_pos(), self.scene_fine.as_ref()) {
                let (sx, sy) = ((pos.x - rect.min.x) * w as f32 / rect.width(), (pos.y - rect.min.y) * h as f32 / rect.height());
                if let Some((gx, gy)) = render3d::pick_ground(scene, &self.cam, w, h, sx, sy, &hm, self.view.zscale) {
                    hover = self.hover_readout(&hm, gx, gy);
                }
            }
        }
        let cam_text = if self.wizard_on() {
            "Drag to turn · Scroll to zoom".to_string()
        } else if self.cam.pan == [0.0, 0.0] {
            format!("θ {:.0}°  φ {:.0}°  zoom {:.2}  fov {:.0}°", self.cam.theta, self.cam.phi, self.cam.zoom, self.cam.fov)
        } else {
            format!("θ {:.0}°  φ {:.0}°  zoom {:.2}  fov {:.0}°  moved {:.0}, {:.0}", self.cam.theta, self.cam.phi, self.cam.zoom, self.cam.fov, self.cam.pan[0], self.cam.pan[1])
        };
        let back = painter.add(egui::Shape::Noop);
        let cam_rect = painter.text(
            rect.right_bottom() + Vec2::new(-10.0, -10.0),
            egui::Align2::RIGHT_BOTTOM,
            if hover.is_empty() { cam_text } else { format!("{hover}    {cam_text}") },
            if self.wizard_on() { egui::FontId::proportional(13.0) } else { egui::FontId::monospace(12.0) },
            if self.wizard_on() { Color32::from_rgb(59, 76, 86) } else { hint_col },
        );
        if self.wizard_on() {
            // (readable over a dark base too)
            painter.set(back, egui::Shape::rect_filled(cam_rect.expand2(Vec2::new(8.0, 4.0)), 7.0, Color32::from_white_alpha(210)));
        }
        // "Scene locked!" beside the camera readout for a moment after trying to move a locked view
        if let Some(at) = self.locked_nudge {
            let t = at.elapsed().as_secs_f32();
            if !self.view_locked || t > 2.0 {
                self.locked_nudge = None;
            } else {
                // stays for 1.4 s, then fades out over 0.6 s
                let a = if t < 1.4 { 1.0 } else { 1.0 - (t - 1.4) / 0.6 };
                let col = Color32::from_rgba_unmultiplied(235, 150, 60, (a * 210.0) as u8);
                let r = painter.text(
                    egui::pos2(cam_rect.left() - 14.0, cam_rect.bottom()),
                    egui::Align2::RIGHT_BOTTOM,
                    "Scene locked!",
                    egui::FontId::proportional(12.0),
                    col,
                );
                ui.interact(r, ui.id().with("scene_locked_note"), egui::Sense::hover()).on_hover_text(
                    "The 3D view is locked, so dragging and scrolling don't move it. Untick Lock view at the top to move it again",
                );
                ui.ctx().request_repaint();
            }
        }
    }

    /// What the mouse is over: the elevation, the cell, and where on the earth when known.
    fn hover_readout(&self, hm: &Grid, gx: f32, gy: f32) -> String {
        let mut z = hm.sample(gx, gy);
        // relief turned upside down is shown with its true heights
        if self.exag < 0.0 && self.custom_hm.is_none() {
            z = -z;
        }
        let unit = if self.cell_known { " m" } else { "" };
        if self.wizard_on() {
            return format!("Height here {z:.0}{unit}");
        }
        let mut s = format!("Elevation {:.1}{unit}   (cell {:.0}, {:.0})", z, gx + 1.0, gy + 1.0);
        // longitude and latitude, for data with a map position (not swapped or code-made)
        if let (Some(g), None, false) = (&self.geo, &self.custom_hm, self.swap) {
            let fx = (gx / (hm.w.max(2) - 1) as f32) as f64;
            let mut fy = (gy / (hm.h.max(2) - 1) as f32) as f64;
            if self.flip {
                fy = 1.0 - fy;
            }
            let x = g.x0 + (fx * (g.w.max(2) - 1) as f64 + 0.5) * g.dx;
            let y = g.y0 - (fy * (g.h.max(2) - 1) as f64 + 0.5) * g.dy;
            let ll = if g.crs == crate::vector::Crs::Geographic { Some([x, y]) } else if g.crs != crate::vector::Crs::Unknown { Some(crate::vector::reproject([x, y], g.crs, crate::vector::Crs::Geographic)) } else { None };
            if let Some([lon, lat]) = ll {
                s += &format!("   {:.5}° {}, {:.5}° {}", lat.abs(), if lat >= 0.0 { "N" } else { "S" }, lon.abs(), if lon >= 0.0 { "E" } else { "W" });
            } else {
                s += &format!("   x {:.1}, y {:.1}", x, y);
            }
        }
        s
    }

    fn screenshot_step(&mut self, ctx: &egui::Context) {
        let wiz_done = self.wiz_script_done();
        let Some(shot) = &mut self.shot else { return };
        shot.frames += 1;
        ctx.request_repaint();
        let mut got: Option<Arc<egui::ColorImage>> = None;
        ctx.input(|i| {
            for e in &i.raw.events {
                if let egui::Event::Screenshot { image, .. } = e {
                    got = Some(image.clone());
                }
            }
        });
        if let Some(img) = got {
            let path = shot.path.clone();
            if let Some(dir) = path.parent() {
                let _ = crate::vfs::create_dir_all(dir);
            }
            let [w, h] = img.size;
            let bytes: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
            if let Err(e) = crate::vfs::save_image_buffer(&path, &bytes, w as u32, h as u32, image::ColorType::Rgba8) {
                eprintln!("could not save screenshot: {e}");
            }
            // testing aid: also write the project's code from the current settings
            if let Ok(p) = std::env::var("JT_DUMP_CODE") {
                let _ = crate::vfs::write(p, self.make_code());
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        let idle = !self.map_worker.busy()
            && !self.cloud_worker.busy()
            && !self.script_worker.busy()
            && self.pending.is_empty()
            && self.export_rx.is_none()
            && self.fetch.running.is_none()
            && self.fetch_test.is_none()
            && wiz_done
            && self.scene_asked.is_none()
            && self.ground_asked.is_none()
            && (!self.live_on || self.live.done())
            && (self.live.tex.is_some() || self.wiz.mode != wizard::Mode::Full)
            && self.map_img.is_some();
        if !idle {
            shot.idle_frames = 0;
        } else {
            shot.idle_frames += 1;
        }
        if !shot.requested && ((shot.frames >= 120 && shot.idle_frames >= 15) || shot.start.elapsed().as_secs() > if std::env::var("JT_WIZARD").is_ok() { 240 } else { 60 }) {
            shot.requested = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot);
        }
    }
}

impl eframe::App for JApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let _slow = crate::liveview::Watch::new();
        self.pump(ctx);
        self.live_on = false;
        if self.point_test.is_some() && !self.script_worker.busy() && self.pending.is_empty() && self.map_img.is_some() {
            if let Some(p) = self.point_test.take() {
                self.point_test(p);
            }
        }
        // (for checking the "Scene locked!" note in automatic screenshots: JT_LOCKED=1)
        if self.shot.is_some() && std::env::var("JT_LOCKED").is_ok() && !self.view_locked {
            self.view_locked = true;
            self.locked_nudge = Some(Instant::now() + std::time::Duration::from_secs(30));
        }
        // (for checking the Get data view in automatic screenshots: JT_TAB=fetch, once the
        // start-up project has run; JT_FETCH_AT="lat,lon" places the square)
        if self.shot.is_some() && !self.script_worker.busy() && self.pending.is_empty() && std::env::var("JT_TAB").as_deref() == Ok("fetch") && self.tab != Tab::Fetch {
            self.tab = Tab::Fetch;
        }
        // (the same for the Auto Generate Scene view: JT_TAB=autoscene; JT_AUTO_REPLY=<file> pastes a reply)
        if self.shot.is_some() && !self.script_worker.busy() && self.pending.is_empty() && std::env::var("JT_TAB").as_deref() == Ok("autoscene") && self.tab != Tab::AutoScene && !self.autoscene_seen() {
            self.tab = Tab::AutoScene;
            if let Ok(f) = std::env::var("JT_AUTO_REPLY") {
                self.autoscene_test_reply(&f);
            }
        }
        // downloads finish (and open) whichever view is showing
        self.fetch_ctx = ctx.clone();
        self.fetch_tick();
        if let Some(dir) = self.fetch_test.take() {
            if !self.script_worker.busy() && self.pending.is_empty() && self.map_img.is_some() {
                self.fetch_test(dir);
            } else {
                self.fetch_test = Some(dir);
            }
        }
        // files dropped on the window
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| {
                    // the browser hands over the file's bytes, not a path
                    #[cfg(target_arch = "wasm32")]
                    if let Some(b) = &f.bytes {
                        return Some(crate::vfs::add_upload(&f.name, b.to_vec()));
                    }
                    f.path.clone()
                })
                .collect()
        });
        if !dropped.is_empty() {
            self.open_many(&dropped);
        }
        // files the browser's file chooser handed over (the desktop dialogs answer at once)
        for (key, paths) in crate::dialog::take_picked() {
            self.picked(&key, paths);
        }
        self.drop_hint(ctx);
        self.wiz_tick();
        if self.wiz.mode != wizard::Mode::Full {
            self.raise_layers();
            self.autosave_tick();
            self.unsaved_tick();
            if self.wizard_on() {
                self.wizard_view(ctx);
                self.point_window(ctx);
                self.preset_window(ctx);
            } else {
                self.splash_view(ctx);
            }
            self.screenshot_step(ctx);
            return;
        }
        egui::TopBottomPanel::top("menu").show(ctx, |ui| self.menu(ui));
        egui::TopBottomPanel::bottom("code").resizable(true).default_height(230.0).min_height(120.0).show(ctx, |ui| self.code_panel(ui));
        egui::SidePanel::left("controls").resizable(true).default_width(360.0).min_width(300.0).show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                let before = self.map.clone();
                let before_data = (self.hm_id, self.flip);
                self.side_panel(ui);
                if self.map != before || (self.hm_id, self.flip) != before_data {
                    // the panel changed the recipe: show the panel's picture again
                    self.custom_tex = None;
                    self.map_override = None;
                }
            });
        });
        // a raising colour layer changed (from the panel or code): rebuild the terrain
        self.raise_layers();
        self.autosave_tick();
        self.unsaved_tick();
        let trace = std::env::var("JT_TRACE").is_ok();
        if trace {
            eprintln!("panels done");
        }
        self.refresh_markers();
        egui::CentralPanel::default().show(ctx, |ui| self.central(ui));
        // a Run while paused lasts until the map, clouds and scene have caught up
        if self.update_once {
            let idle = !self.map_worker.busy() && !self.cloud_worker.busy() && !self.script_worker.busy() && self.scene_asked.is_none() && self.ground_asked.is_none() && self.pending.is_empty();
            let current = self.submitted_map.as_ref() == Some(&(self.hm_id, self.map.clone()));
            self.update_settle = if idle && current { self.update_settle + 1 } else { 0 };
            if self.update_settle >= 4 {
                self.update_once = false;
                self.update_settle = 0;
            } else {
                ctx.request_repaint();
            }
        }
        self.export_window(ctx);
        self.export_preview(ctx);
        self.point_window(ctx);
        self.preset_window(ctx);
        self.about_window(ctx);
        self.reset_dialog(ctx);
        if trace {
            eprintln!("central done");
        }
        self.screenshot_step(ctx);
    }
}

// ----------------------------------------------------------------- tooltips

/// The hover explanation for a control, by its label.
fn tip(label: &str) -> &'static str {
    match label {
        "Band under the ground" => "Colour of the thin band that runs just below the surface all round the base",
        "Pale layers" => "Colour of the palest rock layers. The others are mixed between this and the dark layers",
        "Dark layers" => "Colour of the darkest rock layers, the lines between layers and the thread of soil at the top",
        "Stones and veins" => "Colour of the mineral veins and of about half the stones. The other stones take the colours of the layers and the deep rock",
        "Deep rock" => "Colour of the rough rock at the bottom of the base",
        "Detail" => "Working resolution of the elevation data: 1 = every cell, lower = faster but coarser",
        "Flip north / south" => "Mirror the map top-to-bottom, for data stored south-up",
        "Slope colours" => "Colour each spot by which way its slope faces and how steep it is",
        "By height" => "Colour by elevation with a palette",
        "Plain" => "One flat colour everywhere",
        "Colour intensity" => "How strongly steepness shows in the slope colours",
        "Direction °" => "Compass direction the sunlight comes from: 0 = north, 90 = east, 315 = north-west",
        "Height °" => "Height of the sun above the horizon: low = long shadows, 90 = straight overhead",
        "Cast shadows (ray traced)" => "Shadows cast by hills onto the ground behind them",
        "Sun size ° (softness)" => "Width of the sun's disc. The real sun is 0.533°; bigger gives softer shadow edges",
        "Include slope lighting" => "Also darken slopes facing away from the sun in the shadow layer",
        "Slope lighting (Lambert)" => "Slopes facing the sun are bright, slopes facing away are darker",
        "Darkest slope" => "How dark slopes facing away from the sun get: 0 = black, 1 = no darkening",
        "Darkest" => "How dark the most enclosed spots get: 0 = black, 1 = no darkening",
        "Directions" => "Number of sky directions traced for ambient occlusion: more = smoother but slower",
        "Search distance" => "How far, in cells, each sky ray looks for blocking terrain",
        "Contour lines" => "Draw lines of equal elevation on the map",
        "Lines" => "How many contour lines across the height range",
        "Opacity" => "How solid it looks: 0 = invisible, 1 = fully solid",
        "Colour" => "Click the swatch to pick a colour, or type a colour name (white, grey30) or a #hex code",
        "Water in 2D" => "Colour water areas on the flat 2D map, which is also the 3D model's surface",
        "Everything below the water level" => "Every connected area lower than the water level becomes water (seas, reservoirs)",
        "Detect flat areas (lakes)" => "Perfectly flat connected areas become water",
        "Flatness" => "How flat ground must be to count as water: closer to 1 = stricter",
        "Only at or below the water level" => "Ignore flat areas higher than the water level, such as plateaus and terraces",
        "Smallest area (0 = auto)" => "Water patches with fewer cells than this are ignored. 0 = automatic (1/400 of the map)",
        "Water in 3D" => "A see-through water surface at the water level on the 3D model",
        "Shoreline" => "Draw a line where water meets land",
        "Line colour" => "Colour of these lines: click the swatch or type a name or #hex code",
        "Line opacity" => "How solid the shoreline lines are: 0 = invisible, 1 = solid",
        "Clouds in 3D" => "Floating cloud layers above the 3D model",
        "Cloud shadows on the ground" => "Darken the map where clouds block the sun",
        "Cover" => "Share of the sky covered by cloud: 0 = clear, 1 = overcast",
        "Layers" => "Number of stacked cloud layers between base and top: more = deeper clouds, slower",
        "Fluffiness (detail)" => "Levels of fine detail in the cloud pattern: more = fluffier, slower",
        "Darkness" => "How much light the clouds absorb: higher = darker clouds and darker cloud shadows",
        "Cloud sun height °" => "Height of the sun used to light the clouds",
        "Cloud sun direction °" => "Compass direction of the sun for the clouds and their shadows",
        "Shadow: darkest" => "How dark cloud shadows get: 0 = black, 1 = no shadow",
        "Shadow sun height °" => "Height of the sun used to cast cloud shadows: 90 = straight down",
        "Turn (theta)" => "Turn the camera around the model, in degrees (you can also drag the 3D view)",
        "Tilt (phi)" => "How high the camera is: 90 = looking straight down, 0 = from the side",
        "Zoom" => "Smaller = closer (you can also scroll over the 3D view)",
        "Field of view (0 = flat)" => "0 = no perspective, the default; bigger angles add perspective",
        "Background" => "Colour behind the 3D model",
        "Solid base" => "Show the model as a solid block with sides down to a base",
        "Base colour" => "Colour of the sides and bottom of the base",
        "Saturation" => "Colourfulness of the base picture: 0 = grey, 1 = as is, 2 = twice as colourful",
        "Contrast" => "Difference between light and dark in the base picture: 0 = flat grey, 1 = as is",
        "Brightness" => "Lighten or darken the base picture",
        "Tint colour" => "Colour mixed into the base picture",
        "Tint strength" => "How much of the tint colour to mix in: 0 = none, 1 = fully tinted",
        "Darken towards the bottom" => "Shade the base picture darker towards the bottom, like soil getting deeper",
        "Repeats around the base" => "How many times the stretched picture repeats around the whole base",
        "Edge lines" => "Outline the edges of the base",
        "Shadow under the model" => "A soft shadow on the ground below the model",
        "Shadow lightness" => "How light the ground shadow is: 0 = black, 1 = same as the background",
        "Line width" => "Thickness of base edge lines and shorelines, in pixels",
        "First colour" => "Colour of the first, third, fifth… stripe",
        "Second colour" => "Colour of the other stripes",
        "Text colour" => "Colour of the distance labels",
        "Border colour" => "Colour of the bar's outline and tick marks",
        "Vignette" => "Darken the corners of saved snapshots and turntable frames",
        "Make sample" => "Make the chosen practice landscape at this size",
        "Reset camera" => "Back to the starting view",
        "Remove" => "Take the picture off the base",
        "Reset look" => "Put all picture adjustments back to normal",
        "Clear output" => "Empty the output box",
        "help()" => "List every code command in the output box",
        "Clouds" => "Cloud settings",
        _ => "Adjust this setting",
    }
}

// ----------------------------------------------------------------- defaults and resets

/// The 3D settings SODcomplex starts with (rayshader's plot_3d defaults plus water shown).
fn default_view() -> View3D {
    let mut view = View3D::default();
    view.water = true;
    view.watercolor = "imhof1".into();
    view.waterlinecolor = Some("#bfe6e3".into());
    view.waterlinealpha = 0.5;
    view
}

impl JApp {
    /// The "Vector layers and labels" section: add layers, colour them by one colour or by the
    /// unique values of a field, soften polygon edges, and label features.
    fn vector_section(&mut self, ui: &mut egui::Ui) {
        let mut header = egui::CollapsingHeader::new(self.hdr("Vector layers and labels")).default_open(false);
        if self.tab_vectors_open {
            header = header.open(Some(true));
            self.tab_vectors_open = false;
        }
        header.show(ui, |ui| {
            reset_button(ui, &mut self.reset_ask, "Vector layers and labels");
            ui.horizontal(|ui| {
                if ui
                    .button("Add vector file…")
                    .on_hover_text("Points, lines or polygons from GeoJSON, a shapefile (.shp, read with its .dbf and .prj), KML or GPX")
                    .clicked()
                {
                    if let Some(ps) = crate::dialog::FileDialog::new().add_filter("Vector data", crate::vector::VECTOR_EXTENSIONS).pick_files() {
                        for p in ps {
                            self.add_vector_file(&p);
                        }
                    }
                }
                if !self.map.vectors.is_empty() && ui.button("Remove all").on_hover_text("Take every vector layer off the map").clicked() {
                    self.map.vectors.clear();
                    self.fit_frame = None;
                    self.point_edit = None;
                }
            });
            ui.horizontal(|ui| {
                if self.point_edit.is_none() {
                    if ui
                        .button("New point layer…")
                        .on_hover_text(
                            "Make your own points: choose where to keep them (a GeoJSON file, which mapping programs such as QGIS and Google Earth open), \
                             then click the 2D map or the 3D model to place each one and give it a name and a class. The layer can then be raised \
                             into 3D, labelled and coloured by class like any vector file.",
                        )
                        .clicked()
                    {
                        self.new_point_layer();
                    }
                } else if ui.button(RichText::new("Stop editing points").strong()).on_hover_text("Stop placing points; they are already saved in their file. Start editing on the layer carries on.").clicked() {
                    self.stop_point_edit();
                }
            });
            ui.small("Or drag elevation and vector files onto the window.");
            if self.geo.is_none() && !self.map.vectors.is_empty() {
                ui.small(
                    RichText::new("The elevation data has no map coordinates, so layers are stretched to fit it. Use a GeoTIFF or .asc file to line them up exactly.")
                        .color(Color32::from_rgb(200, 120, 0)),
                );
            }
            if self.map.vectors.is_empty() {
                return;
            }
            ui.add(egui::Slider::new(&mut self.map.vector_detail, 1..=4).text("Sharpness"))
                .on_hover_text("Map pixels per elevation cell for lines, points and labels: higher = crisper lines and text, but a bigger, slower map");
            ui.small("Layers lower in the list are drawn on top.");
            let n = self.map.vectors.len();
            let (hlo, hhi) = crate::grid::range_of(&self.hm);
            let span = (hhi - hlo).abs().max(1.0);
            let mut action: Option<(usize, i32)> = None;
            #[allow(unused_mut)]
            let mut download: Option<String> = None;
            let mut delete: Option<(usize, usize)> = None;
            let editing = self.editing_file();
            for i in 0..n {
                let layer = &mut self.map.vectors[i];
                let data = layer.data.clone();
                let (np, nl, npg) = data.counts();
                let title = if layer.style.visible { data.name.clone() } else { format!("{} (hidden)", data.name) };
                egui::CollapsingHeader::new(RichText::new(title).strong())
                    .id_salt(("vector_layer", Arc::as_ptr(&layer.data) as usize))
                    .default_open(true)
                    .show(ui, |ui| {
                        let note = layer.placed.note.clone();
                        let st = &mut layer.style;
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut st.visible, "Show").on_hover_text("Show or hide this layer");
                            if i > 0 && ui.small_button("Move up").on_hover_text("Move this layer up the list (drawn earlier, under the others)").clicked() {
                                action = Some((i, -1));
                            }
                            if i + 1 < n && ui.small_button("Move down").on_hover_text("Move this layer down the list (drawn later, on top)").clicked() {
                                action = Some((i, 1));
                            }
                            if ui.small_button("Remove").on_hover_text("Take this layer off the map").clicked() {
                                action = Some((i, 0));
                            }
                        });
                        ui.small(format!("{np} points, {nl} lines, {npg} polygons; {}", note));
                        // in the browser, point layers made there live in its storage: save a copy
                        #[cfg(target_arch = "wasm32")]
                        if data.path.starts_with("/local/") && ui.small_button("Download points").on_hover_text("Save a copy of these points as a GeoJSON file").clicked() {
                            download = Some(data.path.clone());
                        }
                        // a GeoJSON point file can be edited: points added by clicking, wrong ones deleted
                        if nl == 0 && npg == 0 && data.path.to_ascii_lowercase().ends_with(".geojson") {
                            if editing.as_deref() == Some(data.path.as_str()) {
                                ui.horizontal(|ui| {
                                    if ui.button(RichText::new("Stop editing").strong()).on_hover_text("Stop placing points; they are already saved in their file").clicked() {
                                        action = Some((i, 3));
                                    }
                                    ui.small(RichText::new("Editing: click the 2D map or the 3D model to add a point").color(Color32::from_rgb(200, 90, 0)));
                                });
                                let ni = data.field_index("name");
                                let ci = data.field_index("class");
                                egui::ScrollArea::vertical().id_salt(("points_list", i)).max_height(180.0).show(ui, |ui| {
                                    for (k, f) in data.features.iter().enumerate() {
                                        ui.horizontal(|ui| {
                                            if ui.small_button("Delete").on_hover_text("Take this point out of the layer and its file").clicked() {
                                                delete = Some((i, k));
                                            }
                                            let name = ni.and_then(|x| f.attrs.get(x)).map(|s| s.as_str()).filter(|s| !s.is_empty()).unwrap_or("(no name)");
                                            let class = ci.and_then(|x| f.attrs.get(x)).map(|s| s.as_str()).unwrap_or("");
                                            ui.label(format!("{}. {name}", k + 1));
                                            if !class.is_empty() {
                                                ui.small(format!("({class})"));
                                            }
                                        });
                                    }
                                    if data.features.is_empty() {
                                        ui.small("No points yet.");
                                    }
                                });
                            } else if ui.button("Start editing").on_hover_text("Add named points to this file by clicking the 2D map or the 3D model, and delete wrong ones").clicked() {
                                action = Some((i, 2));
                            }
                        }

                        // ---- colours
                        let numeric = crate::vector::numeric_fields(&data);
                        ui.horizontal(|ui| {
                            // 0 = one colour, 1 = unique values, 2 = classes
                            let was = if st.classify.is_some() {
                                2
                            } else if st.color_by.is_some() {
                                1
                            } else {
                                0
                            };
                            let mut mode = was;
                            ui.radio_value(&mut mode, 0, "One colour").on_hover_text("Every feature in the same colour");
                            ui.add_enabled_ui(!data.fields.is_empty(), |ui| {
                                ui.radio_value(&mut mode, 1, "Unique values")
                                    .on_hover_text("A different colour for each value of a field (e.g. land use type)")
                                    .on_disabled_hover_text("This file has no attribute fields");
                            });
                            ui.add_enabled_ui(!numeric.is_empty(), |ui| {
                                ui.radio_value(&mut mode, 2, "Classes")
                                    .on_hover_text("Classified symbols: colours (and optionally sizes) by ranges of a number field, with natural breaks, quantiles, equal intervals or your own breaks")
                                    .on_disabled_hover_text("This file has no fields of numbers");
                            });
                            if mode != was {
                                st.classify = if mode == 2 { numeric.first().map(|f| crate::vector::Classify::new(f, &data)) } else { None };
                            }
                            let unique = mode == 1;
                            if mode != was && (unique || st.color_by.is_some()) {
                                st.color_by = if unique {
                                    // prefer a field with a handful of values
                                    let best = data
                                        .fields
                                        .iter()
                                        .min_by_key(|f| {
                                            let k = data.unique_values(f).len();
                                            if k < 2 {
                                                usize::MAX
                                            } else {
                                                k
                                            }
                                        })
                                        .cloned();
                                    best
                                } else {
                                    None
                                };
                                st.recolor(&data);
                            }
                        });
                        if let Some(field) = st.color_by.clone() {
                            let mut f = field.clone();
                            egui::ComboBox::from_label("Field")
                                .selected_text(f.clone())
                                .show_ui(ui, |ui| {
                                    for name in &data.fields {
                                        ui.selectable_value(&mut f, name.clone(), name);
                                    }
                                })
                                .response
                                .on_hover_text("The attribute whose values pick the colours");
                            if f != field {
                                st.color_by = Some(f);
                                st.recolor(&data);
                            }
                            ui.horizontal(|ui| {
                                let mut p = st.palette.clone();
                                egui::ComboBox::from_id_salt(("vpal", i))
                                    .selected_text(p.clone())
                                    .width(100.0)
                                    .show_ui(ui, |ui| {
                                        for (name, _) in crate::vector::PALETTES {
                                            ui.selectable_value(&mut p, name.to_string(), *name);
                                        }
                                        ui.separator();
                                        ui.label(RichText::new("Crameri scientific").small().strong());
                                        for (name, _) in crate::vector::CRAMERI {
                                            ui.selectable_value(&mut p, name.to_string(), *name);
                                        }
                                    })
                                    .response
                                    .on_hover_text("Colour set for the values: distinct colours, or one of Fabio Crameri's scientific colour maps with the values spread along it");
                                if p != st.palette {
                                    st.palette = p;
                                    st.recolor(&data);
                                }
                                if ui.button("New colours").on_hover_text("Give every value its colour from the palette again").clicked() {
                                    st.recolor(&data);
                                }
                            });
                            let total = st.categories.len();
                            egui::ScrollArea::vertical().id_salt(("vcats", i)).max_height(180.0).show(ui, |ui| {
                                for (k, c) in st.categories.iter_mut().take(200) {
                                    let label = if k.is_empty() { "(empty)".to_string() } else { k.clone() };
                                    color_row(ui, &label, c);
                                }
                            });
                            if total > 200 {
                                ui.small(format!("…and {} more values (palette colours)", total - 200));
                            }
                        } else if let Some(c) = &mut st.classify {
                            class_controls(ui, c, &data, &numeric, i);
                        } else {
                            let label = if npg > 0 || np > 0 { "Fill colour" } else { "Line colour" };
                            color_row(ui, label, &mut st.color);
                        }

                        // ---- symbols
                        if npg > 0 || np > 0 {
                            ui.add(egui::Slider::new(&mut st.fill_opacity, 0.0..=1.0).text("Fill opacity"))
                                .on_hover_text("0 = only outlines, 1 = solid fill (points stay solid until about 0.6)");
                            color_row(ui, "Outline colour", &mut st.outline_color);
                            ui.add(egui::Slider::new(&mut st.outline_width, 0.0..=6.0).text("Outline width"))
                                .on_hover_text("Border around polygons and points, in points (1/500 of the map's longer side); 0 = none");
                        }
                        if nl > 0 {
                            ui.add(egui::Slider::new(&mut st.line_width, 0.2..=12.0).text("Line width")).on_hover_text("Thickness of lines, in points (1/500 of the map's longer side)");
                        }
                        ui.add(egui::Slider::new(&mut st.line_opacity, 0.0..=1.0).text("Line opacity")).on_hover_text("Opacity of lines and outlines");
                        if np > 0 {
                            ui.horizontal(|ui| {
                                ui.label("Points");
                                ui.radio_value(&mut st.point_mode, "map".to_string(), "On the map").on_hover_text("Symbols drawn into the map picture");
                                ui.radio_value(&mut st.point_mode, "3d".to_string(), "3D").on_hover_text("Small spheres standing on the 3D model");
                                ui.radio_value(&mut st.point_mode, "both".to_string(), "Both").on_hover_text("Symbols on the map and spheres on the model");
                            });
                            if st.point_mode != "3d" {
                                ui.add(egui::Slider::new(&mut st.point_size, 1.0..=40.0).text("Point size")).on_hover_text("Size of point symbols on the map, in points");
                                let mut s = st.point_shape.clone();
                                egui::ComboBox::from_label("Point shape")
                                    .selected_text(s.clone())
                                    .show_ui(ui, |ui| {
                                        for sh in crate::vector::POINT_SHAPES {
                                            ui.selectable_value(&mut s, sh.to_string(), *sh);
                                        }
                                    })
                                    .response
                                    .on_hover_text("Symbol drawn at each point");
                                st.point_shape = s;
                            }
                            if st.point_mode != "map" {
                                ui.add(egui::Slider::new(&mut st.point3d_size, 0.05..=5.0).logarithmic(true).text("3D point size %"))
                                    .on_hover_text("Radius of the 3D points as a percentage of the map's longer side");
                                ui.horizontal(|ui| {
                                    ui.label("Height offset");
                                    ui.add(egui::DragValue::new(&mut st.point3d_offset).speed(span / 300.0))
                                        .on_hover_text(
                                            "Raise the 3D points above the ground (positive) or sink them into it (negative), in the elevation data's units. \
                                             Click and type any value.",
                                        );
                                    ui.small("elevation units");
                                });
                            }
                        }

                        // ---- fuzzy edges
                        if npg > 0 {
                            ui.add(egui::Slider::new(&mut st.fuzz, 0.0..=10.0).text("Fuzzy edges %"))
                                .on_hover_text("Soften polygon edges to show an uncertain or gradual boundary: the width of the soft edge as a percentage of the map; 0 = sharp");
                            ui.add_enabled(st.fuzz > 0.0, egui::Slider::new(&mut st.fuzz_irregular, 0.0..=1.0).text("Raggedness"))
                                .on_hover_text("0 = an even, smooth fade; 1 = an irregular, wandering edge")
                                .on_disabled_hover_text("Turn up Fuzzy edges first");
                        }

                        // ---- labels
                        ui.separator();
                        let mut lf = st.label_field.clone().unwrap_or_default();
                        egui::ComboBox::from_label("Labels")
                            .selected_text(if lf.is_empty() { "None".to_string() } else { lf.clone() })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut lf, String::new(), "None");
                                for name in &data.fields {
                                    ui.selectable_value(&mut lf, name.clone(), name);
                                }
                            })
                            .response
                            .on_hover_text("Write the value of this field beside each feature");
                        st.label_field = if lf.is_empty() { None } else { Some(lf) };
                        if st.label_field.is_some() {
                            ui.horizontal(|ui| {
                                ui.radio_value(&mut st.label_mode, "map".to_string(), "On the map").on_hover_text("Labels drawn into the map picture, draped over the terrain");
                                ui.radio_value(&mut st.label_mode, "3d".to_string(), "Floating in 3D")
                                    .on_hover_text("Labels float above the model on leader lines and always face you");
                            });
                            if st.label_mode == "3d" && st.label_height == 0.0 {
                                st.label_height = (span * 0.25).max(1.0).round();
                            }
                            ui.horizontal(|ui| {
                                ui.label("Font");
                                let mut f = st.label_font.clone();
                                egui::ComboBox::from_id_salt(("vfont", i))
                                    .selected_text(f.clone())
                                    .width(130.0)
                                    .show_ui(ui, |ui| {
                                        for (name, _) in crate::text::FONT_CHOICES {
                                            ui.selectable_value(&mut f, name.to_string(), *name);
                                        }
                                    })
                                    .response
                                    .on_hover_text("Typeface of the labels");
                                st.label_font = f;
                            });
                            ui.horizontal(|ui| {
                                ui.toggle_value(&mut st.label_bold, egui::RichText::new("B").strong())
                                    .on_hover_text("Bold: draw the labels in heavier letters so they stand out. Uses the font's own bold where the computer has it, otherwise thickens the letters");
                                ui.toggle_value(&mut st.label_italic, egui::RichText::new("I").italics())
                                    .on_hover_text("Italic: slant the labels, as maps often do for water and natural features. Uses the font's own italic where the computer has it, otherwise leans the letters");
                                ui.small("Bold / italic").on_hover_text("Click B or I to turn bold or italic on or off; both can be on together");
                            });
                            ui.add(egui::Slider::new(&mut st.label_size, 0.3..=5.0).text("Text size")).on_hover_text("Size of the labels (1 = about 2% of the map's height)");
                            color_row(ui, "Text colour", &mut st.label_color);
                            ui.checkbox(&mut st.label_halo, "Halo").on_hover_text("A contrasting outline around the letters so they read on any background");
                            if st.label_halo {
                                color_row(ui, "Halo colour", &mut st.label_halo_color);
                            }
                            if st.label_mode == "3d" {
                                // up to twice the map's height range (further if typed in or set by code)
                                let max_h = (span * 2.0).max(st.label_height).max(1.0);
                                ui.add(egui::Slider::new(&mut st.label_height, 0.0..=max_h).text("Leader line height").suffix(" elev. units"))
                                    .on_hover_text("How high above the ground each label floats, which sets the length of the leader lines, in the elevation data's units (e.g. metres). Drag the slider from 0 (labels sit on the ground) up to twice the map's height range; double-click the number to type an exact height");
                                color_row(ui, "Line colour", &mut st.label_line_color);
                                ui.add(egui::Slider::new(&mut st.label_line_width, 0.0..=6.0).text("Line width")).on_hover_text("Thickness of the leader lines in pixels; 0 = no line");
                                ui.add(egui::Slider::new(&mut st.label_line_alpha, 0.0..=1.0).text("Line opacity")).on_hover_text("How solid the leader lines are");
                                ui.checkbox(&mut st.label_dashed, "Dashed line").on_hover_text("Draw the leader lines dashed");
                                ui.checkbox(&mut st.label_box, "Billboard panel").on_hover_text("A small panel behind each floating label, outlined in the line colour");
                                if st.label_box {
                                    color_row(ui, "Panel colour", &mut st.label_box_color);
                                    ui.add(egui::Slider::new(&mut st.label_box_opacity, 0.0..=1.0).text("Panel opacity")).on_hover_text("0 = see-through, 1 = solid");
                                }
                                ui.checkbox(&mut st.label_avoid_overlap, "Keep labels from overlapping")
                                    .on_hover_text("Nearer labels come first; a label that would cover one is raised above it on a thin line, or left out when there's no room");
                            } else {
                                ui.checkbox(&mut st.label_avoid_overlap, "Keep labels from overlapping")
                                    .on_hover_text("A label that would cover one already placed moves to the right, left or below its point, and is left out only when none of those is free");
                            }
                        }
                    });
            }
            ui.small("The key (legend) is under Scale bar, north arrow, and key.");
            if let Some((i, k)) = delete {
                self.delete_point(i, k);
            }
            #[cfg(target_arch = "wasm32")]
            if let Some(p) = download {
                self.download_points(&p);
            }
            #[cfg(not(target_arch = "wasm32"))]
            let _ = download;
            if let Some((i, d)) = action {
                match d {
                    0 => {
                        if self.editing_file().as_deref() == Some(self.map.vectors[i].data.path.as_str()) {
                            self.point_edit = None;
                        }
                        self.map.vectors.remove(i);
                    }
                    2 if i < self.map.vectors.len() => {
                        let path = self.map.vectors[i].data.path.clone();
                        self.edit_point_layer(&path);
                        self.tab = Tab::Map;
                    }
                    3 => self.stop_point_edit(),
                    -1 if i > 0 => self.map.vectors.swap(i, i - 1),
                    1 if i + 1 < self.map.vectors.len() => self.map.vectors.swap(i, i + 1),
                    _ => {}
                }
            }
        });
    }
}

impl JApp {
    /// Colour layers (Surface colour): colours laid over the landscape by altitude and slope,
    /// each limit with a fuzzy zone, broken up by fractal noise.
    fn colour_layer_controls(&mut self, ui: &mut egui::Ui, lo: f32, hi: f32) {
        let colours_check = self.shot.is_some() && std::env::var("JT_OPEN").as_deref() == Ok("colours");
        if colours_check {
            ui.scroll_to_cursor(Some(egui::Align::TOP));
        }
        egui::CollapsingHeader::new(RichText::new("Colour layers (altitude, slope, breakup)").strong())
            .id_salt("colour_layers")
            .default_open(!self.map.colour_layers.is_empty())
            .open(colours_check.then_some(true))
            .show(ui, |ui| {
                ui.small("Colours laid over the surface colour (or a satellite image) where the height and slope allow, with soft edges and natural patchiness.")
                    .on_hover_text("Layers are painted from the bottom of the list up, so a layer covers the ones listed below it");
                ui.small(RichText::new("The top of the list is on top: a new layer goes above the others.").color(Color32::from_rgb(90, 110, 130)))
                    .on_hover_text("Layers are painted from the bottom of the list up, so each layer covers the ones listed below it. A new layer (or a copy) appears at the top, over the rest. Drag layers in the box, or use Up and Down, to change the order; click one to show its settings.");
                let span = (hi - lo).abs().max(1.0);
                // new layers go on top of everything, a satellite image too
                let above_raster = self.map.raster.is_some() || self.map.colour_layers.last().is_some_and(|l| l.above_raster);
                let layers_before = self.map.colour_layers.len();
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Add layer").on_hover_text("A new layer covering everywhere; then limit it by altitude and slope. It goes at the top of the list, painted over the layers below it and over a satellite image or other raster.").clicked() {
                        let n = self.map.colour_layers.len() as u32;
                        self.map.colour_layers.push(crate::layers::ColourLayer {
                            name: format!("Layer {}", n + 1),
                            min_alt: lo + span * 0.3,
                            max_alt: lo + span * 0.7,
                            min_alt_fuzzy: span * 0.08,
                            max_alt_fuzzy: span * 0.08,
                            seed: n * 17 + 1,
                            above_raster,
                            ..Default::default()
                        });
                        self.colour_sel = Some(self.map.colour_layers.len() - 1);
                    }
                    if ui.button("Example: grass, rock, snow").on_hover_text("Add three layers to start from: grass on gentle ground, rock on steep slopes, snow high up. They go above a satellite image; drag them under its row in the list to put them beneath it").clicked() {
                        let stack = crate::layers::example_stack(lo, hi).into_iter().map(|l| crate::layers::ColourLayer { above_raster, ..l });
                        self.map.colour_layers.extend(stack);
                        self.colour_sel = Some(self.map.colour_layers.len() - 1);
                    }
                    if ui.button("Example: forest").on_hover_text("A patchy dark-green layer on the lower, gentler ground, raised into a lumpy canopy so it reads as woodland from a distance. It goes above a satellite image, if there is one").clicked() {
                        self.map.colour_layers.push(crate::layers::ColourLayer { above_raster, ..crate::layers::example_forest(lo, hi) });
                        self.colour_sel = Some(self.map.colour_layers.len() - 1);
                    }
                    if !self.map.colour_layers.is_empty() && ui.button("Remove all").clicked() {
                        self.map.colour_layers.clear();
                    }
                });
                if self.map.colour_layers.len() != layers_before {
                    self.raster_row_sel = false;
                }
                if !self.cell_known {
                    ui.small(RichText::new("Set the cell size under Elevation data so slopes are measured in true degrees.").color(Color32::from_rgb(200, 120, 0)));
                }
                let n = self.map.colour_layers.len();
                let mut action: Option<(usize, i32)> = None;
                // a row of the box to move to another place (both counted from the bottom)
                let mut move_row: Option<(usize, usize)> = None;

                let (mut paint_start, mut remove_paint, mut paint_saved): (Option<usize>, Option<usize>, Option<usize>) = (None, None, None);
                let fz_speed = (span / 300.0).max(0.01);
                let (base_w, base_h) = (self.hm_base.w, self.hm_base.h);
                // the layers, top of the stack first: drag to reorder, click one to show its settings
                // (the raster has a row of its own among them, to drag layers above or under it)
                let raster = self.map.raster.as_ref().filter(|_| n > 0).map(|r| (r.data.name.clone(), r.style.clone()));
                let has_raster = raster.is_some();
                let total = n + has_raster as usize;
                let rows: Vec<(String, bool)> = (0..total)
                    .rev()
                    .map(|row| match (crate::layers::layer_in_row(&self.map.colour_layers, has_raster, row), &raster) {
                        (None, Some((name, st))) => {
                            let short: String = name.chars().take(24).collect();
                            (format!("Raster: {short}{}", if short.len() < name.len() { "…" } else { "" }), st.show)
                        }
                        (k, _) => {
                            let l = &self.map.colour_layers[k.unwrap_or(0)];
                            (l.name.clone(), l.enabled)
                        }
                    })
                    .collect();
                // (until one is chosen, the top layer's settings show)
                let row_of = |k: usize| crate::layers::row_of(&self.map.colour_layers, has_raster, k);
                let chosen = if has_raster && self.raster_row_sel { Some(crate::layers::under_raster(&self.map.colour_layers)) } else { self.colour_sel.filter(|&k| k < n).map(row_of) };
                let mut sel_d = chosen.or((n > 0).then(|| row_of(n - 1))).map(|row| total - 1 - row);
                let shown_before = sel_d;
                if let Some((from, to)) = reorder_box(
                    ui,
                    "colour_layers_box",
                    &rows,
                    &mut sel_d,
                    "Drag a layer up or down to change the order (the top of the list is painted on top); click one to show its settings below. \
                     The Raster row is your satellite image or other raster: layers above it are painted over the image, layers under it beneath. \
                     You can drag the Raster row too",
                ) {
                    crate::layers::move_row(&mut self.map.colour_layers, has_raster, total - 1 - from, total - 1 - to);
                    self.paint_layer = None;
                    sel_d = Some(to);
                }
                let sel_row = sel_d.map(|d| total - 1 - d);
                let sel_layer = sel_row.and_then(|row| crate::layers::layer_in_row(&self.map.colour_layers, has_raster, row));
                if chosen.is_some() || sel_d != shown_before {
                    self.raster_row_sel = sel_row.is_some() && sel_layer.is_none();
                    if sel_layer.is_some() {
                        self.colour_sel = sel_layer;
                    }
                }
                if let (Some((name, st)), Some(_), None) = (&raster, sel_row, sel_layer) {
                    ui.label(RichText::new(format!("Raster: {name}")).strong());
                    ui.small("Layers above this row are painted over the image, and layers under it beneath. Its own settings are higher up, under Colour from a raster.")
                        .on_hover_text("Drag this row to the bottom of the list to put every layer above the image, or to the top to put them all beneath it");
                    if !st.before_shadows {
                        ui.small("The raster is set to On top, so layers above it get no sun shadows either. Choose Under the shading to shade them all.");
                    }
                }
                if let (Some(i), Some(row)) = (sel_layer, sel_row) {
                    let painting_this = self.paint_layer == Some(i);
                    let under = crate::layers::under_raster(&self.map.colour_layers);
                    let l = &mut self.map.colour_layers[i];
                    ui.label(RichText::new(format!("{} (layer {} of {n}, from the top)", l.name, n - i)).strong());
                    egui::Frame::group(ui.style()).inner_margin(egui::Margin::same(6.0)).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut l.enabled, "Show");
                            ui.add(egui::TextEdit::singleline(&mut l.name).desired_width(110.0)).on_hover_text("The layer's name");
                            // the list shows the top of the stack first, so Up moves a layer over the one above it
                            if row + 1 < total && ui.small_button("Up").on_hover_text("Move up the list: painted over the layer (or satellite image) above it").clicked() {
                                move_row = Some((row, row + 1));
                            }
                            if row > 0 && ui.small_button("Down").on_hover_text("Move down the list: painted under the layer (or satellite image) below it").clicked() {
                                move_row = Some((row, row - 1));
                            }
                            if ui.small_button("Remove").clicked() {
                                action = Some((i, 0));
                            }
                            if ui.small_button("Copy").on_hover_text("Make a copy of this layer, with all its settings (and painting), just above it").clicked() {
                                action = Some((i, 2));
                            }
                        });
                        if let Some((_, st)) = &raster {
                            let mut above = l.above_raster;
                            if ui
                                .checkbox(&mut above, "Above the satellite image (raster)")
                                .on_hover_text(
                                    "Ticked: this layer is painted over the satellite image (or other raster), e.g. snow on the peaks of a photo. Lower Opacity to let the image show through. \
                                     Unticked: it lies beneath the image, and shows only where the image is see-through or blended (see Alpha and Blend mode under Colour from a raster)",
                                )
                                .changed()
                            {
                                // the row next to the raster, on its other side
                                move_row = Some((row, under));
                            }
                            if !l.above_raster && st.show && st.mode == "normal" && st.opacity >= 1.0 {
                                ui.small(RichText::new("Hidden beneath the image: tick the box above to paint it on top.").color(Color32::from_rgb(200, 120, 0)))
                                    .on_hover_text("The image covers the land fully. Any shaping of the ground by this layer still shows");
                            }
                        }
                        color_row(ui, "Colour", &mut l.color);
                        ui.add(egui::Slider::new(&mut l.opacity, 0.0..=1.0).text("Opacity")).on_hover_text("How strongly the layer covers what's below where it lies");
                        ui.add(egui::Slider::new(&mut l.coverage, 0.0..=1.0).text("Coverage")).on_hover_text("Share of the allowed ground the layer covers. With breakup, fewer and smaller patches as it drops.");
                        ui.add(egui::Slider::new(&mut l.variation, 0.0..=1.0).text("Colour variation")).on_hover_text("Lighter and darker mottling of the colour");
                        let mut two = !l.color2.trim().is_empty();
                        if ui.checkbox(&mut two, "Second colour").on_hover_text("Mix a second colour in by large soft patches (e.g. fresh and dry grass)").changed() {
                            l.color2 = if two { l.color.clone() } else { String::new() };
                        }
                        if two {
                            ui.indent("c2", |ui| {
                                color_row(ui, "Second colour", &mut l.color2);
                                ui.add(egui::Slider::new(&mut l.color_scale, 4.0..=400.0).logarithmic(true).text("Patch size (cells)")).on_hover_text("Size of the patches of each colour");
                                ui.add(egui::Slider::new(&mut l.color_contrast, 0.2..=5.0).logarithmic(true).text("Colour contrast")).on_hover_text("Low = the colours blend softly; high = distinct patches of each");
                            });
                        }
                        ui.label(RichText::new("Altitude").strong());
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut l.limit_min_alt, "Minimum").on_hover_text("Only above this height");
                            ui.add_enabled(l.limit_min_alt, egui::DragValue::new(&mut l.min_alt).speed(fz_speed));
                            ui.label("fuzzy zone");
                            ui.add_enabled(l.limit_min_alt, egui::DragValue::new(&mut l.min_alt_fuzzy).range(0.0..=1.0e6).speed(fz_speed))
                                .on_hover_text("Height over which the layer fades in above its lowest altitude (elevation units)");
                        });
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut l.limit_max_alt, "Maximum").on_hover_text("Only below this height");
                            ui.add_enabled(l.limit_max_alt, egui::DragValue::new(&mut l.max_alt).speed(fz_speed));
                            ui.label("fuzzy zone");
                            ui.add_enabled(l.limit_max_alt, egui::DragValue::new(&mut l.max_alt_fuzzy).range(0.0..=1.0e6).speed(fz_speed))
                                .on_hover_text("Height over which the layer fades out below its highest altitude (elevation units)");
                        });
                        ui.small(format!("This data runs from {lo:.0} to {hi:.0}."));
                        ui.label(RichText::new("Slope").strong());
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut l.limit_min_slope, "Minimum").on_hover_text("Only on slopes at least this steep (degrees), e.g. rock on cliffs");
                            ui.add_enabled(l.limit_min_slope, egui::DragValue::new(&mut l.min_slope).range(0.0..=90.0).speed(0.2).suffix("°"));
                            ui.label("fuzzy");
                            ui.add_enabled(l.limit_min_slope, egui::DragValue::new(&mut l.min_slope_fuzzy).range(0.0..=60.0).speed(0.2).suffix("°"));
                        });
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut l.limit_max_slope, "Maximum").on_hover_text("Only on slopes gentler than this (degrees), e.g. grass or snow");
                            ui.add_enabled(l.limit_max_slope, egui::DragValue::new(&mut l.max_slope).range(0.0..=90.0).speed(0.2).suffix("°"));
                            ui.label("fuzzy");
                            ui.add_enabled(l.limit_max_slope, egui::DragValue::new(&mut l.max_slope_fuzzy).range(0.0..=60.0).speed(0.2).suffix("°"));
                        });
                        ui.label(RichText::new("Facing and shape of the ground").strong());
                        ui.add(egui::Slider::new(&mut l.lean, 0.0..=1.0).text("Lean"))
                            .on_hover_text("Prefer slopes facing one way: 0 = any way, 1 = only that way (e.g. snow lingering on shaded north-facing slopes). Flat ground is left alone.");
                        if l.lean > 0.0 {
                            ui.horizontal(|ui| {
                                ui.add_space(12.0);
                                ui.label("Facing");
                                ui.add(egui::DragValue::new(&mut l.lean_direction).range(0.0..=359.0).speed(1.0).suffix("°")).on_hover_text("Compass direction the favoured slopes face: 0 north, 90 east, 180 south, 270 west");
                                for (lab, deg) in [("N", 0.0), ("E", 90.0), ("S", 180.0), ("W", 270.0)] {
                                    if ui.small_button(lab).clicked() {
                                        l.lean_direction = deg;
                                    }
                                }
                            });
                        }
                        ui.add(egui::Slider::new(&mut l.favour, -1.0..=1.0).text("Hollows (-) / rises (+)"))
                            .on_hover_text("Below 0 the layer gathers in hollows and gullies (snow drifts, sediment, damp vegetation); above 0 it keeps to ridges and knolls (bare rock, wind-scoured ground)");
                        if l.favour != 0.0 {
                            ui.indent("fav", |ui| {
                                ui.add(egui::Slider::new(&mut l.favour_zone, 1.0..=60.0).logarithmic(true).text("Compared over (cells)")).on_hover_text("How far around each place counts as its surroundings: small = little dips and bumps, large = whole valleys and ridges");
                            });
                        }
                        ui.add_enabled(i > 0, egui::Checkbox::new(&mut l.inside_below, "Only on the layer below"))
                            .on_hover_text("A child layer: it appears only where the layer above it in this list lies (e.g. wildflowers only within the grass)")
                            .on_disabled_hover_text("The first layer has nothing under it");
                        ui.label(RichText::new("Fractal breakup").strong());
                        ui.add(egui::Slider::new(&mut l.breakup, 0.0..=1.0).text("Breakup"))
                            .on_hover_text("0 = smooth fades across the fuzzy zones; 1 = natural patches with ragged edges instead");
                        ui.add_enabled_ui(l.breakup > 0.0, |ui| {
                            ui.add(egui::Slider::new(&mut l.feature_scale, 2.0..=400.0).logarithmic(true).text("Feature size (cells)")).on_hover_text("Size of the largest patches");
                            ui.add(egui::Slider::new(&mut l.roughness, 0.0..=1.0).text("Roughness")).on_hover_text("How fine the ragged detail goes: 0 = smooth blobs, 1 = rough down to single cells");
                            ui.add(egui::Slider::new(&mut l.contrast, 0.2..=5.0).logarithmic(true).text("Edge contrast")).on_hover_text("Sharpness of the patch edges");
                            ui.add(egui::Slider::new(&mut l.warp, 0.0..=1.0).text("Warp")).on_hover_text("Swirl the patches into flowing, natural shapes instead of round blobs");
                            ui.horizontal(|ui| {
                                ui.add(egui::DragValue::new(&mut l.seed).range(0..=100000)).on_hover_text("Each number gives a different pattern");
                                ui.label("seed");
                                ui.checkbox(&mut l.invert_breakup, "Invert").on_hover_text("Swap where the patches and the gaps fall");
                            });
                        });
                        ui.label(RichText::new("Shape the ground").strong());
                        ui.add(egui::Slider::new(&mut l.smooth_ground, 0.0..=1.0).text("Smooth"))
                            .on_hover_text("Soften the ground under the layer, as snow or sediment blankets it");
                        if l.smooth_ground > 0.0 {
                            ui.indent("sm", |ui| {
                                ui.add(egui::Slider::new(&mut l.smooth_size, 1.0..=30.0).logarithmic(true).text("Over (cells)")).on_hover_text("How widely the ground is softened");
                            });
                        }
                        // balanced: 0 in the middle, raising to the right and digging to the left,
                        // each reaching one and a half times the height range, finely graded near 0
                        // (logarithmic both ways) so small raises like trees are easy to set
                        let reach = (span * 1.5).max(200.0);
                        ui.add(egui::Slider::new(&mut l.displace, -reach..=reach).logarithmic(true).smallest_positive(0.5).clamp_to_range(false).text("Height"))
                            .on_hover_text(
                                "Raise (right) or dig (left) the ground where the layer lies, in elevation units: e.g. 10-25 m for trees, \
                                 or hundreds of metres down to hollow out the earth. Finely graded near 0; type any value in the box. \
                                 0 = colour only.",
                            );
                        ui.horizontal(|ui| {
                            for (lab, v) in [("Dig deep", -span * 0.5), ("Trees", 15.0), ("Flat", 0.0)] {
                                if ui.small_button(lab).clicked() {
                                    l.displace = (v * 10.0f32).round() / 10.0;
                                }
                            }
                        });
                        ui.add_enabled_ui(l.displace != 0.0, |ui| {
                            ui.add(egui::Slider::new(&mut l.displace_roughness, 0.0..=1.0).text("Roughness"))
                                .on_hover_text("0 = a smooth raised sheet; 1 = fully lumpy, like tree crowns and bushes seen from afar");
                            ui.add(egui::Slider::new(&mut l.displace_size, 0.5..=20.0).logarithmic(true).text("Bump size (cells)"))
                                .on_hover_text("Size of the lumps, in cells of the elevation data");
                            ui.add(egui::Slider::new(&mut l.edge_shape, 0.0..=1.0).text("Edges: sharp (0) / bowl (1)"))
                                .on_hover_text("0 = steep walls at the edge of the patch; 1 = a gradual bowl when digging (or a rounded mound when raising), deepest in the middle");
                            if l.edge_shape > 0.0 {
                                ui.add(egui::Slider::new(&mut l.edge_width, 1.0..=200.0).logarithmic(true).text("Bowl slope width (cells)"))
                                    .on_hover_text("How far in from the edge the bowl reaches full depth: small = steep sides and a flat floor, large = a wide shallow dish");
                            }
                        });
                        ui.label(RichText::new("Painted area").strong());
                        match &mut l.paint {
                            None => {
                                if ui.button("Paint this layer…").on_hover_text("Choose where the layer goes by painting on the 2D map; all the settings above still shape it inside the painted area").clicked() {
                                    l.paint = Some(crate::layers::PaintMask::new(base_w, base_h, 0.0));
                                    paint_start = Some(i);
                                }
                            }
                            Some(pm) => {
                                ui.horizontal_wrapped(|ui| {
                                    if ui.selectable_label(painting_this, if painting_this { "Painting (on the 2D Map)" } else { "Paint" }).on_hover_text("Paint on the 2D map: left-drag paints, right-drag erases").clicked() {
                                        paint_start = Some(if painting_this { usize::MAX } else { i });
                                    }
                                    if ui.small_button("Fill all").on_hover_text("Paint everywhere (then erase what you don't want)").clicked() {
                                        pm.data = Arc::new(vec![1.0; pm.w * pm.h]);
                                        paint_saved = Some(i);
                                    }
                                    if ui.small_button("Clear").on_hover_text("Erase the whole painting").clicked() {
                                        pm.data = Arc::new(vec![0.0; pm.w * pm.h]);
                                        paint_saved = Some(i);
                                    }
                                });
                                ui.add(egui::Slider::new(&mut self.brush_size, 1.0..=300.0).logarithmic(true).text("Brush size (cells)"))
                                    .on_hover_text("Size of the paint brush. While painting you can also turn the mouse wheel over the 2D map to change it.");
                                ui.add(egui::Slider::new(&mut self.brush_strength, 0.05..=1.0).text("Brush strength")).on_hover_text("How much each pass paints or erases");
                                ui.add(egui::Slider::new(&mut self.brush_soft, 0.0..=1.0).text("Brush softness")).on_hover_text("0 = a hard-edged brush, 1 = fades from the middle");
                                if ui.small_button("Stop using a painted area").on_hover_text("The layer goes back to covering everywhere its settings allow").clicked() {
                                    remove_paint = Some(i);
                                }
                            }
                        }
                    });
                }
                if let Some(i) = paint_start {
                    if i == usize::MAX {
                        self.paint_layer = None;
                    } else {
                        self.paint_layer = Some(i);
                        self.tab = Tab::Map;
                    }
                }
                if let Some(i) = remove_paint {
                    if let Some(l) = self.map.colour_layers.get_mut(i) {
                        l.paint = None;
                    }
                    if self.paint_layer == Some(i) {
                        self.paint_layer = None;
                    }
                }
                if let Some(i) = paint_saved {
                    let file = self.paint_file(i);
                    if let Some(pm) = self.map.colour_layers.get_mut(i).and_then(|l| l.paint.as_mut()) {
                        if pm.path.is_empty() {
                            pm.path = file.display().to_string();
                        }
                        let _ = pm.save_png(Path::new(&pm.path.clone()));
                    }
                }
                if self.paint_layer.is_some() {
                    ui.separator();
                    if ui.button("Done painting").clicked() {
                        self.paint_layer = None;
                    }
                }
                if let Some((i, d)) = action {
                    match d {
                        0 => {
                            self.map.colour_layers.remove(i);
                            // the one now in its place in the list (the next one down), if any
                            self.colour_sel = if self.map.colour_layers.is_empty() { None } else { Some(i.saturating_sub(1).min(self.map.colour_layers.len() - 1)) };
                        }
                        2 if i < self.map.colour_layers.len() => {
                            let mut c = self.map.colour_layers[i].clone();
                            c.name = format!("{} copy", c.name.trim());
                            // the copy keeps its painting in a file of its own, so painting one
                            // never changes the other
                            if let Some(pm) = &mut c.paint {
                                let stamp = web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
                                let file = self.paint_file(i).with_extension("").display().to_string();
                                pm.path = format!("{file}_copy{stamp}.png");
                                let _ = pm.save_png(Path::new(&pm.path.clone()));
                            }
                            self.map.colour_layers.insert(i + 1, c);
                            self.paint_layer = None;
                            self.colour_sel = Some(i + 1);
                        }
                        _ => {}
                    }
                }
                if let Some((from, to)) = move_row {
                    crate::layers::move_row(&mut self.map.colour_layers, has_raster, from, to);
                    self.colour_sel = crate::layers::layer_in_row(&self.map.colour_layers, has_raster, to);
                    self.paint_layer = None;
                }
            });
    }

    /// The legend (ggplot2-style guides): where it goes, how it looks, and every title and label.
    fn legend_controls(&mut self, ui: &mut egui::Ui) {
        egui::CollapsingHeader::new(RichText::new("Key (legend)").strong()).id_salt("legend_section").default_open(false).show(ui, |ui| {
            let guides_now = self.surface_guides();
            let s = &mut self.legend;
            if guides_now.is_empty() && self.map.vectors.iter().all(|l| !l.style.legend_show || !l.style.visible) {
                ui.small("Nothing is in the key yet: tick \"Show elevation in the key\" or a raster's \"Show in the key\" under Surface colour, or add vector layers.");
            }
            ui.checkbox(&mut s.on_3d, "On the 3D view and pictures").on_hover_text("Show the legend on the 3D view, snapshots, high-quality renders and turntables");
            ui.checkbox(&mut s.on_map, "On the 2D map").on_hover_text("Draw the legend into the 2D map picture (the map is also the model's surface, so it shows on the terrain too)");
            egui::ComboBox::from_label("Position")
                .selected_text(crate::vector::LEGEND_POSITIONS.iter().find(|(k, _)| *k == s.position).map(|(_, l)| *l).unwrap_or("Right"))
                .show_ui(ui, |ui| {
                    for (k, l) in crate::vector::LEGEND_POSITIONS {
                        ui.selectable_value(&mut s.position, k.to_string(), *l);
                    }
                })
                .response
                .on_hover_text("Where the legend sits on the picture (ggplot2 legend.position)");
            egui::ComboBox::from_label("Direction")
                .selected_text(match s.direction.as_str() {
                    "vertical" => "Vertical",
                    "horizontal" => "Horizontal",
                    _ => "Automatic",
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut s.direction, "auto".to_string(), "Automatic");
                    ui.selectable_value(&mut s.direction, "vertical".to_string(), "Vertical");
                    ui.selectable_value(&mut s.direction, "horizontal".to_string(), "Horizontal");
                })
                .response
                .on_hover_text("Entries listed downwards or side by side (automatic: side by side at the top and bottom, as ggplot2)");
            ui.add(egui::Slider::new(&mut s.margin, 0.0..=20.0).text("Gap from the edge %")).on_hover_text("Space between the legend and the edge of the picture or map");
            ui.add(egui::Slider::new(&mut s.offset_x, -50.0..=50.0).text("Move right %")).on_hover_text("Slide the legend right (or left, negative) from its position, as a percentage of the picture's width");
            ui.add(egui::Slider::new(&mut s.offset_y, -50.0..=50.0).text("Move up %")).on_hover_text("Slide the legend up (or down, negative) from its position, as a percentage of the picture's height");
            if ui.small_button("Centre the nudges").on_hover_text("Put the legend back at its position without any sliding").clicked() {
                s.offset_x = 0.0;
                s.offset_y = 0.0;
            }
            ui.separator();
            ui.checkbox(&mut s.on_ground, "On the ground beside the model")
                .on_hover_text("Lay the legend flat on the ground next to the 3D model, like the north arrow; it turns and tilts with the view");
            if s.on_ground {
                egui::ComboBox::from_label("Side")
                    .selected_text(match s.ground_side.as_str() {
                        "n" => "North",
                        "e" => "East",
                        "w" => "West",
                        "ne" => "North-east",
                        "nw" => "North-west",
                        "se" => "South-east",
                        "sw" => "South-west",
                        _ => "South",
                    })
                    .show_ui(ui, |ui| {
                        for (k, l) in [("s", "South"), ("n", "North"), ("e", "East"), ("w", "West"), ("se", "South-east"), ("sw", "South-west"), ("ne", "North-east"), ("nw", "North-west")] {
                            ui.selectable_value(&mut s.ground_side, k.to_string(), l);
                        }
                    })
                    .response
                    .on_hover_text("Which side of the model the legend lies on");
                ui.add(egui::Slider::new(&mut s.ground_distance, -20.0..=60.0).text("Distance from the model %"))
                    .on_hover_text("Gap between the model (or its shadow) and the legend, as a percentage of the model's longer side");
                ui.add(egui::Slider::new(&mut s.ground_slide, -80.0..=80.0).text("Slide along the side %")).on_hover_text("Move the legend along that side of the model");
                ui.add(egui::Slider::new(&mut s.ground_size, 10.0..=150.0).text("Size %")).on_hover_text("The legend's longer side, as a percentage of the model's longer side");
                ui.add(egui::Slider::new(&mut s.ground_angle, -180.0..=180.0).text("Turn °")).on_hover_text("Turn the legend on the ground, e.g. to face your usual view");
            }
            ui.separator();
            ui.horizontal(|ui| {
                ui.label("Heading");
                ui.add(egui::TextEdit::singleline(&mut s.title).hint_text("none").desired_width(170.0)).on_hover_text("An overall heading above the whole legend (leave empty for none)");
            });
            ui.horizontal(|ui| {
                ui.label("Font");
                let mut f = s.font.clone();
                egui::ComboBox::from_id_salt("legend_font")
                    .selected_text(f.clone())
                    .width(130.0)
                    .show_ui(ui, |ui| {
                        for (name, _) in crate::text::FONT_CHOICES {
                            ui.selectable_value(&mut f, name.to_string(), *name);
                        }
                    })
                    .response
                    .on_hover_text("Typeface of the legend");
                s.font = f;
            });
            ui.add(egui::Slider::new(&mut s.text_size, 0.4..=3.0).text("Text size")).on_hover_text("Size of the entry labels");
            ui.add(egui::Slider::new(&mut s.title_size, 0.5..=2.5).text("Title size")).on_hover_text("Size of the titles, relative to the labels");
            ui.add(egui::Slider::new(&mut s.key_size, 0.5..=3.0).text("Key size")).on_hover_text("Size of the symbol squares (ggplot2 legend.key.size)");
            color_row(ui, "Text colour", &mut s.text_color);
            color_row(ui, "Background", &mut s.background);
            ui.add(egui::Slider::new(&mut s.background_alpha, 0.0..=1.0).text("Background opacity")).on_hover_text("0 = no background box, 1 = solid");
            let mut keybg = !matches!(s.key_background.trim(), "" | "none" | "NA");
            if ui.checkbox(&mut keybg, "Square behind area keys").on_hover_text("A plain square behind each polygon symbol, like ggplot2's grey legend keys (off by default)").changed() {
                s.key_background = if keybg { "grey95".into() } else { "none".into() };
            }
            if keybg {
                color_row(ui, "Key square colour", &mut s.key_background);
            }
            ui.checkbox(&mut s.border, "Border").on_hover_text("A thin frame around the legend");
            if s.border {
                color_row(ui, "Border colour", &mut s.border_color);
            }
            ui.separator();
            ui.small("Titles and labels: type over any of them; empty = automatic.");
            let mut elev_tick = s.elevation;
            if ui.checkbox(&mut elev_tick, RichText::new("Elevation").strong()).on_hover_text("A colour bar of the heights (shown while the surface is coloured by height)").changed() {
                s.elevation = elev_tick;
            }
            if s.elevation {
                ui.horizontal(|ui| {
                    ui.add_space(12.0);
                    ui.label("Title");
                    ui.add(egui::TextEdit::singleline(&mut s.elevation_title).hint_text("none").desired_width(150.0)).on_hover_text("The elevation bar's title");
                });
                ui.horizontal(|ui| {
                    ui.add_space(12.0);
                    ui.label("Unit");
                    ui.add(egui::TextEdit::singleline(&mut s.elevation_unit).hint_text("none").desired_width(60.0)).on_hover_text("Written after each height, e.g. m or ft (empty = none)");
                });
                if self.map.surface != Surface::Height {
                    ui.small(RichText::new("Shown when Surface colour is set to By height.").color(Color32::from_rgb(200, 120, 0)));
                }
            }
            if let Some(r) = &mut self.map.raster {
                let data = r.data.clone();
                let st = &mut r.style;
                ui.push_id("legend_raster", |ui| {
                    ui.checkbox(&mut st.legend, RichText::new(format!("Raster: {}", data.name)).strong()).on_hover_text("Include the colouring raster in the key");
                    if !st.legend {
                        return;
                    }
                    let guide = crate::raster::legend_guide(&crate::raster::RasterLayer { data: data.clone(), style: st.clone() });
                    ui.horizontal(|ui| {
                        ui.add_space(12.0);
                        ui.label("Title");
                        let hint = guide.as_ref().map(|g| g.auto_title.clone()).unwrap_or_default();
                        ui.add(egui::TextEdit::singleline(&mut st.legend_title).hint_text(hint).desired_width(170.0)).on_hover_text("The raster's title in the key");
                    });
                    let autos: Vec<String> = match &guide {
                        Some(g) => match &g.bar {
                            Some(b) => b.ticks.iter().map(|t| t.2.clone()).collect(),
                            None => g.items.iter().map(|i| i.auto_label.clone()).collect(),
                        },
                        None => Vec::new(),
                    };
                    for auto in autos.iter().take(40) {
                        let mut v = st.legend_labels.iter().find(|(k, _)| k == auto).map(|(_, l)| l.clone()).unwrap_or_default();
                        let ch = ui
                            .horizontal(|ui| {
                                ui.add_space(24.0);
                                ui.add(egui::TextEdit::singleline(&mut v).hint_text(auto.clone()).desired_width(180.0)).on_hover_text(format!("Label for \"{auto}\""))
                            })
                            .inner
                            .changed();
                        if ch {
                            st.legend_labels.retain(|(k, _)| k != auto);
                            if !v.is_empty() {
                                st.legend_labels.push((auto.clone(), v));
                            }
                        }
                    }
                });
            }
            for (li, layer) in self.map.vectors.iter_mut().enumerate() {
                let guide = crate::vector::legend_guide(layer);
                let st = &mut layer.style;
                ui.push_id(("legend_layer", li), |ui| {
                    ui.checkbox(&mut st.legend_show, RichText::new(&layer.data.name).strong()).on_hover_text("Include this layer in the legend");
                    if !st.legend_show {
                        return;
                    }
                    ui.horizontal(|ui| {
                        ui.label("Title");
                        let hint = if guide.auto_title.is_empty() { "none".to_string() } else { guide.auto_title.clone() };
                        ui.add(egui::TextEdit::singleline(&mut st.legend_title).hint_text(hint).desired_width(170.0)).on_hover_text("This layer's title in the legend");
                    });
                    for it in guide.items.iter().take(60) {
                        let mut v = st.legend_labels.iter().find(|(k, _)| *k == it.auto_label).map(|(_, l)| l.clone()).unwrap_or_default();
                        let r = ui
                            .horizontal(|ui| {
                                ui.add_space(12.0);
                                ui.add(egui::TextEdit::singleline(&mut v).hint_text(it.auto_label.clone()).desired_width(200.0)).on_hover_text(format!("Label for \"{}\"", it.auto_label))
                            })
                            .inner;
                        if r.changed() {
                            st.legend_labels.retain(|(k, _)| *k != it.auto_label);
                            if !v.is_empty() {
                                st.legend_labels.push((it.auto_label.clone(), v));
                            }
                        }
                    }
                });
            }
        });
    }
}

/// The height palettes, then Fabio Crameri's scientific colour maps, for a palette menu.
fn height_palette_items(ui: &mut egui::Ui, value: &mut String) {
    egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
        for (n, _) in shade::HEIGHT_PALETTES {
            ui.selectable_value(value, n.to_string(), *n);
        }
        ui.separator();
        ui.label(RichText::new("Crameri scientific colour maps").small().strong());
        for (n, _) in crate::vector::CRAMERI {
            ui.selectable_value(value, n.to_string(), *n);
        }
    });
}

/// Settings of classified symbols: field, method, number of classes, colour ramp, breaks,
/// class colours and graduated sizes.
fn class_controls(ui: &mut egui::Ui, c: &mut crate::vector::Classify, data: &crate::vector::VectorData, numeric: &[String], i: usize) {
    let before = (c.field.clone(), c.method.clone(), c.n);
    egui::ComboBox::from_label("Number field")
        .selected_text(c.field.clone())
        .show_ui(ui, |ui| {
            for f in numeric {
                ui.selectable_value(&mut c.field, f.clone(), f);
            }
        })
        .response
        .on_hover_text("The field of numbers the classes are made from");
    egui::ComboBox::from_label("Method")
        .selected_text(crate::vector::CLASS_METHODS.iter().find(|(k, _)| *k == c.method).map(|(_, l)| *l).unwrap_or("?"))
        .show_ui(ui, |ui| {
            for (k, l) in crate::vector::CLASS_METHODS {
                ui.selectable_value(&mut c.method, k.to_string(), *l);
            }
        })
        .response
        .on_hover_text(
            "How the class edges are chosen. Natural breaks (Jenks): where the values naturally group. Quantile: the same number of features \
             in each class. Equal interval: equal steps. Pretty: round numbers. Standard deviation: steps of one standard deviation around the \
             mean. Manual: type your own edges below.",
        );
    let mut n = c.n;
    ui.add_enabled(c.method != "pretty", egui::Slider::new(&mut n, 2..=12).text("Classes"))
        .on_hover_text("How many classes")
        .on_disabled_hover_text("Pretty breaks choose their own number of classes from round numbers");
    if n != c.n {
        c.n = n;
        if c.method == "manual" {
            // spread new manual edges evenly between the ends
            let (lo, hi) = (c.breaks.first().copied().unwrap_or(0.0), c.breaks.last().copied().unwrap_or(1.0));
            c.breaks = (0..=n).map(|k| lo + (hi - lo) * k as f64 / n as f64).collect();
        }
    }
    if (c.field.clone(), c.method.clone(), c.n) != before {
        c.rebreak(data);
    }
    ui.horizontal(|ui| {
        let mut r = c.ramp.clone();
        egui::ComboBox::from_id_salt(("vramp", i))
            .selected_text(r.clone())
            .width(100.0)
            .show_ui(ui, |ui| {
                for (name, _) in crate::vector::RAMPS {
                    ui.selectable_value(&mut r, name.to_string(), *name);
                }
                ui.separator();
                ui.label(RichText::new("Crameri scientific").small().strong());
                for (name, _) in crate::vector::CRAMERI {
                    ui.selectable_value(&mut r, name.to_string(), *name);
                }
            })
            .response
            .on_hover_text("Colours from the lowest class to the highest: ColorBrewer and viridis ramps, and Fabio Crameri's scientific colour maps (even steps, colour-blind friendly)");
        if r != c.ramp {
            c.ramp = r;
            c.recolor();
        }
        if ui.button("Reverse").on_hover_text("Turn the colours round: highest class gets the first colour").clicked() {
            c.colors.reverse();
        }
    });
    ui.label("Class edges and colours").on_hover_text("Change an edge to set your own breaks (the method becomes Manual); click a colour to change it");
    let labels = c.labels();
    let span = (c.breaks.last().copied().unwrap_or(1.0) - c.breaks.first().copied().unwrap_or(0.0)).abs().max(1e-9);
    let mut edited = false;
    egui::ScrollArea::vertical().id_salt(("vclasses", i)).max_height(220.0).show(ui, |ui| {
        let nb = c.breaks.len();
        for k in 0..nb {
            ui.horizontal(|ui| {
                ui.label(if k == 0 { "from" } else { "to" });
                let mut b = c.breaks[k];
                if ui.add(egui::DragValue::new(&mut b).speed(span / 400.0)).on_hover_text("A class edge: click and type a value").changed() {
                    c.breaks[k] = b;
                    edited = true;
                }
                if k > 0 {
                    if let Some(col) = c.colors.get_mut(k - 1) {
                        color_row(ui, labels.get(k - 1).map(|s| s.as_str()).unwrap_or(""), col);
                    }
                }
            });
        }
    });
    if edited {
        c.method = "manual".into();
        // keep the edges in order
        for k in 1..c.breaks.len() {
            if c.breaks[k] < c.breaks[k - 1] {
                c.breaks[k] = c.breaks[k - 1];
            }
        }
    }
    let values = c.values(data);
    if !values.is_empty() {
        ui.small(format!("{} features with values from {} to {}", values.len(), crate::text::fmt_num(values[0] as f32), crate::text::fmt_num(values[values.len() - 1] as f32)));
    }
    ui.checkbox(&mut c.graduated, "Graduated sizes").on_hover_text("Bigger points and wider lines for higher classes (graduated symbols)");
    if c.graduated {
        ui.add(egui::Slider::new(&mut c.size_min, 0.2..=3.0).text("Smallest class ×")).on_hover_text("Size of the lowest class's symbols, times the normal size");
        ui.add(egui::Slider::new(&mut c.size_max, 0.5..=5.0).text("Largest class ×")).on_hover_text("Size of the highest class's symbols, times the normal size");
    }
}

/// A small histogram of the raster's bands with the stretch's dark and bright ends marked.
fn histogram_preview(ui: &mut egui::Ui, r: &crate::raster::Raster, st: &crate::raster::RasterStyle) {
    if r.stats.is_empty() {
        return;
    }
    let (resp, painter) = ui.allocate_painter(Vec2::new(ui.available_width().min(300.0), 64.0), egui::Sense::hover());
    let rect = resp.rect;
    painter.rect_filled(rect, 2.0, Color32::from_gray(250));
    painter.rect_stroke(rect, 2.0, egui::Stroke::new(1.0, Color32::from_gray(200)));
    // one value axis for every band
    let lo = r.stats.iter().map(|s| s.min).fold(f32::INFINITY, f32::min);
    let hi = r.stats.iter().map(|s| s.max).fold(f32::NEG_INFINITY, f32::max).max(lo + 1e-6);
    let x_of = |v: f32| rect.left() + (v - lo) / (hi - lo) * rect.width();
    let colours = if r.colour { vec![Color32::from_rgb(210, 60, 60), Color32::from_rgb(60, 160, 60), Color32::from_rgb(60, 90, 210)] } else { vec![Color32::from_gray(90)] };
    for (bs, c) in r.stats.iter().zip(colours.iter()) {
        let peak = bs.hist.iter().copied().max().unwrap_or(1).max(1) as f32;
        let n = bs.hist.len();
        let pts: Vec<egui::Pos2> = bs
            .hist
            .iter()
            .enumerate()
            .map(|(k, h)| {
                let v = bs.min + (bs.max - bs.min) * (k as f32 + 0.5) / n as f32;
                egui::pos2(x_of(v), rect.bottom() - 2.0 - (*h as f32 / peak).sqrt() * (rect.height() - 6.0))
            })
            .collect();
        painter.add(egui::Shape::line(pts, egui::Stroke::new(1.2, *c)));
        if let Some((a, b)) = crate::raster::stretch_range(st, bs, r.full_scale) {
            for v in [a, b] {
                if v >= lo && v <= hi {
                    painter.line_segment([egui::pos2(x_of(v), rect.top()), egui::pos2(x_of(v), rect.bottom())], egui::Stroke::new(1.0, c.gamma_multiply(0.6)));
                }
            }
        }
    }
    resp.on_hover_text(format!(
        "Histogram of the raster's values ({} to {}), with the stretch's dark and bright ends marked{}",
        crate::text::fmt_num(lo),
        crate::text::fmt_num(hi),
        if r.colour { " for each colour" } else { "" }
    ));
}

/// Two grids with the same size and values (missing values count as equal).
fn same_grid(a: &Grid, b: &Grid) -> bool {
    a.w == b.w && a.h == b.h && a.data.iter().zip(b.data.iter()).all(|(x, y)| x == y || (x.is_nan() && y.is_nan()))
}

/// A file's full path with forward slashes, for code that loads it again from anywhere.
fn full_path(p: &Path) -> String {
    let abs = crate::vfs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let s = abs.display().to_string();
    let s = s.strip_prefix(r"\\?\").unwrap_or(&s).to_string();
    s.replace('\\', "/")
}

/// "Where: …": altitude, slope and facing limits, each with a fuzzy zone, for a terrain filter or
/// a forest (`what` names it in the tips). `alo`/`span`: the data's height range. Returns true
/// when a change is finished (not while a value is being dragged).
pub(crate) fn limits_editor(ui: &mut egui::Ui, l: &mut crate::beta::Limits, alo: f32, span: f32, fz_speed: f32, id: impl std::hash::Hash, what: &str) -> bool {
    let mut redo = false;
    let done = |r: egui::Response| (r.changed() && !r.dragged()) || r.drag_stopped();
    let ahi = alo + span;
    egui::CollapsingHeader::new(format!("Where: {}", l.describe())).id_salt(id).default_open(l.any()).show(ui, |ui| {
        // one limit: a tick box, its value and its fuzzy zone
        let mut row = |ui: &mut egui::Ui, slot: &mut Option<[f32; 2]>, label: &str, start: [f32; 2], speed: f32, suffix: &str, tip: &str, fz_tip: &str| -> bool {
            let mut changed = false;
            ui.horizontal(|ui| {
                let mut on = slot.is_some();
                if ui.checkbox(&mut on, label).on_hover_text(tip).changed() {
                    *slot = if on { Some(start) } else { None };
                    changed = true;
                }
                let mut v = slot.unwrap_or(start);
                let r = ui.add_enabled(on, egui::DragValue::new(&mut v[0]).speed(speed).suffix(suffix));
                changed |= done(r);
                ui.label("fuzzy");
                let r = ui.add_enabled(on, egui::DragValue::new(&mut v[1]).range(0.0..=1.0e6).speed(speed).suffix(suffix)).on_hover_text(fz_tip);
                changed |= done(r);
                if on {
                    *slot = Some(v);
                }
            });
            changed
        };
        ui.label(RichText::new("Altitude").strong());
        redo |= row(ui, &mut l.min_alt, "Minimum", [alo + span * 0.5, span * 0.08], fz_speed, "", "Only above this height", &format!("Height over which {what} fades in above its lowest altitude (elevation units)"));
        redo |= row(ui, &mut l.max_alt, "Maximum", [alo + span * 0.75, span * 0.08], fz_speed, "", "Only below this height", &format!("Height over which {what} fades out below its highest altitude (elevation units)"));
        ui.small(format!("This data runs from {alo:.0} to {ahi:.0}."));
        ui.label(RichText::new("Slope").strong());
        redo |= row(ui, &mut l.min_slope, "Minimum", [20.0, 10.0], 0.2, "°", "Only on slopes at least this steep (degrees)", &format!("Degrees over which {what} fades in"));
        redo |= row(ui, &mut l.max_slope, "Maximum", [30.0, 10.0], 0.2, "°", "Only on slopes gentler than this (degrees)", &format!("Degrees over which {what} fades out"));
        ui.label(RichText::new("Direction the ground faces").strong());
        ui.horizontal(|ui| {
            let mut on = l.facing.is_some();
            if ui.checkbox(&mut on, "Facing").on_hover_text("Only on slopes facing one way (flat ground has no facing and is left in)").changed() {
                l.facing = if on { Some([180.0, 45.0, 30.0]) } else { None };
                redo = true;
            }
            let mut v = l.facing.unwrap_or([180.0, 45.0, 30.0]);
            let r = ui.add_enabled(on, egui::DragValue::new(&mut v[0]).range(0.0..=359.0).speed(1.0).suffix("°")).on_hover_text("Compass direction: 0 north, 90 east, 180 south, 270 west");
            redo |= done(r);
            for (lab, deg) in [("N", 0.0), ("E", 90.0), ("S", 180.0), ("W", 270.0)] {
                if ui.add_enabled(on, egui::Button::new(lab).small()).clicked() {
                    v[0] = deg;
                    redo = true;
                }
            }
            if on {
                l.facing = Some(v);
            }
        });
        if let Some(mut v) = l.facing {
            ui.horizontal(|ui| {
                ui.add_space(18.0);
                ui.label("within ±");
                let r = ui.add(egui::DragValue::new(&mut v[1]).range(0.0..=180.0).speed(0.5).suffix("°")).on_hover_text("How far either side of that direction still counts fully");
                redo |= done(r);
                ui.label("fuzzy");
                let r = ui.add(egui::DragValue::new(&mut v[2]).range(0.0..=180.0).speed(0.5).suffix("°")).on_hover_text(format!("Degrees beyond that over which {what} fades out"));
                redo |= done(r);
            });
            l.facing = Some(v);
        }
    });
    redo
}

/// What is being dragged in a layer box: (the box, the row).
#[derive(Clone, Copy, PartialEq)]
struct RowDrag(egui::Id, usize);

/// A box listing layers (in the order shown, each with whether it is on): drag a row up or down
/// to change the order; click a row to choose it (`selected`, an index into `rows`). Returns
/// (from, to) when a row was dropped: the row at `from` now belongs at position `to`.
fn reorder_box(ui: &mut egui::Ui, id_salt: &str, rows: &[(String, bool)], selected: &mut Option<usize>, tip: &str) -> Option<(usize, usize)> {
    let box_id = ui.make_persistent_id(id_salt);
    let mut result = None;
    let frame = egui::Frame::none()
        .fill(ui.visuals().extreme_bg_color)
        .stroke(egui::Stroke::new(1.0f32, Color32::from_gray(185)))
        .inner_margin(egui::Margin::same(3.0))
        .rounding(3.0);
    let shown = frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        if rows.is_empty() {
            ui.small("No layers yet.");
            return;
        }
        let dragging = egui::DragAndDrop::payload::<RowDrag>(ui.ctx()).filter(|p| p.0 == box_id).map(|p| p.1);
        let mut rects = Vec::with_capacity(rows.len());
        for (i, (label, on)) in rows.iter().enumerate() {
            let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 22.0), egui::Sense::click_and_drag());
            let resp = resp.on_hover_cursor(egui::CursorIcon::Grab).on_hover_text(tip);
            if resp.clicked() {
                *selected = Some(i);
            }
            if resp.drag_started() {
                egui::DragAndDrop::set_payload(ui.ctx(), RowDrag(box_id, i));
                *selected = Some(i);
            }
            let chosen = *selected == Some(i);
            let fill = if dragging == Some(i) {
                Color32::from_rgb(255, 222, 180)
            } else if chosen {
                ui.visuals().selection.bg_fill
            } else if resp.hovered() {
                Color32::from_gray(228)
            } else {
                Color32::TRANSPARENT
            };
            let p = ui.painter();
            p.rect_filled(rect, 2.0, fill);
            let col = if chosen {
                ui.visuals().selection.stroke.color
            } else if *on {
                ui.visuals().text_color()
            } else {
                Color32::from_gray(150)
            };
            let text = if *on { format!("☰   {label}") } else { format!("☰   {label}  (off)") };
            p.text(rect.left_center() + egui::vec2(6.0, 0.0), egui::Align2::LEFT_CENTER, text, egui::FontId::proportional(14.0), col);
            rects.push(rect);
        }
        // while a row is dragged: a line where it would land, and the move when let go
        if let Some(from) = dragging {
            if let Some(pos) = ui.ctx().pointer_interact_pos() {
                let all = rects[0].union(*rects.last().unwrap());
                if all.expand2(egui::vec2(0.0, 14.0)).contains(pos) {
                    let to = rects.iter().position(|r| pos.y < r.center().y).unwrap_or(rects.len());
                    let y = if to < rects.len() { rects[to].top() } else { rects[rects.len() - 1].bottom() };
                    ui.painter().hline(all.x_range(), y, egui::Stroke::new(2.5f32, Color32::from_rgb(255, 140, 0)));
                    if ui.input(|i| i.pointer.any_released()) {
                        let to = if to > from { to - 1 } else { to };
                        if to != from {
                            result = Some((from, to));
                        }
                        *selected = Some(to);
                        egui::DragAndDrop::clear_payload(ui.ctx());
                    }
                }
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            }
        }
    });
    let _ = shown;
    result
}

/// A small "Defaults" button at the top of a panel section; asks before resetting.
fn reset_button(ui: &mut egui::Ui, ask: &mut Option<&'static str>, section: &'static str) {
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
        if ui.small_button("↺ Defaults").on_hover_text(format!("Put every \"{section}\" setting back to its default")).clicked() {
            *ask = Some(section);
        }
    });
}

impl JApp {
    fn apply_reset(&mut self, section: &str) {
        let d = MapSettings::default();
        let v = default_view();
        match section {
            "3D objects" => {
                self.objects.clear();
                self.scatters.clear();
                self.obj_selected = None;
                self.obj_mode = 0;
                self.obj_drag = None;
            }
            "Terrain details" => {
                self.terrain.beta.clear();
                self.terrain.beta_refine = 1;
                self.rederive();
            }
            "Elevation data" => {
                self.terrain = crate::detail::TerrainDetail::default();
                self.exag = 1.0;
                self.resolution = 1.0;
                self.flip = false;
                self.swap = false;
                self.rederive();
            }
            "Surface colour" => {
                self.map.surface = d.surface;
                self.map.palette = d.palette;
                self.map.custom = d.custom;
                self.map.colorintensity = d.colorintensity;
                self.map.height_palette = d.height_palette;
                self.map.constant_color = d.constant_color;
                if let Some(r) = &mut self.map.raster {
                    r.style = crate::raster::RasterStyle::for_raster(&r.data);
                }
                self.map.contours = d.contours;
                self.map.contour_levels = d.contour_levels;
                self.map.contour_interval = d.contour_interval;
                self.map.contour_color = d.contour_color.clone();
                self.map.contour_alpha = d.contour_alpha;
                self.map.colour_layers.clear();
            }
            "Sun and shadows" => {
                self.map.sun_angle = d.sun_angle;
                self.map.sun_altitude = d.sun_altitude;
                self.map.ray = d.ray;
                self.map.ray_lambert = d.ray_lambert;
                self.map.ray_darken = d.ray_darken;
                self.map.light_width = d.light_width;
                self.map.lamb = d.lamb;
                self.map.lamb_darken = d.lamb_darken;
                self.map.ambient = d.ambient;
                self.map.ambient_darken = d.ambient_darken;
                self.map.ambient_sunbreaks = d.ambient_sunbreaks;
                self.map.ambient_maxsearch = d.ambient_maxsearch;
                self.map.ambient_strength = d.ambient_strength;
            }
            "Water" => {
                let (lo, hi) = crate::grid::range_of(&self.hm);
                self.map.water_level = if (lo..=hi).contains(&0.0) { 0.0 } else { lo };
                self.map.water2d = d.water2d;
                self.map.water_by_level = d.water_by_level;
                self.map.water_cutoff = d.water_cutoff;
                self.map.water_min_area = d.water_min_area;
                self.map.water_flat_below = d.water_flat_below;
                self.map.water_color = d.water_color;
                self.view.water = v.water;
                self.view.watercolor = v.watercolor;
                self.view.wateralpha = v.wateralpha;
                self.view.waterlinecolor = v.waterlinecolor;
                self.view.waterlinealpha = v.waterlinealpha;
                self.view.waterline_width = v.waterline_width;
                self.view.water_shader = v.water_shader;
                self.view.water_deep_color = v.water_deep_color.clone();
                self.view.water_depth_scale = v.water_depth_scale;
                self.view.water_foam = v.water_foam;
                self.view.water_waves = v.water_waves;
                self.view.water_wave_size = v.water_wave_size;
                self.view.water_glint = v.water_glint;
                self.view.water_sky = v.water_sky;
                self.view.water_wind = v.water_wind;
                self.view.water_caustics = v.water_caustics;
                self.view.water_deep_sim = v.water_deep_sim;
                self.view.water_cloud_refl = v.water_cloud_refl;
            }
            "Clouds" => {
                self.clouds3d = false;
                self.map.cloud_shadows = d.cloud_shadows;
                self.map.cloud_shadow_darken = d.cloud_shadow_darken;
                self.map.cloud_shadow_sun = d.cloud_shadow_sun;
                self.map.clouds = d.clouds;
                self.view.shore_through_clouds = v.shore_through_clouds;
                self.view.edge_through_clouds = v.edge_through_clouds;
            }
            "Mist and haze" => {
                self.view.mist = v.mist;
                self.view.haze = v.haze;
            }
            "Change 3D scene and camera" => {
                self.cam = Camera::default();
                self.view.background = v.background;
                self.view.solid = v.solid;
                self.view.soliddepth = v.soliddepth;
                self.view.solidcolor = v.solidcolor;
                self.view.strata = v.strata;
                self.view.solidlinecolor = v.solidlinecolor;
                self.view.baseshape = v.baseshape;
                self.view.shadow = v.shadow;
                self.view.shadow_darkness = v.shadow_darkness;
                self.view.linewidth = v.linewidth;
                self.smooth = 1;
                self.base_look = crate::grid::PictureLook::default();
            }
            "Scale bar, north arrow, and key" => {
                self.map.scalebar = crate::scalebar::ScaleBar2D::default();
                self.map.compass = crate::scalebar::Compass2D::default();
                self.view.compass = v.compass;
                self.view.compass_position = v.compass_position.clone();
                self.view.compass_angle = v.compass_angle;
                self.view.compass_scale_distance = v.compass_scale_distance;
                self.view.compass_shift_x = v.compass_shift_x;
                self.view.compass_radius = v.compass_radius;
                self.view.compass_color_n = v.compass_color_n.clone();
                self.view.compass_color_arrow = v.compass_color_arrow.clone();
                self.view.compass_color_background = v.compass_color_background.clone();
                self.view.compass_color_bevel = v.compass_color_bevel.clone();
                self.view.scalebar = v.scalebar;
                self.view.sb_position = v.sb_position;
                self.view.sb_segments = v.sb_segments;
                self.view.sb_scale_length = v.sb_scale_length;
                self.view.sb_color_first = v.sb_color_first;
                self.view.sb_color_second = v.sb_color_second;
                self.view.sb_color_text = v.sb_color_text;
                self.view.sb_text_size = v.sb_text_size;
                self.view.sb_limits = v.sb_limits;
                self.view.sb_unit = v.sb_unit;
                self.view.sb_distance = v.sb_distance;
                self.view.sb_shift_y = v.sb_shift_y;
                self.view.label_font = v.label_font.clone();
                self.map.scalebar.font = v.label_font.clone();
                self.map.compass.font = v.label_font;
                self.legend = crate::vector::LegendSettings::default();
                if let Some(r) = &mut self.map.raster {
                    r.style.legend = false;
                    r.style.legend_title.clear();
                    r.style.legend_labels.clear();
                }
                for l in self.map.vectors.iter_mut() {
                    l.style.legend_show = true;
                    l.style.legend_title.clear();
                    l.style.legend_labels.clear();
                }
            }
            "Vector layers and labels" => {
                // the layers stay; their looks go back to the defaults
                self.map.vector_detail = d.vector_detail;
                for (i, l) in self.map.vectors.iter_mut().enumerate() {
                    let mut st = crate::vector::VectorStyle::default();
                    st.color = crate::vector::palette_color("Set1", i, 9);
                    l.style = st;
                }
            }
            "Export options" => {
                self.snap_width = 1600;
                self.snap_shape = "view".into();
                self.snap_height = 1200;
                self.snap_smooth = 3;
                self.stl_width_mm = 125.0;
                self.map_dpi = 300.0;
                self.html_settings = crate::export_html::HtmlSettings::default();
                self.movie_cloud_time = 20.0;
                self.snap_vignette = false;
                self.movie_frames = 360;
                self.movie_fps = 30.0;
                self.movie_kind = "MP4 video".into();
                self.movie_oscillate = false;
                self.hq_settings = crate::hq::HqSettings::default();
                self.dof = crate::hq::DofSettings::default();
                self.tilt_shift = crate::hq::TiltShiftSettings::default();
                self.extras = crate::hq::SnapshotExtras::default();
            }
            _ => {}
        }
        self.output.push((format!("\"{section}\" settings put back to their defaults."), false));
    }

    fn reset_dialog(&mut self, ctx: &egui::Context) {
        let Some(section) = self.reset_ask else { return };
        let mut close = false;
        let mut confirm = false;
        egui::Window::new("Reset to defaults?")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label(format!("Put every \"{section}\" setting back to its default value?"));
                ui.small("Other sections are not changed.");
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("Reset").on_hover_text(tip("Reset")).clicked() {
                        confirm = true;
                    }
                    if ui.button("Cancel").on_hover_text(tip("Cancel")).clicked() {
                        close = true;
                    }
                });
            });
        if confirm {
            self.apply_reset(section);
            close = true;
        }
        if close {
            self.reset_ask = None;
        }
    }
}

// ----------------------------------------------------------------- widgets

/// The rock layers on the sides of the base.
fn strata_ui(ui: &mut egui::Ui, view: &mut View3D, picture: bool) {
    use crate::strata::{Strata, PRESETS};
    let base = view.solidcolor.clone();
    let s = &mut view.strata;
    ui.add_enabled_ui(!picture, |ui| {
        ui.checkbox(&mut s.on, "Rock layers on the sides")
            .on_hover_text("Show layers of rock on the cut sides of the base, like a cliff or a road cutting. They are made up by the program to look natural, not taken from a geological map")
            .on_disabled_hover_text("The picture on the sides covers the rock layers. Remove the picture to use them");
    });
    if !s.on || picture {
        return;
    }
    ui.indent("strata", |ui| {
        let now = s.preset_now();
        egui::ComboBox::from_label("Kind of rock")
            .selected_text(now.map(|i| PRESETS[i].0).unwrap_or("Your own"))
            .show_ui(ui, |ui| {
                for (i, p) in PRESETS.iter().enumerate() {
                    if ui.selectable_label(now == Some(i), p.0).on_hover_text(p.2).clicked() {
                        *s = s.restyled(i);
                    }
                }
            })
            .response
            .on_hover_text("Ready-made rocks. Choosing one sets the colours and all the sliders below; then change anything you like");
        if ui.button("New pattern").on_hover_text("Make different layers with the same settings. Each press gives another pattern").clicked() {
            s.seed = (s.seed + 1) % 10000;
        }
        color_row(ui, "Band under the ground", &mut s.colors[0]);
        color_row(ui, "Pale layers", &mut s.colors[1]);
        color_row(ui, "Dark layers", &mut s.colors[2]);
        color_row(ui, "Deep rock", &mut s.colors[3]);
        color_row(ui, "Stones and veins", &mut s.spot);
        if ui.button("Colours from the base colour").on_hover_text("Make the four rock colours from the Base colour above: paler for the top, darker for the deep rock").clicked() {
            s.colors = Strata::colors_from(&base);
        }
        ui.add(egui::Slider::new(&mut s.sharpen, 0.0..=crate::raster::SHARPEN_MAX).step_by(0.05).text("Sharpen rock")).on_hover_text(
            "Makes the layers, streaks and stones crisper. 0 = as painted, 1 = clear, 2 = strong, 4 = harsh, with bright and dark edges. It changes only the rock layers, not the land. It works on brightness, so the colours stay the same",
        );
        let mut slide = |v: &mut f32, r: std::ops::RangeInclusive<f32>, name: &str, tip: &str| {
            let step = if *r.end() > 1.0 { 1.0 } else { 0.01 };
            ui.add(egui::Slider::new(v, r).step_by(step).text(name)).on_hover_text(tip);
        };
        slide(&mut s.fade, 0.0..=1.0, "Transparency", "How far the plain Base colour shows through the rock layers. 0 = solid rock, 0.5 = soft, muted layers, 1 = only the base colour. The base itself stays solid");
        slide(&mut s.layers, 3.0..=60.0, "Number of layers", "How many layers there are from the highest ground down to the bottom of the base. Few = thick, bold layers; many = thin, fine ones");
        slide(&mut s.follow, 0.0..=1.0, "Follow the land", "1 = the layers rise and fall with the hills. 0 = the layers are level and the land cuts through them, as in a canyon. In between is a mix");
        slide(&mut s.folds, 0.0..=1.0, "Folds", "Big, slow bends in the layers, as if the ground had been squeezed. 0 = none, 1 = strongly folded");
        slide(&mut s.tilt, 0.0..=45.0, "Lean °", "Tips all the layers to one side, in degrees. 0 = not leaning. On a wide, thin base a few degrees already cross the whole side");
        slide(&mut s.tilt_direction, 0.0..=360.0, "Lean towards °", "Compass direction the leaning layers go down towards: 0 = north, 90 = east, 180 = south, 270 = west. It only matters when Lean is above 0");
        slide(&mut s.rough, 0.0..=1.0, "Roughness", "Wavy edges, uneven thickness and grain in the rock. 0 = smooth, even layers; 1 = rugged");
        slide(&mut s.soft, 0.0..=1.0, "Border smoothness", "How softly one layer passes into the next. 0 = crisp borders with small ripples, 0.5 = clean and smooth, 1 = the layers melt into each other");
        slide(&mut s.grain, 0.0..=1.0, "Rock grain", "Short dark and pale streaks along the layers, and fine speckle, as in real rock. 0 = clean, flat layers, 1 = very weathered");
        slide(&mut s.veins, 0.0..=1.0, "Mineral veins", "Thin broken threads of another mineral, along the layers and here and there across them. 0 = none, 1 = strong");
        slide(&mut s.inclusions, 0.0..=1.0, "Stones in the rock", "Pebbles, stones and lenses caught in the rock (geologists call them inclusions), more of them towards the bottom. 0 = none, 1 = crowded");
        slide(&mut s.contrast, 0.0..=1.0, "Layer contrast", "How much the layers differ from each other. 0 = nearly one colour, 1 = strong stripes");
        slide(&mut s.top_band, 0.0..=0.3, "Band thickness", "Thickness of the soil and pale band just under the ground, as a share of the block's height. 0 = no band");
        slide(&mut s.deep, 0.0..=1.0, "Deep rock height", "How far up from the bottom the dark, rough rock reaches. 0 = none, 0.5 = half way up, 1 = all the way");
    });
}

fn color_row(ui: &mut egui::Ui, label: &str, value: &mut String) {
    ui.horizontal(|ui| {
        let c = parse_color(value).unwrap_or([0.5, 0.5, 0.5]);
        let mut rgb = [(c[0] * 255.0) as u8, (c[1] * 255.0) as u8, (c[2] * 255.0) as u8];
        let t = color_tip(label);
        if egui::color_picker::color_edit_button_srgb(ui, &mut rgb).on_hover_text(&t).changed() {
            *value = color_to_hex([rgb[0] as f32 / 255.0, rgb[1] as f32 / 255.0, rgb[2] as f32 / 255.0]);
        }
        ui.add(egui::TextEdit::singleline(value).desired_width(90.0)).on_hover_text(&t);
        ui.label(label).on_hover_text(&t);
    });
}

/// Tooltip for a colour control: what it colours, plus how to choose a colour.
fn color_tip(label: &str) -> String {
    let what = tip(label);
    let how = "Click the swatch to pick a colour, or type a colour name (white, grey30, dodgerblue) or a #hex code.";
    if what == "Adjust this setting" || label == "Colour" {
        format!("{label}. {how}")
    } else {
        format!("{what}. {how}")
    }
}

fn named_or_color(ui: &mut egui::Ui, id: &str, label: &str, value: &mut String, names: &[&str]) {
    ui.horizontal(|ui| {
        let is_named = names.contains(&value.as_str());
        egui::ComboBox::from_id_salt(id).selected_text(if is_named { value.clone() } else { "custom".to_string() }).width(100.0).show_ui(ui, |ui| {
            for n in names {
                ui.selectable_value(value, n.to_string(), *n);
            }
            if ui.selectable_label(!is_named, "custom").clicked() && is_named {
                *value = "#4a90c0".into();
            }
        })
        .response
        .on_hover_text("Water colour: palette-matched colours (imhof1…, desert, bw), or custom to pick your own");
        if !is_named {
            let c = parse_color(value).unwrap_or([0.3, 0.5, 0.8]);
            let mut rgb = [(c[0] * 255.0) as u8, (c[1] * 255.0) as u8, (c[2] * 255.0) as u8];
            if egui::color_picker::color_edit_button_srgb(ui, &mut rgb).on_hover_text(color_tip(label)).changed() {
                *value = color_to_hex([rgb[0] as f32 / 255.0, rgb[1] as f32 / 255.0, rgb[2] as f32 / 255.0]);
            }
        }
        ui.label(label).on_hover_text("Water colour: pick a named colour or custom");
    });
}

/// A little sky dial: the dot's direction is the sun's compass direction, its distance from the
/// centre how low the sun is. Drag it to move the sun.
fn sun_widget(ui: &mut egui::Ui, angle: &mut f32, altitude: &mut f32) {
    let size = 96.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::click_and_drag());
    let c = rect.center();
    let r = size / 2.0 - 10.0;
    if resp.dragged() || resp.clicked() {
        if let Some(p) = resp.interact_pointer_pos() {
            let d = p - c;
            let dist = d.length().min(r);
            *angle = d.x.atan2(-d.y).to_degrees().rem_euclid(360.0);
            *altitude = (90.0 * (1.0 - dist / r)).clamp(0.5, 90.0);
        }
    }
    let p = ui.painter();
    p.circle_filled(c, r, Color32::from_rgb(40, 60, 90));
    p.circle_stroke(c, r, egui::Stroke::new(1.0_f32, Color32::from_gray(140)));
    p.circle_stroke(c, r * 0.5, egui::Stroke::new(0.5_f32, Color32::from_gray(90)));
    for (t, a) in [("N", 0.0f32), ("E", 90.0), ("S", 180.0), ("W", 270.0)] {
        let ar = a.to_radians();
        p.text(c + Vec2::new(ar.sin(), -ar.cos()) * (r + 6.0), egui::Align2::CENTER_CENTER, t, egui::FontId::proportional(10.0), Color32::from_gray(200));
    }
    let ar = angle.to_radians();
    let dist = r * (1.0 - *altitude / 90.0);
    let sp = c + Vec2::new(ar.sin(), -ar.cos()) * dist;
    p.line_segment([c, sp], egui::Stroke::new(1.0_f32, Color32::from_rgb(255, 220, 100)));
    p.circle_filled(sp, 6.0, Color32::from_rgb(255, 210, 80));
}

#[allow(dead_code)]
fn _unused(_: &CloudParams) {}
