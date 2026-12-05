//! What differs between the Windows program and the web app (the `web` branch, published on
//! GitHub Pages), in one place. On the desktop every function here is the plain std or rfd call,
//! so the Windows program behaves exactly as without it.
//!
//! - Files: on the desktop they are read and written on disk. In the browser there is no disk:
//!   files the person opens (picked or dropped) are kept in memory under "/web/<name>" and found
//!   by their file name from any path (so projects and scripts that name C:/maps/hill.tif find
//!   the hill.tif opened in the page); files the program saves become downloads under their
//!   file name; the autosave goes to the browser's local storage ("/keep/..."). Saves made of
//!   several files (an OBJ model with its material and picture, film frames, a website folder)
//!   are gathered into one ZIP download (`bundle`).
//! - File dialogs: `FileDialog` has rfd's builder. On the desktop it is rfd's native dialog. In
//!   the browser "open" starts the browser's file picker and returns at once with nothing; the
//!   picked files arrive a frame later (`take_picked_grouped`, labelled with the dialog's first
//!   filter name), and "save" returns a download path straight away.
//! - Background work: `spawn` starts a thread on the desktop; in the browser (one thread) the
//!   work runs at the start of the next frame, so the frame that asked for it is drawn first.
//! - The clock: `Instant` (std's panics in the browser).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

#[cfg(not(target_arch = "wasm32"))]
pub use std::time::Instant;
#[cfg(target_arch = "wasm32")]
pub use web_time::Instant;

/// Running in a web browser.
pub const WEB: bool = cfg!(target_arch = "wasm32");

/// The start of the paths of files saved as downloads in the browser.
pub const DOWNLOAD: &str = "/download/";

/// The start of the paths of text files the browser keeps between visits (local storage).
pub const KEEP: &str = "/keep/";

fn memfs() -> &'static Mutex<HashMap<String, Arc<Vec<u8>>>> {
    static M: OnceLock<Mutex<HashMap<String, Arc<Vec<u8>>>>> = OnceLock::new();
    M.get_or_init(|| Mutex::new(HashMap::new()))
}

fn key(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

/// The file name at the end of a path.
fn file_name(k: &str) -> &str {
    k.rsplit('/').next().filter(|n| !n.is_empty()).unwrap_or("sodcomplex_file")
}

/// Where a file of this name is kept if the person opened it in the page.
fn by_name(p: &Path) -> String {
    format!("/web/{}", file_name(&key(p)))
}

/// In the browser: paths kept in the page's memory rather than downloaded.
fn in_memory(k: &str) -> bool {
    k.starts_with("/web/") || k.starts_with("/tmp/") || k.starts_with(KEEP)
}

/// Keep a file the person gave the web app (picked or dropped); returns its path.
pub fn remember(name: &str, bytes: Vec<u8>) -> PathBuf {
    let p = format!("/web/{}", file_name(&name.replace('\\', "/")));
    memfs().lock().unwrap().insert(p.clone(), Arc::new(bytes));
    PathBuf::from(p)
}

/// Read a whole file.
pub fn read(p: impl AsRef<Path>) -> std::io::Result<Vec<u8>> {
    let p = p.as_ref();
    if !WEB {
        return std::fs::read(p);
    }
    let m = memfs().lock().unwrap();
    if let Some(b) = m.get(&key(p)).or_else(|| m.get(&by_name(p))) {
        return Ok((**b).clone());
    }
    drop(m);
    if let Some(t) = local_get(&key(p)) {
        return Ok(t.into_bytes());
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::NotFound,
        format!("{} isn't open in this page: open it (File → Open, or pick it with the other files) or drop it on the page", file_name(&key(p))),
    ))
}

pub fn read_to_string(p: impl AsRef<Path>) -> std::io::Result<String> {
    let b = read(p)?;
    String::from_utf8(b).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}

/// Open a picture file (PNG, JPEG, GIF...).
pub fn open_image(p: impl AsRef<Path>) -> Result<image::DynamicImage, String> {
    let p = p.as_ref();
    if !WEB {
        return image::open(p).map_err(|e| e.to_string());
    }
    let b = read(p).map_err(|e| e.to_string())?;
    image::ImageReader::new(std::io::Cursor::new(b)).with_guessed_format().map_err(|e| e.to_string())?.decode().map_err(|e| e.to_string())
}

/// Whether a file is there.
pub fn exists(p: impl AsRef<Path>) -> bool {
    let p = p.as_ref();
    if !WEB {
        return p.exists();
    }
    let m = memfs().lock().unwrap();
    m.contains_key(&key(p)) || m.contains_key(&by_name(p)) || local_get(&key(p)).is_some()
}

/// Write a whole file (making its folder on the desktop). In the browser the page's own files
/// stay in memory, `/keep/` text also goes to local storage, and anything else is downloaded
/// under its file name (or added to the bundle being gathered).
pub fn write(p: impl AsRef<Path>, bytes: impl AsRef<[u8]>) -> Result<(), String> {
    let (p, bytes) = (p.as_ref(), bytes.as_ref());
    if !WEB {
        if let Some(dir) = p.parent().filter(|d| !d.as_os_str().is_empty()) {
            let _ = std::fs::create_dir_all(dir);
        }
        return std::fs::write(p, bytes).map_err(|e| e.to_string());
    }
    let k = key(p);
    if k.starts_with(KEEP) {
        if let Ok(t) = std::str::from_utf8(bytes) {
            local_set(&k, t);
        }
    }
    if in_memory(&k) {
        memfs().lock().unwrap().insert(k, Arc::new(bytes.to_vec()));
        return Ok(());
    }
    // what the person saves can still be opened in this visit (Get data opens what it saved)
    memfs().lock().unwrap().insert(format!("/web/{}", file_name(&k)), Arc::new(bytes.to_vec()));
    if let Some(b) = bundle_slot().lock().unwrap().as_mut() {
        let rel = k.strip_prefix(&b.root).unwrap_or(file_name(&k)).trim_start_matches('/').to_string();
        b.files.push((if rel.is_empty() { file_name(&k).to_string() } else { rel }, bytes.to_vec()));
        return Ok(());
    }
    download(file_name(&k), bytes)
}

/// Delete a file (from the page's memory in the browser).
pub fn remove_file(p: impl AsRef<Path>) {
    let p = p.as_ref();
    if WEB {
        memfs().lock().unwrap().remove(&key(p));
    } else {
        let _ = std::fs::remove_file(p);
    }
}

/// A writer that saves its bytes with `write` when finished (for encoders that write as they go).
pub struct FileWriter {
    path: PathBuf,
    buf: Vec<u8>,
}

impl FileWriter {
    pub fn create(p: impl AsRef<Path>) -> Result<FileWriter, String> {
        Ok(FileWriter { path: p.as_ref().to_path_buf(), buf: Vec::new() })
    }
    pub fn finish(self) -> Result<(), String> {
        write(&self.path, &self.buf)
    }
}

impl std::io::Write for FileWriter {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.buf.extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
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

/// Make a folder (nothing to do in the browser).
pub fn create_dir_all(p: impl AsRef<Path>) {
    if !WEB {
        let _ = std::fs::create_dir_all(p);
    }
}

/// Whether a folder is missing or empty (always in the browser, where folders are ZIP files).
pub fn dir_is_free(p: impl AsRef<Path>) -> bool {
    if WEB {
        return true;
    }
    let p = p.as_ref();
    !p.exists() || std::fs::read_dir(p).map(|mut d| d.next().is_none()).unwrap_or(false)
}

/// Delete a folder's files and the folder (temporary film frames).
pub fn remove_dir_files(p: impl AsRef<Path>) {
    let p = p.as_ref();
    if WEB {
        let k = format!("{}/", key(p).trim_end_matches('/'));
        memfs().lock().unwrap().retain(|name, _| !name.starts_with(&k));
        return;
    }
    if let Ok(rd) = std::fs::read_dir(p) {
        for e in rd.flatten() {
            let _ = std::fs::remove_file(e.path());
        }
    }
    let _ = std::fs::remove_dir(p);
}

/// This run's process id (0 in the browser).
pub fn pid() -> u32 {
    if WEB {
        0
    } else {
        std::process::id()
    }
}

/// Milliseconds since 1970.
pub fn now_millis() -> u128 {
    #[cfg(target_arch = "wasm32")]
    {
        js_sys::Date::now() as u128
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0)
    }
}

/// A path in words: in the browser, where the file really went.
pub fn describe(p: &Path) -> String {
    if !WEB {
        return p.display().to_string();
    }
    let k = key(p);
    if k.starts_with(KEEP) {
        "this browser's storage".into()
    } else if let Some(n) = k.strip_prefix("/web/") {
        n.to_string()
    } else if bundle_slot().lock().unwrap().is_some() {
        format!("{} (in the ZIP download)", file_name(&k))
    } else {
        format!("{} (in your Downloads)", file_name(&k))
    }
}

/// Run some work in the background: a thread on the desktop; in the browser, at the start of
/// the next frame (`run_queued`).
pub fn spawn<F: FnOnce() + Send + 'static>(f: F) {
    if WEB {
        queue().lock().unwrap().push(Box::new(f));
        repaint();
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
        repaint();
    }
}

// ------------------------------------------------------------------ the window to repaint

fn ctx_slot() -> &'static Mutex<Option<eframe::egui::Context>> {
    static C: OnceLock<Mutex<Option<eframe::egui::Context>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(None))
}

/// The window, so work finishing later can wake it.
pub fn set_ctx(ctx: &eframe::egui::Context) {
    let mut c = ctx_slot().lock().unwrap();
    if c.is_none() {
        *c = Some(ctx.clone());
    }
}

/// Ask for another frame.
pub fn repaint() {
    if let Some(c) = ctx_slot().lock().unwrap().as_ref() {
        c.request_repaint();
    }
}

// ------------------------------------------------------------------ saves of several files

struct Bundle {
    name: String,
    root: String,
    files: Vec<(String, Vec<u8>)>,
}

fn bundle_slot() -> &'static Mutex<Option<Bundle>> {
    static B: OnceLock<Mutex<Option<Bundle>>> = OnceLock::new();
    B.get_or_init(|| Mutex::new(None))
}

/// Gather the files `f` saves into one ZIP download named `zip_name` in the browser (files under
/// `root` keep their folders inside it); on the desktop simply run `f`.
pub fn bundle<R>(zip_name: &str, root: &Path, f: impl FnOnce() -> R) -> R {
    if !WEB {
        return f();
    }
    bundle_begin(zip_name, root);
    let r = f();
    bundle_end();
    r
}

/// Start gathering saved files into one ZIP download (web app; nothing on the desktop).
pub fn bundle_begin(zip_name: &str, root: &Path) {
    if WEB {
        *bundle_slot().lock().unwrap() = Some(Bundle { name: zip_name.to_string(), root: key(root).trim_end_matches('/').to_string(), files: Vec::new() });
    }
}

/// Download the files gathered since `bundle_begin` as one ZIP.
pub fn bundle_end() {
    let b = bundle_slot().lock().unwrap().take();
    if let Some(b) = b {
        if !b.files.is_empty() {
            let _ = download(&b.name, &zip_store(&b.files));
        }
    }
}

/// A ZIP archive of files, stored (pictures and models are compressed already or small).
pub fn zip_store(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    let le16 = |v: &mut Vec<u8>, x: u16| v.extend_from_slice(&x.to_le_bytes());
    let le32 = |v: &mut Vec<u8>, x: u32| v.extend_from_slice(&x.to_le_bytes());
    for (name, data) in files {
        let mut crc = flate2::Crc::new();
        crc.update(data);
        let crc = crc.sum();
        let offset = out.len() as u32;
        let n = name.as_bytes();
        // local header
        le32(&mut out, 0x0403_4b50);
        le16(&mut out, 20);
        le16(&mut out, 0x0800); // names in UTF-8
        le16(&mut out, 0); // stored
        le16(&mut out, 0);
        le16(&mut out, 0x21); // 1980-01-01
        le32(&mut out, crc);
        le32(&mut out, data.len() as u32);
        le32(&mut out, data.len() as u32);
        le16(&mut out, n.len() as u16);
        le16(&mut out, 0);
        out.extend_from_slice(n);
        out.extend_from_slice(data);
        // its central directory entry
        le32(&mut central, 0x0201_4b50);
        le16(&mut central, 20);
        le16(&mut central, 20);
        le16(&mut central, 0x0800);
        le16(&mut central, 0);
        le16(&mut central, 0);
        le16(&mut central, 0x21);
        le32(&mut central, crc);
        le32(&mut central, data.len() as u32);
        le32(&mut central, data.len() as u32);
        le16(&mut central, n.len() as u16);
        le16(&mut central, 0);
        le16(&mut central, 0);
        le16(&mut central, 0);
        le16(&mut central, 0);
        le32(&mut central, 0);
        le32(&mut central, offset);
        central.extend_from_slice(n);
    }
    let start = out.len() as u32;
    out.extend_from_slice(&central);
    le32(&mut out, 0x0605_4b50);
    le16(&mut out, 0);
    le16(&mut out, 0);
    le16(&mut out, files.len() as u16);
    le16(&mut out, files.len() as u16);
    le32(&mut out, central.len() as u32);
    le32(&mut out, start);
    le16(&mut out, 0);
    out
}

// ------------------------------------------------------------------ files picked in the browser

fn picked() -> &'static Mutex<Vec<(String, PathBuf)>> {
    static P: OnceLock<Mutex<Vec<(String, PathBuf)>>> = OnceLock::new();
    P.get_or_init(|| Mutex::new(Vec::new()))
}

/// Files the browser's picker has delivered since last asked, with the files of one dialog
/// together: (what they were for, paths).
pub fn take_picked_grouped() -> Vec<(String, Vec<PathBuf>)> {
    let mut out: Vec<(String, Vec<PathBuf>)> = Vec::new();
    for (purpose, p) in std::mem::take(&mut *picked().lock().unwrap()) {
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

    /// In the browser: open the browser's picker; the files arrive later (take_picked_grouped).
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
    /// In the browser a folder is a ZIP download: the folder's files are gathered into it.
    #[cfg(target_arch = "wasm32")]
    pub fn pick_folder(self) -> Option<PathBuf> {
        Some(PathBuf::from(DOWNLOAD.trim_end_matches('/')))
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
        let purpose = self.filters.first().map(|f| f.0.clone()).or_else(|| self.title.clone()).unwrap_or_default();
        wasm_bindgen_futures::spawn_local(async move {
            let files = if many { d.pick_files().await.unwrap_or_default() } else { d.pick_file().await.into_iter().collect() };
            for f in files {
                let bytes = f.read().await;
                let p = remember(&f.file_name(), bytes);
                picked().lock().unwrap().push((purpose.clone(), p));
            }
            repaint();
        });
    }
}

// ------------------------------------------------------------------ browser storage and downloads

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
    // the browser needs the address until the download has started
    let u = url.clone();
    let done = wasm_bindgen::closure::Closure::once_into_js(move || {
        let _ = web_sys::Url::revoke_object_url(&u);
    });
    if let Some(w) = web_sys::window() {
        let _ = w.set_timeout_with_callback_and_timeout_and_arguments_0(done.unchecked_ref(), 60_000);
    }
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
pub fn download(_name: &str, _bytes: &[u8]) -> Result<(), String> {
    Ok(())
}

/// A setting from the web app's address after #: …/#preset=tasikkenyir&code=… (URL-encoded).
pub fn address_param(name: &str) -> Option<String> {
    #[cfg(target_arch = "wasm32")]
    {
        let hash = web_sys::window()?.location().hash().ok()?;
        let want = format!("{name}=");
        let raw = hash.trim_start_matches('#').split('&').find_map(|kv| kv.strip_prefix(want.as_str()))?.to_string();
        return Some(js_sys::decode_uri_component(&raw).ok().and_then(|s| s.as_string()).unwrap_or(raw));
    }
    #[allow(unreachable_code)]
    {
        let _ = name;
        None
    }
}

/// The preset the web app's address names: …/#preset=tasikkenyir.
pub fn start_preset() -> Option<String> {
    address_param("preset")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembered_files_read_back_by_name() {
        // (the desktop reads the disk; the page's memory is checked through its helpers)
        let p = remember("C:\\data\\hill.asc", b"ncols 3".to_vec());
        assert_eq!(p, PathBuf::from("/web/hill.asc"));
        assert_eq!(by_name(Path::new("D:/elsewhere/hill.asc")), "/web/hill.asc");
        assert!(memfs().lock().unwrap().contains_key("/web/hill.asc"));
        assert!(in_memory("/keep/autosave.R") && !in_memory("/download/x.png"));
    }

    #[test]
    fn zip_holds_its_files() {
        let z = zip_store(&[("a.txt".into(), b"hello".to_vec()), ("dir/b.bin".into(), vec![0, 1, 2])]);
        assert_eq!(&z[..4], &[0x50, 0x4b, 0x03, 0x04]);
        let end = &z[z.len() - 22..];
        assert_eq!(&end[..4], &[0x50, 0x4b, 0x05, 0x06]);
        assert_eq!(u16::from_le_bytes([end[10], end[11]]), 2);
        assert!(z.windows(9).any(|w| w == b"dir/b.bin"));
    }
}
