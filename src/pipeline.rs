//! The 2D map recipe the side panel controls, its cached computation on a worker thread,
//! and the equivalent script for the code box.

use crate::clouds::CloudParams;
use crate::grid::{Grid, Img};
use crate::render3d::{Camera, View3D};
use crate::shade;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Condvar, Mutex};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Surface {
    Sphere,
    Height,
    Constant,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MapSettings {
    pub zscale: f32,
    pub sun_angle: f32,
    pub sun_altitude: f32,
    pub surface: Surface,
    pub palette: String,
    pub custom: [String; 5],
    pub colorintensity: f32,
    pub height_palette: String,
    pub constant_color: String,
    pub ray: bool,
    pub ray_lambert: bool,
    pub ray_darken: f32,
    pub light_width: f32,
    pub lamb: bool,
    pub lamb_darken: f32,
    pub ambient: bool,
    pub ambient_darken: f32,
    pub ambient_sunbreaks: usize,
    pub ambient_maxsearch: f32,
    /// how strongly the occlusion shows: its values raised to this power (1 = rayshader's)
    pub ambient_strength: f32,
    pub water2d: bool,
    pub water_by_level: bool,
    pub water_level: f32,
    pub water_cutoff: f32,
    pub water_min_area: f32,
    /// Flat-area mode: only flat areas at or below the water level count as lakes.
    pub water_flat_below: bool,
    pub water_color: String,
    pub contours: bool,
    pub contour_levels: usize,
    pub contour_color: String,
    pub contour_alpha: f32,
    /// contour spacing in elevation units (0 = the number of lines instead)
    pub contour_interval: f32,
    /// smooth the contour lines: the heights are softened over about this many cells first (0 = off)
    pub contour_smooth: f32,
    pub cloud_shadows: bool,
    pub cloud_shadow_darken: f32,
    pub cloud_shadow_sun: f32,
    pub clouds: CloudParams,
    /// metres per map cell (from the file, the sample, or typed in)
    pub cell_size: f32,
    pub scalebar: crate::scalebar::ScaleBar2D,
    pub compass: crate::scalebar::Compass2D,
    /// vector layers drawn on the map, bottom first
    pub vectors: Vec<crate::vector::VectorLayer>,
    /// map pixels per elevation cell for the vector layers (1-4: sharper lines and labels)
    pub vector_detail: usize,
    /// rows and columns of the grid swapped / turned upside down (so vectors follow)
    pub grid_swap: bool,
    pub grid_flip: bool,
    /// a raster that colours the surface, mixed in with a blend mode
    pub raster: Option<crate::raster::RasterLayer>,
    /// where the elevation data sits on the map (for lining rasters up)
    pub placement: crate::raster::Placement,
    /// the vector layers' legend on the 2D map (None = no legend there)
    pub legend: Option<Arc<crate::vector::LegendSpec>>,
    /// colour layers laid over the surface colour by altitude, slope and fractal breakup
    pub colour_layers: Vec<crate::layers::ColourLayer>,
    /// the ground before colour layers raised it (where the layers lie is decided on it); None
    /// when no layer raises the ground
    pub layer_base: Option<crate::layers::GridRef>,
}

impl Default for MapSettings {
    fn default() -> Self {
        MapSettings {
            zscale: 50.0,
            sun_angle: 315.0,
            sun_altitude: 45.0,
            surface: Surface::Sphere,
            palette: "verdant".into(),
            custom: ["#fff673".into(), "#55967a".into(), "#8fb28a".into(), "#55967a".into(), "#cfe0a9".into()],
            colorintensity: 1.0,
            height_palette: "default".into(),
            constant_color: "white".into(),
            ray: true,
            ray_lambert: true,
            ray_darken: 0.5,
            light_width: 0.533,
            lamb: true,
            lamb_darken: 0.7,
            ambient: false,
            ambient_darken: 0.0,
            ambient_sunbreaks: 24,
            ambient_maxsearch: 30.0,
            ambient_strength: 2.5,
            water2d: true,
            water_by_level: true,
            water_level: 0.0,
            water_cutoff: 0.999,
            water_min_area: 100.0,
            water_flat_below: true,
            water_color: "imhof1".into(),
            contours: false,
            contour_levels: 10,
            contour_color: "black".into(),
            contour_alpha: 0.6,
            contour_interval: 0.0,
            contour_smooth: 0.0,
            cloud_shadows: false,
            cloud_shadow_darken: 0.0,
            cloud_shadow_sun: 90.0,
            clouds: CloudParams::default(),
            cell_size: 50.0,
            scalebar: crate::scalebar::ScaleBar2D::default(),
            compass: crate::scalebar::Compass2D::default(),
            vectors: Vec::new(),
            vector_detail: 2,
            grid_swap: false,
            grid_flip: false,
            raster: None,
            placement: crate::raster::Placement::default(),
            colour_layers: Vec::new(),
            layer_base: None,
            legend: None,
        }
    }
}

enum Cached {
    G(Arc<Grid>),
    I(Arc<Img>),
}

#[derive(Default)]
pub struct Cache {
    hm_id: u64,
    items: HashMap<String, Cached>,
}

impl Cache {
    fn grid(&mut self, key: String, f: impl FnOnce() -> Grid) -> Arc<Grid> {
        if let Some(Cached::G(g)) = self.items.get(&key) {
            return g.clone();
        }
        let g = Arc::new(f());
        self.items.insert(key, Cached::G(g.clone()));
        g
    }
    fn img(&mut self, key: String, f: impl FnOnce() -> Img) -> Arc<Img> {
        if let Some(Cached::I(g)) = self.items.get(&key) {
            return g.clone();
        }
        let g = Arc::new(f());
        self.items.insert(key, Cached::I(g.clone()));
        g
    }
}

pub fn texture_for(s: &MapSettings) -> Img {
    if s.palette == "custom" {
        shade::create_texture(&s.custom[0], &s.custom[1], &s.custom[2], &s.custom[3], &s.custom[4], None)
    } else {
        shade::builtin_texture(&s.palette).unwrap_or_else(|| shade::builtin_texture("imhof1").unwrap())
    }
}

/// Run the recipe: surface colour → water → shadows → contours.
pub fn compute(hm: &Arc<Grid>, hm_id: u64, s: &MapSettings, cache: &mut Cache, stage: &dyn Fn(&str)) -> Img {
    if cache.hm_id != hm_id {
        cache.items.clear();
        cache.hm_id = hm_id;
    }
    stage("Colouring the surface");
    let base = match s.surface {
        Surface::Sphere => {
            let key = format!("sphere {} {} {:?} {:?}", s.palette, s.sun_angle, s.colorintensity, if s.palette == "custom" { s.custom.clone() } else { Default::default() });
            cache.img(key, || shade::sphere_shade(hm, s.sun_angle, &texture_for(s), s.colorintensity, None))
        }
        Surface::Height => cache.img(format!("height {}", s.height_palette), || shade::height_shade(hm, &shade::height_palette(&s.height_palette), None)),
        Surface::Constant => Arc::new(shade::constant_shade(hm, &s.constant_color, 1.0)),
    };
    let mut img: Img = (*base).clone();
    // colour layers: under the raster, or above it (when one shows)
    let raster_shown = s.raster.as_ref().is_some_and(|r| r.style.show);
    let over = |l: &crate::layers::ColourLayer| raster_shown && l.above_raster;
    let mut layer_masks = Vec::new();
    if s.colour_layers.iter().any(|l| l.enabled) {
        stage("Laying the colour layers");
        let mask_ground: &Grid = s.layer_base.as_ref().map(|b| &*b.0).unwrap_or(hm);
        layer_masks = crate::layers::masks(&s.colour_layers, mask_ground, s.cell_size);
        crate::layers::lay(&mut img, &s.colour_layers, &layer_masks, |l| !over(l));
    }
    // a raster's colours, lined up with the grid (cached: reprojecting every cell takes a moment)
    let raster_img = |cache: &mut Cache| -> Option<(Arc<Img>, crate::raster::RasterStyle)> {
        let r = s.raster.as_ref().filter(|r| r.style.show)?;
        let st = &r.style;
        let key = format!(
            "raster {:p} {} {} {} {} {} {} {:?} {}",
            Arc::as_ptr(&r.data),
            st.palette,
            st.min,
            st.max,
            st.stretch,
            st.smooth,
            hm.w * 100000 + hm.h,
            s.placement,
            // everything that changes the raster's colours (brightness and contrast were missing,
            // so moving those sliders kept showing the old colours)
            format!("{} {} {} {} {} {} {}", st.color_stretch, st.stretch_low, st.stretch_high, st.stddev_n, st.gamma, st.brightness, st.contrast)
        );
        let mut ov = cache.img(key.clone(), || crate::raster::resample(&r.data, st, hm.w, hm.h, &s.placement));
        if st.sharpen > 0.0 && crate::raster::can_sharpen(&r.data) {
            let key = format!("sharpened {} {} {key}", st.sharpen, st.sharpen_radius);
            // (only the latest: dragging the slider would pile them up)
            cache.items.retain(|k, _| *k == key || !k.starts_with("sharpened "));
            ov = cache.img(key, || {
                stage("Sharpening the picture");
                crate::raster::sharpen(&ov, &r.data, st, &s.placement)
            });
        }
        Some((ov, st.clone()))
    };
    if let Some((ov, st)) = raster_img(cache).filter(|(_, st)| st.before_shadows) {
        stage("Blending the raster");
        crate::raster::blend(&mut img, &ov, &st.mode, st.opacity);
        crate::layers::lay(&mut img, &s.colour_layers, &layer_masks, over);
    }
    if s.water2d {
        stage("Finding water");
        let key = format!("water {} {} {} {} {} {}", s.water_by_level, s.water_level, s.water_cutoff, s.water_min_area, s.zscale, s.water_flat_below);
        let mask = cache.grid(key, || {
            let min_area = if s.water_min_area > 0.0 { Some(s.water_min_area) } else { None };
            if s.water_by_level {
                // only ground that is really below the level (rayshader's pmax(hm, level) trick
                // also floods every flat area above it, such as terrace tops)
                shade::water_below(hm, s.water_level, min_area)
            } else {
                let mh = if s.water_flat_below { Some(s.water_level) } else { None };
                shade::detect_water(hm, s.zscale, s.water_cutoff, min_area, mh)
            }
        });
        img = shade::add_water(&img, &mask, &s.water_color);
    }
    if s.ray {
        stage("Tracing sun shadows");
        let key = format!("ray {} {} {} {} {}", s.sun_altitude, s.sun_angle, s.zscale, s.ray_lambert, s.light_width);
        let sh = cache.grid(key, || {
            let ab = shade::sun_anglebreaks(s.sun_altitude, s.light_width.max(0.001));
            shade::ray_shade(hm, s.sun_altitude, s.sun_angle, s.zscale, s.ray_lambert, Some(&ab), None)
        });
        img = shade::add_shadow(&img, &sh, s.ray_darken);
    }
    if s.lamb {
        stage("Shading slopes");
        let key = format!("lamb {} {} {}", s.sun_altitude, s.sun_angle, s.zscale);
        let sh = cache.grid(key, || shade::lamb_shade(hm, s.sun_altitude, s.sun_angle, s.zscale));
        img = shade::add_shadow(&img, &sh, s.lamb_darken);
    }
    if s.ambient {
        stage("Tracing ambient occlusion (this one takes a while)");
        let key = format!("ambient {} {} {} {}", s.ambient_sunbreaks, s.ambient_maxsearch, s.zscale, s.ambient_strength);
        let sh = cache.grid(key, || shade::ao_strength(shade::ambient_shade(hm, s.ambient_sunbreaks, s.ambient_maxsearch, s.zscale), s.ambient_strength));
        img = shade::add_shadow(&img, &sh, s.ambient_darken);
    }
    if s.cloud_shadows {
        stage("Casting cloud shadows");
        let key = format!("cloudshade {:?} {} {}", s.clouds, s.cloud_shadow_sun, s.zscale);
        let sh = cache.grid(key, || crate::clouds::cloud_shade(hm, &s.clouds, s.cloud_shadow_sun, s.zscale));
        img = shade::add_shadow(&img, &sh, s.cloud_shadow_darken);
    }
    if s.contours {
        stage("Drawing contours");
        // smoothed contours: traced on softened heights, so the lines run in smooth curves
        let soft;
        let chm: &Grid = if s.contour_smooth > 0.0 {
            soft = shade::smooth_heights(hm, s.contour_smooth);
            &soft
        } else {
            hm
        };
        let ov = if s.contour_interval > 0.0 {
            shade::contour_overlay_interval(chm, s.contour_interval, &s.contour_color, 1)
        } else {
            shade::contour_overlay(chm, s.contour_levels, &s.contour_color, 1)
        };
        img = shade::add_overlay(&img, &ov, s.contour_alpha);
    }
    if let Some((ov, st)) = raster_img(cache).filter(|(_, st)| !st.before_shadows) {
        stage("Blending the raster");
        crate::raster::blend(&mut img, &ov, &st.mode, st.opacity);
        crate::layers::lay(&mut img, &s.colour_layers, &layer_masks, over);
    }
    // missing data shows as transparent
    for (p, v) in img.data.iter_mut().zip(hm.data.iter()) {
        if !v.is_finite() {
            p[3] = 0.0;
        }
    }
    let mut cell = s.cell_size;
    if s.vectors.iter().any(|l| l.style.visible) && hm.w > 1 && hm.h > 1 {
        stage("Drawing vector layers");
        let detail = s.vector_detail.clamp(1, 4);
        // keep the enlarged map within a sensible size
        let detail = (1..=detail).rev().find(|d| (hm.w.max(hm.h) - 1) * d + 1 <= 4096).unwrap_or(1);
        img = crate::vector::upscale(&img, detail);
        cell /= detail as f32;
        let fr = crate::vector::Frame { gw: hm.w, gh: hm.h, detail: detail as f32, swap: s.grid_swap, flip: s.grid_flip, keep_alpha: true };
        crate::vector::draw_layers(&mut img, &s.vectors, fr);
    }
    if s.scalebar.show {
        crate::scalebar::draw_2d(&mut img, cell, &s.scalebar);
    }
    if s.compass.show {
        crate::scalebar::draw_compass_2d(&mut img, &s.compass);
    }
    if let Some(l) = &s.legend {
        crate::vector::draw_legend(&mut img, l);
    }
    img
}

fn q(s: &str) -> String {
    format!("\"{}\"", s)
}

fn n(v: f32) -> String {
    let r = (v * 1000.0).round() / 1000.0;
    if r == r.trunc() {
        format!("{}", r as i64)
    } else {
        format!("{}", r)
    }
}

fn b(v: bool) -> &'static str {
    if v {
        "TRUE"
    } else {
        "FALSE"
    }
}

/// The script equivalent to the current panel settings.
pub fn to_code(s: &MapSettings, v: &View3D, cam: &Camera, clouds3d: bool, data_name: &str, data_code: &str) -> String {
    let mut o = String::new();
    o += &format!("# SODcomplex script made from the panel settings ({data_name})\n");
    o += "# Edit anything, then press Run (Ctrl+Enter). Type help() for every command.\n";
    o += data_code;
    let raised = s.layer_base.is_some();
    if raised {
        o += "# Colour layers that raise the ground: where they lie is decided on the ground before raising\n";
        o += "hm_base = hm\n";
        for l in crate::layers::displacing(&s.colour_layers) {
            o += &format!("hm = add_layer_displacement(hm, hm_base, cellsize = {}, {})\n", n(s.cell_size), crate::layers::code_args(&l));
        }
        o += "\n";
    }
    o += "map = hm |>\n";
    match s.surface {
        Surface::Sphere => {
            if s.palette == "custom" {
                o += &format!(
                    "  sphere_shade(sunangle = {}, colorintensity = {},\n    texture = create_texture({}, {}, {}, {}, {}))",
                    n(s.sun_angle),
                    n(s.colorintensity),
                    q(&s.custom[0]),
                    q(&s.custom[1]),
                    q(&s.custom[2]),
                    q(&s.custom[3]),
                    q(&s.custom[4])
                );
            } else {
                o += &format!("  sphere_shade(texture = {}, sunangle = {}, colorintensity = {})", q(&s.palette), n(s.sun_angle), n(s.colorintensity));
            }
        }
        Surface::Height => o += &format!("  height_shade(texture = {})", q(&s.height_palette)),
        Surface::Constant => o += &format!("  constant_shade(color = {})", q(&s.constant_color)),
    }
    // (the layers above the raster come after it)
    let raster_shown = s.raster.as_ref().is_some_and(|r| r.style.show);
    let layers_code = |over: bool| -> String {
        let ground = if raised { "hm_base" } else { "hm" };
        let these = s.colour_layers.iter().filter(|l| l.enabled && (raster_shown && l.above_raster) == over);
        these.map(|l| format!(" |>\n  add_colour_layer({ground}, cellsize = {}, {})", n(s.cell_size), crate::layers::code_args(l))).collect()
    };
    o += &layers_code(false);
    if let Some(r) = s.raster.as_ref().filter(|r| r.style.show && r.style.before_shadows) {
        o += &format!(" |>\n  {}{}", crate::raster::to_code(r), layers_code(true));
    }
    if s.water2d {
        let area = if s.water_min_area > 0.0 { format!(", min_area = {}", n(s.water_min_area)) } else { String::new() };
        if s.water_by_level {
            o += &format!(" |>\n  add_water(water_below(hm, level = {}{area}), color = {})", n(s.water_level), q(&s.water_color));
        } else {
            let mh = if s.water_flat_below { format!(", max_height = {}", n(s.water_level)) } else { String::new() };
            o += &format!(" |>\n  add_water(detect_water(hm, zscale = {}, cutoff = {}{area}{mh}), color = {})", n(s.zscale), s.water_cutoff, q(&s.water_color));
        }
    }
    if s.ray {
        let ab = if (s.light_width - 0.533).abs() > 1e-4 { format!(", lightwidth = {}", n(s.light_width)) } else { String::new() };
        o += &format!(
            " |>\n  add_shadow(ray_shade(hm, sunaltitude = {}, sunangle = {}, zscale = {}, lambert = {}{ab}), {})",
            n(s.sun_altitude),
            n(s.sun_angle),
            n(s.zscale),
            b(s.ray_lambert),
            n(s.ray_darken)
        );
    }
    if s.lamb {
        o += &format!(" |>\n  add_shadow(lamb_shade(hm, sunaltitude = {}, sunangle = {}, zscale = {}), {})", n(s.sun_altitude), n(s.sun_angle), n(s.zscale), n(s.lamb_darken));
    }
    if s.ambient {
        o += &format!(
            " |>\n  add_shadow(ambient_shade(hm, sunbreaks = {}, maxsearch = {}, zscale = {}, strength = {}), {})",
            s.ambient_sunbreaks,
            n(s.ambient_maxsearch),
            n(s.zscale),
            n(s.ambient_strength),
            n(s.ambient_darken)
        );
    }
    let c = &s.clouds;
    let cloud_args = format!(
        "start_altitude = {}, end_altitude = {}, cloud_cover = {}, layers = {}, frequency = {}, fractal_levels = {}, attenuation_coef = {}, seed = {}, time = {}",
        n(c.start_altitude),
        n(c.end_altitude),
        n(c.cloud_cover),
        c.layers,
        c.frequency,
        c.fractal_levels,
        n(c.attenuation_coef),
        c.seed,
        n(c.time)
    );
    // SODcomplex's cloud shape and light additions, only when used
    let d = crate::clouds::CloudParams::default();
    let mut cloud_args = cloud_args;
    let extra: Vec<String> = [
        ("taper", c.taper, d.taper),
        ("edge_sharpness", c.edge_sharpness, d.edge_sharpness),
        ("warp", c.warp, d.warp),
        ("wisps", c.wisps, d.wisps),
        ("drift_speed", c.drift_speed, d.drift_speed),
        ("light_propagation", c.light_propagation, d.light_propagation),
        ("silver_lining", c.silver_lining, d.silver_lining),
        ("sky_light", c.sky_light, d.sky_light),
        ("streak", c.streak, d.streak),
        ("density", c.density, d.density),
    ]
    .iter()
    .filter(|(_, v, dv)| (v - dv).abs() > 1e-6)
    .map(|(k, v, _)| format!("{k} = {}", n(*v)))
    .collect();
    if !c.fill_between {
        cloud_args += ", fill_between = FALSE";
    }
    if !extra.is_empty() {
        cloud_args += &format!(",\n  {}", extra.join(", "));
        if c.drift_speed != 0.0 {
            cloud_args += &format!(", drift_heading = {}", n(c.drift_heading));
        }
        if c.streak > 0.0 {
            cloud_args += &format!(", streak_direction = {}", n(c.streak_direction));
        }
        if c.sky_light > 0.0 {
            cloud_args += &format!(", sky_tint = {}", q(&c.sky_tint));
        }
    }
    if s.cloud_shadows {
        o += &format!(
            " |>\n  add_shadow(cloud_shade(hm, zscale = {}, sun_altitude = {}, sun_angle = {}, {cloud_args}), {})",
            n(s.zscale),
            n(s.cloud_shadow_sun),
            n(c.sun_angle),
            n(s.cloud_shadow_darken)
        );
    }
    if s.contours {
        o += &format!(
            " |>\n  add_overlay(generate_contour_overlay(hm, {}, color = {}), alphalayer = {})",
            if s.contour_interval > 0.0 { format!("interval = {}", n(s.contour_interval)) } else { format!("nlevels = {}", s.contour_levels) }
                + &if s.contour_smooth > 0.0 { format!(", smooth = {}", n(s.contour_smooth)) } else { String::new() },
            q(&s.contour_color),
            n(s.contour_alpha)
        );
    }
    if let Some(r) = s.raster.as_ref().filter(|r| r.style.show && !r.style.before_shadows) {
        o += &format!(" |>\n  {}{}", crate::raster::to_code(r), layers_code(true));
    }
    for l in s.vectors.iter().filter(|l| l.style.visible) {
        o += &format!(" |>\n  {}", crate::vector::to_code(l, s.vector_detail));
    }
    if s.scalebar.show {
        let b = &s.scalebar;
        o += &format!(
            " |>\n  add_overlay(generate_scalebar_overlay(heightmap = hm, cellsize = {}, length = {}, x = {}, y = {}, unit = {},\n    color1 = {}, color2 = {}, text_color = {}, border_color = {}, text_size = {}, thickness = {}, segments = {}))",
            n(s.cell_size),
            n(b.length),
            n(b.x),
            n(b.y),
            q(&b.unit),
            q(&b.color1),
            q(&b.color2),
            q(&b.text_color),
            q(&b.border_color),
            n(b.text_size),
            n(b.thickness),
            b.segments
        );
    }
    if s.compass.show {
        let c = &s.compass;
        o += &format!(
            " |>\n  add_overlay(generate_compass_overlay(heightmap = hm, x = {}, y = {}, size = {}, bearing = {}, text_size = {},\n    color1 = {}, color2 = {}, text_color = {}, border_color = {}))",
            n(c.x),
            n(c.y),
            n(c.size),
            n(c.bearing),
            n(c.text_size),
            q(&c.color1),
            q(&c.color2),
            q(&c.text_color),
            q(&c.border_color)
        );
    }
    o += "\n\nplot_map(map)\n\n";
    o += &format!("map |> plot_3d(hm, zscale = {}", n(v.zscale));
    if v.baseshape != "rectangle" {
        o += &format!(", baseshape = {}", q(&v.baseshape));
    }
    o += &format!(", solid = {}, solidcolor = {}", b(v.solid), q(&v.solidcolor));
    if v.strata.on {
        let s = &v.strata;
        o += &format!(
            ",\n        strata = TRUE, strata_colors = c({}), strata_layers = {}, strata_follow = {}, strata_folds = {}, strata_rough = {},\n        strata_tilt = {}, strata_tilt_direction = {}, strata_top = {}, strata_deep = {}, strata_contrast = {}, strata_transparency = {}, strata_seed = {},\n        strata_smooth = {}, strata_grain = {}, strata_veins = {}, strata_inclusions = {}, strata_inclusion_color = {}, strata_sharpen = {}",
            s.colors.iter().map(|c| q(c)).collect::<Vec<_>>().join(", "),
            n(s.layers),
            n(s.follow),
            n(s.folds),
            n(s.rough),
            n(s.tilt),
            n(s.tilt_direction),
            n(s.top_band),
            n(s.deep),
            n(s.contrast),
            n(s.fade),
            s.seed,
            n(s.soft),
            n(s.grain),
            n(s.veins),
            n(s.inclusions),
            q(&s.spot),
            n(s.sharpen)
        );
    }
    // the base thickness (None = automatic)
    if let Some(d) = v.soliddepth {
        o += &format!(", soliddepth = {}", n(d));
    }
    match &v.solidlinecolor {
        Some(l) => {
            o += &format!(", solidlinecolor = {}", q(l));
            if (v.linewidth - 2.0).abs() > 1e-3 {
                o += &format!(", linewidth = {}", n(v.linewidth));
            }
        }
        None => o += ", solidlinecolor = NULL",
    }
    o += &format!(",\n        shadow = {}, shadow_darkness = {}", b(v.shadow), n(v.shadow_darkness));
    if v.water {
        o += &format!(",\n        water = TRUE, waterdepth = {}, watercolor = {}, wateralpha = {}", n(v.waterdepth), q(&v.watercolor), n(v.wateralpha));
        if let Some(l) = &v.waterlinecolor {
            o += &format!(", waterlinecolor = {}, waterlinealpha = {}", q(l), n(v.waterlinealpha));
        }
        if v.water_shader {
            o += &format!(
                ",\n        water_shader = TRUE, water_deep_color = {}, water_depth_scale = {}, water_foam = {}, water_waves = {}, water_wave_size = {}, water_glint = {}, water_sky = {},\n        water_wind = {}, water_caustics = {}",
                q(&v.water_deep_color),
                n(v.water_depth_scale),
                n(v.water_foam),
                n(v.water_waves),
                n(v.water_wave_size),
                n(v.water_glint),
                n(v.water_sky),
                n(v.water_wind),
                n(v.water_caustics)
            );
            if v.water_deep_sim {
                o += ", water_deep = TRUE";
            }
            if !v.water_cloud_refl {
                o += ", water_cloud_reflections = FALSE";
            }
        }
    }
    if v.shore_through_clouds > 0.0 || v.edge_through_clouds > 0.0 {
        o += &format!(
            ",\n        shoreline_cloud_visibility = {}, edgeline_cloud_visibility = {}",
            n(v.shore_through_clouds),
            n(v.edge_through_clouds)
        );
    }
    o += &format!(
        ",\n        theta = {}, phi = {}, zoom = {}, fov = {}, background = {}{})\n",
        n(cam.theta),
        n(cam.phi),
        n(cam.zoom),
        n(cam.fov),
        q(&v.background),
        if cam.pan != [0.0, 0.0] { format!(", pan = c({}, {})", n(cam.pan[0]), n(cam.pan[1])) } else { String::new() }
    );
    // 3D points and floating labels come from the panel's layers (add_vector_layer above)
    if v.scalebar {
        let limits = match v.sb_limits {
            Some(l) => format!("limits = c({}, {}), ", n(l[0]), n(l[1])),
            None => String::new(),
        };
        o += &format!(
            "render_scalebar({limits}position = {}, segments = {}, scale_length = {}, label_unit = {},\n  color_first = {}, color_second = {}, color_text = {}, text_size = {}{})\n",
            q(&v.sb_position),
            v.sb_segments,
            n(v.sb_scale_length),
            q(&v.sb_unit),
            q(&v.sb_color_first),
            q(&v.sb_color_second),
            q(&v.sb_color_text),
            n(v.sb_text_size),
            if v.sb_shift_y != 0.0 { format!(", shift_y = {}", n(v.sb_shift_y)) } else { String::new() }
        );
    }
    if v.compass {
        let rad = match v.compass_radius {
            Some(r) => format!("compass_radius = {}, ", n(r)),
            None => String::new(),
        };
        o += &format!(
            "render_compass(position = {}, angle = {}, scale_distance = {}, {rad}\n  color_n = {}, color_arrow = {}, color_background = {}, color_bevel = {}{})\n",
            q(&v.compass_position),
            n(v.compass_angle),
            n(v.compass_scale_distance),
            q(&v.compass_color_n),
            q(&v.compass_color_arrow),
            q(&v.compass_color_background),
            q(&v.compass_color_bevel),
            if v.compass_shift_x != 0.0 { format!(", shift_x = {}", n(v.compass_shift_x)) } else { String::new() }
        );
    }
    if v.mist.on {
        let m = &v.mist;
        o += &format!(
            "\nrender_mist(amount = {}, depth = {}, settle = {}, patchiness = {}, patch_size = {}, seed = {}, color = {})\n",
            n(m.amount),
            n(m.depth),
            n(m.settle),
            n(m.patchiness),
            n(m.patch_size),
            m.seed,
            q(&m.color)
        );
    }
    if v.haze.on {
        o += &format!("\nrender_haze(amount = {}, start = {}, color = {})\n", n(v.haze.amount), n(v.haze.start), q(&v.haze.color));
    }
    if clouds3d {
        o += &format!("\nrender_clouds(hm, zscale = {}, sun_altitude = {}, sun_angle = {},\n  {cloud_args})\n", n(v.zscale), n(c.sun_altitude), n(c.sun_angle));
    }
    o += "\n# render_snapshot(\"my_map.png\")\n";
    o
}

// ------------------------------------------------------------------ worker

/// A background thread that always works on the most recent job only.
///
/// - Desktop: a `std::thread`.
/// - Threaded browser build: a Web Worker (see `threads.rs`); the job runs inside the worker
///   pool, and the main thread only hands jobs over (it never waits for the worker).
/// - Single-threaded browser build: the job runs on the next frame, inside `try_recv`, so the
///   "working" state still shows for a frame before the page waits for it.
pub struct Worker<J: Send + 'static, R: Send + 'static> {
    slot: Arc<(Mutex<Option<J>>, Condvar)>,
    rx: Receiver<R>,
    busy: Arc<AtomicBool>,
    pub stage: Arc<Mutex<String>>,
    #[cfg(all(target_arch = "wasm32", not(target_feature = "atomics")))]
    run: Mutex<(Box<dyn FnMut(J, &dyn Fn(&str)) -> R + Send>, std::sync::mpsc::Sender<R>)>,
    #[cfg(all(target_arch = "wasm32", not(target_feature = "atomics")))]
    ctx: eframe::egui::Context,
    #[cfg(all(target_arch = "wasm32", target_feature = "atomics"))]
    signal: Arc<crate::threads::Signal>,
}

impl<J: Send + 'static, R: Send + 'static> Worker<J, R> {
    #[cfg(all(target_arch = "wasm32", not(target_feature = "atomics")))]
    pub fn new(ctx: eframe::egui::Context, f: impl FnMut(J, &dyn Fn(&str)) -> R + Send + 'static) -> Self {
        let (tx, rx) = channel();
        let slot: Arc<(Mutex<Option<J>>, Condvar)> = Arc::new((Mutex::new(None), Condvar::new()));
        Worker { slot, rx, busy: Arc::new(AtomicBool::new(false)), stage: Arc::new(Mutex::new(String::new())), run: Mutex::new((Box::new(f), tx)), ctx }
    }
    #[cfg(all(target_arch = "wasm32", target_feature = "atomics"))]
    pub fn new(_ctx: eframe::egui::Context, mut f: impl FnMut(J, &dyn Fn(&str)) -> R + Send + 'static) -> Self {
        use crate::threads::PLock;
        let slot: Arc<(Mutex<Option<J>>, Condvar)> = Arc::new((Mutex::new(None), Condvar::new()));
        let (tx, rx) = channel();
        let busy = Arc::new(AtomicBool::new(false));
        let stage = Arc::new(Mutex::new(String::new()));
        let signal = Arc::new(crate::threads::Signal::default());
        let (s2, b2, st2, sig2) = (slot.clone(), busy.clone(), stage.clone(), signal.clone());
        // the page redraws every 100 ms while a worker is busy (`JApp::pump`), so the worker
        // doesn't need to wake it (and so never touches egui's locks)
        crate::threads::spawn(move || loop {
            let seen = sig2.current();
            let job = s2.0.plock().take();
            let Some(job) = job else {
                sig2.wait(seen);
                continue;
            };
            b2.store(true, Ordering::SeqCst);
            let st3 = st2.clone();
            let set_stage = move |s: &str| *st3.plock() = s.to_string();
            let r = crate::threads::pool().install(|| f(job, &set_stage));
            if tx.send(r).is_err() {
                break;
            }
            if s2.0.plock().is_none() {
                b2.store(false, Ordering::SeqCst);
            }
        });
        Worker { slot, rx, busy, stage, signal }
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub fn new(ctx: eframe::egui::Context, mut f: impl FnMut(J, &dyn Fn(&str)) -> R + Send + 'static) -> Self {
        let slot: Arc<(Mutex<Option<J>>, Condvar)> = Arc::new((Mutex::new(None), Condvar::new()));
        let (tx, rx) = channel();
        let busy = Arc::new(AtomicBool::new(false));
        let stage = Arc::new(Mutex::new(String::new()));
        let (s2, b2, st2) = (slot.clone(), busy.clone(), stage.clone());
        std::thread::spawn(move || loop {
            let job = {
                let (m, cv) = &*s2;
                let mut g = m.lock().unwrap();
                while g.is_none() {
                    g = cv.wait(g).unwrap();
                }
                b2.store(true, Ordering::SeqCst);
                g.take().unwrap()
            };
            let st3 = st2.clone();
            let ctx2 = ctx.clone();
            let set_stage = move |s: &str| {
                *st3.lock().unwrap() = s.to_string();
                ctx2.request_repaint();
            };
            let r = f(job, &set_stage);
            if tx.send(r).is_err() {
                break;
            }
            let (m, _) = &*s2;
            if m.lock().unwrap().is_none() {
                b2.store(false, Ordering::SeqCst);
            }
            ctx.request_repaint();
        });
        Worker { slot, rx, busy, stage }
    }
    pub fn submit(&self, j: J) {
        use crate::threads::PLock;
        let (m, cv) = &*self.slot;
        *m.plock() = Some(j);
        self.busy.store(true, Ordering::SeqCst);
        cv.notify_one();
        #[cfg(all(target_arch = "wasm32", target_feature = "atomics"))]
        self.signal.notify();
        #[cfg(all(target_arch = "wasm32", not(target_feature = "atomics")))]
        self.ctx.request_repaint();
    }
    /// What the worker is doing now (for the status line).
    pub fn stage_text(&self) -> String {
        use crate::threads::PLock;
        self.stage.plock().clone()
    }
    pub fn try_recv(&self) -> Option<R> {
        #[cfg(all(target_arch = "wasm32", not(target_feature = "atomics")))]
        {
            let job = self.slot.0.lock().unwrap().take();
            if let Some(job) = job {
                let mut run = self.run.lock().unwrap();
                let (f, tx) = &mut *run;
                let r = f(job, &|_: &str| {});
                let _ = tx.send(r);
                self.busy.store(false, Ordering::SeqCst);
                self.ctx.request_repaint();
            }
        }
        let mut last = None;
        while let Ok(r) = self.rx.try_recv() {
            last = Some(r);
        }
        last
    }
    pub fn busy(&self) -> bool {
        self.busy.load(Ordering::SeqCst)
    }
}