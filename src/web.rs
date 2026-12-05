//! The web app's own work, which a browser page does differently from the Windows program
//! (only built for WebAssembly):
//!
//! - downloads over the network with the browser's `fetch` (the Windows program uses curl):
//!   Get data's tiles, GMRT grids, place search and the map's tiles. Tiles are kept in the page's
//!   memory at the same paths as the Windows program's tile cache, so the rest of fetch.rs
//!   (laying the square out, writing the GeoTIFF) runs unchanged;
//! - MP4 films, encoded by the browser's own H.264 encoder (WebCodecs) and wrapped in an MP4 file
//!   by mp4.rs (the Windows program uses R's av package);
//! - waiting without blocking the page (`sleep`), so long work can show its progress.

use crate::fetch::{self, Job, Progress, Source, Square};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;

/// Wait `ms` milliseconds without blocking the page.
pub async fn sleep(ms: i32) {
    let p = js_sys::Promise::new(&mut |resolve, _| {
        if let Some(w) = web_sys::window() {
            let _ = w.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms);
        }
    });
    let _ = JsFuture::from(p).await;
}

/// Fetch an address's bytes (an error for a failed request or a status other than 2xx).
pub async fn fetch_bytes(url: &str) -> Result<Vec<u8>, String> {
    let w = web_sys::window().ok_or("no window")?;
    let opts = web_sys::RequestInit::new();
    opts.set_mode(web_sys::RequestMode::Cors);
    let req = web_sys::Request::new_with_str_and_init(url, &opts).map_err(|e| format!("{e:?}"))?;
    let resp = JsFuture::from(w.fetch_with_request(&req)).await.map_err(|_| "the server couldn't be reached (or doesn't let web pages read it)".to_string())?;
    let resp: web_sys::Response = resp.dyn_into().map_err(|_| "no response")?;
    if !resp.ok() {
        return Err(format!("the server answered {}", resp.status()));
    }
    let buf = JsFuture::from(resp.array_buffer().map_err(|e| format!("{e:?}"))?).await.map_err(|e| format!("{e:?}"))?;
    Ok(js_sys::Uint8Array::new(&buf).to_vec())
}

/// Fetch one tile into the page's tile cache (its address, then its fallback). True when it came.
pub async fn fetch_tile(src: Source, z: u32, x: u32, y: u32) -> bool {
    let path = fetch::tile_path(src, z, x, y);
    if crate::platform::exists(&path) {
        return true;
    }
    let mut got = fetch_bytes(&src.url(z, x, y)).await.ok().filter(|b| !b.is_empty());
    if got.is_none() {
        if let Some(u) = src.fallback_url(z, x, y) {
            got = fetch_bytes(&u).await.ok().filter(|b| !b.is_empty());
        }
    }
    match got {
        Some(b) => crate::platform::write(&path, &b).is_ok(),
        None => false,
    }
}

/// Fetch many tiles, eight at a time, counting them in `prog` as they finish.
async fn fetch_tiles(src: Source, list: Vec<(u32, u32, u32)>, prog: Arc<Progress>, cancel: Arc<AtomicBool>) {
    let list = Arc::new(list);
    let next = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let running = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    for _ in 0..8 {
        let (list, next, running, prog, cancel) = (list.clone(), next.clone(), running.clone(), prog.clone(), cancel.clone());
        running.fetch_add(1, Ordering::SeqCst);
        wasm_bindgen_futures::spawn_local(async move {
            loop {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let i = next.fetch_add(1, Ordering::SeqCst);
                let Some(&(z, x, y)) = list.get(i) else { break };
                fetch_tile(src, z, x, y).await;
                prog.done.fetch_add(1, Ordering::Relaxed);
                crate::platform::repaint();
            }
            running.fetch_sub(1, Ordering::SeqCst);
        });
    }
    while running.load(Ordering::SeqCst) > 0 {
        sleep(40).await;
    }
}

/// Get data in the web app: fetch what the job needs over the network, then lay it out and save
/// it with the same code as the Windows program (fetch::run), and report the result.
pub fn start_job(job: Job, prog: Arc<Progress>, cancel: Arc<AtomicBool>, done: impl FnOnce(Result<std::path::PathBuf, String>) + 'static) {
    wasm_bindgen_futures::spawn_local(async move {
        let fetched = match &job {
            Job::Elevation { sq, src: Source::Gmrt, .. } => fetch_gmrt(sq, &prog).await,
            Job::Elevation { sq, .. } => {
                let (z, list) = fetch::elevation_tiles(sq);
                *prog.stage.lock().unwrap() = format!("Fetching elevation tiles (zoom {z})");
                prog.total.store(list.len(), Ordering::Relaxed);
                fetch_tiles(Source::Terrarium, list, prog.clone(), cancel.clone()).await;
                Ok(())
            }
            Job::Imagery { sq, src, .. } => {
                let (z, list) = fetch::imagery_tiles(sq, *src);
                *prog.stage.lock().unwrap() = format!("Fetching {} tiles (zoom {z})", src.about().0);
                prog.total.store(list.len(), Ordering::Relaxed);
                fetch_tiles(*src, list, prog.clone(), cancel.clone()).await;
                Ok(())
            }
        };
        // a frame for the window to show "Laying out…" before the page is busy with it
        sleep(30).await;
        let r = fetched.and_then(|_| fetch::run(&job, &prog, &cancel));
        done(r);
        crate::platform::repaint();
    });
}

/// GMRT: the whole square's grid in one request, kept where fetch::fetch_gmrt reads it.
async fn fetch_gmrt(sq: &Square, prog: &Progress) -> Result<(), String> {
    prog.total.store(2, Ordering::Relaxed);
    *prog.stage.lock().unwrap() = format!("Fetching GMRT for {:.0} km (large squares take a minute)", sq.km);
    let bytes = fetch_bytes(&fetch::gmrt_url(sq))
        .await
        .map_err(|e| format!("GMRT couldn't be fetched ({e}). Try again, or use the 30 m source."))?;
    crate::platform::write(fetch::gmrt_temp_path(sq), &bytes)?;
    prog.done.store(1, Ordering::Relaxed);
    Ok(())
}

/// Look a place up by name (or "lat, lon"), as fetch::find_place does.
pub async fn find_place(q: String) -> Result<Vec<(String, f64, f64)>, String> {
    match fetch::place_query(&q) {
        Ok(coords) => Ok(coords),
        Err(url) => {
            let bytes = fetch_bytes(&url)
                .await
                .map_err(|_| "The place search couldn't be reached. Type a latitude and longitude instead (e.g. -15.744, 29.199).".to_string())?;
            Ok(crate::vector::place_results(&String::from_utf8_lossy(&bytes)))
        }
    }
}

// ------------------------------------------------------------------ MP4 films

#[wasm_bindgen(inline_js = r#"
export function sod_mp4_open(w, h, fps) {
  if (typeof VideoEncoder === 'undefined') {
    throw new Error("this browser has no video encoder (WebCodecs). Use a recent Chrome, Edge, Firefox or Safari, or save the film as a GIF or PNG frames");
  }
  const st = { chunks: [], desc: null, err: null, enc: null, cfg: null, w, h, fps, n: 0 };
  st.enc = new VideoEncoder({
    output: (chunk, meta) => {
      const b = new Uint8Array(chunk.byteLength);
      chunk.copyTo(b);
      st.chunks.push({ data: b, key: chunk.type === 'key' });
      if (meta && meta.decoderConfig && meta.decoderConfig.description && !st.desc) {
        const d = meta.decoderConfig.description;
        st.desc = d instanceof ArrayBuffer ? new Uint8Array(d.slice(0)) : new Uint8Array(d.buffer.slice(d.byteOffset, d.byteOffset + d.byteLength));
      }
    },
    error: (e) => { st.err = e; },
  });
  return st;
}

export async function sod_mp4_configure(st) {
  const bitrate = Math.round(Math.min(40e6, Math.max(2e6, st.w * st.h * st.fps * 0.12)));
  for (const codec of ['avc1.640034', 'avc1.640033', 'avc1.64002A', 'avc1.640028', 'avc1.4D4033', 'avc1.42E033', 'avc1.42E01F']) {
    const cfg = { codec, width: st.w, height: st.h, bitrate, framerate: st.fps, avc: { format: 'avc' } };
    try {
      const s = await VideoEncoder.isConfigSupported(cfg);
      if (s.supported) { st.enc.configure(cfg); st.cfg = cfg; return; }
    } catch (e) {}
  }
  throw new Error("the browser can't encode an H.264 video of " + st.w + " x " + st.h + " pixels; try a smaller picture, or save as GIF or PNG frames");
}

export function sod_mp4_frame(st, rgba) {
  if (st.err) throw st.err;
  const us = 1e6 / st.fps;
  const f = new VideoFrame(rgba, { format: 'RGBA', codedWidth: st.w, codedHeight: st.h, timestamp: Math.round(st.n * us), duration: Math.round(us) });
  st.enc.encode(f, { keyFrame: st.n % Math.max(1, Math.round(st.fps * 2)) === 0 });
  f.close();
  st.n += 1;
  return st.enc.encodeQueueSize;
}

export async function sod_mp4_close(st) {
  await st.enc.flush();
  st.enc.close();
  if (st.err) throw st.err;
  if (!st.desc) throw new Error("the video encoder gave no stream description");
  const sizes = new Uint32Array(st.chunks.length);
  const keys = new Uint8Array(st.chunks.length);
  let total = 0;
  st.chunks.forEach((c, i) => { sizes[i] = c.data.length; keys[i] = c.key ? 1 : 0; total += c.data.length; });
  const data = new Uint8Array(total);
  let o = 0;
  for (const c of st.chunks) { data.set(c.data, o); o += c.data.length; }
  return [st.desc, sizes, keys, data];
}
"#)]
extern "C" {
    #[wasm_bindgen(catch)]
    fn sod_mp4_open(w: u32, h: u32, fps: f64) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch)]
    async fn sod_mp4_configure(st: &JsValue) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch)]
    fn sod_mp4_frame(st: &JsValue, rgba: &[u8]) -> Result<u32, JsValue>;
    #[wasm_bindgen(catch)]
    async fn sod_mp4_close(st: &JsValue) -> Result<JsValue, JsValue>;
}

fn js_err(e: JsValue) -> String {
    e.dyn_ref::<js_sys::Error>().map(|e| String::from(e.message())).or_else(|| e.as_string()).unwrap_or_else(|| format!("{e:?}"))
}

/// An MP4 film being made by the browser's video encoder.
pub struct Mp4Film {
    st: JsValue,
    w: usize,
    h: usize,
    fps: f32,
}

impl Mp4Film {
    /// Start a film `w` x `h` (even sizes) at `fps`.
    pub async fn start(w: usize, h: usize, fps: f32) -> Result<Mp4Film, String> {
        let st = sod_mp4_open(w as u32, h as u32, fps as f64).map_err(js_err)?;
        sod_mp4_configure(&st).await.map_err(js_err)?;
        Ok(Mp4Film { st, w, h, fps })
    }

    /// Add one frame (RGBA, 8 bits a channel); waits while the encoder catches up.
    pub async fn frame(&mut self, rgba: &[u8]) -> Result<(), String> {
        if rgba.len() != self.w * self.h * 4 {
            return Err("a frame of the wrong size".into());
        }
        let mut queued = sod_mp4_frame(&self.st, rgba).map_err(js_err)?;
        while queued > 4 {
            sleep(5).await;
            queued = js_sys::Reflect::get(&js_sys::Reflect::get(&self.st, &"enc".into()).unwrap_or(JsValue::NULL), &"encodeQueueSize".into())
                .ok()
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0) as u32;
        }
        Ok(())
    }

    /// Finish: the MP4 file's bytes.
    pub async fn finish(self) -> Result<Vec<u8>, String> {
        let out = sod_mp4_close(&self.st).await.map_err(js_err)?;
        let a: js_sys::Array = out.dyn_into().map_err(|_| "no video")?;
        let desc = js_sys::Uint8Array::new(&a.get(0)).to_vec();
        let sizes = js_sys::Uint32Array::new(&a.get(1)).to_vec();
        let keys = js_sys::Uint8Array::new(&a.get(2)).to_vec();
        let data = js_sys::Uint8Array::new(&a.get(3)).to_vec();
        let mut samples = Vec::with_capacity(sizes.len());
        let mut o = 0usize;
        for (s, k) in sizes.iter().zip(&keys) {
            let s = *s as usize;
            samples.push((&data[o..o + s], *k != 0));
            o += s;
        }
        crate::mp4::mux_avc(self.w as u32, self.h as u32, self.fps, &desc, &samples)
    }
}

/// Save a film's frames as an MP4 download: `next(i)` makes frame i (RGBA bytes, w x h), with a
/// pause between frames so the page stays responsive and shows the progress; `done` gets the
/// outcome.
pub fn make_mp4(
    frames: usize,
    w: usize,
    h: usize,
    fps: f32,
    name: String,
    mut next: impl FnMut(usize) -> Result<Vec<u8>, String> + 'static,
    done: impl FnOnce(Result<(), String>) + 'static,
) {
    wasm_bindgen_futures::spawn_local(async move {
        let r = async {
            let mut film = Mp4Film::start(w, h, fps).await?;
            for i in 0..frames {
                let rgba = next(i)?;
                film.frame(&rgba).await?;
                crate::platform::repaint();
                sleep(0).await;
            }
            let bytes = film.finish().await?;
            crate::platform::write(Path::new(&format!("{}{}", crate::platform::DOWNLOAD, name)), &bytes)
        }
        .await;
        done(r);
        crate::platform::repaint();
    });
}

/// Run `step(i)` for i in 0..n with a pause between steps (so the page stays responsive and shows
/// progress), then `done`.
pub fn run_steps(n: usize, mut step: impl FnMut(usize) -> Result<(), String> + 'static, done: impl FnOnce(Result<(), String>) + 'static) {
    wasm_bindgen_futures::spawn_local(async move {
        let mut r = Ok(());
        for i in 0..n {
            if let Err(e) = step(i) {
                r = Err(e);
                break;
            }
            crate::platform::repaint();
            sleep(0).await;
        }
        done(r);
        crate::platform::repaint();
    });
}
