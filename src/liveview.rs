//! Keeping the 3D view quick to move on any computer, also one with few cores and no graphics
//! card (everything is drawn by the processor).
//!
//! - While the view moves, the light scene (`render3d::build_light_scene`) is drawn at a size the
//!   computer keeps up with: the size follows how long the last pictures took.
//! - Once it rests, the full scene is drawn on a background thread, so the program never stops to
//!   wait for it: first without edge smoothing when that is a good deal quicker, then as it should
//!   be. Moving again drops a picture that isn't finished.

use crate::grid::Img;
use crate::pipeline::Worker;
use crate::render3d::{self, Camera, Scene};
use eframe::egui;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use web_time::Instant;

/// How long one picture may take while the view moves.
const SMOOTH_MS: f32 = 34.0;
/// The sizes the moving picture can have, as shares of the view's width and height.
const SIZES: [f32; 8] = [0.2, 0.25, 0.32, 0.4, 0.5, 0.64, 0.8, 1.0];
/// A full picture that takes longer than this shows a rough one first.
const SLOW_MS: f32 = 400.0;

/// The size to use after a moving picture at `SIZES[now]` took `ms`.
fn next_size(now: usize, ms: f32) -> usize {
    // (about in step with the number of pixels)
    let would = |i: usize| ms * (SIZES[i] / SIZES[now]).powi(2);
    if ms > SMOOTH_MS * 1.3 {
        (0..now).rev().find(|&i| would(i) <= SMOOTH_MS).unwrap_or(0)
    } else if now + 1 < SIZES.len() && would(now + 1) < SMOOTH_MS * 0.9 {
        now + 1
    } else {
        now
    }
}

/// How sharp a picture is.
#[derive(Clone, Copy, PartialEq, PartialOrd, Debug)]
enum Sharp {
    /// the light scene, for while the view moves
    Moving,
    /// the full scene without edge smoothing
    Rough,
    Full,
}

/// What a picture shows: the camera, the size in pixels, the edge smoothing, and what else it
/// depends on.
type Shows<K> = (Camera, [usize; 2], usize, K);

/// What is done to a picture after it is drawn: (the picture, its depths, whether it is the one
/// at rest).
pub type Finish = Arc<dyn Fn(Img, &[f32], bool) -> Img + Send + Sync>;

struct Job {
    id: u64,
    scene: Arc<Scene>,
    cam: Camera,
    size: [usize; 2],
    ss: usize,
    finish: Option<Finish>,
    stop: Arc<AtomicBool>,
}

/// JT_TRACE=1: how long each picture took, on the console.
fn trace(s: &str) {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *ON.get_or_init(|| std::env::var("JT_TRACE").is_ok()) {
        eprintln!("{s}");
    }
}

/// JT_TRACE=1: says when one pass of the window's own work took long enough to be felt.
pub struct Watch(Instant);

impl Watch {
    pub fn new() -> Self {
        Watch(Instant::now())
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let ms = self.0.elapsed().as_millis();
        if ms > 15 {
            trace(&format!("window: {ms} ms"));
        }
    }
}

fn picture(img: &Img) -> egui::ColorImage {
    egui::ColorImage::from_rgba_unmultiplied([img.w, img.h], &render3d::to_srgb_bytes(img))
}

/// A view of the 3D scene that is redrawn as needed.
pub struct LiveView<K: PartialEq + Clone> {
    name: &'static str,
    worker: Worker<Job, (u64, Option<(egui::ColorImage, f32)>)>,
    pub tex: Option<egui::TextureHandle>,
    shown: Option<(Shows<K>, Sharp)>,
    /// the picture being drawn in the background: what it will show, its number, and the flag that
    /// stops it
    asked: Option<(Shows<K>, Sharp, u64, Arc<AtomicBool>)>,
    asks: u64,
    moved: Option<Instant>,
    size: usize,
    /// how long the last picture took while moving, and at rest (ms)
    pub moving_ms: f32,
    pub still_ms: f32,
}

impl<K: PartialEq + Clone> LiveView<K> {
    pub fn new(name: &'static str, ctx: egui::Context) -> Self {
        let worker = Worker::new(ctx, |j: Job, _: &dyn Fn(&str)| {
            let t = Instant::now();
            let made = render3d::render_unless(&j.scene, &j.cam, j.size[0], j.size[1], j.ss, 1.0, &j.stop).map(|(img, depth)| {
                picture(&match &j.finish {
                    Some(f) => f(img, &depth, true),
                    None => img,
                })
            });
            (j.id, made.map(|p| (p, t.elapsed().as_secs_f32() * 1000.0)))
        });
        LiveView { name, worker, tex: None, shown: None, asked: None, asks: 0, moved: None, size: 4, moving_ms: 0.0, still_ms: 0.0 }
    }

    /// The size of the view in pixels, once it has been drawn.
    pub fn pixels(&self) -> Option<[usize; 2]> {
        self.shown.as_ref().map(|s| s.0 .1)
    }

    /// Whether the picture at rest is showing, with nothing left to draw.
    pub fn done(&self) -> bool {
        self.asked.is_none() && self.shown.as_ref().is_some_and(|s| s.1 == Sharp::Full)
    }

    fn put(&mut self, ctx: &egui::Context, img: egui::ColorImage) {
        match &mut self.tex {
            Some(t) => t.set(img, egui::TextureOptions::LINEAR),
            None => self.tex = Some(ctx.load_texture(self.name, img, egui::TextureOptions::LINEAR)),
        }
    }

    fn stop(&mut self) {
        if let Some(a) = self.asked.take() {
            a.3.store(true, Ordering::Relaxed);
        }
    }

    /// Bring the picture up to date. `key` stands for everything it depends on besides the camera,
    /// the size and the edge smoothing `ss`; `moving` says the person is moving the view now; `full`
    /// is the full scene, when it is ready.
    #[allow(clippy::too_many_arguments)]
    pub fn update(&mut self, ctx: &egui::Context, cam: Camera, size: [usize; 2], ss: usize, key: K, moving: bool, full: Option<&Arc<Scene>>, light: &Scene, finish: Option<Finish>) {
        let want: Shows<K> = (cam, size, ss, key);
        // a picture finished in the background
        while let Some(r) = self.worker.try_recv() {
            if let (Some((img, ms)), Some((shows, sharp, ..))) = (r.1, self.asked.take_if(|a| a.2 == r.0)) {
                if sharp == Sharp::Full {
                    self.still_ms = ms;
                }
                trace(&format!("{}: {sharp:?} {:?} in {ms:.0} ms", self.name, img.size));
                self.put(ctx, img);
                self.shown = Some((shows, sharp));
            }
        }
        if self.asked.as_ref().is_some_and(|a| a.0 != want) {
            self.stop();
        }
        let now_shown = self.shown.as_ref().filter(|s| s.0 == want).map(|s| s.1);
        // the light picture: while moving, when the camera was moved some other way, and after a
        // change whose full picture takes a while
        let other_view = self.shown.as_ref().map_or(true, |s| s.0 .0 != cam || s.0 .1 != size);
        if now_shown.is_none() && (moving || other_view || self.still_ms > 150.0) {
            let k = SIZES[self.size];
            let [w, h] = size.map(|n| ((n as f32 * k) as usize).max(8));
            let t = Instant::now();
            let img = crate::threads::blocking(|| {
                let (img, depth) = render3d::render_unless(light, &cam, w, h, 1, k, &AtomicBool::new(false)).expect("nobody stops it");
                picture(&match &finish {
                    Some(f) => f(img, &depth, false),
                    None => img,
                })
            });
            self.moving_ms = t.elapsed().as_secs_f32() * 1000.0;
            trace(&format!("{}: moving, {w} x {h} in {:.0} ms", self.name, self.moving_ms));
            self.size = next_size(self.size, self.moving_ms);
            self.put(ctx, img);
            self.shown = Some((want, Sharp::Moving));
            self.moved = Some(Instant::now());
            self.stop();
            ctx.request_repaint_after(Duration::from_millis(60));
            return;
        }
        if moving {
            // held still with the button down: the sharp picture can wait for a moment too
            self.moved.get_or_insert_with(Instant::now);
        }
        if now_shown == Some(Sharp::Full) {
            return;
        }
        if self.asked.is_some() {
            // (worker threads in the browser can't wake the page)
            ctx.request_repaint_after(Duration::from_millis(30));
            return;
        }
        let Some(full) = full else {
            ctx.request_repaint_after(Duration::from_millis(30));
            return;
        };
        // rested long enough? Without background threads the page waits for the picture, so there
        // it takes a longer pause, and a longer one still for the slow full picture.
        let rough_first = ss > 1 && now_shown != Some(Sharp::Rough) && (self.still_ms > SLOW_MS || !crate::threads::THREADED);
        let pause = Duration::from_millis(match (crate::threads::THREADED, rough_first) {
            (true, _) if moving => 200,
            (true, _) => 70,
            (false, true) => 300,
            (false, false) => 1200,
        });
        let rested = self.moved.map_or(pause, |m| m.elapsed());
        if rested < pause {
            ctx.request_repaint_after(pause - rested);
            return;
        }
        let sharp = if rough_first { Sharp::Rough } else { Sharp::Full };
        let stop = Arc::new(AtomicBool::new(false));
        self.asks += 1;
        self.worker.submit(Job { id: self.asks, scene: full.clone(), cam, size, ss: if rough_first { 1 } else { ss }, finish, stop: stop.clone() });
        self.asked = Some((want, sharp, self.asks, stop));
        ctx.request_repaint_after(Duration::from_millis(30));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A computer that takes `ms` for a whole picture of the moving view.
    fn settle(ms: f32) -> f32 {
        let mut i = 4;
        for _ in 0..20 {
            i = next_size(i, ms * SIZES[i].powi(2));
        }
        // it must not keep switching between two sizes
        assert_eq!(i, next_size(i, ms * SIZES[i].powi(2)));
        SIZES[i]
    }

    #[test]
    fn the_moving_picture_suits_the_computer() {
        assert_eq!(settle(10.0), 1.0);
        assert_eq!(settle(5000.0), 0.2);
        for ms in [40.0, 80.0, 150.0, 300.0, 700.0] {
            let s = settle(ms);
            assert!(ms * s * s <= SMOOTH_MS * 1.3, "{ms} ms: {s}");
            assert!(s == 1.0 || ms * s * s > SMOOTH_MS * 0.4, "{ms} ms: {s}");
        }
    }
}
