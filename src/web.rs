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
        // every file kept in this browser (downloads, opened files, the autosave) is loaded
        // before the program starts, so saved projects find them
        crate::vfs::load_kept().await;
        restore_save_folder().await;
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

/// Run `f` on the page after `ms` milliseconds.
pub fn after(ms: i32, f: fn()) {
    let cb = Closure::once_into_js(f);
    if let Some(w) = web_sys::window() {
        let _ = w.set_timeout_with_callback_and_timeout_and_arguments_0(cb.unchecked_ref(), ms);
    }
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

/// Fetch a list of (address, second address, file) into the kept files (skipping ones kept from before), eight at a time,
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
                // fetched before and kept in this browser: no need to fetch it again
                if crate::vfs::restore(&path).await {
                    prog.done.fetch_add(1, Ordering::Relaxed);
                    repaint();
                    continue;
                }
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

// ------------------------------------------------------------------ the browser's storage
//
// Every file the program writes is kept in IndexedDB (see `vfs`), which lasts after the tab is
// closed or reloaded. Nothing is kept only in memory.

#[wasm_bindgen(inline_js = r#"
let dbp = null;
function db() {
  if (!dbp) {
    dbp = new Promise((ok, fail) => {
      const r = indexedDB.open('sodcomplex', 1);
      r.onupgradeneeded = () => { r.result.createObjectStore('files'); r.result.createObjectStore('handles'); };
      r.onsuccess = () => ok(r.result);
      r.onerror = () => fail(r.error);
    });
  }
  return dbp;
}
export async function sod_db_load_all(skip) {
  const out = [];
  try {
    const d = await db();
    await new Promise((ok, fail) => {
      const t = d.transaction('files', 'readonly');
      const c = t.objectStore('files').openCursor();
      c.onsuccess = () => {
        const cur = c.result;
        if (!cur) return ok();
        const k = String(cur.key);
        if (!(skip && k.startsWith(skip))) out.push(k, new Uint8Array(cur.value));
        cur.continue();
      };
      c.onerror = () => fail(c.error);
    });
  } catch (e) {
    console.error('SODcomplex: could not load the files kept in this browser', e);
  }
  return out;
}
export async function sod_db_get(key) {
  try {
    const d = await db();
    return await new Promise((ok) => {
      const r = d.transaction('files', 'readonly').objectStore('files').get(key);
      r.onsuccess = () => ok(r.result ? new Uint8Array(r.result) : null);
      r.onerror = () => ok(null);
    });
  } catch (e) {
    return null;
  }
}
// writes go in the order they were made (one queue), each with its own copy of the bytes
let q = Promise.resolve();
let pending = 0;
function queue(f) {
  pending++;
  q = q.then(f).catch((e) => console.error('SODcomplex: could not keep a file in this browser', e)).finally(() => { pending--; });
}
function tx(d, f) {
  return new Promise((ok, fail) => {
    const t = d.transaction('files', 'readwrite');
    f(t.objectStore('files'));
    t.oncomplete = () => ok();
    t.onerror = () => fail(t.error);
    t.onabort = () => fail(t.error);
  });
}
export function sod_db_put(key, bytes) {
  const copy = new Uint8Array(bytes).buffer;
  queue(async () => tx(await db(), (s) => s.put(copy, key)));
}
export function sod_db_delete(key) {
  queue(async () => tx(await db(), (s) => s.delete(key)));
}
export function sod_db_clear_except(keep) {
  queue(async () => {
    const d = await db();
    const keys = await new Promise((ok) => {
      const r = d.transaction('files', 'readonly').objectStore('files').getAllKeys();
      r.onsuccess = () => ok(r.result.map(String));
      r.onerror = () => ok([]);
    });
    await tx(d, (s) => { for (const k of keys) if (!k.startsWith(keep)) s.delete(k); });
  });
}
export function sod_ask_persistent() {
  try { if (navigator.storage && navigator.storage.persist) navigator.storage.persist(); } catch (e) {}
}
// The save folder (Chrome, Edge): a folder on the computer the person chose; what would be
// downloaded is written there instead. Its handle is kept, so it is remembered next visit.
let dir = null;
let dirq = Promise.resolve();
function downloadBytes(name, copy) {
  const url = URL.createObjectURL(new Blob([copy]));
  const a = document.createElement('a');
  a.href = url; a.download = name; a.click();
  setTimeout(() => URL.revokeObjectURL(url), 10000);
}
export function sod_can_pick_dir() { return typeof globalThis.showDirectoryPicker === 'function'; }
export async function sod_dir_restore() {
  try {
    const d = await db();
    const h = await new Promise((ok) => {
      const r = d.transaction('handles', 'readonly').objectStore('handles').get('savedir');
      r.onsuccess = () => ok(r.result || null);
      r.onerror = () => ok(null);
    });
    if (h) dir = h;
  } catch (e) {}
}
export async function sod_pick_dir() {
  try {
    const h = await globalThis.showDirectoryPicker({ id: 'sodcomplex-save', mode: 'readwrite' });
    dir = h;
    const d = await db();
    await tx2(d, 'handles', (s) => s.put(h, 'savedir'));
    return h.name;
  } catch (e) {
    return null;
  }
}
// a folder for one scene info packet (asked for each time, so each packet can go in its own)
let packetdir = null;
export async function sod_pick_packet_dir() {
  try {
    packetdir = await globalThis.showDirectoryPicker({ id: 'sodcomplex-packet', mode: 'readwrite' });
    return packetdir.name;
  } catch (e) {
    return null;
  }
}
export function sod_packet_write(name, bytes) {
  if (!packetdir) { downloadBytes(name, new Uint8Array(bytes)); return; }
  const h = packetdir;
  const copy = new Uint8Array(bytes);
  dirq = dirq.then(async () => {
    try {
      const f = await h.getFileHandle(name, { create: true });
      const w = await f.createWritable();
      await w.write(copy);
      await w.close();
    } catch (e) {
      console.error('SODcomplex: could not write ' + name + ' to the packet folder; downloading it instead', e);
      downloadBytes(name, copy);
    }
  });
}
export function sod_forget_dir() {
  dir = null;
  db().then((d) => tx2(d, 'handles', (s) => s.delete('savedir'))).catch(() => {});
}
export function sod_dir_name() { return dir ? dir.name : ''; }
// write `name` into the save folder (true), or false when there is none; if writing fails
// (permission refused), the file is downloaded as usual instead
export function sod_dir_write(name, bytes) {
  if (!dir) return false;
  const h = dir;
  const copy = new Uint8Array(bytes);
  dirq = dirq.then(async () => {
    try {
      let perm = await h.queryPermission({ mode: 'readwrite' });
      if (perm !== 'granted') perm = await h.requestPermission({ mode: 'readwrite' });
      if (perm !== 'granted') throw new Error('permission ' + perm);
      const f = await h.getFileHandle(name, { create: true });
      const w = await f.createWritable();
      await w.write(copy);
      await w.close();
    } catch (e) {
      console.error('SODcomplex: could not write ' + name + ' to the save folder; downloading it instead', e);
      downloadBytes(name, copy);
    }
  });
  return true;
}
function tx2(d, store, f) {
  return new Promise((ok, fail) => {
    const t = d.transaction(store, 'readwrite');
    f(t.objectStore(store));
    t.oncomplete = () => ok();
    t.onerror = () => fail(t.error);
  });
}
// "Leave site?" when there is work not yet kept, or a file still being written
let unsaved = false;
export function sod_set_unsaved(v) { unsaved = v; }
addEventListener('beforeunload', (e) => {
  if (unsaved || pending > 0) { e.preventDefault(); e.returnValue = ''; }
});
"#)]
extern "C" {
    async fn sod_db_load_all(skip: &str) -> JsValue;
    async fn sod_db_get(key: &str) -> JsValue;
    fn sod_db_put(key: &str, bytes: &[u8]);
    fn sod_db_delete(key: &str);
    fn sod_db_clear_except(keep: &str);
    fn sod_ask_persistent();
    fn sod_set_unsaved(v: bool);
    fn sod_can_pick_dir() -> bool;
    async fn sod_dir_restore();
    async fn sod_pick_dir() -> JsValue;
    fn sod_forget_dir();
    async fn sod_pick_packet_dir() -> JsValue;
    fn sod_packet_write(name: &str, bytes: &[u8]);
    fn sod_dir_name() -> String;
    fn sod_dir_write(name: &str, bytes: &[u8]) -> bool;
}

/// Whether this browser can write into a folder the person chooses (Chrome and Edge).
pub fn can_pick_folder() -> bool {
    sod_can_pick_dir()
}

/// Ask for a folder for a scene info packet; `done` gets its name, or None if none was chosen.
pub fn pick_packet_folder(done: impl FnOnce(Option<String>) + 'static) {
    wasm_bindgen_futures::spawn_local(async move {
        let v = sod_pick_packet_dir().await;
        done(v.as_string());
        repaint();
    });
}

/// Write a file of the packet into the folder chosen with `pick_packet_folder`.
pub fn write_packet_file(name: &str, bytes: &[u8]) {
    sod_packet_write(name, bytes);
}

/// Load the save folder chosen on an earlier visit (when the page opens).
pub async fn restore_save_folder() {
    sod_dir_restore().await;
}

/// If the person chose a save folder, write `name` there (and answer true) instead of
/// downloading it.
pub fn write_to_save_folder(name: &str, bytes: &[u8]) -> bool {
    sod_dir_write(name, bytes)
}

/// The "Save to folder" line: choose a folder on the computer where everything SODcomplex
/// saves (elevation, imagery, pictures, films, projects, points…) is written, instead of the
/// manual save location (the browser asks, or uses its downloads folder). Chrome and Edge only;
/// other browsers are told how to choose.
pub fn save_folder_ui(ui: &mut egui::Ui) {
    let name = sod_dir_name();
    ui.horizontal_wrapped(|ui| {
        if !sod_can_pick_dir() {
            ui.small("Saving to: manual save location").on_hover_text(
                "Each file you save is handed to the browser, which puts it in its downloads folder or asks you where it goes. \
                 This browser can't save straight into a folder you choose (Chrome and Edge can). To be asked where each file goes, \
                 turn on \"Always ask where to save files\" (or similar) in the browser's download settings. \
                 A picture or data file saved together with its credits or attribution file comes as one .zip holding both, so you are asked only once. \
                 Everything is also kept in this browser's storage, so saved projects find their files again",
            );
            return;
        }
        if name.is_empty() {
            ui.small("Saving to: manual save location").on_hover_text(
                "Each file you save is handed to the browser, which puts it in its downloads folder or asks you where it goes \
                 (set this in the browser's download settings). A picture or data file saved together with its credits or attribution file \
                 comes as one .zip holding both, so you are asked only once. Choose save folder… to have files written straight into a folder instead",
            );
        } else {
            ui.small(format!("Saving to folder: {name}")).on_hover_text(
                "Everything SODcomplex saves is written straight into this folder on your computer, with no questions, \
                 each file beside its credits or attribution file",
            );
        }
        let b = ui.small_button(if name.is_empty() { "Choose save folder…" } else { "Change…" }).on_hover_text(
            "Choose a folder on your computer: from now on everything SODcomplex saves (downloaded elevation and imagery, \
             projects, pictures, films, 3D models, points) is written straight into it, with no questions, instead of the manual save location. \
             It is remembered next visit (the browser may ask once to allow it again). Everything is also kept in this browser's storage",
        );
        if b.clicked() {
            wasm_bindgen_futures::spawn_local(async {
                let _ = sod_pick_dir().await;
                repaint();
            });
        }
        if !name.is_empty() && ui.small_button("Use manual save location").on_hover_text("Stop saving into the chosen folder: each file is handed to the browser again, which puts it in its downloads folder or asks you where it goes").clicked() {
            sod_forget_dir();
        }
    });
}

/// Every kept file (path, bytes), except those whose path starts with `skip`.
pub async fn db_load_all(skip: &str) -> Vec<(String, Vec<u8>)> {
    let v = sod_db_load_all(skip).await;
    let Ok(a) = v.dyn_into::<js_sys::Array>() else { return Vec::new() };
    let mut out = Vec::new();
    let mut i = 0;
    while i + 1 < a.length() {
        if let Some(k) = a.get(i).as_string() {
            out.push((k, js_sys::Uint8Array::new(&a.get(i + 1)).to_vec()));
        }
        i += 2;
    }
    out
}

/// One kept file, if there is one.
pub async fn db_get(key: &str) -> Option<Vec<u8>> {
    let v = sod_db_get(key).await;
    if v.is_null() || v.is_undefined() {
        return None;
    }
    Some(js_sys::Uint8Array::new(&v).to_vec())
}

/// Keep a file (or write it again). Only from the page's main thread.
pub fn db_put(key: &str, bytes: &[u8]) {
    sod_db_put(key, bytes);
}

/// Stop keeping a file. Only from the page's main thread.
pub fn db_delete(key: &str) {
    sod_db_delete(key);
}

/// Stop keeping every file whose path does not start with `keep`.
pub fn db_clear_except(keep: &str) {
    sod_db_clear_except(keep);
}

/// Ask the browser not to clear the kept files by itself when the computer runs low on space.
pub fn ask_persistent_storage() {
    sod_ask_persistent();
}

/// Whether closing or reloading the tab now would lose work (the browser then asks first).
pub fn set_unsaved(v: bool) {
    sod_set_unsaved(v);
}
