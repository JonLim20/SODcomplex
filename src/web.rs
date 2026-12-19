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
