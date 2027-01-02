// the shared (release) build opens only its window, no console window behind it
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
// the threaded browser build (nightly): atomic wait/notify for waking workers
#![cfg_attr(all(target_arch = "wasm32", target_feature = "atomics"), feature(stdarch_wasm_atomic_wait))]

mod app;
mod beta;
mod clouds;
mod credits;
mod detail;
mod dialog;
mod export;
mod export_html;
mod fetch;
mod grid;
mod pipeline;
mod raster;
mod hq;
mod layers;
mod liveview;
mod memo;
mod mist;
mod mp4;
mod objects;
mod render3d;
mod scalebar;
mod text;
mod threads;
mod script;
mod shade;
mod strata;
#[cfg(test)]
mod speed;
mod terrain;
mod vector;
mod vfs;
#[cfg(target_arch = "wasm32")]
mod web;

/// The browser version starts here (trunk builds it; see docs/BUILDING.md).
#[cfg(target_arch = "wasm32")]
fn main() {
    // the threaded build also runs this in each worker it starts: only the page starts the app
    if web_sys::window().is_none() {
        return;
    }
    web::start();
}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> eframe::Result<()> {
    use eframe::egui;
    use std::path::PathBuf;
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
