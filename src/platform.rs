//! What differs between the Windows program and the web app, in one place.
//!
//! - Files: on the desktop they are read and written on disk. In the browser there is no disk:
//!   files the person opens (picked or dropped) are kept in memory under a made-up path
//!   ("/web/<name>"), and files the program saves become downloads ("/download/<name>").
//!   Everything reads and writes through `read`, `read_to_string` and `write`, so the rest of
//!   the program doesn't need to know which it is.
//! - File dialogs: `FileDialog` has the same builder as rfd's. On the desktop it is rfd's
//!   native dialog. In the browser, "open" starts the browser's file picker and returns at once
//!   with nothing; the picked files arrive a moment later (`take_picked`, with the dialog's first
//!   filter name saying what they were for), and "save" returns a download path straight away.
//! - Background work: `spawn` starts a thread on the desktop and runs the work in place in the
//!   browser (a plain web page has one thread).
//! - The clock: `Instant` works in both (std's panics in the browser).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

pub use web_time::Instant;

/// Running in a web browser.
pub const WEB: bool = cfg!(target_arch = "wasm32");

/// The start of the paths of files saved as downloads in the browser.
pub const DOWNLOAD: &str = "/download/";

/// The start of the paths of text files the browser keeps between visits (its local storage):
/// the autosave.
pub const KEEP: &str = "/keep/";

#[cfg(target_arch = "wasm32")]
fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok()?
}

#[cfg(target_arch = "wasm32")]
fn local_get(k: &str) -> Option<String> {
    storage()?.get_item(&format!("sodcomplex:{k}")).ok()?
}

#[cfg(target_arch = "wasm32")]
fn local_set(k: &str, v: &str) {
    if let Some(s) = storage() {
        let _ = s.set_item(&format!("sodcomplex:{k}"), v);
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn local_get(_k: &str) -> Option<String> {
    None
}

#[cfg(not(target_arch = "wasm32"))]
fn local_set(_k: &str, _v: &str) {}

fn memfs() -> &'static Mutex<HashMap<String, Arc<Vec<u8>>>> {
    static M: OnceLock<Mutex<HashMap<String, Arc<Vec<u8>>>>> = OnceLock::new();
    M.get_or_init(|| Mutex::new(HashMap::new()))
}

fn key(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

/// In the browser: paths kept in the page's memory (opened files, paintings, temporary
/// frames, the autosave) rather than downloaded.
fn in_memory(k: &str) -> bool {
    k.starts_with("/web/") || k.starts_with("/tmp/") || k.starts_with(KEEP)
}

/// Where a file of this name would be kept if the person opened it in the page.
fn by_name(p: &Path) -> String {
    let k = key(p);
    format!("/web/{}", k.rsplit('/').next().unwrap_or(&k))
}

/// Keep a file the person gave the web app (picked or dropped); returns its path.
pub fn remember(name: &str, bytes: Vec<u8>) -> PathBuf {
    let name = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let p = format!("/web/{name}");
    memfs().lock().unwrap().insert(p.clone(), Arc::new(bytes));
    PathBuf::from(p)
}

/// Read a whole file (one kept in memory first, then the disk).
pub fn read(p: impl AsRef<Path>) -> std::io::Result<Vec<u8>> {
    let p = p.as_ref();
    if let Some(b) = memfs().lock().unwrap().get(&key(p)) {
        return Ok((**b).clone());
    }
    if WEB {
        // a path from a project or script (C:/maps/hill.tif) finds the file opened by that name
        if let Some(b) = memfs().lock().unwrap().get(&by_name(p)) {
            return Ok((**b).clone());
        }
        if let Some(t) = local_get(&key(p)) {
            return Ok(t.into_bytes());
        }
        return Err(std::io::Error::new(std::io::ErrorKind::NotFound, format!("{} isn't open in this page: open it with File → Open or drop it here", p.display())));
    }
    std::fs::read(p)
}

pub fn read_to_string(p: impl AsRef<Path>) -> std::io::Result<String> {
    let b = read(p)?;
    String::from_utf8(b).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}

/// Open a picture file (PNG, JPEG, GIF...), recognised from its bytes.
pub fn open_image(p: impl AsRef<Path>) -> Result<image::DynamicImage, String> {
    let b = read(p).map_err(|e| e.to_string())?;
    image::ImageReader::new(std::io::Cursor::new(b)).with_guessed_format().map_err(|e| e.to_string())?.decode().map_err(|e| e.to_string())
}

/// Whether a file is there.
pub fn exists(p: impl AsRef<Path>) -> bool {
    let p = p.as_ref();
    let m = memfs().lock().unwrap();
    m.contains_key(&key(p)) || if WEB { m.contains_key(&by_name(p)) || local_get(&key(p)).is_some() } else { p.exists() }
}

/// Write a whole file. In the browser a download path becomes a download; any other path is
/// kept in memory for this visit.
pub fn write(p: impl AsRef<Path>, bytes: impl AsRef<[u8]>) -> Result<(), String> {
    let (p, bytes) = (p.as_ref(), bytes.as_ref());
    if WEB {
        let k = key(p);
        if k.starts_with(KEEP) {
            if let Ok(t) = std::str::from_utf8(bytes) {
                local_set(&k, t);
            }
        }
        // the page's own files stay in memory; anything else the person saves (a picture, a
        // model, a project, a script's render_snapshot("view.png")...) is downloaded by its name
        if !in_memory(&k) {
            let name = k.rsplit('/').next().filter(|n| !n.is_empty()).unwrap_or("sodcomplex_file");
            return download(name, bytes);
        }
        memfs().lock().unwrap().insert(k, Arc::new(bytes.to_vec()));
        return Ok(());
    }
    if let Some(dir) = p.parent().filter(|d| !d.as_os_str().is_empty()) {
        let _ = std::fs::create_dir_all(dir);
    }
    std::fs::write(p, bytes).map_err(|e| e.to_string())
}

/// This run's process id (0 in the browser, which has none).
pub fn pid() -> u32 {
    if WEB {
        0
    } else {
        std::process::id()
    }
}

/// A folder for temporary files (a made-up one in the browser, kept in memory).
pub fn temp_dir() -> PathBuf {
    if WEB {
        PathBuf::from("/tmp")
    } else {
        std::env::temp_dir()
    }
}

/// Milliseconds since 1970 (for names that must not repeat).
pub fn now_millis() -> u128 {
    web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0)
}

/// The web app's address can name a preset to open with: …/#preset=tasikkenyir.
pub fn start_preset() -> Option<String> {
    #[cfg(target_arch = "wasm32")]
    {
        let hash = web_sys::window()?.location().hash().ok()?;
        return hash.trim_start_matches('#').split('&').find_map(|kv| kv.strip_prefix("preset=")).map(|s| s.to_string());
    }
    #[allow(unreachable_code)]
    None
}

/// A path in words: in the browser, where the file really went.
pub fn describe(p: &Path) -> String {
    let k = key(p);
    if WEB && !in_memory(&k) {
        format!("{} (in your Downloads)", k.rsplit('/').next().unwrap_or(&k))
    } else if k.starts_with(KEEP) {
        "this browser's storage".into()
    } else if let Some(n) = k.strip_prefix("/web/") {
        n.to_string()
    } else {
        p.display().to_string()
    }
}

/// Run some work in the background: a thread on the desktop, right now in the browser.
/// In the browser the work waits for the start of the next frame (`run_queued`), so the frame
/// that asked for it is drawn first with its "working" note; the page then pauses while it runs.
pub fn spawn<F: FnOnce() + Send + 'static>(f: F) {
    if WEB {
        queue().lock().unwrap().push(Box::new(f));
        if let Some(c) = ctx_slot().lock().unwrap().as_ref() {
            c.request_repaint();
        }
    } else {
        std::thread::spawn(f);
    }
}

type Job = Box<dyn FnOnce() + Send>;

fn queue() -> &'static Mutex<Vec<Job>> {
    static Q: OnceLock<Mutex<Vec<Job>>> = OnceLock::new();
    Q.get_or_init(|| Mutex::new(Vec::new()))
}

/// Run the work `spawn` queued in the browser (called at the start of each frame).
pub fn run_queued() {
    let jobs = std::mem::take(&mut *queue().lock().unwrap());
    let any = !jobs.is_empty();
    for j in jobs {
        j();
    }
    if any {
        if let Some(c) = ctx_slot().lock().unwrap().as_ref() {
            c.request_repaint();
        }
    }
}

// ------------------------------------------------------------------ the window to repaint

fn ctx_slot() -> &'static Mutex<Option<eframe::egui::Context>> {
    static C: OnceLock<Mutex<Option<eframe::egui::Context>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(None))
}

/// The window, so files arriving later can wake it.
pub fn set_ctx(ctx: &eframe::egui::Context) {
    *ctx_slot().lock().unwrap() = Some(ctx.clone());
}

// ------------------------------------------------------------------ files picked in the browser

fn picked() -> &'static Mutex<Vec<(String, PathBuf)>> {
    static P: OnceLock<Mutex<Vec<(String, PathBuf)>>> = OnceLock::new();
    P.get_or_init(|| Mutex::new(Vec::new()))
}

/// Files the browser's picker has delivered since last asked: (what they were for, path).
pub fn take_picked() -> Vec<(String, PathBuf)> {
    std::mem::take(&mut *picked().lock().unwrap())
}

/// The same, with the files of one dialog together: (what they were for, paths).
pub fn take_picked_grouped() -> Vec<(String, Vec<PathBuf>)> {
    let mut out: Vec<(String, Vec<PathBuf>)> = Vec::new();
    for (purpose, p) in take_picked() {
        match out.iter_mut().find(|(q, _)| *q == purpose) {
            Some((_, v)) => v.push(p),
            None => out.push((purpose, vec![p])),
        }
    }
    out
}

/// rfd's file dialog builder, for both the desktop and the browser.
#[derive(Default, Clone)]
pub struct FileDialog {
    filters: Vec<(String, Vec<String>)>,
    name: Option<String>,
    title: Option<String>,
}

impl FileDialog {
    pub fn new() -> FileDialog {
        FileDialog::default()
    }
    pub fn add_filter(mut self, name: &str, ext: &[&str]) -> FileDialog {
        self.filters.push((name.to_string(), ext.iter().map(|e| e.to_string()).collect()));
        self
    }
    pub fn set_file_name(mut self, name: impl Into<String>) -> FileDialog {
        self.name = Some(name.into());
        self
    }
    pub fn set_title(mut self, title: impl Into<String>) -> FileDialog {
        self.title = Some(title.into());
        self
    }
    /// What the picked files are for (the first filter's name, or the title).
    fn purpose(&self) -> String {
        self.filters.first().map(|f| f.0.clone()).or_else(|| self.title.clone()).unwrap_or_default()
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn native(&self) -> rfd::FileDialog {
        let mut d = rfd::FileDialog::new();
        for (n, e) in &self.filters {
            d = d.add_filter(n.as_str(), e);
        }
        if let Some(n) = &self.name {
            d = d.set_file_name(n.as_str());
        }
        if let Some(t) = &self.title {
            d = d.set_title(t.as_str());
        }
        d
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn pick_file(self) -> Option<PathBuf> {
        self.native().pick_file()
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub fn pick_files(self) -> Option<Vec<PathBuf>> {
        self.native().pick_files()
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub fn pick_folder(self) -> Option<PathBuf> {
        self.native().pick_folder()
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub fn save_file(self) -> Option<PathBuf> {
        self.native().save_file()
    }

    /// In the browser: open the browser's picker; the files arrive later (take_picked).
    #[cfg(target_arch = "wasm32")]
    pub fn pick_file(self) -> Option<PathBuf> {
        self.browser_pick(false);
        None
    }
    #[cfg(target_arch = "wasm32")]
    pub fn pick_files(self) -> Option<Vec<PathBuf>> {
        self.browser_pick(true);
        None
    }
    /// In the browser there are no folders: files are saved as downloads one by one.
    #[cfg(target_arch = "wasm32")]
    pub fn pick_folder(self) -> Option<PathBuf> {
        Some(PathBuf::from(DOWNLOAD))
    }
    /// In the browser the file is saved as a download with the suggested name.
    #[cfg(target_arch = "wasm32")]
    pub fn save_file(self) -> Option<PathBuf> {
        Some(PathBuf::from(format!("{DOWNLOAD}{}", self.name.clone().unwrap_or_else(|| "sodcomplex_file".into()))))
    }

    #[cfg(target_arch = "wasm32")]
    fn browser_pick(&self, many: bool) {
        let mut d = rfd::AsyncFileDialog::new();
        for (n, e) in &self.filters {
            d = d.add_filter(n.as_str(), e);
        }
        let purpose = self.purpose();
        wasm_bindgen_futures::spawn_local(async move {
            let files = if many { d.pick_files().await.unwrap_or_default() } else { d.pick_file().await.into_iter().collect() };
            for f in files {
                let bytes = f.read().await;
                let p = remember(&f.file_name(), bytes);
                picked().lock().unwrap().push((purpose.clone(), p));
            }
            if let Some(c) = ctx_slot().lock().unwrap().as_ref() {
                c.request_repaint();
            }
        });
    }
}

// ------------------------------------------------------------------ downloads

/// Save bytes as a download in the browser (nothing to do on the desktop).
#[cfg(target_arch = "wasm32")]
pub fn download(name: &str, bytes: &[u8]) -> Result<(), String> {
    use wasm_bindgen::JsCast;
    let err = |e: wasm_bindgen::JsValue| format!("{e:?}");
    let arr = js_sys::Uint8Array::from(bytes);
    let parts = js_sys::Array::new();
    parts.push(&arr.buffer());
    let blob = web_sys::Blob::new_with_u8_array_sequence(&parts).map_err(err)?;
    let url = web_sys::Url::create_object_url_with_blob(&blob).map_err(err)?;
    let doc = web_sys::window().and_then(|w| w.document()).ok_or("no document")?;
    let a: web_sys::HtmlAnchorElement = doc.create_element("a").map_err(err)?.dyn_into().map_err(|_| "no link")?;
    a.set_href(&url);
    a.set_download(name);
    a.click();
    let _ = web_sys::Url::revoke_object_url(&url);
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
pub fn download(_name: &str, _bytes: &[u8]) -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembered_files_read_back() {
        let p = remember("C:\\data\\hill.asc", b"ncols 3".to_vec());
        assert_eq!(p, PathBuf::from("/web/hill.asc"));
        assert!(exists(&p));
        assert_eq!(read_to_string(&p).unwrap(), "ncols 3");
        assert!(read(Path::new("/web/none.asc")).is_err());
    }
}
