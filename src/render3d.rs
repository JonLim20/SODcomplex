//! The 3D view: builds a scene like rayshader's plot_3d (textured terrain, solid base,
//! soft ground shadow, transparent water, floating cloud layers) and draws it with a
//! z-buffered software rasterizer so snapshots are exact and need no GPU features.

use crate::mist::{Haze, HazeView, Mist};
use crate::grid::{darken_color, lin3, linear_to_srgb, parse_color, Grid, Img};
use rayon::prelude::*;
use std::sync::atomic::{AtomicBool, Ordering};
use crate::threads::PLock;
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, PartialEq)]
pub struct View3D {
    pub zscale: f32,
    pub solid: bool,
    pub soliddepth: Option<f32>,
    pub solidcolor: String,
    /// rock layers on the sides of the base
    pub strata: crate::strata::Strata,
    pub solidlinecolor: Option<String>,
    pub shadow: bool,
    pub shadowdepth: Option<f32>,
    pub shadowcolor: Option<String>,
    pub shadow_darkness: f32,
    pub shadowwidth: Option<f32>,
    pub water: bool,
    pub waterdepth: f32,
    pub watercolor: String,
    pub wateralpha: f32,
    pub waterlinecolor: Option<String>,
    pub waterlinealpha: f32,
    pub linewidth: f32,
    pub background: String,
    pub baseshape: String,
    /// How much the shorelines show through clouds (0 = hidden like the ground, 1 = always on top).
    pub shore_through_clouds: f32,
    /// shoreline and water-edge line thickness in pixels (rayshader uses `linewidth` for both)
    pub waterline_width: f32,
    /// metres per map cell (for scale bar labels)
    pub cell_size: f32,
    /// rayshader render_scalebar: a striped bar beside the model
    pub scalebar: bool,
    pub sb_position: String,
    pub sb_segments: usize,
    pub sb_scale_length: f32,
    pub sb_color_first: String,
    pub sb_color_second: String,
    pub sb_color_text: String,
    pub sb_text_size: f32,
    /// custom end labels (rayshader `limits`); None = from the map's real size
    pub sb_limits: Option<[f32; 2]>,
    pub sb_unit: String,
    /// how far the scale bar sits from the model (1 = rayshader's 1/10 of the side)
    pub sb_distance: f32,
    /// moves the scale bar up (+) or down (−), as a share of the model's longer side
    pub sb_shift_y: f32,
    /// font for scale bar and compass labels (text::FONT_CHOICES)
    pub label_font: String,
    /// rayshader render_compass: a north arrow on a disc beside the model
    pub compass: bool,
    pub compass_position: String,
    /// degrees the arrow is turned from map north (rayshader angle)
    pub compass_angle: f32,
    pub compass_scale_distance: f32,
    /// moves the compass right/east (+) or left/west (−), as a share of the model's longer side
    pub compass_shift_x: f32,
    /// None = 1/10 of the map width (rayshader default)
    pub compass_radius: Option<f32>,
    pub compass_color_n: String,
    pub compass_color_arrow: String,
    pub compass_color_background: String,
    pub compass_color_bevel: String,
    /// How much the base edge lines show through clouds.
    pub edge_through_clouds: f32,
    /// 3D points and floating labels from the vector layers in the panel
    pub markers: Arc<Vec<Marker3D>>,
    /// 3D points and floating labels added by code (render_label, render_points...)
    pub code_markers: Arc<Vec<Marker3D>>,
    /// 3D objects standing on the terrain (the panel's "3D objects")
    pub objects: Arc<Vec<crate::objects::Object3D>>,
    /// the vector layers' legend, drawn on every picture of the model
    pub legend: Option<Arc<crate::vector::LegendSpec>>,
    /// basic water shader: colour and clearness by depth, shore foam, sunlit ripples and glints,
    /// sky reflection at low angles (baked into the water surface, so it costs nothing per frame)
    pub water_shader: bool,
    pub water_deep_color: String,
    /// depth (elevation units) over which the water turns to the deep colour; 0 = automatic
    pub water_depth_scale: f32,
    pub water_foam: f32,
    pub water_waves: f32,
    /// ripple size in cells
    pub water_wave_size: f32,
    pub water_glint: f32,
    /// reflections (after Terragen's water shader): the land and sky mirrored in the water,
    /// stronger the lower you look across it (Fresnel); 0 = none
    pub water_sky: f32,
    /// wind patches: calm, glassy stretches between rippled ones (0 = even ripples everywhere)
    pub water_wind: f32,
    /// caustics: rippling light patterns on the bed of shallow water
    pub water_caustics: f32,
    /// simulate deep water: lakes in satellite-made elevation data are a flat surface with no
    /// bed, so the water is taken to deepen with distance from the shore
    pub water_deep_sim: bool,
    /// the reflections also mirror the cloud layers
    pub water_cloud_refl: bool,
    /// sun direction and height for the ripples (from Sun and shadows)
    pub water_sun: [f32; 2],
    /// low-lying mist, and the softening of distance (see mist.rs)
    pub mist: Mist,
    pub haze: Haze,
}

/// Something placed on the 3D model at a spot of the elevation grid: a small sphere, a floating
/// label on a leader line (rayshader render_label), or both (the line then starts on the point).
#[derive(Clone, Debug, PartialEq)]
pub struct Marker3D {
    /// cell coordinates in the current elevation grid (column, row)
    pub x: f32,
    pub y: f32,
    pub point: Option<Point3D>,
    pub label: Option<FloatLabel>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Point3D {
    pub color: String,
    /// radius as a percentage of the map's longer side
    pub size: f32,
    /// height of the point's bottom above the ground, in elevation units (negative = below)
    pub offset: f32,
    /// 1 = solid; less = see-through
    pub alpha: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FloatLabel {
    pub text: String,
    /// height of the top of the leader line, in elevation units: above the ground (relative) or
    /// above sea level
    pub height: f32,
    pub relative: bool,
    pub line_color: String,
    /// leader line thickness in pixels; 0 = no line
    pub line_width: f32,
    pub line_alpha: f32,
    pub dashed: bool,
    pub text_color: String,
    pub text_size: f32,
    pub font: String,
    pub bold: bool,
    pub italic: bool,
    pub halo: Option<String>,
    /// a billboard panel behind the text: (colour, opacity)
    pub background: Option<(String, f32)>,
    /// keep clear of labels already placed: raised above them, or left out when there's no room
    pub avoid_overlap: bool,
}

impl Default for View3D {
    fn default() -> Self {
        View3D {
            zscale: 1.0,
            solid: true,
            soliddepth: None,
            solidcolor: "#624924".into(),
            strata: Default::default(),
            solidlinecolor: Some("grey30".into()),
            shadow: true,
            shadowdepth: None,
            shadowcolor: None,
            shadow_darkness: 0.5,
            shadowwidth: None,
            water: false,
            waterdepth: 0.0,
            watercolor: "dodgerblue".into(),
            wateralpha: 0.5,
            waterlinecolor: None,
            waterlinealpha: 1.0,
            linewidth: 2.0,
            background: "#fffbee".into(),
            baseshape: "rectangle".into(),
            shore_through_clouds: 0.0,
            waterline_width: 2.0,
            cell_size: 1.0,
            scalebar: false,
            sb_position: "W".into(),
            sb_segments: 10,
            sb_scale_length: 1.0,
            sb_color_first: "darkred".into(),
            sb_color_second: "grey80".into(),
            sb_color_text: "black".into(),
            sb_text_size: 1.0,
            sb_limits: None,
            sb_unit: "auto".into(),
            sb_distance: 1.0,
            sb_shift_y: 0.0,
            label_font: "Arial".into(),
            compass: false,
            compass_position: "SE".into(),
            compass_angle: 0.0,
            compass_scale_distance: 1.0,
            compass_shift_x: 0.0,
            compass_radius: None,
            compass_color_n: "darkred".into(),
            compass_color_arrow: "grey90".into(),
            compass_color_background: "grey60".into(),
            compass_color_bevel: "grey20".into(),
            edge_through_clouds: 0.0,
            markers: Arc::new(Vec::new()),
            code_markers: Arc::new(Vec::new()),
            objects: Arc::new(Vec::new()),
            legend: None,
            water_shader: false,
            water_deep_color: "#0e4a66".into(),
            water_depth_scale: 0.0,
            water_foam: 0.5,
            water_waves: 0.5,
            water_wave_size: 6.0,
            water_glint: 0.6,
            water_sky: 0.6,
            water_wind: 0.5,
            water_caustics: 0.4,
            water_deep_sim: false,
            water_cloud_refl: true,
            water_sun: [315.0, 45.0],
            mist: Mist::default(),
            haze: Haze::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub theta: f32,
    pub phi: f32,
    pub zoom: f32,
    pub fov: f32,
    /// where the view looks, moved across the ground from the model's centre (east, south) in
    /// cells (Ctrl + right-drag; render_camera(pan = ...))
    pub pan: [f32; 2],
}

impl Default for Camera {
    fn default() -> Self {
        // SODcomplex's starting view (the person's choice): looking north, 30° down, zoom 0.619,
        // 50° perspective. plot_3d() in code keeps rayshader's 45/45.
        Camera { theta: 0.0, phi: 30.0, zoom: 0.619, fov: 50.0, pan: [0.0, 0.0] }
    }
}

#[derive(Clone, Copy)]
struct V {
    p: [f32; 3],
    uv: [f32; 2],
}

#[derive(Clone, Copy)]
struct Tri {
    i: [u32; 3],
    m: u16,
}

enum MatKind {
    Tex(Arc<Img>),
    /// A cloud's or mist sheet's picture, its colours in display values (see `soft_tex`).
    Soft(Arc<Img>),
    /// A texture repeated sideways (u wraps), used for a picture around the base.
    Wrap(Arc<Img>),
    /// The rock layers around the base, at full height, half, a quarter...
    Rock(crate::strata::Mips),
    Flat([f32; 3]),
}

/// Which things fade with distance in haze: the land, water and clouds do; the ground and things
/// to read don't. Of the base only the sides facing away do: they peep out along the far edge of
/// the land, while the sides in view stay solid like a plinth.
#[derive(Clone, Copy, PartialEq)]
pub enum Fade {
    No,
    Yes,
    FarSide,
}

struct Material {
    kind: MatKind,
    alpha: f32,
    lit: bool,
    cloud: bool,
    /// faces wound so their normal points outward (the 3D points)
    oriented: bool,
    /// the shaded water surface: reflects more sky at low viewing angles
    water: bool,
    /// whether it fades with distance when there is haze
    haze: Fade,
    /// a sheet of mist
    mist: bool,
}

/// A cloud's or mist sheet's picture with its colours in display (sRGB) values. Dozens of these
/// sheets lie over each other at every pixel, so they are blended as they are shown, without
/// converting back and forth each time.
fn soft_tex(img: &Img) -> Arc<Img> {
    Arc::new(Img { w: img.w, h: img.h, data: img.data.iter().map(|p| [srgb_enc(p[0]), srgb_enc(p[1]), srgb_enc(p[2]), p[3]]).collect() })
}

/// The light scene shown while the view moves: this many cells along the longer side, and
/// fewer sheets of cloud and mist.
const LIGHT_CELLS: usize = 180;
const LIGHT_CLOUDS: usize = 8;
const LIGHT_MIST: usize = 5;

/// Sheets lying close above each other, pressed into one: `sheets` from the lowest up, all the
/// same size. Seen from above it looks as the separate ones did.
fn press(sheets: &[&Img]) -> Img {
    let mut out = sheets[0].clone();
    for s in &sheets[1..] {
        for (d, s) in out.data.iter_mut().zip(&s.data) {
            let a = s[3] + d[3] * (1.0 - s[3]);
            if a > 0.0 {
                for k in 0..3 {
                    let c = (srgb_enc(s[k]) * s[3] + srgb_enc(d[k]) * d[3] * (1.0 - s[3])) / a;
                    d[k] = srgb_dec(c);
                }
            }
            d[3] = a;
        }
    }
    out
}

/// `n` sheets shared out over at most `most` groups of neighbours.
fn groups(n: usize, most: usize) -> Vec<std::ops::Range<usize>> {
    let g = n.min(most);
    (0..g).map(|i| i * n / g..(i + 1) * n / g).collect()
}

/// The cloud sheets for the light scene: neighbours pressed together.
fn light_clouds(clouds: &[CloudLayer]) -> Vec<CloudLayer> {
    let mut order: Vec<&CloudLayer> = clouds.iter().collect();
    order.sort_by(|a, b| a.altitude.total_cmp(&b.altitude));
    let same = order.windows(2).all(|p| (p[0].img.w, p[0].img.h) == (p[1].img.w, p[1].img.h));
    let most = if same { LIGHT_CLOUDS } else { order.len() };
    groups(order.len(), most)
        .into_par_iter()
        .map(|r| {
            let part = &order[r];
            let img = if part.len() == 1 { part[0].img.clone() } else { Arc::new(press(&part.iter().map(|c| &*c.img).collect::<Vec<_>>())) };
            CloudLayer { altitude: part.iter().map(|c| c.altitude).sum::<f32>() / part.len() as f32, img }
        })
        .collect()
}

struct Line {
    a: [f32; 3],
    b: [f32; 3],
    color: [f32; 3],
    alpha: f32,
    through: f32,
    /// thickness in pixels
    width: f32,
    /// dash length in pixels (0 = solid)
    dash: f32,
    /// fades with distance when there is haze (not the base's or the labels' lines)
    haze: bool,
}

impl Scene {
    /// Where every corner of the scene lies (for tests).
    #[cfg(test)]
    pub fn corners(&self) -> Vec<f32> {
        self.verts.iter().flat_map(|v| [v.p[0], v.p[1], v.p[2], v.uv[0], v.uv[1]]).collect()
    }
    /// The radius of the sphere the view fits (scene units = cells).
    pub fn radius(&self) -> f32 {
        self.radius
    }
    /// The point the view turns around (scene units).
    pub fn center(&self) -> [f32; 3] {
        self.center
    }
}

/// A material as the web page draws it: a picture (repeated sideways or not) or one colour
/// (linear RGB), its opacity, and whether it is shaded by a light facing the viewer.
pub struct WebMat {
    pub tex: Option<(Arc<Img>, bool)>,
    pub color: [f32; 3],
    pub alpha: f32,
    pub lit: bool,
    /// the shaded water surface (it shows the reflections) / a cloud layer
    pub water: bool,
    pub cloud: bool,
    /// how it fades in haze / a sheet of mist
    pub haze: Fade,
    pub mist: bool,
}

/// How the shaded water reflects, for the HTML export: the water level (scene units), how
/// strongly it reflects, the ripple strength, frequency (per cell) and wind, the grid size in
/// cells, whether the clouds are mirrored too, and the roughness picture (how much the wind
/// ruffles each part of the water, in red, over the grid).
pub struct WebWater {
    pub y: f32,
    pub sky: f32,
    pub waves: f32,
    pub freq: f32,
    pub wind: f32,
    pub grid: [f32; 2],
    pub clouds: bool,
    pub rough: Img,
}

/// The scene's pieces for the HTML export: vertices used by the kept triangles, triangles by
/// material (opaque first), lines and the fixed labels (scale bar, north arrow).
pub struct WebParts {
    pub pos: Vec<[f32; 3]>,
    pub uv: Vec<[f32; 2]>,
    /// (material, see-through, triangles)
    pub groups: Vec<(usize, bool, Vec<[u32; 3]>)>,
    pub mats: Vec<WebMat>,
    /// (a, b, linear colour, opacity, fades with haze)
    pub lines: Vec<([f32; 3], [f32; 3], [f32; 3], f32, bool)>,
    /// (position, text, linear colour, size)
    pub labels: Vec<([f32; 3], String, [f32; 3], f32)>,
    /// the ground shadow, drawn see-through so it suits any background: (material, the colour
    /// given for it (sRGB) or none to darken the background, how dark)
    pub shadow: Option<(usize, Option<[f32; 3]>, f32)>,
    /// the water's reflections, when the shaded water reflects
    pub water: Option<WebWater>,
    /// the haze, and the corners of the land it is measured over
    pub haze: Option<(Haze, [[f32; 3]; 8])>,
}

/// Take a scene apart for the HTML export. `skip_terrain` leaves out the terrain surface
/// (material 0), which the page rebuilds from its heights.
pub fn web_parts(scene: &Scene, skip_terrain: bool) -> WebParts {
    let mut remap: Vec<u32> = vec![u32::MAX; scene.verts.len()];
    let mut pos = Vec::new();
    let mut uv = Vec::new();
    let mut groups: Vec<(usize, bool, Vec<[u32; 3]>)> = Vec::new();
    for (list, transparent) in [(&scene.opaque, false), (&scene.transparent, true)] {
        let mut by: std::collections::BTreeMap<u16, Vec<[u32; 3]>> = std::collections::BTreeMap::new();
        for t in list.iter() {
            if skip_terrain && t.m == 0 {
                continue;
            }
            let mut o = [0u32; 3];
            for k in 0..3 {
                let i = t.i[k] as usize;
                if remap[i] == u32::MAX {
                    remap[i] = pos.len() as u32;
                    pos.push(scene.verts[i].p);
                    uv.push(scene.verts[i].uv);
                }
                o[k] = remap[i];
            }
            by.entry(t.m).or_default().push(o);
        }
        for (m, tris) in by {
            // the ground shadow is drawn see-through
            let see_through = transparent || scene.shadow_mask.as_ref().map(|s| s.0 == m).unwrap_or(false);
            groups.push((m as usize, see_through, tris));
        }
    }
    let mut mats: Vec<WebMat> = scene
        .mats
        .iter()
        .map(|m| {
            let (tex, color) = match &m.kind {
                MatKind::Tex(img) => (Some((img.clone(), false)), [1.0; 3]),
                MatKind::Soft(img) => {
                    let light = img.data.iter().map(|p| [srgb_dec(p[0]), srgb_dec(p[1]), srgb_dec(p[2]), p[3]]).collect();
                    (Some((Arc::new(Img { w: img.w, h: img.h, data: light }), false)), [1.0; 3])
                }
                MatKind::Wrap(img) => (Some((img.clone(), true)), [1.0; 3]),
                MatKind::Rock(m) => (Some((m[0].clone(), true)), [1.0; 3]),
                MatKind::Flat(c) => (None, *c),
            };
            WebMat { tex, color, alpha: m.alpha, lit: m.lit, water: m.water, cloud: m.cloud, haze: m.haze, mist: m.mist }
        })
        .collect();
    let lines = scene.lines.iter().map(|l| (l.a, l.b, l.color, l.alpha, l.haze)).collect();
    let labels = scene.labels.iter().filter(|l| !l.depth_test).map(|l| (l.pos, l.text.clone(), l.color, l.size)).collect();
    let shadow = scene.shadow_mask.as_ref().map(|(m, mask, color, dark)| {
        let m = *m as usize;
        mats[m] = WebMat { tex: Some((mask.clone(), false)), color: [1.0; 3], alpha: 1.0, lit: false, water: false, cloud: false, haze: Fade::No, mist: false };
        (m, *color, *dark)
    });
    let water = scene.mirror_y.filter(|_| scene.water_sky > 0.0).map(|y| {
        // the wind patches, as the 3D view ruffles the reflections with them (the ripples
        // themselves are fine noise the page makes)
        let [gw, gh] = scene.water_grid;
        let k = (512.0 / gw.max(gh).max(1.0)).min(1.0);
        let (tw, th) = (((gw * k).round() as usize).max(2), ((gh * k).round() as usize).max(2));
        let n = crate::clouds::Perlin::new(23);
        let mut rough = Img::new(tw, th, [0.0, 0.0, 0.0, 1.0]);
        for ty in 0..th {
            for tx in 0..tw {
                let gx = tx as f32 / (tw - 1) as f32 * gw;
                let gy = ty as f32 / (th - 1) as f32 * gh;
                let r = (scene.water_waves * wind_mult(&n, gx, gy, 1.0 / scene.water_freq, scene.water_wind)).clamp(0.0, 1.0);
                // stored as display values so the picture keeps them exactly as numbers
                let v = crate::grid::srgb_to_linear(r);
                rough.set(tx, ty, [v, v, v, 1.0]);
            }
        }
        WebWater {
            y,
            sky: scene.water_sky,
            waves: scene.water_waves,
            freq: scene.water_freq,
            wind: scene.water_wind,
            grid: scene.water_grid,
            clouds: !scene.refl_clouds.is_empty(),
            rough,
        }
    });
    WebParts { pos, uv, groups, mats, lines, labels, shadow, water, haze: scene.haze.clone().map(|h| (h, scene.land)) }
}

pub struct Scene {
    verts: Vec<V>,
    opaque: Vec<Tri>,
    transparent: Vec<Tri>,
    lines: Vec<Line>,
    mats: Vec<Material>,
    pub(crate) center: [f32; 3],
    pub(crate) radius: f32,
    pub background: [f32; 3],
    linewidth: f32,
    pub triangles: usize,
    labels: Vec<Label3D>,
    label_font: String,
    legend: Option<Arc<crate::vector::LegendSpec>>,
    /// how strongly the shaded water reflects the land and sky (0 = flat water)
    water_sky: f32,
    /// the land mirrored in the water plane (drawn into a reflection picture first), and the cloud
    /// layers mirrored too
    refl: Vec<Tri>,
    refl_clouds: Vec<Tri>,
    /// the grid's size in cells (for the ripples and wind patches at each water pixel), the
    /// ripple strength and frequency, and the wind patches
    water_grid: [f32; 2],
    water_waves: f32,
    water_freq: f32,
    water_wind: f32,
    /// high-quality render lighting for lit faces: (towards the sun, sky light, sun strength)
    sun: Option<([f32; 3], f32, f32)>,
    /// the soft ground shadow as see-through darkening, for the HTML export: (its material, a
    /// white picture whose opacity is the shadow, the shadow colour if one was given (sRGB),
    /// how dark the shadow makes the background)
    shadow_mask: Option<(u16, Arc<Img>, Option<[f32; 3]>, f32)>,
    /// the water level the reflections mirror in (when the shaded water reflects)
    mirror_y: Option<f32>,
    /// the haze, and the corners of the land it is measured over
    haze: Option<Haze>,
    land: [[f32; 3]; 8],
}

struct Label3D {
    pos: [f32; 3],
    text: String,
    color: [f32; 3],
    size: f32,
    /// floating vector labels: their own font, halo, billboard panel, hidden behind terrain
    font: Option<String>,
    halo: Option<[f32; 3]>,
    background: Option<([f32; 3], f32)>,
    border: Option<[f32; 3]>,
    depth_test: bool,
    avoid_overlap: bool,
    style: crate::text::TextStyle,
    /// the leader line's look (colour, opacity, width in pixels, dash length; 0 = solid), so the
    /// short line drawn up to a label that was raised clear of another matches it
    line: Option<([f32; 3], f32, f32, f32)>,
}

impl Label3D {
    fn plain(pos: [f32; 3], text: String, color: [f32; 3], size: f32) -> Self {
        Label3D { pos, text, color, size, font: None, halo: None, background: None, border: None, depth_test: false, avoid_overlap: false, style: Default::default(), line: None }
    }
}

fn col(s: &str) -> [f32; 3] {
    lin3(parse_color(s).unwrap_or([0.5, 0.5, 0.5]))
}

/// Where a point of the scene appears in a view `w` x `h` pixels (None when behind the camera).
pub fn screen_point(scene: &Scene, cam: &Camera, w: usize, h: usize, p: [f32; 3]) -> Option<(f32, f32)> {
    let q = Proj::new(scene, cam, w, h).project(p);
    q.ok.then_some((q.x, q.y))
}

/// The grid position (column, row) of the ground under a point of the 3D view, found by
/// stepping along the line of sight from the camera until it meets the terrain. `w` x `h` is the
/// size the view was rendered at and (sx, sy) the point in those pixels.
pub fn pick_ground(scene: &Scene, cam: &Camera, w: usize, h: usize, sx: f32, sy: f32, hm: &Grid, zscale: f32) -> Option<(f32, f32)> {
    if hm.w < 2 || hm.h < 2 {
        return None;
    }
    let pr = Proj::new(scene, cam, w, h);
    let zs = zscale.max(1e-9);
    let (ox, oy) = ((hm.w - 1) as f32 / 2.0, (hm.h - 1) as f32 / 2.0);
    // back from the view's turned space to the scene
    let unrot = |r: [f32; 3]| -> [f32; 3] {
        let q1 = r[1] * pr.cp + r[2] * pr.sp;
        let z1 = -r[1] * pr.sp + r[2] * pr.cp;
        let q0 = r[0] * pr.ct + z1 * pr.st;
        let q2 = -r[0] * pr.st + z1 * pr.ct;
        [q0 + pr.center[0], q1 + pr.center[1], q2 + pr.center[2]]
    };
    // the ray: a start point near the camera and a direction away from it, in turned space
    // far enough to cross the whole scene from the camera (narrow fields of view put the camera
    // far away: at fov 33.6 it is about 3.5 radii from the middle)
    let reach = if pr.persp { pr.d + scene.radius * 2.0 } else { scene.radius * 3.0 };
    let (start, dir) = if pr.persp {
        let a = (sx - pr.cx) / pr.half * pr.t;
        let b = -(sy - pr.cy) / pr.half * pr.t;
        let len = (a * a + b * b + 1.0).sqrt();
        ([0.0, 0.0, pr.d], [a / len, b / len, -1.0 / len])
    } else {
        ([(sx - pr.cx) / pr.s, -(sy - pr.cy) / pr.s, scene.radius * 1.5], [0.0, 0.0, -1.0])
    };
    let ground = |p: [f32; 3]| -> Option<f32> {
        let (gx, gy) = (p[0] + ox, p[2] + oy);
        if gx < 0.0 || gy < 0.0 || gx > (hm.w - 1) as f32 || gy > (hm.h - 1) as f32 {
            return None;
        }
        let z = hm.sample(gx, gy);
        z.is_finite().then(|| z / zs)
    };
    let step = (reach / 40_000.0).max(0.5);
    let n = ((reach / step) as usize + 1).min(40_001);
    let mut prev: Option<f32> = None;
    for k in 0..n {
        let t = k as f32 * step;
        let p = unrot([start[0] + dir[0] * t, start[1] + dir[1] * t, start[2] + dir[2] * t]);
        if let Some(g) = ground(p) {
            if p[1] <= g {
                // home in between the last step above the ground and this one
                let (mut lo, mut hi) = (prev.unwrap_or(t), t);
                for _ in 0..12 {
                    let m = (lo + hi) / 2.0;
                    let q = unrot([start[0] + dir[0] * m, start[1] + dir[1] * m, start[2] + dir[2] * m]);
                    match ground(q) {
                        Some(gq) if q[1] <= gq => hi = m,
                        _ => lo = m,
                    }
                }
                let q = unrot([start[0] + dir[0] * hi, start[1] + dir[1] * hi, start[2] + dir[2] * hi]);
                return Some((q[0] + ox, q[2] + oy));
            }
            prev = Some(t);
        }
    }
    None
}

/// Fast linear -> sRGB and back (4096-step tables), for blending see-through surfaces.
fn srgb_tables() -> &'static (Vec<f32>, Vec<f32>) {
    static T: std::sync::OnceLock<(Vec<f32>, Vec<f32>)> = std::sync::OnceLock::new();
    T.get_or_init(|| {
        let n = 4096;
        let enc = (0..=n).map(|i| crate::grid::linear_to_srgb(i as f32 / n as f32)).collect();
        let dec = (0..=n).map(|i| crate::grid::srgb_to_linear(i as f32 / n as f32)).collect();
        (enc, dec)
    })
}

#[inline]
fn lut(t: &[f32], v: f32) -> f32 {
    let x = v.clamp(0.0, 1.0) * (t.len() - 1) as f32;
    let i = (x as usize).min(t.len() - 2);
    let f = x - i as f32;
    t[i] + (t[i + 1] - t[i]) * f
}

#[inline]
fn srgb_enc(v: f32) -> f32 {
    lut(&srgb_tables().0, v)
}

#[inline]
fn srgb_dec(v: f32) -> f32 {
    lut(&srgb_tables().1, v)
}

fn gaussian_blur(g: &Grid, sigma: f32) -> Grid {
    if sigma < 0.3 {
        return g.clone();
    }
    let r = (sigma * 3.0).ceil() as isize;
    let k: Vec<f32> = (-r..=r).map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp()).collect();
    let ks: f32 = k.iter().sum();
    let mut tmp = g.clone();
    for y in 0..g.h {
        for x in 0..g.w {
            let mut s = 0.0;
            for (j, kv) in k.iter().enumerate() {
                let xx = (x as isize + j as isize - r).clamp(0, g.w as isize - 1) as usize;
                s += g.get(xx, y) * kv;
            }
            tmp.set(x, y, s / ks);
        }
    }
    let mut out = tmp.clone();
    for y in 0..g.h {
        for x in 0..g.w {
            let mut s = 0.0;
            for (j, kv) in k.iter().enumerate() {
                let yy = (y as isize + j as isize - r).clamp(0, g.h as isize - 1) as usize;
                s += tmp.get(x, yy) * kv;
            }
            out.set(x, y, s / ks);
        }
    }
    out
}

/// Distance (in cells) from each water cell (below the water level) to the nearest dry cell, by
/// a two-pass chamfer transform (1 across, 1.414 diagonally); 0 on dry land. The map's edges
/// don't count as shore, so open water running off the edge stays deep.
fn shore_distance(hm: &Grid, level: f32) -> Grid {
    let (w, h) = (hm.w, hm.h);
    let big = (w + h) as f32 * 2.0;
    let mut d: Vec<f32> = hm.data.iter().map(|&e| if e.is_finite() && e < level { big } else { 0.0 }).collect();
    let step = |d: &mut Vec<f32>, x: usize, y: usize, nx: isize, ny: isize, c: f32| {
        if nx < 0 || ny < 0 || nx >= w as isize || ny >= h as isize {
            return;
        }
        let v = d[ny as usize * w + nx as usize] + c;
        let i = y * w + x;
        if v < d[i] {
            d[i] = v;
        }
    };
    for y in 0..h {
        for x in 0..w {
            if d[y * w + x] > 0.0 {
                let (xi, yi) = (x as isize, y as isize);
                step(&mut d, x, y, xi - 1, yi, 1.0);
                step(&mut d, x, y, xi, yi - 1, 1.0);
                step(&mut d, x, y, xi - 1, yi - 1, 1.414);
                step(&mut d, x, y, xi + 1, yi - 1, 1.414);
            }
        }
    }
    for y in (0..h).rev() {
        for x in (0..w).rev() {
            if d[y * w + x] > 0.0 {
                let (xi, yi) = (x as isize, y as isize);
                step(&mut d, x, y, xi + 1, yi, 1.0);
                step(&mut d, x, y, xi, yi + 1, 1.0);
                step(&mut d, x, y, xi + 1, yi + 1, 1.414);
                step(&mut d, x, y, xi - 1, yi + 1, 1.414);
            }
        }
    }
    // water with no shore at all anywhere stays at the far end of the scale
    Grid { w, h, data: d.into_iter().map(|v| v.min(big)).collect() }
}

/// Wind patches (after Terragen's water shader): how much of the ripples a place keeps, 1 in the
/// rippled stretches down to 1 - wind in the calm, glassy ones. Patches are about 14 ripples
/// across.
#[inline]
fn wind_mult(n: &crate::clouds::Perlin, gx: f32, gy: f32, wave_size: f32, wind: f32) -> f32 {
    if wind <= 0.0 {
        return 1.0;
    }
    let f = 1.0 / (wave_size.max(0.5) * 14.0);
    let v = n.noise(gx * f, gy * f, 7.7) + 0.5 * n.noise(gx * f * 2.1, gy * f * 2.1, 3.3);
    let s = ((v + 0.2) / 0.5).clamp(0.0, 1.0);
    1.0 - wind * (1.0 - s * s * (3.0 - 2.0 * s))
}

/// The shaded water surface as a texture over the grid (u east, v south): colour from the water
/// colour (shallow) to the deep colour and clearer in the shallows (light absorbed with depth),
/// foam where it is shallow by the shore, and small ripples lit by the sun with glints. Baked
/// once per scene, so the 3D view stays as fast as with flat water.
fn water_texture(hm: &Grid, v: &View3D) -> Arc<Img> {
    // (the last few are kept: the scene is rebuilt for every small change, and for the light
    // scene shown while the view moves)
    static MADE: Mutex<Vec<(String, Arc<Img>)>> = Mutex::new(Vec::new());
    let key = format!(
        "{} {} {} {} {} {} {} {} {} {} {} {:?} {} {}",
        v.watercolor, v.water_deep_color, v.water_depth_scale, v.water_wave_size, v.water_waves, v.wateralpha, v.water_wind, v.water_caustics, v.water_glint, v.water_foam, v.waterdepth, v.water_sun, v.water_deep_sim, crate::memo::grid_key(hm)
    );
    if let Some(m) = MADE.plock().iter().find(|m| m.0 == key) {
        return m.1.clone();
    }
    let made = Arc::new(paint_water(hm, v));
    let mut kept = MADE.plock();
    if kept.len() >= 2 {
        kept.remove(0);
    }
    kept.push((key, made.clone()));
    made
}

fn paint_water(hm: &Grid, v: &View3D) -> Img {
    use crate::clouds::Perlin;
    let (lo, hi) = hm.min_max();
    let range = (hi - lo).abs().max(1e-6);
    let k = ((512.0 / hm.w.max(hm.h) as f32).ceil() as usize).clamp(1, 4);
    let (tw, th) = ((hm.w.max(2) - 1) * k + 1, (hm.h.max(2) - 1) * k + 1);
    let shallow = col(&crate::shade::water_color_3d(&v.watercolor));
    let deep = col(&v.water_deep_color);
    let scale = if v.water_depth_scale > 0.0 { v.water_depth_scale } else { range * 0.08 };
    let foam_depth = scale * 0.35;
    let ripples = Perlin::new(11);
    let foam_noise = Perlin::new(5);
    let (az, alt) = (v.water_sun[0].to_radians(), v.water_sun[1].to_radians().max(0.02));
    // world: x east, y up, z south
    let l = [az.sin() * alt.cos(), alt.sin(), -az.cos() * alt.cos()];
    let hv = {
        let h = [l[0], l[1] + 1.0, l[2]];
        let n = (h[0] * h[0] + h[1] * h[1] + h[2] * h[2]).sqrt().max(1e-6);
        [h[0] / n, h[1] / n, h[2] / n]
    };
    let freq = 1.0 / v.water_wave_size.max(0.5);
    let amp = v.water_waves.clamp(0.0, 1.0) * 2.5;
    let height = |x: f32, y: f32| ripples.noise(x * freq, y * freq, 0.3) + 0.5 * ripples.noise(x * freq * 2.3, y * freq * 2.3, 1.7) + 0.25 * ripples.noise(x * freq * 5.1, y * freq * 5.1, 4.1);
    let base_a = v.wateralpha.clamp(0.0, 1.0);
    let wind_noise = Perlin::new(23);
    let wind = v.water_wind.clamp(0.0, 1.0);
    let caustic_noise = Perlin::new(31);
    let caustics = v.water_caustics.clamp(0.0, 1.0);
    let cfreq = 1.0 / (v.water_wave_size.max(0.5) * 0.9);
    // simulated deep water: each water cell's distance from the shore (cells), turned into a depth
    // that reaches about four depth scales (well into the deep colour) a few percent of the map in
    let shore = v.water_deep_sim.then(|| shore_distance(hm, v.waterdepth));
    let reach = (hm.w.max(hm.h) as f32 * 0.04).max(6.0);
    let rows: Vec<Vec<[f32; 4]>> = {
        use rayon::prelude::*;
        (0..th)
            .into_par_iter()
            .map(|y| {
                let mut row = vec![[0.0f32; 4]; tw];
                for (x, px) in row.iter_mut().enumerate() {
                    let (gx, gy) = (x as f32 / k as f32, y as f32 / k as f32);
                    let e = hm.sample(gx, gy);
                    if !e.is_finite() {
                        continue;
                    }
                    let mut depth = v.waterdepth - e;
                    if depth <= 0.0 {
                        *px = [shallow[0], shallow[1], shallow[2], 0.0];
                        continue;
                    }
                    if let Some(sd) = &shore {
                        let dist = sd.sample(gx, gy);
                        depth = depth.max(scale * 4.0 * (dist / reach).clamp(0.0, 1.0).powf(0.7));
                    }
                    let t = 1.0 - (-depth / scale).exp();
                    let mut c = [shallow[0] + (deep[0] - shallow[0]) * t, shallow[1] + (deep[1] - shallow[1]) * t, shallow[2] + (deep[2] - shallow[2]) * t];
                    let mut a = base_a * 0.55 + (base_a.max(0.9) - base_a * 0.55) * t;
                    // caustics: light focused by the ripples into bright threads on a shallow bed,
                    // fading out as the water deepens
                    if caustics > 0.0 {
                        let ridge = |n: f32| (1.0 - n.abs() * 2.2).max(0.0).powi(3);
                        let cz = ridge(caustic_noise.noise(gx * cfreq, gy * cfreq, 0.6)) * 0.6 + ridge(caustic_noise.noise(gx * cfreq * 1.9 + 3.1, gy * cfreq * 1.9, 2.4)) * 0.4;
                        let ca = caustics * cz * (-depth / (scale * 0.5)).exp() * 1.1;
                        c[0] += ca * 0.95;
                        c[1] += ca;
                        c[2] += ca * 0.9;
                        a += (1.0 - a) * ca * 0.5;
                    }
                    let amp = amp * wind_mult(&wind_noise, gx, gy, v.water_wave_size, wind);
                    if amp > 0.0 {
                        let d = 0.35;
                        let dhx = (height(gx + d, gy) - height(gx - d, gy)) / (2.0 * d) * amp;
                        let dhy = (height(gx, gy + d) - height(gx, gy - d)) / (2.0 * d) * amp;
                        let n = {
                            let n = [-dhx, 1.0, -dhy];
                            let m = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
                            [n[0] / m, n[1] / m, n[2] / m]
                        };
                        let ndl = n[0] * l[0] + n[1] * l[1] + n[2] * l[2];
                        let shade = (1.0 + (ndl - l[1]) * 0.9).clamp(0.6, 1.5);
                        for ch in c.iter_mut() {
                            *ch *= shade;
                        }
                        let spec = (n[0] * hv[0] + n[1] * hv[1] + n[2] * hv[2]).max(0.0).powf(220.0) * v.water_glint.clamp(0.0, 1.0) * 1.5;
                        for ch in c.iter_mut() {
                            *ch += spec;
                        }
                        a += (1.0 - a) * spec.min(1.0);
                    }
                    if v.water_foam > 0.0 && depth < foam_depth {
                        let f0 = (1.0 - depth / foam_depth).powf(1.5);
                        let nz = foam_noise.noise(gx * 0.45, gy * 0.45, 0.5) * 0.5 + 0.5;
                        let s = ((nz + f0 * 0.5 - 0.45) / 0.3).clamp(0.0, 1.0);
                        let f = (f0 * s * s * (3.0 - 2.0 * s) * v.water_foam.clamp(0.0, 1.0) * 1.3).min(1.0);
                        for ch in c.iter_mut() {
                            *ch += (0.95 - *ch) * f;
                        }
                        a += (0.95 - a).max(0.0) * f;
                    }
                    *px = [c[0].clamp(0.0, 1.0), c[1].clamp(0.0, 1.0), c[2].clamp(0.0, 1.0), a.clamp(0.0, 1.0)];
                }
                row
            })
            .collect()
    };
    let mut img = Img::new(tw, th, [0.0; 4]);
    for (y, row) in rows.into_iter().enumerate() {
        img.data[y * tw..(y + 1) * tw].copy_from_slice(&row);
    }
    img
}

/// Depths used by plot_3d, in scene units (elevation / zscale).
pub struct Depths {
    pub solid: f32,
    pub shadow: f32,
    pub shadow_width: f32,
}

pub fn depths(hm: &Grid, v: &View3D) -> Depths {
    let zs = v.zscale.max(1e-9);
    let (mn, mx) = hm.min_max();
    let maxdim = hm.w.max(hm.h) as f32;
    let solid = match v.soliddepth {
        None => {
            // automatic base: two fifths of the height range below the lowest point (twice
            // rayshader's one fifth, for a sturdier-looking block)
            if mn != mx {
                mn / zs - (mx / zs - mn / zs) * 0.4
            } else {
                mn / zs - maxdim / 12.5
            }
        }
        Some(d) => {
            if d > mn {
                mn / zs
            } else {
                d / zs
            }
        }
    };
    let min_sh = if v.solid { mn.min(solid * zs) } else { mn };
    let shadow = match v.shadowdepth {
        None => {
            if min_sh != mx {
                if v.solid {
                    solid - (mx / zs - min_sh / zs) / 5.0
                } else {
                    min_sh / zs - (mx / zs - min_sh / zs) / 5.0
                }
            } else if v.solid {
                solid - maxdim / 25.0
            } else {
                mn / zs - maxdim / 25.0
            }
        }
        Some(d) => d / zs,
    };
    let shadow_width = v.shadowwidth.unwrap_or(((hm.w.min(hm.h) as f32) / 10.0).floor().max(5.0));
    Depths { solid, shadow, shadow_width }
}

/// A picture wrapped around the sides of the solid base (already adjusted for look).
#[derive(Clone)]
pub struct BasePicture {
    pub img: Arc<Img>,
    /// How many times the picture repeats around the whole base.
    pub repeats: f32,
    /// Keep the picture's proportions; then size sets its height relative to the base.
    pub keep_shape: bool,
    pub size: f32,
}

#[derive(Clone)]
pub struct CloudLayer {
    pub altitude: f32,
    pub img: Arc<Img>,
}

/// Build the scene. `hm` must already carry the base-shape cut-out (missing cells).
/// Extra lighting for the high-quality render (see hq.rs).
pub struct HqScene {
    /// lit ground around the model, covering one shadow width on every side
    pub ground_tex: Arc<Img>,
    /// direction towards the sun (world x east, y up, z south), sky light and sun strength
    pub sun: [f32; 3],
    pub ambient: f32,
    pub strength: f32,
    /// light the base, objects and points as the 3D view does (from the camera) instead of
    /// from the sun ("Like the 3D view")
    pub headlight: bool,
}

pub fn build_scene(
    hm: &Grid,
    tex: Arc<Img>,
    v: &View3D,
    clouds: &[CloudLayer],
    base_pic: Option<&BasePicture>,
    hq: Option<&HqScene>,
    max_cells: usize,
) -> Scene {
    build(hm, tex, v, clouds, base_pic, hq, max_cells, false)
}

/// The scene shown while the view moves: coarser land, and the clouds and mist in fewer sheets.
pub fn build_light_scene(hm: &Grid, tex: Arc<Img>, v: &View3D, clouds: &[CloudLayer], base_pic: Option<&BasePicture>) -> Scene {
    build(hm, tex, v, clouds, base_pic, None, LIGHT_CELLS, true)
}

#[allow(clippy::too_many_arguments)]
fn build(hm: &Grid, tex: Arc<Img>, v: &View3D, clouds: &[CloudLayer], base_pic: Option<&BasePicture>, hq: Option<&HqScene>, max_cells: usize, light: bool) -> Scene {
    let zs = v.zscale.max(1e-9);
    let w = hm.w;
    let h = hm.h;
    let step = ((w.max(h) as f32 / max_cells.max(8) as f32).ceil() as usize).max(1);
    let mut xs: Vec<usize> = (0..w).step_by(step).collect();
    if *xs.last().unwrap() != w - 1 {
        xs.push(w - 1);
    }
    let mut ys: Vec<usize> = (0..h).step_by(step).collect();
    if *ys.last().unwrap() != h - 1 {
        ys.push(h - 1);
    }
    let nx = xs.len();
    let ny = ys.len();
    let ox = (w - 1) as f32 / 2.0;
    let oy = (h - 1) as f32 / 2.0;
    let d = depths(hm, v);
    let (mn, mx) = hm.min_max();

    let mut verts: Vec<V> = Vec::with_capacity(nx * ny + 1024);
    let mut valid = vec![false; nx * ny];
    for (j, &y) in ys.iter().enumerate() {
        for (i, &x) in xs.iter().enumerate() {
            let e = hm.get(x, y);
            valid[j * nx + i] = e.is_finite();
            verts.push(V {
                p: [x as f32 - ox, if e.is_finite() { e / zs } else { 0.0 }, y as f32 - oy],
                uv: [x as f32 / (w - 1) as f32, y as f32 / (h - 1) as f32],
            });
        }
    }
    // the terrain's triangles: two per cell with data at all four corners (cells touching missing
    // data are left out, as in version 8)
    let mut cell_tris: Vec<[usize; 3]> = Vec::with_capacity((nx - 1) * (ny - 1) * 2);
    for j in 0..ny - 1 {
        for i in 0..nx - 1 {
            let a = j * nx + i;
            let (b, c) = (a + 1, a + nx);
            let dd = c + 1;
            if valid[a] && valid[b] && valid[c] && valid[dd] {
                cell_tris.push([a, c, b]);
                cell_tris.push([b, c, dd]);
            }
        }
    }
    // boundary edges: (vertex a, vertex b) along the outline of those cells
    let cell_ok = |i: isize, j: isize| -> bool {
        if i < 0 || j < 0 || i >= nx as isize - 1 || j >= ny as isize - 1 {
            return false;
        }
        let (i, j) = (i as usize, j as usize);
        valid[j * nx + i] && valid[j * nx + i + 1] && valid[(j + 1) * nx + i] && valid[(j + 1) * nx + i + 1]
    };
    let mut edges: Vec<(usize, usize)> = Vec::new();
    for j in 0..ny as isize - 1 {
        for i in 0..nx as isize - 1 {
            if !cell_ok(i, j) {
                continue;
            }
            let a = j as usize * nx + i as usize;
            if !cell_ok(i, j - 1) {
                edges.push((a, a + 1));
            }
            if !cell_ok(i, j + 1) {
                edges.push((a + nx, a + nx + 1));
            }
            if !cell_ok(i - 1, j) {
                edges.push((a, a + nx));
            }
            if !cell_ok(i + 1, j) {
                edges.push((a + 1, a + nx + 1));
            }
        }
    }

    let mut mats: Vec<Material> = Vec::new();
    let mut opaque: Vec<Tri> = Vec::new();
    let mut transparent: Vec<Tri> = Vec::new();
    let mut lines: Vec<Line> = Vec::new();
    let mut refl: Vec<Tri> = Vec::new();
    let mut refl_clouds: Vec<Tri> = Vec::new();
    // the water level the reflections mirror in, when the water reflects
    let mut mirror_y: Option<f32> = None;

    // --- terrain surface (unlit, textured: rgl lit = FALSE)
    mats.push(Material { kind: MatKind::Tex(tex), alpha: 1.0, lit: false, cloud: false, oriented: false, water: false, haze: Fade::Yes, mist: false });
    for t in &cell_tris {
        opaque.push(Tri { i: [t[0] as u32, t[1] as u32, t[2] as u32], m: 0 });
    }

    let quad = |verts: &mut Vec<V>, list: &mut Vec<Tri>, p: [[f32; 3]; 4], uv: [[f32; 2]; 4], m: u16| {
        let base = verts.len() as u32;
        for k in 0..4 {
            verts.push(V { p: p[k], uv: uv[k] });
        }
        list.push(Tri { i: [base, base + 1, base + 2], m });
        list.push(Tri { i: [base, base + 2, base + 3], m });
    };
    let zuv = [[0.0f32; 2]; 4];

    // --- solid base
    let base_y = d.solid;
    if v.solid {
        let m = mats.len() as u16;
        // make_base draws the sides unlit (lit = FALSE): one flat colour on every face
        mats.push(Material { kind: MatKind::Flat(col(&v.solidcolor)), alpha: 1.0, lit: hq.is_some(), cloud: false, oriented: false, water: false, haze: Fade::FarSide, mist: false });
        // sides: flat colour, or the person's picture wrapped around them
        let side_m = match base_pic {
            Some(bp) => {
                mats.push(Material { kind: MatKind::Wrap(bp.img.clone()), alpha: 1.0, lit: false, cloud: false, oriented: false, water: false, haze: Fade::FarSide, mist: false });
                m + 1
            }
            // the base's rock layers: one picture once around, from the ground down to the bottom
            None if v.strata.on => {
                let lit = hq.is_some_and(|q| !q.headlight);
                mats.push(Material { kind: MatKind::Rock(crate::strata::picture(hm, zs, base_y, &v.strata, &v.solidcolor)), alpha: 1.0, lit, cloud: false, oriented: false, water: false, haze: Fade::FarSide, mist: false });
                m + 1
            }
            None => m,
        };
        let rock = base_pic.is_none() && v.strata.on;
        let rect = !hm.has_missing();
        let perimeter = if rect { 4.0 * ox + 4.0 * oy } else { std::f32::consts::TAU * ox.min(oy) };
        let side_u = |x: f32, z: f32, mid: [f32; 2]| -> f32 {
            if rect {
                // walk the outline clockwise from the north-west corner
                let dn = (mid[1] + oy).abs();
                let de = (mid[0] - ox).abs();
                let ds = (mid[1] - oy).abs();
                let dw = (mid[0] + ox).abs();
                let m = dn.min(de).min(ds).min(dw);
                if m == dn {
                    x + ox
                } else if m == de {
                    2.0 * ox + (z + oy)
                } else if m == ds {
                    2.0 * ox + 2.0 * oy + (ox - x)
                } else {
                    4.0 * ox + 2.0 * oy + (oy - z)
                }
            } else {
                (z.atan2(x) + std::f32::consts::PI) / std::f32::consts::TAU * perimeter
            }
        };
        let top = mx / zs;
        let height = (top - base_y).max(1e-6);
        // picture tile size in scene units: either the picture's own shape (height = base height
        // x size, width from its aspect ratio) or stretched to repeat epeats times around
        let (tile, tile_h) = match base_pic {
            Some(b) if b.keep_shape => {
                let th = height * b.size.clamp(0.02, 10.0);
                (th * b.img.w as f32 / b.img.h.max(1) as f32, th)
            }
            Some(b) => (perimeter / b.repeats.max(0.05), height),
            None => (perimeter, height),
        };
        for &(a, b) in &edges {
            let pa = verts[a].p;
            let pb = verts[b].p;
            let uv = if base_pic.is_some() || rock {
                let mid = [(pa[0] + pb[0]) / 2.0, (pa[2] + pb[2]) / 2.0];
                let mut ua = side_u(pa[0], pa[2], mid);
                let mut ub = side_u(pb[0], pb[2], mid);
                if ub - ua > perimeter / 2.0 {
                    ua += perimeter;
                } else if ua - ub > perimeter / 2.0 {
                    ub += perimeter;
                }
                let (ua, ub) = (ua / tile, ub / tile);
                // the picture spans from the highest point of the map down to the base,
                // so the terrain profile cuts it like a cross-section
                let va = (top - pa[1]) / tile_h;
                let vb = (top - pb[1]) / tile_h;
                let vbot = height / tile_h;
                let (va, vb, vbot) = if rock { (0.0, 0.0, 1.0) } else { (va, vb, vbot) };
                [[ua, va], [ub, vb], [ub, vbot], [ua, vbot]]
            } else {
                zuv
            };
            // the rock layers in a few steps down: each wall is drawn as triangles, and on tall
            // sloping ones the layers would show a small zigzag where the two halves meet
            let steps = if rock { 6 } else { 1 };
            let (qa, qb) = ([pa[0], base_y, pa[2]], [pb[0], base_y, pb[2]]);
            let part = |a: [f32; 3], b: [f32; 3], k: usize| if k == 0 { a } else if k == steps { b } else { [a[0], a[1] + (b[1] - a[1]) * k as f32 / steps as f32, a[2]] };
            for k in 0..steps {
                let v = |i: usize, k: usize| if k == 0 { uv[i] } else if k == steps { uv[3 - i] } else { [uv[i][0], uv[i][1] + (uv[3 - i][1] - uv[i][1]) * k as f32 / steps as f32] };
                quad(&mut verts, &mut opaque, [part(pa, qa, k), part(pb, qb, k), part(pb, qb, k + 1), part(pa, qa, k + 1)], [v(0, k), v(1, k), v(1, k + 1), v(0, k + 1)], side_m);
            }
        }
        if !hm.has_missing() {
            quad(
                &mut verts,
                &mut opaque,
                [[-ox, base_y, -oy], [ox, base_y, -oy], [ox, base_y, oy], [-ox, base_y, oy]],
                zuv,
                m,
            );
        } else {
            // the base's underside follows the terrain's outline, triangle by triangle
            for t in &cell_tris {
                let first = verts.len() as u32;
                for k in 0..3 {
                    let p = verts[t[k]].p;
                    verts.push(V { p: [p[0], base_y, p[2]], uv: [0.0, 0.0] });
                }
                opaque.push(Tri { i: [first, first + 1, first + 2], m });
            }
        }
        if let Some(lc) = &v.solidlinecolor {
            let c = col(lc);
            for &(a, b) in &edges {
                let pa = verts[a].p;
                let pb = verts[b].p;
                lines.push(Line { a: pa, b: pb, color: c, alpha: 1.0, through: v.edge_through_clouds, width: v.linewidth, dash: 0.0, haze: true });
                lines.push(Line { a: [pa[0], base_y, pa[2]], b: [pb[0], base_y, pb[2]], color: c, alpha: 1.0, through: v.edge_through_clouds, width: v.linewidth, dash: 0.0, haze: false });
            }
            if !hm.has_missing() {
                for &(i, j) in &[(0usize, 0usize), (nx - 1, 0), (0, ny - 1), (nx - 1, ny - 1)] {
                    let p = verts[j * nx + i].p;
                    lines.push(Line { a: p, b: [p[0], base_y, p[2]], color: c, alpha: 1.0, through: v.edge_through_clouds, width: v.linewidth, dash: 0.0, haze: false });
                }
            }
        }
    }

    // --- soft ground shadow below the model
    let bg = parse_color(&v.background).unwrap_or([1.0, 1.0, 1.0]);
    let mut shadow_mask = None;
    if let (true, Some(hq)) = (v.shadow, hq) {
        // high-quality render: the ground is lit by the ray-traced lighting, spanning exactly
        // one shadow width around the model
        let sw = d.shadow_width;
        let m = mats.len() as u16;
        mats.push(Material { kind: MatKind::Tex(hq.ground_tex.clone()), alpha: 1.0, lit: false, cloud: false, oriented: false, water: false, haze: Fade::No, mist: false });
        let y = d.shadow;
        let (x0, x1, z0, z1) = (-ox - sw, ox + sw, -oy - sw, oy + sw);
        quad(
            &mut verts,
            &mut opaque,
            [[x0, y, z0], [x1, y, z0], [x1, y, z1], [x0, y, z1]],
            [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            m,
        );
    } else if v.shadow {
        let sc = match &v.shadowcolor {
            Some(s) => parse_color(s).unwrap_or([0.3; 3]),
            None => darken_color(bg, v.shadow_darkness),
        };
        let sw = d.shadow_width;
        let total_w = w as f32 + 2.0 * sw;
        let total_h = h as f32 + 2.0 * sw;
        let k = (total_w.max(total_h) / 320.0).max(1.0);
        let tw = (total_w / k).ceil() as usize + 1;
        let th = (total_h / k).ceil() as usize + 1;
        let mut mask = Grid::new(tw, th, 0.0);
        for ty in 0..th {
            for tx in 0..tw {
                let gx = tx as f32 * k - sw;
                let gy = ty as f32 * k - sw;
                if gx >= 0.0 && gy >= 0.0 && gx <= (w - 1) as f32 && gy <= (h - 1) as f32 && hm.get(gx as usize, gy as usize).is_finite() {
                    mask.set(tx, ty, 1.0);
                }
            }
        }
        let blurred = gaussian_blur(&mask, sw / 4.0 / k);
        let bl = lin3(bg);
        let sl = lin3(sc);
        let mut img = Img::new(tw, th, [0.0, 0.0, 0.0, 1.0]);
        let mut mask = Img::new(tw, th, [1.0, 1.0, 1.0, 0.0]);
        for (i, m) in blurred.data.iter().enumerate() {
            let t = m.clamp(0.0, 1.0);
            img.data[i] = [bl[0] + (sl[0] - bl[0]) * t, bl[1] + (sl[1] - bl[1]) * t, bl[2] + (sl[2] - bl[2]) * t, 1.0];
            mask.data[i][3] = t;
        }
        let m = mats.len() as u16;
        shadow_mask = Some((m, Arc::new(mask), v.shadowcolor.as_ref().map(|s| parse_color(s).unwrap_or([0.3; 3])), v.shadow_darkness));
        mats.push(Material { kind: MatKind::Tex(Arc::new(img)), alpha: 1.0, lit: false, cloud: false, oriented: false, water: false, haze: Fade::No, mist: false });
        let y = d.shadow;
        let x0 = -ox - sw;
        let x1 = x0 + (tw - 1) as f32 * k;
        let z0 = -oy - sw;
        let z1 = z0 + (th - 1) as f32 * k;
        quad(
            &mut verts,
            &mut opaque,
            [[x0, y, z0], [x1, y, z0], [x1, y, z1], [x0, y, z1]],
            [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            m,
        );
    }

    // --- water
    if v.water {
        let wy = v.waterdepth / zs;
        let floor = if v.solid { base_y } else { mn / zs };
        if wy > floor {
            let wc = col(&crate::shade::water_color_3d(&v.watercolor));
            let m = mats.len() as u16;
            mats.push(Material { kind: MatKind::Flat(wc), alpha: v.wateralpha.clamp(0.0, 1.0), lit: false, cloud: false, oriented: false, water: false, haze: Fade::Yes, mist: false });
            // the water surface: flat colour (rayshader), or the shaded surface texture
            let top = if v.water_shader {
                let mt = mats.len() as u16;
                mats.push(Material { kind: MatKind::Tex(water_texture(hm, v)), alpha: 1.0, lit: false, cloud: false, oriented: false, water: true, haze: Fade::Yes, mist: false });
                mt
            } else {
                m
            };
            // reflections: the land above the water, mirrored in its plane (parts reaching below
            // the water are pressed flat onto it), drawn into a reflection picture at render time
            if v.water_shader && v.water_sky > 0.0 {
                mirror_y = Some(wy);
                let n_terrain = nx * ny;
                let off = verts.len() as u32;
                for k in 0..n_terrain {
                    let q = verts[k];
                    verts.push(V { p: [q.p[0], (2.0 * wy - q.p[1]).min(wy), q.p[2]], uv: q.uv });
                }
                let mut mirror = |t: &[usize; 3]| {
                    if t.iter().any(|&k| verts[k].p[1] > wy) {
                        refl.push(Tri { i: [t[0] as u32 + off, t[1] as u32 + off, t[2] as u32 + off], m: 0 });
                    }
                };
                if light {
                    // (a mirror broken up by ripples looks the same from every second cell)
                    for j in (0..ny - 1).step_by(2) {
                        for i in (0..nx - 1).step_by(2) {
                            let (r, d) = ((i + 2).min(nx - 1), (j + 2).min(ny - 1));
                            let (a, b, c, e) = (j * nx + i, j * nx + r, d * nx + i, d * nx + r);
                            if valid[a] && valid[b] && valid[c] && valid[e] {
                                mirror(&[a, c, b]);
                                mirror(&[b, c, e]);
                            }
                        }
                    }
                } else {
                    cell_tris.iter().for_each(&mut mirror);
                }
            }
            let uv_of = |p: [f32; 3]| [(p[0] + ox) / (w - 1).max(1) as f32, (p[2] + oy) / (h - 1).max(1) as f32];
            if !hm.has_missing() {
                quad(&mut verts, &mut transparent, [[-ox, wy, -oy], [ox, wy, -oy], [ox, wy, oy], [-ox, wy, oy]], [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]], top);
            } else {
                // the water surface follows the terrain's outline, triangle by triangle
                for t in &cell_tris {
                    let first = verts.len() as u32;
                    for k in 0..3 {
                        let p = verts[t[k]].p;
                        let q = [p[0], wy, p[2]];
                        verts.push(V { p: q, uv: uv_of(q) });
                    }
                    transparent.push(Tri { i: [first, first + 1, first + 2], m: top });
                }
            }
            // side walls of the water box, only where the terrain edge is below the water
            for &(a, b) in &edges {
                let pa = verts[a].p;
                let pb = verts[b].p;
                if pa[1] >= wy && pb[1] >= wy {
                    continue;
                }
                let ba = if v.solid { base_y.max(pa[1].min(wy)) } else { pa[1].min(wy) };
                let bb = if v.solid { base_y.max(pb[1].min(wy)) } else { pb[1].min(wy) };
                quad(
                    &mut verts,
                    &mut transparent,
                    [[pa[0], wy, pa[2]], [pb[0], wy, pb[2]], [pb[0], bb, pb[2]], [pa[0], ba, pa[2]]],
                    zuv,
                    m,
                );
            }
            if let Some(lc) = &v.waterlinecolor {
                let c = col(&crate::shade::waterline_color_3d(lc));
                let al = v.waterlinealpha;
                // the water box's top edge along the model's sides, nudged a fraction outward so it
                // isn't lost in the walls it lies on
                let out = |p: [f32; 3]| [p[0] * 1.0008, p[1], p[2] * 1.0008];
                for &(a, b) in &edges {
                    let pa = verts[a].p;
                    let pb = verts[b].p;
                    if pa[1] < wy || pb[1] < wy {
                        lines.push(Line { a: out([pa[0], wy, pa[2]]), b: out([pb[0], wy, pb[2]]), color: c, alpha: al, through: v.shore_through_clouds, width: v.waterline_width, dash: 0.0, haze: true });
                    }
                }
                // vertical edges of the water box at the model's corners, from where the water
                // meets the terrain (or the base) up to the water surface
                if !hm.has_missing() {
                    for &(i, j) in &[(0usize, 0usize), (nx - 1, 0), (0, ny - 1), (nx - 1, ny - 1)] {
                        let p = verts[j * nx + i].p;
                        if p[1] < wy {
                            let bottom = if v.solid { p[1].max(base_y) } else { p[1] };
                            lines.push(Line { a: out([p[0], bottom, p[2]]), b: out([p[0], wy, p[2]]), color: c, alpha: al, through: v.shore_through_clouds, width: v.waterline_width, dash: 0.0, haze: true });
                        }
                    }
                }
                // shoreline: traced across the same two triangles per cell that draw the terrain,
                // so it lies exactly on the visible surface (never dipping under it and being
                // hidden). Ground exactly at the water level counts as dry, so flat shores at a
                // whole-number level still get their line. Lifted a hair to win the depth test.
                let lift = 0.03f32;
                {
                    {
                        for &tri in &cell_tris {
                            let p = [verts[tri[0]].p, verts[tri[1]].p, verts[tri[2]].p];
                            let wet = [p[0][1] < wy, p[1][1] < wy, p[2][1] < wy];
                            if wet[0] == wet[1] && wet[1] == wet[2] {
                                continue;
                            }
                            let mut pts: Vec<[f32; 3]> = Vec::with_capacity(2);
                            for e in 0..3 {
                                let (u, w2) = (p[e], p[(e + 1) % 3]);
                                if wet[e] != wet[(e + 1) % 3] {
                                    let dy = w2[1] - u[1];
                                    let t = if dy.abs() > 1e-12 { ((wy - u[1]) / dy).clamp(0.0, 1.0) } else { 0.5 };
                                    pts.push([u[0] + (w2[0] - u[0]) * t, wy + lift, u[2] + (w2[2] - u[2]) * t]);
                                }
                            }
                            if pts.len() == 2 {
                                lines.push(Line { a: pts[0], b: pts[1], color: c, alpha: al, through: v.shore_through_clouds, width: v.waterline_width, dash: 0.0, haze: true });
                            }
                        }
                    }
                }
            }
        }
    }

    // --- mist: sheets draped over the valley floors
    if let Some(mut mist) = crate::mist::stack(hm, &v.mist, v.water.then_some(v.waterdepth)) {
        let (nx, ny) = (mist.nx, mist.ny);
        if light {
            mist.sheets = groups(mist.sheets.len(), LIGHT_MIST)
                .into_par_iter()
                .map(|r| {
                    let part = &mist.sheets[r];
                    let n = part.len() as f32;
                    let heights = (0..nx * ny).map(|i| part.iter().map(|s| s.heights[i]).sum::<f32>() / n).collect();
                    crate::mist::Sheet { heights, img: Arc::new(press(&part.iter().map(|s| &*s.img).collect::<Vec<_>>())) }
                })
                .collect();
        }
        let shown: Vec<Arc<Img>> = mist.sheets.par_iter().map(|s| soft_tex(&s.img)).collect();
        for (sheet, img) in mist.sheets.iter().zip(shown) {
            let m = mats.len() as u16;
            mats.push(Material { kind: MatKind::Soft(img), alpha: 1.0, lit: false, cloud: false, oriented: false, water: false, haze: Fade::Yes, mist: true });
            let first = verts.len() as u32;
            for j in 0..ny {
                for i in 0..nx {
                    let (u, w) = (i as f32 / (nx - 1) as f32, j as f32 / (ny - 1) as f32);
                    verts.push(V { p: [(2.0 * u - 1.0) * ox, sheet.heights[j * nx + i] / zs, (2.0 * w - 1.0) * oy], uv: [u, w] });
                }
            }
            for j in 0..ny - 1 {
                for i in (0..nx - 1).filter(|&i| mist.shows(sheet, i, j)) {
                    let a = first + (j * nx + i) as u32;
                    let (b, c) = (a + 1, a + nx as u32);
                    transparent.push(Tri { i: [a, c, b], m });
                    transparent.push(Tri { i: [b, c, c + 1], m });
                }
            }
        }
    }

    // --- clouds: floating translucent layers
    let pressed = if light { light_clouds(clouds) } else { Vec::new() };
    let clouds = if light { &pressed[..] } else { clouds };
    let shown: Vec<Arc<Img>> = clouds.par_iter().map(|c| soft_tex(&c.img)).collect();
    for (cl, img) in clouds.iter().zip(shown) {
        let m = mats.len() as u16;
        mats.push(Material { kind: MatKind::Soft(img), alpha: 1.0, lit: false, cloud: true, oriented: false, water: false, haze: Fade::Yes, mist: false });
        let y = cl.altitude / zs;
        quad(
            &mut verts,
            &mut transparent,
            [[-ox, y, -oy], [ox, y, -oy], [ox, y, oy], [-ox, y, oy]],
            [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            m,
        );
        // the cloud mirrored in the water, for the reflection picture
        if let Some(wy) = mirror_y.filter(|_| v.water_cloud_refl) {
            if y > wy {
                let ym = 2.0 * wy - y;
                quad(&mut verts, &mut refl_clouds, [[-ox, ym, -oy], [ox, ym, -oy], [ox, ym, oy], [-ox, ym, oy]], [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]], m);
            }
        }
    }

    // --- scale bar beside the model (rayshader render_scalebar): `segments` alternating
    // prisms at the height of the highest point, offset 1/10 of the map size outside the edge,
    // radius offset/8, end labels "0" and the real length
    let mut labels: Vec<Label3D> = Vec::new();
    // how far the compass reaches from the centre (x, z), so the view frames it like rgl does
    let mut reach = (0.0f32, 0.0f32);
    if v.scalebar {
        let top_y = mx / zs + v.sb_shift_y * (2.0 * ox).max(2.0 * oy);
        let along_x = v.sb_position == "N" || v.sb_position == "S";
        let base_offset = if along_x { 2.0 * ox / 10.0 } else { 2.0 * oy / 10.0 };
        let r = (base_offset / 8.0).max(0.5);
        let offset = base_offset * v.sb_distance.max(0.0);
        let frac = v.sb_scale_length.clamp(0.01, 1.0);
        let (len_cells, start, end) = if along_x {
            let z = if v.sb_position == "N" { -oy - offset } else { oy + offset };
            let l = 2.0 * ox * frac;
            (l, [-ox, top_y, z], [-ox + l, top_y, z])
        } else {
            let x = if v.sb_position == "W" { -ox - offset } else { ox + offset };
            let l = 2.0 * oy * frac;
            (l, [x, top_y, oy], [x, top_y, oy - l])
        };
        let m1 = mats.len() as u16;
        mats.push(Material { kind: MatKind::Flat(col(&v.sb_color_first)), alpha: 1.0, lit: true, cloud: false, oriented: false, water: false, haze: Fade::No, mist: false });
        mats.push(Material { kind: MatKind::Flat(col(&v.sb_color_second)), alpha: 1.0, lit: true, cloud: false, oriented: false, water: false, haze: Fade::No, mist: false });
        let segs = v.sb_segments.max(1);
        let (sx, sz) = if along_x { (0.0, r) } else { (r, 0.0) };
        let corner = |p: [f32; 3], dy: f32, ds: f32| [p[0] + sx * ds, p[1] + dy, p[2] + sz * ds];
        for k in 0..segs {
            let t0 = k as f32 / segs as f32;
            let t1 = (k + 1) as f32 / segs as f32;
            let a = [start[0] + (end[0] - start[0]) * t0, top_y, start[2] + (end[2] - start[2]) * t0];
            let b = [start[0] + (end[0] - start[0]) * t1, top_y, start[2] + (end[2] - start[2]) * t1];
            let m = if k % 2 == 0 { m1 } else { m1 + 1 };
            // square prism from a to b: top, bottom and the two sides
            for dy in [r, -r] {
                quad(&mut verts, &mut opaque, [corner(a, dy, -1.0), corner(b, dy, -1.0), corner(b, dy, 1.0), corner(a, dy, 1.0)], zuv, m);
            }
            for ds in [-1.0f32, 1.0] {
                quad(&mut verts, &mut opaque, [corner(a, -r, ds), corner(b, -r, ds), corner(b, r, ds), corner(a, r, ds)], zuv, m);
            }
            if k == 0 || k == segs - 1 {
                let p = if k == 0 { a } else { b };
                quad(&mut verts, &mut opaque, [corner(p, -r, -1.0), corner(p, -r, 1.0), corner(p, r, 1.0), corner(p, r, -1.0)], zuv, m);
            }
        }
        let len_m = len_cells * v.cell_size.abs();
        let (l0, l1) = match v.sb_limits {
            Some(l) => {
                let u = if v.sb_unit == "auto" { String::new() } else { format!(" {}", v.sb_unit) };
                (crate::text::fmt_num(l[0]), format!("{}{}", crate::text::fmt_num(l[1]), u))
            }
            None => ("0".to_string(), crate::text::length_label(len_m, &v.sb_unit)),
        };
        let tc = col(&v.sb_color_text);
        labels.push(Label3D::plain([start[0], top_y + r * 3.0, start[2]], l0, tc, v.sb_text_size));
        labels.push(Label3D::plain([end[0], top_y + r * 3.0, end[2]], l1, tc, v.sb_text_size));
    }

    // --- north arrow (rayshader render_compass): a bevelled disc of radius maxwidth/10 lying on
    // the ground shadow (or at the top of the map without one), just outside the chosen corner,
    // with an arrow pointing north and an "N"
    if v.compass {
        let maxwidth = (2.0 * ox).max(2.0 * oy);
        let r = match v.compass_radius {
            Some(cr) => (cr / 1.5).max(0.5),
            None => (maxwidth / 10.0).max(1.0),
        };
        let swd = if v.shadow { d.shadow_width } else { 0.0 };
        let k = v.compass_scale_distance.max(0.1);
        let (xmin, xmax) = (-(ox + swd) * k, (ox + swd) * k);
        let (zmin, zmax) = (-(oy + swd) * k, (oy + swd) * k);
        let y0 = if v.shadow { d.shadow } else { mx / zs };
        let (cx, cz) = match v.compass_position.as_str() {
            "N" => (0.0, zmin - r),
            "NE" => (xmax + r, zmin - r),
            "E" => (xmax + r, 0.0),
            "S" => (0.0, zmax + r),
            "SW" => (xmin - r, zmax + r),
            "W" => (xmin - r, 0.0),
            "NW" => (xmin - r, zmin - r),
            _ => (xmax + r, zmax + r),
        };
        let cx = cx + v.compass_shift_x * maxwidth;
        reach = (cx.abs() + r * 1.3, cz.abs() + r * 1.3);
        let lift = r * 0.03;
        let a = v.compass_angle.to_radians();
        // local (east, north) → world (x, z): north is −z, turned clockwise by the angle
        let at = |e: f32, n: f32, dy: f32| -> [f32; 3] {
            let (s, c) = a.sin_cos();
            let ex = e * c + n * s;
            let nn = -e * s + n * c;
            [cx + ex, y0 + dy, cz - nn]
        };
        let mb = mats.len() as u16;
        for c in [&v.compass_color_bevel, &v.compass_color_background, &v.compass_color_n, &v.compass_color_arrow] {
            mats.push(Material { kind: MatKind::Flat(col(c)), alpha: 1.0, lit: false, cloud: false, oriented: false, water: false, haze: Fade::No, mist: false });
        }
        let segs = 48;
        for (rad, dy, m) in [(r, lift, mb), (r * 0.86, lift * 2.0, mb + 1)] {
            for i in 0..segs {
                let t0 = std::f32::consts::TAU * i as f32 / segs as f32;
                let t1 = std::f32::consts::TAU * (i + 1) as f32 / segs as f32;
                let p0 = at(0.0, 0.0, dy);
                let p1 = at(rad * t0.cos(), rad * t0.sin(), dy);
                let p2 = at(rad * t1.cos(), rad * t1.sin(), dy);
                quad(&mut verts, &mut opaque, [p0, p1, p2, p2], zuv, m);
            }
        }
        // arrow: a slim diamond; the north half in the "N" colour, the south half in the arrow colour
        let (hw, hl) = (r * 0.22, r * 0.72);
        let dy = lift * 3.0;
        quad(&mut verts, &mut opaque, [at(0.0, hl, dy), at(hw, 0.0, dy), at(-hw, 0.0, dy), at(-hw, 0.0, dy)], zuv, mb + 2);
        quad(&mut verts, &mut opaque, [at(0.0, -hl, dy), at(-hw, 0.0, dy), at(hw, 0.0, dy), at(hw, 0.0, dy)], zuv, mb + 3);
        labels.push(Label3D::plain(at(0.0, r * 1.25, dy), "N".into(), col(&v.compass_color_n), 1.4));
    }

    // --- the legend laid flat on the ground beside the model
    if let Some(spec) = v.legend.as_ref().filter(|s| s.settings.on_ground) {
        let s = &spec.settings;
        let limg = crate::vector::legend_image(spec, 1100.0);
        let maxside = (2.0 * ox).max(2.0 * oy).max(1.0);
        let size = s.ground_size.max(1.0) / 100.0 * maxside;
        let aspect = limg.h as f32 / limg.w.max(1) as f32;
        let (lw, lh) = if aspect <= 1.0 { (size, size * aspect) } else { (size / aspect, size) };
        let swd = if v.shadow { d.shadow_width } else { 0.0 };
        let gap = s.ground_distance / 100.0 * maxside;
        let slide = s.ground_slide / 100.0 * maxside;
        let (ex, ez) = (ox + swd, oy + swd);
        let (east, north) = (ex + gap + lw / 2.0, -ez - gap - lh / 2.0);
        let (west, south) = (-east, -north);
        let (cx, cz) = match s.ground_side.as_str() {
            "n" => (slide, north),
            "e" => (east, slide),
            "w" => (west, slide),
            "ne" => (east + slide, north),
            "nw" => (west + slide, north),
            "se" => (east + slide, south),
            "sw" => (west + slide, south),
            _ => (slide, south),
        };
        let y0 = (if v.shadow { d.shadow } else if v.solid { base_y } else { mn / zs }) + maxside * 0.002;
        let (sa, ca) = s.ground_angle.to_radians().sin_cos();
        let corner = |x: f32, z: f32| [cx + x * ca - z * sa, y0, cz + x * sa + z * ca];
        let pts = [corner(-lw / 2.0, -lh / 2.0), corner(lw / 2.0, -lh / 2.0), corner(lw / 2.0, lh / 2.0), corner(-lw / 2.0, lh / 2.0)];
        for p in &pts {
            reach.0 = reach.0.max(p[0].abs());
            reach.1 = reach.1.max(p[2].abs());
        }
        let m = mats.len() as u16;
        mats.push(Material { kind: MatKind::Tex(Arc::new(limg)), alpha: 1.0, lit: false, cloud: false, oriented: false, water: false, haze: Fade::No, mist: false });
        quad(&mut verts, &mut transparent, pts, [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]], m);
    }

    // --- 3D points (small lit spheres) and floating labels on leader lines (rayshader
    // render_points / render_label)
    let mut marker_top = f32::NEG_INFINITY;
    {
        let all: Vec<&Marker3D> = v.markers.iter().chain(v.code_markers.iter()).collect();
        let maxside = (w.max(h) as f32 - 1.0).max(1.0);
        // fewer facets when there are very many points
        let npts = all.iter().filter(|m| m.point.is_some()).count();
        let (rings, segs) = if npts > 3000 { (4usize, 6usize) } else if npts > 600 { (6, 10) } else { (8, 14) };
        let mut point_mats: std::collections::HashMap<(String, u32), u16> = std::collections::HashMap::new();
        for m in all {
            if !(m.x.is_finite() && m.y.is_finite()) || m.x < -0.5 || m.y < -0.5 || m.x > w as f32 - 0.5 || m.y > h as f32 - 0.5 {
                continue;
            }
            let ground = hm.sample(m.x, m.y);
            if !ground.is_finite() {
                continue;
            }
            let (px, pz) = (m.x - ox, m.y - oy);
            let mut line_start = ground / zs;
            if let Some(p) = &m.point {
                let r = (p.size / 100.0 * maxside).max(0.05);
                let cy = (ground + p.offset) / zs + r;
                let alpha = p.alpha.clamp(0.0, 1.0);
                let solid = alpha >= 0.999;
                let mi = *point_mats.entry((p.color.clone(), (alpha * 1000.0) as u32)).or_insert_with(|| {
                    mats.push(Material { kind: MatKind::Flat(col(&p.color)), alpha, lit: true, cloud: false, oriented: true, water: false, haze: Fade::No, mist: false });
                    (mats.len() - 1) as u16
                });
                // a UV sphere
                let at = |i: usize, j: usize| -> [f32; 3] {
                    let th = std::f32::consts::PI * i as f32 / rings as f32;
                    let ph = std::f32::consts::TAU * j as f32 / segs as f32;
                    [px + r * th.sin() * ph.cos(), cy + r * th.cos(), pz + r * th.sin() * ph.sin()]
                };
                for i in 0..rings {
                    for j in 0..segs {
                        // see-through points are blended in like the water (sorted far to near)
                        let list = if solid { &mut opaque } else { &mut transparent };
                        quad(&mut verts, list, [at(i, j), at(i, j + 1), at(i + 1, j + 1), at(i + 1, j)], zuv, mi);
                    }
                }
                line_start = cy + r;
                marker_top = marker_top.max(cy + r);
            }
            if let Some(l) = &m.label {
                let top = if l.relative { (ground + l.height) / zs } else { l.height / zs };
                let top = top.max(line_start);
                let dash = if l.dashed { (l.line_width * 4.0).max(5.0) } else { 0.0 };
                if l.line_width > 0.0 && top > line_start {
                    lines.push(Line {
                        a: [px, line_start, pz],
                        b: [px, top, pz],
                        color: col(&l.line_color),
                        alpha: l.line_alpha.clamp(0.0, 1.0),
                        through: 1.0,
                        width: l.line_width,
                        dash,
                        haze: false,
                    });
                }
                labels.push(Label3D {
                    pos: [px, top, pz],
                    text: l.text.clone(),
                    color: col(&l.text_color),
                    size: l.text_size,
                    font: Some(l.font.clone()),
                    halo: l.halo.as_ref().map(|c| col(c)),
                    background: l.background.as_ref().map(|(c, a)| (col(c), *a)),
                    border: if l.background.is_some() && l.line_width > 0.0 { Some(col(&l.line_color)) } else { None },
                    depth_test: true,
                    avoid_overlap: l.avoid_overlap,
                    style: crate::text::TextStyle::new(l.bold, l.italic),
                    line: if l.line_width > 0.0 { Some((col(&l.line_color), l.line_alpha.clamp(0.0, 1.0), l.line_width, dash)) } else { None },
                });
                marker_top = marker_top.max(top);
            }
        }
    }

    // --- 3D objects standing on the terrain: each model scaled to its height in metres (across
    // in cells of the map, up in height units like the terrain), turned, and set down so its
    // base meets the lowest ground under its footprint (so it never floats on a slope)
    {
        let cell = v.cell_size.abs().max(1e-6);
        let mut obj_mats: std::collections::HashMap<u32, u16> = std::collections::HashMap::new();
        // forests of many objects use the lighter models
        let low = v.objects.len() > 300;
        for o in v.objects.iter() {
            if !(o.u.is_finite() && o.v.is_finite()) || o.size <= 0.0 {
                continue;
            }
            let (gx, gy) = (o.u.clamp(0.0, 1.0) * (w - 1) as f32, o.v.clamp(0.0, 1.0) * (h - 1) as f32);
            let mesh = crate::objects::mesh_for_detail(o, low);
            if mesh.pos.is_empty() {
                continue;
            }
            let across = o.size / cell; // cells per unit of the model across
            let up = o.size / zs; // height units per unit of the model up
            // the lowest ground under the footprint
            let r = (mesh.reach() * across).max(0.5);
            let mut ground = hm.sample(gx, gy);
            for k in 0..8 {
                let a = std::f32::consts::TAU * k as f32 / 8.0;
                let z = hm.sample((gx + r * a.cos()).clamp(0.0, (w - 1) as f32), (gy + r * a.sin()).clamp(0.0, (h - 1) as f32));
                if z.is_finite() {
                    ground = if ground.is_finite() { ground.min(z) } else { z };
                }
            }
            if !ground.is_finite() {
                continue;
            }
            let base = (ground + o.offset) / zs;
            let (s, c) = o.rotation.to_radians().sin_cos();
            let (px, pz) = (gx - ox, gy - oy);
            let main = o.main_color();
            let first = verts.len() as u32;
            for p in &mesh.pos {
                // turned clockwise seen from above (x east, z south)
                let (x, z) = (p[0] * c - p[2] * s, p[0] * s + p[2] * c);
                verts.push(V { p: [px + x * across, base + p[1] * up, pz + z * across], uv: [0.0, 0.0] });
            }
            for (t, part) in mesh.tris.iter().zip(&mesh.part) {
                let srgb = if *part == 0 { main.unwrap_or(mesh.colors[0]) } else { mesh.colors[*part as usize] };
                let key = (((srgb[0] * 255.0) as u32) << 16) | (((srgb[1] * 255.0) as u32) << 8) | ((srgb[2] * 255.0) as u32);
                let mi = *obj_mats.entry(key).or_insert_with(|| {
                    mats.push(Material { kind: MatKind::Flat(lin3(srgb)), alpha: 1.0, lit: true, cloud: false, oriented: false, water: false, haze: Fade::Yes, mist: false });
                    (mats.len() - 1) as u16
                });
                opaque.push(Tri { i: [first + t[0], first + t[1], first + t[2]], m: mi });
            }
            marker_top = marker_top.max(base + up);
        }
    }

    // framing: bounding box of terrain, base and ground shadow (clouds excluded)
    let sw = if v.shadow { d.shadow_width } else { 0.0 };
    let ylo = if v.shadow { d.shadow } else if v.solid { base_y } else { mn / zs };
    // tall leader lines and points are kept in the picture (labels get a little room above)
    let yhi = if marker_top.is_finite() { (mx / zs).max(marker_top + (marker_top - ylo).abs() * 0.04) } else { mx / zs };
    let center = [0.0, (ylo + yhi) / 2.0, 0.0];
    let hx = (ox + sw).max(reach.0);
    let hz = (oy + sw).max(reach.1);
    let hy = (yhi - ylo) / 2.0;
    let radius = (hx * hx + hy * hy + hz * hz).sqrt().max(1.0);
    let triangles = opaque.len() + transparent.len();
    Scene {
        verts,
        opaque,
        transparent,
        lines,
        mats,
        center,
        radius,
        background: lin3(bg),
        sun: hq.filter(|h| !h.headlight).map(|h| (h.sun, h.ambient, h.strength)),
        shadow_mask,
        mirror_y,
        haze: v.haze.on.then(|| v.haze.clone()),
        land: std::array::from_fn(|k| [if k & 1 == 0 { -ox } else { ox }, if k & 2 == 0 { mn / zs } else { mx / zs }, if k & 4 == 0 { -oy } else { oy }]),
        linewidth: v.linewidth,
        triangles,
        labels,
        label_font: v.label_font.clone(),
        legend: v.legend.clone(),
        water_sky: if v.water_shader { v.water_sky.clamp(0.0, 1.0) } else { 0.0 },
        refl,
        refl_clouds,
        water_grid: [(w.max(2) - 1) as f32, (h.max(2) - 1) as f32],
        water_waves: v.water_waves.clamp(0.0, 1.0),
        water_freq: 1.0 / v.water_wave_size.max(0.5),
        water_wind: v.water_wind.clamp(0.0, 1.0),
    }
}

#[derive(Clone, Copy)]
struct P {
    x: f32,
    y: f32,
    key: f32,
    winv: f32,
    ok: bool,
}

struct Proj {
    ct: f32,
    st: f32,
    cp: f32,
    sp: f32,
    center: [f32; 3],
    persp: bool,
    s: f32,
    d: f32,
    half: f32,
    t: f32,
    cx: f32,
    cy: f32,
}

impl Proj {
    fn new(scene: &Scene, cam: &Camera, w: usize, h: usize) -> Self {
        let th = cam.theta.to_radians();
        let ph = cam.phi.to_radians();
        let half = w.min(h) as f32 / 2.0;
        let zoom = cam.zoom.max(0.01);
        // as rgl (Frustum::enclose): any field of view above 0 is a perspective view
        let persp = cam.fov > 0.0;
        let fov = cam.fov.clamp(0.01, 179.0).to_radians();
        let d = scene.radius / (fov / 2.0).sin();
        Proj {
            ct: th.cos(),
            st: th.sin(),
            cp: ph.cos(),
            sp: ph.sin(),
            center: [scene.center[0] + cam.pan[0], scene.center[1], scene.center[2] + cam.pan[1]],
            persp,
            s: half / (scene.radius * zoom),
            d,
            half,
            t: (fov / 2.0).tan() * zoom,
            cx: w as f32 / 2.0,
            cy: h as f32 / 2.0,
        }
    }
    #[inline]
    fn rot(&self, p: [f32; 3]) -> [f32; 3] {
        let q = [p[0] - self.center[0], p[1] - self.center[1], p[2] - self.center[2]];
        let x1 = q[0] * self.ct - q[2] * self.st;
        let z1 = q[0] * self.st + q[2] * self.ct;
        let y2 = q[1] * self.cp - z1 * self.sp;
        let z2 = q[1] * self.sp + z1 * self.cp;
        [x1, y2, z2]
    }
    #[inline]
    fn rot_dir(&self, n: [f32; 3]) -> [f32; 3] {
        let x1 = n[0] * self.ct - n[2] * self.st;
        let z1 = n[0] * self.st + n[2] * self.ct;
        [x1, n[1] * self.cp - z1 * self.sp, n[1] * self.sp + z1 * self.cp]
    }
    #[inline]
    fn project(&self, p: [f32; 3]) -> P {
        let r = self.rot(p);
        if self.persp {
            let depth = self.d - r[2];
            if depth < self.d * 0.02 {
                return P { x: 0.0, y: 0.0, key: 0.0, winv: 0.0, ok: false };
            }
            let k = self.half / (depth * self.t);
            P { x: self.cx + r[0] * k, y: self.cy - r[1] * k, key: 1.0 / depth, winv: 1.0 / depth, ok: true }
        } else {
            P { x: self.cx + r[0] * self.s, y: self.cy - r[1] * self.s, key: r[2], winv: 1.0, ok: true }
        }
    }
    /// The distance along the line of sight that a projected point's `key` stands for.
    #[inline]
    fn dist(&self, key: f32) -> f32 {
        if self.persp {
            1.0 / key.max(1e-9)
        } else {
            -key
        }
    }
}

/// The haze as seen from a camera: measured from the land's nearest corner to its farthest.
fn haze_view(scene: &Scene, pr: &Proj) -> Option<HazeView> {
    let h = scene.haze.as_ref()?;
    let dist = scene.land.map(|p| pr.dist(pr.project(p).key));
    let (near, far) = dist.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), &d| (a.min(d), b.max(d)));
    let color = if h.color == crate::mist::BACKGROUND { scene.background } else { col(&h.color) };
    let mut view = HazeView::new(h, color, near, far, scene.land[7][0] + scene.land[7][2])?;
    view.shown = color.map(srgb_enc);
    Some(view)
}

/// The picture is drawn in bands of this many rows, shared out over the processor's cores.
const BAND: usize = 32;

/// The pixels of row `fy` between `xmin` and `xmax` where a triangle may lie (a little too many
/// rather than too few; the caller still tests each one). Empty when the first is past the last.
#[inline]
fn span(a: P, b: P, c: P, inv_area: f32, fy: f32, xmin: usize, xmax: usize) -> (usize, usize) {
    if xmax < xmin + 6 {
        return (xmin, xmax);
    }
    let fx = xmin as f32 + 0.5;
    let (mut lo, mut hi) = (0.0f32, (xmax - xmin) as f32);
    // each corner's weight at the first pixel and its change from one pixel to the next
    let w0 = ((b.x - fx) * (c.y - fy) - (b.y - fy) * (c.x - fx)) * inv_area;
    let w1 = ((c.x - fx) * (a.y - fy) - (c.y - fy) * (a.x - fx)) * inv_area;
    let (d0, d1) = ((b.y - c.y) * inv_area, (c.y - a.y) * inv_area);
    for (w, d) in [(w0, d0), (w1, d1), (1.0 - w0 - w1, -d0 - d1)] {
        let x = (-1e-4 - w) / d;
        if d > 1e-7 {
            lo = lo.max(x - 1.5);
        } else if d < -1e-7 {
            hi = hi.min(x + 1.5);
        } else if w < -1e-3 - 1e-7 * hi.max(0.0) {
            return (1, 0);
        }
    }
    if !(lo <= hi) {
        return (1, 0);
    }
    (xmin + lo as usize, (xmin + hi as usize + 1).min(xmax))
}

/// Render the scene into a linear RGB image (alpha 1). `ss` = supersampling factor.
pub fn render(scene: &Scene, cam: &Camera, w: usize, h: usize, ss: usize) -> Img {
    render_with_depth(scene, cam, w, h, ss).0
}

/// Render and also return each pixel's distance from the camera, scaled 0 (near side of the
/// scene) .. 1 (far side; also the background). Used for depth of field.
pub fn render_with_depth(scene: &Scene, cam: &Camera, w: usize, h: usize, ss: usize) -> (Img, Vec<f32>) {
    render_unless(scene, cam, w, h, ss, 1.0, &AtomicBool::new(false)).expect("nobody stops it")
}

/// `render_with_depth` that gives up (None) soon after `stop` is set. `size` is the picture's size
/// as a share of the size it is shown at: lines and labels are made that much smaller, so they
/// look the same.
pub fn render_unless(scene: &Scene, cam: &Camera, w: usize, h: usize, ss: usize, size: f32, stop: &AtomicBool) -> Option<(Img, Vec<f32>)> {
    let stopped = || stop.load(Ordering::Relaxed);
    let ss = ss.clamp(1, 4);
    // the pixels drawn for one pixel shown
    let px_size = ss as f32 * size;
    let rw = (w * ss).max(1);
    let rh = (h * ss).max(1);
    // (thinner bands for small pictures, so every core gets its share)
    let band = if rh < 640 { BAND / 2 } else { BAND };
    let pr = Proj::new(scene, cam, rw, rh);
   
    let pv: Vec<P> = scene.verts.par_iter().map(|v| pr.project(v.p)).collect();

    // per-triangle flat shading for lit materials (headlight)
    let shade_of = |t: &Tri| -> f32 {
        let m = &scene.mats[t.m as usize];
        if !m.lit {
            return 1.0;
        }
        let a = scene.verts[t.i[0] as usize].p;
        let b = scene.verts[t.i[1] as usize].p;
        let c = scene.verts[t.i[2] as usize].p;
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-12);
        let nw = [n[0] / l, n[1] / l, n[2] / l];
        if let Some((sun, ambient, strength)) = scene.sun {
            // high-quality render: sunlight on the outward face plus sky light
            let cx = (a[0] + b[0] + c[0]) / 3.0 - scene.center[0];
            let cz = (a[2] + b[2] + c[2]) / 3.0 - scene.center[2];
            let mut no = nw;
            let outward = if m.oriented {
                false
            } else if no[1].abs() > 0.9 { no[1] < 0.0 && (a[1] + b[1] + c[1]) / 3.0 > scene.center[1] } else { no[0] * cx + no[2] * cz < 0.0 };
            if outward {
                no = [-no[0], -no[1], -no[2]];
            }
            let d = (no[0] * sun[0] + no[1] * sun[1] + no[2] * sun[2]).max(0.0);
            return ambient + strength * d;
        }
        let nv = pr.rot_dir(nw);
        0.45 + 0.55 * nv[2].abs().min(1.0).max(nv[1].abs() * 0.6)
    };

    let nb = (rh + band - 1) / band;
    let bin = |tris: &[Tri]| -> Vec<Vec<u32>> {
        let mut bins: Vec<Vec<u32>> = vec![Vec::new(); nb];
        for (k, t) in tris.iter().enumerate() {
            let a = pv[t.i[0] as usize];
            let b = pv[t.i[1] as usize];
            let c = pv[t.i[2] as usize];
            if !(a.ok && b.ok && c.ok) {
                continue;
            }
            let ymin = a.y.min(b.y).min(c.y);
            let ymax = a.y.max(b.y).max(c.y);
            let xmin = a.x.min(b.x).min(c.x);
            let xmax = a.x.max(b.x).max(c.x);
            if ymax < 0.0 || ymin >= rh as f32 || xmax < 0.0 || xmin >= rw as f32 {
                continue;
            }
            let b0 = (ymin.max(0.0) as usize) / band;
            let b1 = ((ymax.min(rh as f32 - 1.0)) as usize) / band;
            for bb in b0..=b1.min(nb - 1) {
                bins[bb].push(k as u32);
            }
        }
        bins
    };
    // water reflections (after Terragen's water shader): the land mirrored in the water plane is
    // drawn into a reflection picture first; each water pixel then mixes it in by how low it is
    // seen (Fresnel), broken up by the ripples where the wind roughens the water
    let sky = lin3([0.81, 0.89, 0.94]);
    let up_rot = pr.rot_dir([0.0, 1.0, 0.0]);
    let wind_noise = crate::clouds::Perlin::new(23);
    let rip_noise = crate::clouds::Perlin::new(29);
    let reflecting = scene.water_sky > 0.0;
    let (refl_bins, opaque_bins) = rayon::join(|| if reflecting { bin(&scene.refl) } else { vec![Vec::new(); nb] }, || bin(&scene.opaque));
    // the mirrored clouds, far to near
    let sorted_rc: Vec<Tri> = if reflecting {
        let mut rc: Vec<(f32, Tri)> = scene.refl_clouds.iter().map(|t| ((pv[t.i[0] as usize].key + pv[t.i[1] as usize].key + pv[t.i[2] as usize].key) / 3.0, *t)).collect();
        rc.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        rc.into_iter().map(|(_, t)| t).collect()
    } else {
        Vec::new()
    };
    let refl_cloud_bins = bin(&sorted_rc);
    // transparent: far to near. Mist is many small triangles among the few large ones of the
    // water and the clouds, so with mist they go by what lies above what first: water, mist,
    // then clouds and see-through points (the other way round from below)
    let misty = scene.mats.iter().any(|m| m.mist);
    let tier = |t: &Tri| -> i8 {
        let m = &scene.mats[t.m as usize];
        let k = if m.mist { 1 } else if m.cloud || m.oriented { 2 } else { 0 };
        if !misty { 0 } else if pr.sp >= 0.0 { k } else { -k }
    };
    let mut tr: Vec<(i8, f32, u32)> = scene
        .transparent
        .iter()
        .enumerate()
        .map(|(k, t)| {
            let key = (pv[t.i[0] as usize].key + pv[t.i[1] as usize].key + pv[t.i[2] as usize].key) / 3.0;
            (tier(t), key, k as u32)
        })
        .collect();
    tr.par_sort_unstable_by(|a, b| a.0.cmp(&b.0).then(a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal)).then(a.2.cmp(&b.2)));
    let sorted_tr: Vec<Tri> = tr.iter().map(|t| scene.transparent[t.2 as usize]).collect();
    let trans_bins = bin(&sorted_tr);

    let haze = haze_view(scene, &pr);
    let fades = |t: &Tri| match scene.mats[t.m as usize].haze {
        Fade::No => false,
        Fade::Yes => true,
        Fade::FarSide => {
            let [a, b, c] = t.i.map(|i| scene.verts[i as usize].p);
            let (u, v) = ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
            let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
            let dot = |p: [f32; 3], q: [f32; 3]| p[0] * q[0] + p[1] * q[1] + p[2] * q[2];
            // pointing out of the model, and towards the camera?
            let out = dot(n, [a[0] - scene.center[0], a[1] - scene.center[1], a[2] - scene.center[2]]);
            let (nv, r) = (pr.rot_dir(n), pr.rot(a));
            let seen = if pr.persp { dot(nv, [-r[0], -r[1], pr.d - r[2]]) } else { nv[2] };
            out * seen < 0.0
        }
    };
    let mut color = vec![scene.background; rw * rh];
    let mut depth = vec![f32::NEG_INFINITY; rw * rh];
    // how much cloud lies in front of each pixel (0..1), so lines can fade behind clouds
    let mut cover = vec![0.0f32; rw * rh];

    color
        .par_chunks_mut(rw * band)
        .zip(depth.par_chunks_mut(rw * band))
        .zip(cover.par_chunks_mut(rw * band))
        .enumerate()
        .for_each(|(bi, ((cb, db), vb_cov))| {
            if stopped() {
                return;
            }
            let y0 = bi * band;
            let y1 = (y0 + band).min(rh);
            // which pixels of this band a water triangle covers in front of the solid scene
            let cover = |t: &Tri, db: &[f32], mask: &mut [bool]| -> bool {
                let a = pv[t.i[0] as usize];
                let b = pv[t.i[1] as usize];
                let c = pv[t.i[2] as usize];
                let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
                if area.abs() < 1e-12 {
                    return false;
                }
                let inv_area = 1.0 / area;
                let xmin = a.x.min(b.x).min(c.x).floor().max(0.0) as usize;
                let xmax = (a.x.max(b.x).max(c.x).ceil() as isize).min(rw as isize - 1);
                let ymin = (a.y.min(b.y).min(c.y).floor().max(y0 as f32)) as usize;
                let ymax = (a.y.max(b.y).max(c.y).ceil() as isize).min(y1 as isize - 1);
                if xmax < 0 || ymax < ymin as isize {
                    return false;
                }
                let mut any = false;
                for py in ymin..=(ymax as usize) {
                    let fy = py as f32 + 0.5;
                    let (x0, x1) = span(a, b, c, inv_area, fy, xmin, xmax as usize);
                    for px in x0..=x1 {
                        let fx = px as f32 + 0.5;
                        let w0 = ((b.x - fx) * (c.y - fy) - (b.y - fy) * (c.x - fx)) * inv_area;
                        let w1 = ((c.x - fx) * (a.y - fy) - (c.y - fy) * (a.x - fx)) * inv_area;
                        let w2 = 1.0 - w0 - w1;
                        if w0 < -1e-5 || w1 < -1e-5 || w2 < -1e-5 {
                            continue;
                        }
                        let idx = (py - y0) * rw + px;
                        if w0 * a.key + w1 * b.key + w2 * c.key >= db[idx] {
                            mask[idx] = true;
                            any = true;
                        }
                    }
                }
                any
            };
            let raster = |t: &Tri, transparent: bool, cb: &mut [[f32; 3]], db: &mut [f32], cv: &mut [f32], sh_px: &mut [bool], rf: &[[f32; 3]], mask: &[bool]| {
                let a = pv[t.i[0] as usize];
                let b = pv[t.i[1] as usize];
                let c = pv[t.i[2] as usize];
                let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
                if area.abs() < 1e-12 {
                    return;
                }
                let inv_area = 1.0 / area;
                let xmin = a.x.min(b.x).min(c.x).floor().max(0.0) as usize;
                let xmax = (a.x.max(b.x).max(c.x).ceil() as isize).min(rw as isize - 1);
                let ymin = (a.y.min(b.y).min(c.y).floor().max(y0 as f32)) as usize;
                let ymax = (a.y.max(b.y).max(c.y).ceil() as isize).min(y1 as isize - 1);
                if xmax < 0 || ymax < ymin as isize {
                    return;
                }
                let m = &scene.mats[t.m as usize];
                let sh = shade_of(t);
                let haze = haze.as_ref().filter(|_| fades(t));
                let va = &scene.verts[t.i[0] as usize];
                let vb = &scene.verts[t.i[1] as usize];
                let vc = &scene.verts[t.i[2] as usize];
                // the rock layers in the height that suits how many pixels they get here, measured
                // on the side of the triangle that goes straight down (a slanting one would give
                // steep places another height than their neighbours). Between two heights they are
                // mixed, so the change from one to the next doesn't show.
                let rock = match &m.kind {
                    MatKind::Rock(mips) => {
                        let sides = [(a, b, va, vb), (b, c, vb, vc), (c, a, vc, va)];
                        let down = sides.iter().min_by(|p, q| (p.2.uv[0] - p.3.uv[0]).abs().total_cmp(&(q.2.uv[0] - q.3.uv[0]).abs())).unwrap();
                        let rows = (down.2.uv[1] - down.3.uv[1]).abs() * mips[0].h as f32 / (down.0.x - down.1.x).hypot(down.0.y - down.1.y).max(1e-3);
                        let level = rows.max(1.0).log2().min((mips.len() - 1) as f32);
                        let (fine, mix) = (level as usize, ((level.fract() - 0.25) * 2.0).clamp(0.0, 1.0));
                        Some((&mips[fine], &mips[(fine + 1).min(mips.len() - 1)], mix))
                    }
                    _ => None,
                };
                if let MatKind::Soft(img) = &m.kind {
                    // a sheet of cloud or mist: blended in display values all the way
                    for py in ymin..=(ymax as usize) {
                        let fy = py as f32 + 0.5;
                        let (x0, x1) = span(a, b, c, inv_area, fy, xmin, xmax as usize);
                        // along a row everything below changes evenly from pixel to pixel
                        let fx = x0 as f32 + 0.5;
                        let w0 = ((b.x - fx) * (c.y - fy) - (b.y - fy) * (c.x - fx)) * inv_area;
                        let w1 = ((c.x - fx) * (a.y - fy) - (c.y - fy) * (a.x - fx)) * inv_area;
                        let w = [w0, w1, 1.0 - w0 - w1];
                        let (d0, d1) = ((b.y - c.y) * inv_area, (c.y - a.y) * inv_area);
                        let dw = [d0, d1, -d0 - d1];
                        let mix = |w: [f32; 3], p: [f32; 3]| w[0] * p[0] + w[1] * p[1] + w[2] * p[2];
                        let even = |p: [f32; 3]| (mix(w, p), mix(dw, p));
                        let (key0, dkey) = even([a.key, b.key, c.key]);
                        let (wi0, dwi) = even([a.winv, b.winv, c.winv]);
                        let (u0, du) = even([a.winv * va.uv[0], b.winv * vb.uv[0], c.winv * vc.uv[0]]);
                        let (v0, dv) = even([a.winv * va.uv[1], b.winv * vb.uv[1], c.winv * vc.uv[1]]);
                        for px in x0..=x1 {
                            let idx = (py - y0) * rw + px;
                            if !mask.is_empty() && !mask[idx] {
                                continue;
                            }
                            let n = (px - x0) as f32;
                            if w[0] + n * dw[0] < -1e-5 || w[1] + n * dw[1] < -1e-5 || w[2] + n * dw[2] < -1e-5 {
                                continue;
                            }
                            let key = key0 + n * dkey;
                            if key < db[idx] {
                                continue;
                            }
                            let wi = 1.0 / (wi0 + n * dwi);
                            let (u, v) = ((u0 + n * du) * wi, (v0 + n * dv) * wi);
                            let Some(rgba) = img.sample_seen(u, v, 0.001) else { continue };
                            let al = (rgba[3] * m.alpha).clamp(0.0, 1.0);
                            let mut col = [rgba[0], rgba[1], rgba[2]];
                            if let Some(h) = haze {
                                let k = h.share(pr.dist(key));
                                for i in 0..3 {
                                    col[i] += (h.shown[i] - col[i]) * k;
                                }
                            }
                            cv[idx] = 1.0 - (1.0 - cv[idx]) * (1.0 - al);
                            let d = &mut cb[idx];
                            if !sh_px[idx] {
                                sh_px[idx] = true;
                                *d = d.map(srgb_enc);
                            }
                            for i in 0..3 {
                                d[i] += (col[i] - d[i]) * al;
                            }
                        }
                    }
                    return;
                }
                for py in ymin..=(ymax as usize) {
                    let fy = py as f32 + 0.5;
                    let (x0, x1) = span(a, b, c, inv_area, fy, xmin, xmax as usize);
                    for px in x0..=x1 {
                        // the reflection picture is only made where water shows
                        if !mask.is_empty() && !mask[(py - y0) * rw + px] {
                            continue;
                        }
                        let fx = px as f32 + 0.5;
                        let w0 = ((b.x - fx) * (c.y - fy) - (b.y - fy) * (c.x - fx)) * inv_area;
                        let w1 = ((c.x - fx) * (a.y - fy) - (c.y - fy) * (a.x - fx)) * inv_area;
                        let w2 = 1.0 - w0 - w1;
                        if w0 < -1e-5 || w1 < -1e-5 || w2 < -1e-5 {
                            continue;
                        }
                        let key = w0 * a.key + w1 * b.key + w2 * c.key;
                        let idx = (py - y0) * rw + px;
                        if transparent {
                            if key < db[idx] {
                                continue;
                            }
                        } else if key <= db[idx] {
                            continue;
                        }
                        let rgba = match &m.kind {
                            MatKind::Flat(c) => [c[0], c[1], c[2], 1.0],
                            MatKind::Wrap(img) => {
                                let wi = w0 * a.winv + w1 * b.winv + w2 * c.winv;
                                let u = (w0 * a.winv * va.uv[0] + w1 * b.winv * vb.uv[0] + w2 * c.winv * vc.uv[0]) / wi;
                                let v = (w0 * a.winv * va.uv[1] + w1 * b.winv * vb.uv[1] + w2 * c.winv * vc.uv[1]) / wi;
                                // repeat sideways always, and downwards when the picture is shorter than the base
                                let v = if v > 1.0 { v - v.floor() } else { v.max(0.0) };
                                img.sample_uv(u.rem_euclid(1.0), v)
                            }
                            MatKind::Rock(mips) => {
                                let wi = w0 * a.winv + w1 * b.winv + w2 * c.winv;
                                let u = (w0 * a.winv * va.uv[0] + w1 * b.winv * vb.uv[0] + w2 * c.winv * vc.uv[0]) / wi;
                                let v = (w0 * a.winv * va.uv[1] + w1 * b.winv * vb.uv[1] + w2 * c.winv * vc.uv[1]) / wi;
                                // (the far end of the picture is the corner it starts from)
                                let u = if u > 1.0 { u - 1.0 } else { u.max(0.0) };
                                let (fine, coarse, mix) = rock.unwrap_or((&mips[0], &mips[0], 0.0));
                                if mix <= 0.0 {
                                    fine.sample_uv(u, v)
                                } else if mix >= 1.0 {
                                    coarse.sample_uv(u, v)
                                } else {
                                    let (p, q) = (fine.sample_uv(u, v), coarse.sample_uv(u, v));
                                    [0, 1, 2, 3].map(|k| p[k] + (q[k] - p[k]) * mix)
                                }
                            }
                            MatKind::Tex(img) | MatKind::Soft(img) => {
                                let wi = w0 * a.winv + w1 * b.winv + w2 * c.winv;
                                let u = (w0 * a.winv * va.uv[0] + w1 * b.winv * vb.uv[0] + w2 * c.winv * vc.uv[0]) / wi;
                                let v = (w0 * a.winv * va.uv[1] + w1 * b.winv * vb.uv[1] + w2 * c.winv * vc.uv[1]) / wi;
                                img.sample_uv(u, v)
                            }
                        };
                        let mut col = [rgba[0] * sh, rgba[1] * sh, rgba[2] * sh];
                        if transparent {
                            let mut al = (rgba[3] * m.alpha).clamp(0.0, 1.0);
                            if m.water && reflecting && al > 0.001 {
                                // where on the water this pixel is (perspective-correct)
                                let wi = w0 * a.winv + w1 * b.winv + w2 * c.winv;
                                let mut p = [0.0f32; 3];
                                for k in 0..3 {
                                    p[k] = (w0 * a.winv * va.p[k] + w1 * b.winv * vb.p[k] + w2 * c.winv * vc.p[k]) / wi;
                                }
                                let u = (w0 * a.winv * va.uv[0] + w1 * b.winv * vb.uv[0] + w2 * c.winv * vc.uv[0]) / wi;
                                let v = (w0 * a.winv * va.uv[1] + w1 * b.winv * vb.uv[1] + w2 * c.winv * vc.uv[1]) / wi;
                                let (gx, gy) = (u * scene.water_grid[0], v * scene.water_grid[1]);
                                // the angle it is seen at: Schlick's Fresnel term for water (index of
                                // refraction 1.33, 2% straight down), lifted so the mirror shows from above
                                let r = pr.rot(p);
                                let vd = if pr.persp { [-r[0], -r[1], pr.d - r[2]] } else { [0.0, 0.0, 1.0] };
                                let vl = (vd[0] * vd[0] + vd[1] * vd[1] + vd[2] * vd[2]).sqrt().max(1e-6);
                                let cosv = ((vd[0] * up_rot[0] + vd[1] * up_rot[1] + vd[2] * up_rot[2]) / vl).abs().min(1.0);
                                let schlick = 0.02 + 0.98 * (1.0 - cosv).powi(5);
                                let rough = scene.water_waves * wind_mult(&wind_noise, gx, gy, 1.0 / scene.water_freq, scene.water_wind);
                                let mut amount = (scene.water_sky * (0.3 + 0.7 * schlick.sqrt()) * (1.0 - 0.45 * rough)).clamp(0.0, 1.0);
                                // the mirrored land, shifted by the ripples; open sky reflects half as
                                // strongly, so the water keeps its own colour under a pale sky
                                let rc = if rf.is_empty() {
                                    amount *= 0.5;
                                    sky
                                } else {
                                    let f = scene.water_freq * 1.7;
                                    let shift = rough * 5.0 * px_size;
                                    let ox = (rip_noise.noise(gx * f, gy * f, 2.2) * shift).round() as isize;
                                    let oy = (rip_noise.noise(gx * f, gy * f, 5.9) * shift * 0.6).round() as isize;
                                    let sx = (px as isize + ox).clamp(0, rw as isize - 1) as usize;
                                    let sy = ((py - y0) as isize + oy).clamp(0, (y1 - y0) as isize - 1) as usize;
                                    let m = rf[sy * rw + sx];
                                    if m[0] < 0.0 {
                                        amount *= 0.5;
                                        sky
                                    } else {
                                        // rough water blurs the mirror towards the sky's colour
                                        [m[0] + (sky[0] - m[0]) * rough * 0.35, m[1] + (sky[1] - m[1]) * rough * 0.35, m[2] + (sky[2] - m[2]) * rough * 0.35]
                                    }
                                };
                                for k in 0..3 {
                                    col[k] += (rc[k] - col[k]) * amount;
                                }
                                al += (1.0 - al) * amount;
                            }
                            if al <= 0.001 {
                                continue;
                            }
                            if let Some(h) = haze {
                                col = h.over(col, pr.dist(key), srgb_enc, srgb_dec);
                            }
                            // mixed in display (sRGB) values, as OpenGL blends in rgl, so see-through
                            // water and clouds come out as rayshader shows them
                            let d = &mut cb[idx];
                            if !sh_px[idx] {
                                sh_px[idx] = true;
                                *d = d.map(srgb_enc);
                            }
                            for i in 0..3 {
                                d[i] = srgb_enc(col[i]) * al + d[i] * (1.0 - al);
                            }
                        } else {
                            if let Some(h) = haze {
                                col = h.over(col, pr.dist(key), srgb_enc, srgb_dec);
                            }
                            cb[idx] = col;
                            db[idx] = key;
                        }
                    }
                }
            };
            for &k in &opaque_bins[bi] {
                raster(&scene.opaque[k as usize], false, cb, db, vb_cov, &mut [], &[], &[]);
            }
            // pixels whose colour is in display values for now: those something see-through lies over
            let mut shown = vec![false; if trans_bins[bi].is_empty() { 0 } else { cb.len() }];
            let back = |cb: &mut [[f32; 3]], shown: &[bool]| {
                for (c, _) in cb.iter_mut().zip(shown).filter(|(_, s)| **s) {
                    *c = c.map(srgb_dec);
                }
            };
            // the reflection picture of this band, made only where water shows: the mirrored
            // land, and the mirrored clouds over it, against the sky
            let mut rcb: Vec<[f32; 3]> = Vec::new();
            if reflecting && (!refl_bins[bi].is_empty() || !refl_cloud_bins[bi].is_empty()) {
                let mut mask = vec![false; cb.len()];
                let mut any = false;
                for &k in &trans_bins[bi] {
                    let t = &sorted_tr[k as usize];
                    if scene.mats[t.m as usize].water {
                        any |= cover(t, db, &mut mask);
                    }
                }
                if any {
                    rcb = vec![sky; cb.len()];
                    let mut rdb = vec![f32::NEG_INFINITY; cb.len()];
                    let mut rcv = vec![0.0f32; cb.len()];
                    for &k in &refl_bins[bi] {
                        raster(&scene.refl[k as usize], false, &mut rcb, &mut rdb, &mut rcv, &mut [], &[], &mask);
                    }
                    if !refl_cloud_bins[bi].is_empty() {
                        let mut rshown = vec![false; cb.len()];
                        for &k in &refl_cloud_bins[bi] {
                            raster(&sorted_rc[k as usize], true, &mut rcb, &mut rdb, &mut rcv, &mut rshown, &[], &mask);
                        }
                        back(&mut rcb, &rshown);
                    }
                    // (-1 marks open sky: nothing mirrored there)
                    for i in 0..rcb.len() {
                        if rdb[i] == f32::NEG_INFINITY && rcv[i] < 0.02 {
                            rcb[i] = [-1.0, 0.0, 0.0];
                        }
                    }
                }
            }
            for &k in &trans_bins[bi] {
                raster(&sorted_tr[k as usize], true, cb, db, vb_cov, &mut shown, &rcb, &[]);
            }
            back(cb, &shown);
        });

    if stopped() {
        return None;
    }

    // lines on top, depth-tested against the opaque surfaces
    // A line point is drawn only when its centre pixel is not behind the surface there (with a
    // tolerance that follows the surface's own depth slope, so lines lying on an edge still show),
    // and its thickness never paints over anything nearer. Lines behind terrain or the base block
    // therefore never show through, not even at silhouettes.

    let base_tol = |key: f32| if pr.persp { key.abs() * 0.0008 } else { scene.radius * 0.0012 };
    let local_slope = |cx: isize, cy: isize| -> f32 {
        let i = cy as usize * rw + cx as usize;
        let c = depth[i];
        if !c.is_finite() {
            return 0.0;
        }
        let mut g = 0.0f32;
        for (dx, dy) in [(-1isize, 0isize), (1, 0), (0, -1), (0, 1), (-1, -1), (1, 1), (-1, 1), (1, -1)] {
            let (nx, ny) = (cx + dx, cy + dy);
            if nx < 0 || ny < 0 || nx >= rw as isize || ny >= rh as isize {
                continue;
            }
            let v = depth[ny as usize * rw + nx as usize];
            if v.is_finite() {
                g = g.max((v - c).abs());
            }
        }
        g
    };
    for l in &scene.lines {
        let wf = l.width * px_size;
        let lw = wf.round().max(1.0) as isize;
        // lines thinner than a pixel are drawn one pixel wide and fainter
        let thin = if wf < 1.0 { wf.max(0.05) } else { 1.0 };
        let a = pr.project(l.a);
        let b = pr.project(l.b);
        if !(a.ok && b.ok) {
            continue;
        }
        let n = ((b.x - a.x).abs().max((b.y - a.y).abs()).ceil() as usize).max(1);
        for s in 0..=n {
            let t = s as f32 / n as f32;
            let x = a.x + (b.x - a.x) * t;
            let y = a.y + (b.y - a.y) * t;
            let key = a.key + (b.key - a.key) * t;
            let (cx, cy) = (x as isize, y as isize);
            if cx < 0 || cy < 0 || cx >= rw as isize || cy >= rh as isize {
                continue;
            }
            if l.dash > 0.0 && ((s as f32 / px_size / l.dash) as usize) % 2 == 1 {
                continue;
            }
            let dzc = depth[cy as usize * rw + cx as usize];
            let tol = base_tol(key) + local_slope(cx, cy) * 1.5;
            if dzc.is_finite() && key + tol < dzc {
                continue; // hidden behind terrain, the base or another surface
            }
            let c = match haze.as_ref().filter(|_| l.haze) {
                Some(h) => h.over(l.color, pr.dist(key), srgb_enc, srgb_dec),
                None => l.color,
            };
            let r0 = -(lw - 1) / 2;
            for dy in r0..r0 + lw {
                for dx in r0..r0 + lw {
                    let px = x as isize + dx;
                    let py = y as isize + dy;
                    if px < 0 || py < 0 || px >= rw as isize || py >= rh as isize {
                        continue;
                    }
                    let idx = py as usize * rw + px as usize;
                    let dz = depth[idx];
                    let pass = !dz.is_finite() || key + tol >= dz;
                    if pass {
                        let d = color[idx];
                        let al = thin * l.alpha * (1.0 - cover[idx] * (1.0 - l.through.clamp(0.0, 1.0)));
                        color[idx] = [c[0] * al + d[0] * (1.0 - al), c[1] * al + d[1] * (1.0 - al), c[2] * al + d[2] * (1.0 - al)];
                    }
                }
            }
        }
    }

    // scale bar labels, drawn flat on the screen like rgl text
    // fixed labels first, then floating ones nearest first, so nearer labels get the first choice
    // of room when labels keep clear of each other
    let mut order: Vec<(usize, f32)> = scene.labels.iter().enumerate().map(|(i, l)| (i, if l.depth_test { pr.project(l.pos).key } else { f32::INFINITY })).collect();
    order.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let mut taken: Vec<[f32; 4]> = Vec::new();
    for &(li, _) in &order {
        let lab = &scene.labels[li];
        let p = pr.project(lab.pos);
        if !p.ok {
            continue;
        }
        let dot = (lab.size * 2.0 * px_size).max(1.0);
        let font = lab.font.as_deref().unwrap_or(&scene.label_font);
        if lab.depth_test {
            // a floating label whose anchor is behind the terrain stays hidden, like its line
            let (cx, cy) = (p.x as isize, p.y as isize);
            if cx >= 0 && cy >= 0 && cx < rw as isize && cy < rh as isize {
                let dz = depth[cy as usize * rw + cx as usize];
                if dz.is_finite() && p.key + base_tol(p.key) * 4.0 < dz {
                    continue;
                }
            }
        }
        // floating labels sit just above the top of their leader line, like billboards
        let (tx, mut by) = if lab.depth_test { (p.x, p.y - dot * 2.5) } else { (p.x, p.y) };
        {
            let tw = crate::text::label_width_styled(font, &lab.text, dot, lab.style);
            let th = dot * 7.0;
            let pad = dot * 2.0;
            let boxed = |by: f32| [tx - tw / 2.0 - pad, by - th - pad * 1.2, tx + tw / 2.0 + pad, by + pad * 0.9];
            let hits = |b: &[f32; 4]| taken.iter().any(|t| t[0] < b[2] && b[0] < t[2] && t[1] < b[3] && b[1] < t[3]);
            let mut bx = boxed(by);
            if lab.avoid_overlap && hits(&bx) {
                // raise it above the labels in the way, a step at a time; leave it out when there's no room
                let start = by;
                let mut tries = 0;
                while hits(&bx) && tries < 6 {
                    by -= th + pad * 2.0;
                    bx = boxed(by);
                    tries += 1;
                }
                if hits(&bx) || bx[1] < 0.0 {
                    continue;
                }
                // a line from where it was up to where it went, in the leader line's colour,
                // opacity, width and dashes, so it reads as the same line carried on up
                if let Some((lc, la, lwidth, dash)) = lab.line {
                    let wf = lwidth * px_size;
                    let lw = wf.round().max(1.0) as isize;
                    let thin = if wf < 1.0 { wf.max(0.05) } else { 1.0 };
                    let al = (thin * la).clamp(0.0, 1.0);
                    let x = tx.round() as isize;
                    let r0 = -(lw - 1) / 2;
                    let (y_top, y_end) = ((by + pad * 0.9).max(0.0) as isize, (start.min(rh as f32)) as isize);
                    for y in y_top..y_end {
                        // dashes counted down from the old spot, so they carry on the leader line's
                        if dash > 0.0 && (((y_end - 1 - y) as f32 / px_size / dash) as usize) % 2 == 1 {
                            continue;
                        }
                        for dx in r0..r0 + lw {
                            let xx = x + dx;
                            // (never across another label)
                            let (fx, fy) = (xx as f32, y as f32);
                            if taken.iter().any(|t| fx >= t[0] && fx <= t[2] && fy >= t[1] && fy <= t[3]) {
                                continue;
                            }
                            if xx >= 0 && xx < rw as isize && y >= 0 {
                                let d = &mut color[y as usize * rw + xx as usize];
                                for k in 0..3 {
                                    d[k] += (lc[k] - d[k]) * al;
                                }
                            }
                        }
                    }
                }
            }
            taken.push(bx);
        }
        if let Some((bc, ba)) = lab.background {
            let tw = crate::text::label_width_styled(font, &lab.text, dot, lab.style);
            let th = dot * 7.0;
            let pad = dot * 2.0;
            let (x0, x1) = ((tx - tw / 2.0 - pad).floor() as isize, (tx + tw / 2.0 + pad).ceil() as isize);
            let (y0, y1) = ((by - th - pad * 1.2).floor() as isize, (by + pad * 0.9).ceil() as isize);
            let bw = (ss as isize).max(1);
            for y in y0.max(0)..y1.min(rh as isize) {
                for x in x0.max(0)..x1.min(rw as isize) {
                    let edge = x < x0 + bw || x >= x1 - bw || y < y0 + bw || y >= y1 - bw;
                    let d = &mut color[y as usize * rw + x as usize];
                    match (edge, lab.border) {
                        (true, Some(c)) => *d = c,
                        _ => {
                            for k in 0..3 {
                                d[k] += (bc[k] - d[k]) * ba.clamp(0.0, 1.0);
                            }
                        }
                    }
                }
            }
        }
        crate::text::draw_label_styled(font, &lab.text, tx, by, dot, lab.halo.is_some(), lab.style, &mut |x, y, a, halo| {
            if x < 0 || y < 0 || x >= rw as isize || y >= rh as isize {
                return;
            }
            let c = if halo {
                match lab.halo {
                    Some(h) => h,
                    None => return,
                }
            } else {
                lab.color
            };
            let d = &mut color[y as usize * rw + x as usize];
            for k in 0..3 {
                d[k] += (c[k] - d[k]) * a;
            }
        });
    }

    if stopped() {
        return None;
    }
    // downsample
    let mut out = Img::new(w, h, [0.0, 0.0, 0.0, 1.0]);
    let inv = 1.0 / (ss * ss) as f32;
    out.data.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        for x in 0..w {
            let mut s = [0.0f32; 3];
            for sy in 0..ss {
                for sx in 0..ss {
                    let c = color[(y * ss + sy) * rw + x * ss + sx];
                    s[0] += c[0];
                    s[1] += c[1];
                    s[2] += c[2];
                }
            }
            row[x] = [s[0] * inv, s[1] * inv, s[2] * inv, 1.0];
        }
    });
    // distance per output pixel (centre sample), 0 = near side of the scene, 1 = far side
    let r = scene.radius.max(1e-6);
    let mut dist = vec![1.0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let k = depth[(y * ss + ss / 2) * rw + x * ss + ss / 2];
            if !k.is_finite() {
                continue;
            }
            let along = if pr.persp { 1.0 / k.max(1e-9) - (pr.d - r) } else { r - k };
            dist[y * w + x] = (along / (2.0 * r)).clamp(0.0, 1.0);
        }
    }
    // the legend, flat on the picture (kept sharp by depth of field)
    if let Some(spec) = scene.legend.as_ref().filter(|s| s.settings.on_3d) {
        if let Some([x0, y0, x1, y1]) = crate::vector::draw_legend(&mut out, spec) {
            for y in y0..y1 {
                for x in x0..x1 {
                    dist[y * w + x] = -1.0;
                }
            }
        }
    }
    Some((out, dist))
}

/// rayshader render_snapshot vignette: darken towards the corners.
pub fn vignette(img: &mut Img, strength: f32, radius: f32, color: [f32; 3]) {
    let cx = img.w as f32 / 2.0;
    let cy = img.h as f32 / 2.0;
    let rmax = (cx * cx + cy * cy).sqrt();
    let c = lin3(color);
    for y in 0..img.h {
        for x in 0..img.w {
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            let r = (dx * dx + dy * dy).sqrt() / rmax * radius.max(0.1);
            let t = (r.powi(3) * strength).clamp(0.0, 1.0) * 0.85;
            let p = img.get(x, y);
            img.set(x, y, [p[0] + (c[0] - p[0]) * t, p[1] + (c[1] - p[1]) * t, p[2] + (c[2] - p[2]) * t, 1.0]);
        }
    }
}

pub fn to_srgb_bytes(img: &Img) -> Vec<u8> {
    static LUT: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    let lut = LUT.get_or_init(|| (0..4096).map(|i| crate::grid::to_u8(linear_to_srgb(i as f32 / 4095.0))).collect());
    let mut out = vec![255u8; img.w * img.h * 4];
    out.par_chunks_mut(1 << 16).zip(img.data.par_chunks(1 << 14)).for_each(|(o, i)| {
        for (o, p) in o.chunks_exact_mut(4).zip(i) {
            for k in 0..3 {
                o[k] = lut[(p[k].clamp(0.0, 1.0) * 4095.0) as usize];
            }
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mouse_finds_the_ground_with_a_narrow_view() {
        // a narrow view (fov 33.6, as the presets use) puts the camera about 3.5 radii away
        let (g, _) = crate::terrain::sample("kayira", 400, 1);
        let tex = Arc::new(Img::new(g.w, g.h, [0.5, 0.4, 0.3, 1.0]));
        let v = View3D { zscale: 15.069, ..View3D::default() };
        let scene = build_scene(&g, tex, &v, &[], None, None, 300);
        for fov in [33.6f32, 10.0, 50.0, 0.0] {
            let cam = Camera { theta: 90.4, phi: 31.8, zoom: 0.669, fov, pan: [0.0, 0.0] };
            let hit = pick_ground(&scene, &cam, 800, 600, 400.0, 300.0, &g, v.zscale);
            assert!(hit.is_some(), "no ground under the middle of the view at fov {fov}");
        }
    }

    /// Every kind of see-through thing at once, over hilly land with a lake.
    fn misty_lake() -> (Grid, Arc<Img>, View3D, Vec<CloudLayer>) {
        let g = Grid { w: 120, h: 90, data: (0..120 * 90).map(|i| 60.0 + ((i % 120) as f32 * 0.07).sin() * 50.0 + ((i / 120) as f32 * 0.09).cos() * 40.0).collect() };
        let tex = Arc::new(Img::new(g.w, g.h, [0.3, 0.4, 0.2, 1.0]));
        let mut v = View3D { zscale: 6.0, water: true, waterdepth: 50.0, water_shader: true, water_sky: 0.8, water_cloud_refl: true, ..View3D::default() };
        v.mist.on = true;
        v.haze.on = true;
        let cloud = |k: usize| {
            let mut i = Img::new(40, 30, [0.9, 0.9, 0.95, 0.0]);
            i.data.iter_mut().enumerate().for_each(|(n, p)| p[3] = 0.06 * ((n % 40 + k) as f32 * 0.2).sin().max(0.0));
            CloudLayer { altitude: 220.0 + k as f32, img: Arc::new(i) }
        };
        (g, tex, v, (0..24).map(cloud).collect())
    }

    #[test]
    fn the_light_scene_looks_like_the_full_one() {
        let (g, tex, v, clouds) = misty_lake();
        let full = build_scene(&g, tex.clone(), &v, &clouds, None, None, 700);
        let light = build_light_scene(&g, tex, &v, &clouds, None);
        assert!(light.transparent.len() < full.transparent.len() && light.refl.len() < full.refl.len());
        let cam = Camera::default();
        let (a, b) = (render(&full, &cam, 300, 200, 1), render(&light, &cam, 300, 200, 1));
        let off: f32 = a.data.iter().zip(&b.data).map(|(p, q)| (0..3).map(|k| (srgb_enc(p[k]) - srgb_enc(q[k])).abs()).sum::<f32>() / 3.0).sum::<f32>() / a.data.len() as f32;
        assert!(off < 0.012, "{off}");
    }

    #[test]
    fn a_stopped_picture_is_given_up() {
        let (g, tex, v, clouds) = misty_lake();
        let scene = build_light_scene(&g, tex, &v, &clouds, None);
        let go = |stop: bool| render_unless(&scene, &Camera::default(), 80, 60, 1, 1.0, &AtomicBool::new(stop));
        assert!(go(true).is_none() && go(false).is_some());
    }

    #[test]
    fn a_row_span_never_misses_a_pixel() {
        // (corners from a simple number sequence)
        let mut n = 7u32;
        let mut next = || {
            n = n.wrapping_mul(1103515245).wrapping_add(12345);
            (n >> 16) as f32 / 65536.0 * 260.0 - 30.0
        };
        for _ in 0..400 {
            let [a, b, c] = [0; 3].map(|_| P { x: next(), y: next(), key: 0.0, winv: 1.0, ok: true });
            let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
            if area.abs() < 1e-3 {
                continue;
            }
            let inv = 1.0 / area;
            for y in 0..200 {
                let fy = y as f32 + 0.5;
                let (x0, x1) = span(a, b, c, inv, fy, 0, 199);
                for x in 0..200 {
                    let fx = x as f32 + 0.5;
                    let w0 = ((b.x - fx) * (c.y - fy) - (b.y - fy) * (c.x - fx)) * inv;
                    let w1 = ((c.x - fx) * (a.y - fy) - (c.y - fy) * (a.x - fx)) * inv;
                    let inside = w0 >= -1e-5 && w1 >= -1e-5 && 1.0 - w0 - w1 >= -1e-5;
                    assert!(!inside || (x0..=x1).contains(&x), "pixel {x}, {y} of {:?}", [(a.x, a.y), (b.x, b.y), (c.x, c.y)]);
                }
            }
        }
    }

    fn crowded_labels(line_width: f32, dashed: bool, bold: bool) -> Img {
        let (g, _) = crate::terrain::sample("kayira", 200, 1);
        let tex = Arc::new(Img::new(g.w, g.h, [0.5, 0.45, 0.35, 1.0]));
        let mut v = View3D { zscale: 15.0, ..View3D::default() };
        let label = |text: &str| FloatLabel {
            text: text.into(),
            height: 300.0,
            relative: true,
            line_color: "red".into(),
            line_width,
            line_alpha: 1.0,
            dashed,
            text_color: "black".into(),
            text_size: 1.0,
            font: "Arial".into(),
            bold,
            italic: false,
            halo: Some("white".into()),
            background: None,
            avoid_overlap: true,
        };
        let (cx, cy) = (g.w as f32 / 2.0, g.h as f32 / 2.0);
        v.markers = Arc::new(vec![
            Marker3D { x: cx, y: cy, point: None, label: Some(label("Near summit")) },
            Marker3D { x: cx + 14.0, y: cy + 1.0, point: None, label: Some(label("Second peak")) },
        ]);
        let scene = build_scene(&g, tex, &v, &[], None, None, 300);
        render(&scene, &Camera { zoom: 0.45, ..Camera::default() }, 600, 400, 1)
    }

    /// pure red pixels (the leader lines) in each row
    fn red_rows(img: &Img) -> Vec<usize> {
        (0..img.h).map(|y| (0..img.w).filter(|&x| { let p = img.get(x, y); p[0] > 0.6 && p[1] < 0.15 && p[2] < 0.15 }).count()).collect()
    }

    #[test]
    fn raised_label_line_matches_the_leader_line() {
        // a thick leader line stays thick where it is carried up to a raised label
        let thick = red_rows(&crowded_labels(4.0, false, false));
        let thin = red_rows(&crowded_labels(1.0, false, false));
        let widest = |r: &[usize]| r.iter().copied().max().unwrap_or(0);
        assert!(widest(&thick) >= 3, "thick lines should be about 4 px wide, got {}", widest(&thick));
        // rows with any red at all: the raised part adds rows above the plain leader lines
        let rows = |r: &[usize]| r.iter().filter(|&&n| n > 0).count();
        assert!(rows(&thick) > 0 && rows(&thin) > 0);
        // dashed: some rows along the line are left out
        let dashed = red_rows(&crowded_labels(4.0, true, false));
        assert!(rows(&dashed) < rows(&thick), "dashed lines should have gaps");
        // no leader line: no raised line either
        let none = red_rows(&crowded_labels(0.0, false, false));
        assert_eq!(rows(&none), 0);
    }

    #[test]
    #[ignore]
    fn write_label_sample() {
        // cargo test write_label_sample -- --ignored: target/labels_*.png to look at
        for (name, w, d, b) in [("thick", 4.0, false, false), ("dashed_bold", 3.0, true, true)] {
            let img = crowded_labels(w, d, b);
            crate::export::save_png(&img, std::path::Path::new(&format!("target/labels_{name}.png"))).unwrap();
        }
    }
}
