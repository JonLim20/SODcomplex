// the shared (release) build opens only its window, no console window behind it
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod beta;
mod clouds;
mod detail;
mod export;
mod export_html;
mod fetch;
mod grid;
mod pipeline;
mod raster;
mod hq;
mod layers;
mod mp4;
mod objects;
mod platform;
mod render3d;
mod scalebar;
mod text;
mod script;
mod shade;
mod terrain;
mod vector;
#[cfg(target_arch = "wasm32")]
mod web;

#[cfg(not(target_arch = "wasm32"))]
use eframe::egui;
#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;

/// The web app: started by the page (web/index.html) once the program has loaded, drawing into
/// its canvas with id "sodcomplex".
#[cfg(target_arch = "wasm32")]
fn main() {
    use wasm_bindgen::JsCast;
    wasm_bindgen_futures::spawn_local(async {
        let doc = web_sys::window().and_then(|w| w.document()).expect("no page");
        let canvas = doc
            .get_element_by_id("sodcomplex")
            .expect("the page has no canvas with id sodcomplex")
            .dyn_into::<web_sys::HtmlCanvasElement>()
            .expect("sodcomplex is not a canvas");
        let started = eframe::WebRunner::new()
            .start(canvas, eframe::WebOptions::default(), Box::new(|cc| Ok(Box::new(app::JApp::new(cc, None, Vec::new(), None)))))
            .await;
        // take the "Loading" note away, or say what went wrong
        if let Some(note) = doc.get_element_by_id("loading") {
            match started {
                Ok(()) => note.remove(),
                Err(e) => note.set_inner_html(&format!("SODcomplex could not start in this browser: {e:?}")),
            }
        }
    });
}

/// The Windows program.
#[cfg(not(target_arch = "wasm32"))]
fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let mut screenshot: Option<PathBuf> = None;
    let mut open: Vec<PathBuf> = Vec::new();
    let mut script: Option<PathBuf> = None;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--screenshot" if i + 1 < args.len() => {
                screenshot = Some(PathBuf::from(&args[i + 1]));
                i += 1;
            }
            "--script" if i + 1 < args.len() => {
                script = Some(PathBuf::from(&args[i + 1]));
                i += 1;
            }
            a if !a.starts_with("--") => open.push(PathBuf::from(a)),
            _ => {}
        }
        i += 1;
    }

    let mut vp = egui::ViewportBuilder::default()
        .with_title("SODcomplex")
        .with_icon(app::logo_icon())
        .with_inner_size([1440.0, 900.0])
        .with_min_inner_size([900.0, 600.0]);
    if screenshot.is_some() {
        vp = vp.with_active(false);
        #[cfg(target_os = "windows")]
        {
            vp = vp.with_window_level(egui::WindowLevel::AlwaysOnBottom);
        }
    }
    #[allow(unused_mut)]
    let mut options = eframe::NativeOptions { viewport: vp, ..Default::default() };
    #[cfg(target_os = "macos")]
    if screenshot.is_some() {
        options.event_loop_builder = Some(Box::new(|b| {
            use eframe::winit::platform::macos::EventLoopBuilderExtMacOS;
            b.with_activate_ignoring_other_apps(false);
        }));
    }
    if std::env::var("JT_TRACE").is_ok() {
        eprintln!("starting window");
    }
    eframe::run_native(
        "SODcomplex",
        options,
        Box::new(move |cc| Ok(Box::new(app::JApp::new(cc, screenshot, open, script)))),
    )
}
