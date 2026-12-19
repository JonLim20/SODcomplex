//! The browser version: start-up, downloads and the file chooser.
#![cfg(target_arch = "wasm32")]

use eframe::egui;
use std::sync::OnceLock;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

static CTX: OnceLock<egui::Context> = OnceLock::new();

/// Ask for a new frame from outside egui (e.g. when the browser hands over a file).
pub fn repaint() {
    if let Some(c) = CTX.get() {
        c.request_repaint();
    }
}

/// Start the program in the page's `<canvas id="sodcomplex_canvas">`.
pub fn start() {
    eframe::WebLogger::init(log::LevelFilter::Warn).ok();
    console_panic_messages();
    #[cfg(target_feature = "atomics")]
    {
        // not isolated yet: the page is about to reload, or to go to the single-threaded build
        let isolated = js_sys::Reflect::get(&js_sys::global(), &"crossOriginIsolated".into()).map(|v| v.is_truthy()).unwrap_or(false);
        if !isolated {
            return;
        }
        crate::threads::init();
    }
    wasm_bindgen_futures::spawn_local(async {
        let document = web_sys::window().expect("no window").document().expect("no document");
        let canvas = document
            .get_element_by_id("sodcomplex_canvas")
            .expect("the page has no sodcomplex_canvas")
            .dyn_into::<web_sys::HtmlCanvasElement>()
            .expect("sodcomplex_canvas is not a canvas");
        let r = eframe::WebRunner::new()
            .start(
                canvas,
                eframe::WebOptions::default(),
                Box::new(|cc| {
                    let _ = CTX.set(cc.egui_ctx.clone());
                    Ok(Box::new(crate::app::JApp::new(cc, None, Vec::new(), None)))
                }),
            )
            .await;
        if let Some(el) = document.get_element_by_id("loading") {
            match r {
                Ok(()) => el.remove(),
                Err(e) => el.set_inner_html(&format!("<p>SODcomplex could not start in this browser: {e:?}</p>")),
            }
        }
    });
}

/// Show a crash in the page as well as in the console, so people can report it.
fn console_panic_messages() {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        prev(info);
        if let Some(el) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.get_element_by_id("crash")) {
            el.set_text_content(Some(&format!("SODcomplex stopped with an error. Reload the page to start again.\n\n{info}")));
            let _ = el.set_attribute("style", "display:block");
        }
    }));
}

/// Hand bytes to the browser as a download named `name`.
pub fn download(name: &str, bytes: &[u8]) {
    let run = || -> Option<()> {
        let arr = js_sys::Array::new();
        arr.push(&js_sys::Uint8Array::from(bytes));
        let opts = web_sys::BlobPropertyBag::new();
        opts.set_type(mime(name));
        let blob = web_sys::Blob::new_with_u8_array_sequence_and_options(&arr, &opts).ok()?;
        let url = web_sys::Url::create_object_url_with_blob(&blob).ok()?;
        let doc = web_sys::window()?.document()?;
        let a = doc.create_element("a").ok()?.dyn_into::<web_sys::HtmlAnchorElement>().ok()?;
        a.set_href(&url);
        a.set_download(name);
        a.click();
        // let the browser start the download before the link is freed
        let cb = Closure::once_into_js(move || {
            let _ = web_sys::Url::revoke_object_url(&url);
        });
        web_sys::window()?.set_timeout_with_callback_and_timeout_and_arguments_0(cb.unchecked_ref(), 10_000).ok()?;
        Some(())
    };
    if run().is_none() {
        log::error!("could not download {name}");
    }
}

fn mime(name: &str) -> &'static str {
    match name.rsplit('.').next().map(|e| e.to_ascii_lowercase()).as_deref() {
        Some("png") => "image/png",
        Some("gif") => "image/gif",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("svg") => "image/svg+xml",
        Some("mp4") => "video/mp4",
        Some("webm") => "video/webm",
        Some("html") | Some("htm") => "text/html",
        Some("csv") => "text/csv",
        Some("r") | Some("txt") | Some("obj") | Some("mtl") | Some("geojson") => "text/plain",
        _ => "application/octet-stream",
    }
}

/// Open the browser's file chooser; `done` gets each chosen file's name and bytes.
pub fn choose_files(accept: &str, multiple: bool, done: impl FnOnce(Vec<(String, Vec<u8>)>) + 'static) {
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else { return };
    let Ok(input) = doc.create_element("input").map(|e| e.unchecked_into::<web_sys::HtmlInputElement>()) else { return };
    input.set_type("file");
    input.set_multiple(multiple);
    if !accept.is_empty() {
        input.set_accept(accept);
    }
    let inp = input.clone();
    let mut done = Some(done);
    let on_change = Closure::<dyn FnMut()>::new(move || {
        let Some(list) = inp.files() else { return };
        let files: Vec<web_sys::File> = (0..list.length()).filter_map(|i| list.get(i)).collect();
        let Some(done) = done.take() else { return };
        wasm_bindgen_futures::spawn_local(async move {
            let mut got = Vec::new();
            for f in files {
                if let Ok(buf) = wasm_bindgen_futures::JsFuture::from(f.array_buffer()).await {
                    got.push((f.name(), js_sys::Uint8Array::new(&buf).to_vec()));
                }
            }
            done(got);
            repaint();
        });
    });
    input.set_onchange(Some(on_change.as_ref().unchecked_ref()));
    on_change.forget();
    input.click();
}

/// Put "working…" in the tab's title while SODcomplex works (and take it off after).
pub fn show_busy(busy: bool) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static SHOWN: AtomicBool = AtomicBool::new(false);
    if SHOWN.swap(busy, Ordering::Relaxed) != busy {
        if let Some(d) = web_sys::window().and_then(|w| w.document()) {
            d.set_title(if busy { "SODcomplex (working…)" } else { "SODcomplex" });
        }
    }
}

// Saving to a file the person chooses on their computer, and writing it again as it changes
// (Chrome and Edge: the File System Access API). Each chosen file is kept as a handle by number.
#[wasm_bindgen(inline_js = r#"
const handles = new Map();
const queues = new Map();
let next = 1;
export function sod_can_save_picker() { return typeof globalThis.showSaveFilePicker === 'function'; }
export async function sod_save_picker(name) {
  try {
    const h = await globalThis.showSaveFilePicker({ suggestedName: name, types: [{ description: 'GeoJSON points', accept: { 'application/geo+json': ['.geojson'] } }] });
    const id = next++;
    handles.set(id, h);
    return [id, h.name];
  } catch (e) {
    return null;
  }
}
export function sod_write_handle(id, bytes) {
  const h = handles.get(id);
  if (!h) return;
  const copy = bytes.slice();
  const prev = queues.get(id) || Promise.resolve();
  const p = prev.then(async () => {
    const w = await h.createWritable();
    await w.write(copy);
    await w.close();
  }).catch((e) => console.error('SODcomplex: could not save to the chosen file', e));
  queues.set(id, p);
}
"#)]
extern "C" {
    fn sod_can_save_picker() -> bool;
    async fn sod_save_picker(name: &str) -> JsValue;
    fn sod_write_handle(id: u32, bytes: &[u8]);
}

/// Whether this browser can save to a file the person chooses (Chrome, Edge) and keep it updated.
pub fn can_pick_save_file() -> bool {
    sod_can_save_picker()
}

/// Ask where to save (the browser's own Save dialog); `done` gets the chosen file's number and
/// name, or `None` if the person cancelled.
pub fn pick_save_file(suggested: &str, done: impl FnOnce(Option<(u32, String)>) + 'static) {
    let suggested = suggested.to_string();
    wasm_bindgen_futures::spawn_local(async move {
        let v = sod_save_picker(&suggested).await;
        let got = js_sys::Array::try_from(v).ok().and_then(|a| {
            let id = a.get(0).as_f64()? as u32;
            let name = a.get(1).as_string()?;
            Some((id, name))
        });
        done(got);
        repaint();
    });
}

/// Write the whole file chosen with `pick_save_file` again.
pub fn write_chosen_file(id: u32, bytes: &[u8]) {
    sod_write_handle(id, bytes);
}

// "Open it after saving": the saved picture, GIF, video or page is shown over the program,
// with a link to open it in its own tab. (Opening a tab by itself when an export finishes
// would be stopped by the browser's pop-up blocker, since no click started it.)
#[wasm_bindgen(inline_js = r#"
export function sod_show_file(name, mime, bytes) {
  const old = document.getElementById('sod-viewer');
  if (old) old.remove();
  const url = URL.createObjectURL(new Blob([bytes.slice()], { type: mime }));
  const box = document.createElement('div');
  box.id = 'sod-viewer';
  box.style.cssText = 'position:fixed;inset:0;z-index:1000;background:rgba(10,14,20,0.88);display:flex;flex-direction:column;align-items:center;justify-content:center;gap:10px;font:14px system-ui,sans-serif;color:#fff';
  const bar = document.createElement('div');
  bar.style.cssText = 'display:flex;gap:16px;align-items:center';
  const title = document.createElement('span');
  title.textContent = name + ' (also downloaded)';
  const open = document.createElement('a');
  open.href = url; open.target = '_blank'; open.rel = 'noopener'; open.textContent = 'Open in a new tab';
  open.style.cssText = 'color:#8cf';
  const close = document.createElement('button');
  close.textContent = 'Close'; close.style.cssText = 'font:inherit;padding:4px 14px;cursor:pointer';
  bar.append(title, open, close);
  let view;
  const fit = 'max-width:94vw;max-height:84vh;background:#fff;box-shadow:0 4px 30px #000';
  if (mime.startsWith('image/')) { view = document.createElement('img'); view.src = url; view.alt = name; }
  else if (mime.startsWith('video/')) { view = document.createElement('video'); view.src = url; view.controls = true; view.autoplay = true; view.loop = true; view.muted = true; }
  else if (mime === 'text/html') { view = document.createElement('iframe'); view.src = url; view.style.cssText = 'width:94vw;height:84vh;border:0'; }
  if (view) { if (!view.style.cssText) view.style.cssText = fit; box.append(bar, view); } else { box.append(bar); }
  const shut = () => { box.remove(); document.removeEventListener('keydown', esc, true); setTimeout(() => URL.revokeObjectURL(url), 60000); };
  const esc = (e) => { if (e.key === 'Escape') { e.stopPropagation(); shut(); } };
  close.addEventListener('click', shut);
  box.addEventListener('click', (e) => { if (e.target === box) shut(); });
  document.addEventListener('keydown', esc, true);
  document.body.append(box);
}
"#)]
extern "C" {
    fn sod_show_file(name: &str, mime: &str, bytes: &[u8]);
}

static TO_SHOW: std::sync::Mutex<Vec<std::path::PathBuf>> = std::sync::Mutex::new(Vec::new());

/// Show a saved file over the program (from any thread: a worker's request waits for the page).
pub fn show_file(path: &std::path::Path) {
    use crate::threads::PLock;
    if web_sys::window().is_none() {
        TO_SHOW.plock().push(path.to_path_buf());
        return;
    }
    let Ok(bytes) = crate::vfs::read(path) else { return };
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    sod_show_file(&name, mime(&name), &bytes);
}

/// Show the files workers asked to show since the last frame.
pub fn show_waiting_files() {
    use crate::threads::PLock;
    let w = std::mem::take(&mut *TO_SHOW.plock());
    for p in w {
        show_file(&p);
    }
}

// ------------------------------------------------------------------ fetching from the web

#[wasm_bindgen(inline_js = r#"
export async function sod_fetch(url) {
  try {
    const r = await fetch(url, { mode: 'cors', credentials: 'omit' });
    if (!r.ok) return null;
    return new Uint8Array(await r.arrayBuffer());
  } catch (e) {
    return null;
  }
}
"#)]
extern "C" {
    fn sod_fetch(url: &str) -> js_sys::Promise;
}

/// Fetch an address with the browser (None when it fails, or the site refuses the page).
/// Only from the page's main thread.
pub async fn get(url: &str) -> Option<Vec<u8>> {
    let v = wasm_bindgen_futures::JsFuture::from(sod_fetch(url)).await.ok()?;
    if v.is_null() || v.is_undefined() {
        return None;
    }
    let bytes = js_sys::Uint8Array::new(&v).to_vec();
    (!bytes.is_empty()).then_some(bytes)
}

/// Fetch a list of (address, second address, file) into the in-memory files, eight at a time,
/// counting each one finished in `prog.done`; then call `then` (also when cancelled).
pub fn fetch_all(list: Vec<(String, Option<String>, std::path::PathBuf)>, prog: std::sync::Arc<crate::fetch::Progress>, cancel: std::sync::Arc<std::sync::atomic::AtomicBool>, then: impl FnOnce() + 'static) {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::atomic::Ordering;
    let n = list.len().clamp(1, 8);
    let queue = Rc::new(RefCell::new(std::collections::VecDeque::from(list)));
    let left = Rc::new(std::cell::Cell::new(n));
    let then: Rc<RefCell<Option<Box<dyn FnOnce()>>>> = Rc::new(RefCell::new(Some(Box::new(then))));
    for _ in 0..n {
        let (queue, left, then, prog, cancel) = (queue.clone(), left.clone(), then.clone(), prog.clone(), cancel.clone());
        wasm_bindgen_futures::spawn_local(async move {
            loop {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let Some((url, second, path)) = queue.borrow_mut().pop_front() else { break };
                let mut got = get(&url).await;
                if got.is_none() {
                    if let Some(u) = second {
                        got = get(&u).await;
                    }
                }
                if let Some(b) = got {
                    let _ = crate::vfs::write(&path, b);
                }
                prog.done.fetch_add(1, Ordering::Relaxed);
                repaint();
            }
            left.set(left.get() - 1);
            if left.get() == 0 {
                if let Some(f) = then.borrow_mut().take() {
                    f();
                }
                repaint();
            }
        });
    }
}
