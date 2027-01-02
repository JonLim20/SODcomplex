//! How long the slow steps take, on the sample projects. Not run with the other tests:
//!
//! cargo test --release speed -- --ignored --nocapture
//!
//! With JT_SPEED_KEEP=<folder> each step's result is kept there; with JT_SPEED_CHECK=<folder>
//! the results are compared with the kept ones, to see that a faster step gives the same picture.
//! JT_SPEED_ONLY=benmacdhui times one sample only; JT_SPEED_STEP=clouds only the single steps
//! with that in their name.

use crate::grid::{Grid, Img};
use crate::render3d::{self, Camera, View3D};
use crate::script::{Effect, Interp};
use crate::{clouds, layers, shade};
use std::path::PathBuf;
use std::sync::Arc;

struct Run {
    keep: Option<PathBuf>,
    check: Option<PathBuf>,
    bad: Vec<String>,
}

impl Run {
    /// Time a step (the best of up to three runs, one if it is slow) and keep or check what it made.
    fn step<T>(&mut self, name: &str, f: impl Fn() -> T, flat: impl Fn(&T) -> Vec<f32>) -> T {
        let mut best = f64::INFINITY;
        let mut out = None;
        let start = web_time::Instant::now();
        for _ in 0..3 {
            if out.is_some() && start.elapsed().as_secs_f64() > 0.5 {
                break;
            }
            crate::memo::clear();
            let t = web_time::Instant::now();
            out = Some(f());
            best = best.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        let out = out.unwrap();
        let mut note = String::new();
        let file = format!("{}.f32", name.replace(' ', "_"));
        if let Some(d) = &self.keep {
            let b: Vec<u8> = flat(&out).iter().flat_map(|v| v.to_le_bytes()).collect();
            std::fs::write(d.join(&file), b).unwrap();
        }
        if let Some(d) = &self.check {
            let new = flat(&out);
            let old: Vec<f32> = std::fs::read(d.join(&file)).unwrap_or_default().chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
            if old.len() != new.len() {
                note = "  DIFFERENT SIZE".into();
            } else {
                let differ = old.iter().zip(&new).filter(|(a, b)| a.to_bits() != b.to_bits() && !(a.is_nan() && b.is_nan())).count();
                let most = old.iter().zip(&new).map(|(a, b)| (a - b).abs()).filter(|d| d.is_finite()).fold(0.0f32, f32::max);
                note = if differ == 0 { "  same".into() } else { format!("  {differ} of {} values differ, by at most {most}", new.len()) };
            }
            if note != "  same" {
                self.bad.push(name.into());
            }
        }
        eprintln!("{name:<34}{best:>9.1} ms{note}");
        out
    }
}

/// Whether a step that no other step needs is wanted.
fn wanted(name: &str) -> bool {
    std::env::var("JT_SPEED_STEP").map_or(true, |s| name.contains(&s))
}

fn of_grid(g: &Grid) -> Vec<f32> {
    g.data.clone()
}

fn of_img(i: &Img) -> Vec<f32> {
    i.data.iter().flatten().copied().collect()
}

/// The Red Lake sample with every effect of the 3D view switched on.
pub fn busy_scene() -> (Arc<Grid>, Arc<Img>, View3D, Vec<render3d::CloudLayer>, Camera) {
    let (g, _) = crate::terrain::sample("redlake", 400, 1);
    let (lo, hi) = g.min_max();
    let zs = (hi - lo) / (g.w.max(g.h) as f32 * 0.2);
    let tex = Arc::new(shade::height_shade(&g, &shade::height_palette("default"), None));
    let mut view = View3D { zscale: zs, water: true, waterdepth: lo + (hi - lo) * 0.3, water_shader: true, water_sky: 0.8, water_cloud_refl: true, water_waves: 0.5, water_wind: 0.5, ..View3D::default() };
    view.mist.on = true;
    view.haze.on = true;
    view.strata.on = true;
    let p = clouds::CloudParams { start_altitude: hi * 1.1, end_altitude: hi * 1.4, ..Default::default() };
    let field = clouds::cloud_field(g.w, g.h, &p, 320);
    let sheets = clouds::fill_between(field.layer_images(&p, zs, Some(&g))).into_iter().map(|(altitude, img)| render3d::CloudLayer { altitude, img: Arc::new(img) }).collect();
    (Arc::new(g), tex, view, sheets, Camera::default())
}

#[test]
#[ignore]
fn speed() {
    let dir = |k: &str| std::env::var(k).ok().map(PathBuf::from);
    let mut r = Run { keep: dir("JT_SPEED_KEEP"), check: dir("JT_SPEED_CHECK"), bad: Vec::new() };
    let quiet = |_: &str| {};
    for (key, _, code) in crate::terrain::PRESETS {
        if *key == "kayira_start" || std::env::var("JT_SPEED_ONLY").is_ok_and(|o| o != *key) {
            continue;
        }
        let (g, cell) = crate::terrain::sample(key, 400, 1);
        let parsed = Interp::new(Arc::new(g.clone()), View3D::default(), Camera::default(), &quiet).run(code);
        let terrain = parsed.effects.iter().find_map(|e| if let Effect::UseData { terrain, .. } = e { Some((**terrain).clone()) } else { None }).unwrap();
        let hm = Arc::new(r.step(&format!("{key} filters"), || crate::detail::apply_cell(&g, &terrain, cell), of_grid));
        eprintln!("  {} x {}", hm.w, hm.h);
        let run = || Interp::new(hm.clone(), View3D::default(), Camera::default(), &quiet).run(code);
        let find = |o: &crate::script::Output| {
            o.effects.iter().find_map(|e| if let Effect::Plot3D { texture, hm, view, cam } = e { Some((texture.clone(), hm.clone(), view.clone(), *cam)) } else { None }).unwrap()
        };
        let out = r.step(&format!("{key} whole map"), run, |o| of_img(&find(o).0));
        let (tex, land, view, cam) = find(&out);
        let scene = r.step(&format!("{key} 3D scene"), || render3d::build_scene(&land, tex.clone(), &view, &[], None, None, 700), |s| s.corners());
        r.step(&format!("{key} 3D picture"), || render3d::render(&scene, &cam, 1280, 800, 2), of_img);
        if *key != "benmacdhui" {
            continue;
        }
        let zs = view.zscale;
        if wanted("sun shadows") {
            r.step("sun shadows", || shade::ray_shade(&land, 40.0, 315.0, zs, false, None, None), of_grid);
        }
        if wanted("low sun shadows") {
            r.step("low sun shadows", || shade::ray_shade(&land, 8.0, 100.0, zs, true, None, None), of_grid);
        }
        if wanted("ambient occlusion") {
            r.step("ambient occlusion", || shade::ambient_shade(&land, 24, 30.0, zs), of_grid);
        }
        if wanted("slope shading") {
            r.step("slope shading", || shade::lamb_shade(&land, 40.0, 315.0, zs), of_grid);
        }
        if wanted("sphere shade") {
            r.step("sphere shade", || shade::sphere_shade(&land, 315.0, &shade::builtin_texture("imhof1").unwrap(), 1.0, None), of_img);
        }
        let (lo, hi) = hm.min_max();
        let mut stack = layers::example_stack(lo, hi);
        stack.push(layers::example_forest(lo, hi));
        if wanted("example colour layers") {
            r.step("example colour layers", || { let mut i = shade::constant_shade(&hm, "white", 1.0); layers::apply(&mut i, &hm, &stack, 10.0); i }, of_img);
        }
        if wanted("raised forest") {
            r.step("raised forest", || { let mut g = (*hm).clone(); layers::displace(&mut g, &hm, &stack, 10.0); g }, of_grid);
        }
        let p = clouds::CloudParams { warp: 0.5, wisps: 0.5, ..Default::default() };
        let field = r.step("cloud field", || clouds::cloud_field(land.w, land.h, &p, 320), |f| f.density.iter().flat_map(|g| g.data.clone()).collect());
        if wanted("cloud shadows") {
            r.step("cloud shadows", || field.ground_shadow(&land, &p, 40.0, zs), of_grid);
        }
        if wanted("plain cloud shadows") {
            r.step("plain cloud shadows", || clouds::cloud_shade(&land, &clouds::CloudParams::default(), 40.0, zs), of_grid);
        }
        let sheets = r.step("cloud sheets", || clouds::fill_between(field.layer_images(&p, zs, Some(&land))), |v| v.iter().flat_map(|(_, i)| of_img(i)).collect());
        let sheets: Vec<_> = sheets.into_iter().map(|(altitude, img)| render3d::CloudLayer { altitude, img: Arc::new(img) }).collect();
        let cloudy = render3d::build_scene(&land, tex.clone(), &view, &sheets, None, None, 700);
        if wanted("3D picture with clouds") {
            r.step("3D picture with clouds", || render3d::render(&cloudy, &cam, 1280, 800, 2), of_img);
        }
        let inp = crate::hq::HqInput { hm: land.clone(), tex: tex.clone(), view: view.clone(), clouds: Vec::new(), base_pic: None, cam, cloud_shadow: None };
        let hq = crate::hq::HqSettings { light_direction: 315.0, light_altitude: 40.0, light_size: 0.533, ..Default::default() };
        if wanted("high quality picture") {
            r.step("high quality picture", || crate::hq::render_highquality(&inp, 1280, 800, 2, &hq, &quiet).0, of_img);
        }
    }
    // everything at once: reflecting water, clouds, mist and haze, as the view moves and as it rests
    if wanted("everything on") {
        let (hm, tex, view, sheets, cam) = busy_scene();
        let scene = r.step("everything on, scene", || render3d::build_scene(&hm, tex.clone(), &view, &sheets, None, None, 700), |s| s.corners());
        let small = r.step("everything on, light scene", || render3d::build_light_scene(&hm, tex.clone(), &view, &sheets, None), |s| s.corners());
        r.step("everything on, moving", || render3d::render(&small, &cam, 640, 400, 1), of_img);
        for k in [0.2, 0.4, 0.8] {
            let (w, h) = ((1280.0 * k) as usize, (800.0 * k) as usize);
            r.step(&format!("everything on, moving at {k}"), || render3d::render(&small, &cam, w, h, 1), of_img);
        }
        r.step("everything on, at rest", || render3d::render(&scene, &cam, 1280, 800, 2), of_img);
    }
    assert!(r.bad.is_empty(), "these steps changed: {:?}", r.bad);
}
