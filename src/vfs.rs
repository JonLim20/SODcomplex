//! Files, on the desktop and in the browser.
//!
//! On the desktop this is simply `std::fs`. In the browser there is no file system, so every
//! file is kept in the browser's own storage (IndexedDB), which lasts after the tab is closed
//! or reloaded, with the same function names and signatures. Nothing is kept only in memory:
//! every file written is stored there at once, and all of them are loaded again when the page
//! opens (the fetched tiles in the download cache when they are next needed). A copy of each
//! file is held in memory while the tab is open, so the program can read it straight away.
//!
//! - files the person opens (with a file dialog or by dropping them on the page) are put under
//!   `/uploads/`, and the program then reads them by path as it does on the desktop;
//! - a file written under `/downloads/` (where the web "save" dialog points) is also handed to
//!   the browser as a download;
//! - `/local/` holds the autosave and the program's own files;
//! - `/tmp/` is the download cache (fetched tiles), kept like the rest.

#[cfg(not(target_arch = "wasm32"))]
pub use std::fs::*;

#[cfg(target_arch = "wasm32")]
pub use web::*;

/// `image::open`, reading through this module (so uploads open in the browser).
pub fn open_image<P: AsRef<std::path::Path>>(p: P) -> image::ImageResult<image::DynamicImage> {
    #[cfg(not(target_arch = "wasm32"))]
    return image::open(p);
    #[cfg(target_arch = "wasm32")]
    {
        let bytes = read(p.as_ref()).map_err(image::ImageError::IoError)?;
        let fmt = image::ImageFormat::from_path(p.as_ref()).ok();
        let mut r = image::ImageReader::new(std::io::Cursor::new(bytes));
        match fmt {
            Some(f) => r.set_format(f),
            None => r = r.with_guessed_format().map_err(image::ImageError::IoError)?,
        }
        r.decode()
    }
}

/// `image::save_buffer`, writing through this module (so saves download in the browser).
pub fn save_image_buffer<P: AsRef<std::path::Path>>(p: P, buf: &[u8], w: u32, h: u32, color: image::ColorType) -> image::ImageResult<()> {
    #[cfg(not(target_arch = "wasm32"))]
    return image::save_buffer(p, buf, w, h, color);
    #[cfg(target_arch = "wasm32")]
    {
        let fmt = image::ImageFormat::from_path(p.as_ref())?;
        let mut out = std::io::Cursor::new(Vec::new());
        image::write_buffer_with_format(&mut out, buf, w, h, color, fmt)?;
        write(p, out.into_inner()).map_err(image::ImageError::IoError)
    }
}

/// A folder for working files (in the browser it is kept in the browser's storage like the rest).
pub fn temp_dir() -> std::path::PathBuf {
    #[cfg(not(target_arch = "wasm32"))]
    return std::env::temp_dir();
    #[cfg(target_arch = "wasm32")]
    return std::path::PathBuf::from("/tmp");
}

/// This program's process id (the browser has none: 0).
pub fn pid() -> u32 {
    #[cfg(not(target_arch = "wasm32"))]
    return std::process::id();
    #[cfg(target_arch = "wasm32")]
    return 0;
}

/// Run `f` in the background: a thread on the desktop, the task worker in the threaded browser
/// build. The single-threaded browser build runs it straight away, and the caller gets its
/// result on the next frame as usual.
pub fn spawn<F: FnOnce() + Send + 'static>(f: F) {
    #[cfg(not(target_arch = "wasm32"))]
    std::thread::spawn(f);
    #[cfg(all(target_arch = "wasm32", target_feature = "atomics"))]
    crate::threads::run_task(f);
    #[cfg(all(target_arch = "wasm32", not(target_feature = "atomics")))]
    f();
}

#[cfg(target_arch = "wasm32")]
mod web {
    use crate::threads::PLock;
    use std::collections::HashMap;
    use std::io::{self, Cursor, Read, Seek, SeekFrom, Write};
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex, OnceLock};

    fn files() -> &'static Mutex<HashMap<String, Arc<Vec<u8>>>> {
        static F: OnceLock<Mutex<HashMap<String, Arc<Vec<u8>>>>> = OnceLock::new();
        F.get_or_init(|| Mutex::new(HashMap::new()))
    }

    const ROOTS: [&str; 4] = ["/uploads/", "/downloads/", "/local/", "/tmp/"];

    /// Where a path lives in the browser: the four folders above as they are; any other path
    /// (a relative one from code such as `save_png(map, "map.png")`, or a desktop path in a
    /// project) is a download, under its file name.
    fn key(p: &Path) -> String {
        let s = p.to_string_lossy().replace('\\', "/");
        if ROOTS.iter().any(|r| s.starts_with(r)) {
            return s;
        }
        let name = s.rsplit('/').next().unwrap_or("download");
        format!("/downloads/{}", if name.is_empty() { "download" } else { name })
    }

    fn not_found(p: &Path) -> io::Error {
        io::Error::new(
            io::ErrorKind::NotFound,
            format!("{} is not kept in this browser (it was made in another browser or on another computer, or the browser's storage was cleared). Open the file with the button that uses it, and it is kept from then on", p.display()),
        )
    }

    fn storage() -> Option<web_sys::Storage> {
        web_sys::window()?.local_storage().ok()?
    }

    /// Where the fetched tiles of the download cache live: these are loaded when needed, not
    /// when the page opens (there can be many).
    const TILE_CACHE: &str = "/tmp/sodcomplex_tiles/";

    /// When the page opens, before the program starts: load every kept file (except the tile
    /// cache) from the browser's storage, and move older autosaves out of local storage.
    pub async fn load_kept() {
        crate::web::ask_persistent_storage();
        let got = crate::web::db_load_all(TILE_CACHE).await;
        let n = got.len();
        {
            let mut f = files().plock();
            for (k, b) in got {
                f.insert(k, Arc::new(b));
            }
        }
        // the first web versions kept /local/ files in local storage (text only)
        if let Some(st) = storage() {
            let len = st.length().unwrap_or(0);
            let keys: Vec<String> = (0..len).filter_map(|i| st.key(i).ok().flatten()).filter(|k| k.starts_with("sodcomplex:/local/")).collect();
            for k in keys {
                if let Some(v) = st.get_item(&k).ok().flatten() {
                    let path = k.trim_start_matches("sodcomplex:").to_string();
                    if !files().plock().contains_key(&path) {
                        crate::web::db_put(&path, v.as_bytes());
                        files().plock().insert(path, Arc::new(v.into_bytes()));
                    }
                }
                let _ = st.remove_item(&k);
            }
        }
        log::info!("{n} kept files loaded");
    }

    /// Make sure `p` is ready to read, loading it from the browser's storage if it is kept there
    /// but not loaded yet (the tile cache). Only from the page's main thread.
    pub async fn restore(p: &Path) -> bool {
        let k = key(p);
        if files().plock().contains_key(&k) {
            return true;
        }
        match crate::web::db_get(&k).await {
            Some(b) if !b.is_empty() => {
                files().plock().insert(k, Arc::new(b));
                true
            }
            _ => false,
        }
    }

    /// How many files are kept, and their total size in bytes.
    pub fn kept_size() -> (usize, u64) {
        let f = files().plock();
        (f.len(), f.values().map(|b| b.len() as u64).sum())
    }

    /// Delete every kept file except the autosave and the program's own files (`/local/`).
    pub fn clear_kept() {
        let keys: Vec<String> = files().plock().keys().filter(|k| !k.starts_with("/local/")).cloned().collect();
        for k in &keys {
            files().plock().remove(k);
        }
        crate::web::db_clear_except("/local/");
    }

    /// Put a file the person gave us (upload or drop) where the program can read it.
    pub fn add_upload(name: &str, bytes: Vec<u8>) -> PathBuf {
        let name = name.replace(['/', '\\'], "_");
        let p = PathBuf::from(format!("/uploads/{name}"));
        put(&p, bytes);
        p
    }

    fn get(p: &Path) -> io::Result<Arc<Vec<u8>>> {
        let k = key(p);
        if let Some(b) = files().plock().get(&k) {
            return Ok(b.clone());
        }
        // a file named in code or a project: the person may have opened it with that name
        if !k.starts_with("/uploads/") {
            if let Some(name) = k.rsplit('/').next() {
                if let Some(b) = files().plock().get(&format!("/uploads/{name}")) {
                    return Ok(b.clone());
                }
            }
        }
        Err(not_found(p))
    }

    /// Downloads and local-storage saves made on a worker, waiting for the page (only the page
    /// can reach them); `flush` hands them over each frame.
    /// (A removed file waits here too, with no bytes, so the order is kept.)
    static WAITING: Mutex<Vec<(PathBuf, Option<Arc<Vec<u8>>>)>> = Mutex::new(Vec::new());

    pub fn flush() {
        let w = std::mem::take(&mut *WAITING.plock());
        for (p, b) in w {
            match b {
                Some(b) => to_browser(&p, &b),
                None => crate::web::db_delete(&key(&p)),
            }
        }
    }

    fn put(p: &Path, bytes: Vec<u8>) {
        let bytes = Arc::new(bytes);
        files().plock().insert(key(p), bytes.clone());
        if web_sys::window().is_some() {
            to_browser(p, &bytes);
        } else {
            WAITING.plock().push((p.to_path_buf(), Some(bytes)));
        }
    }

    /// Files that are also written to a file the person chose on their computer (by its number).
    static CHOSEN: Mutex<Vec<(String, u32)>> = Mutex::new(Vec::new());

    /// From now on, whatever is written to `p` is also saved to the chosen file `id`.
    pub fn link_chosen_file(p: &Path, id: u32) {
        let k = key(p);
        let mut c = CHOSEN.plock();
        c.retain(|(q, _)| *q != k);
        c.push((k, id));
    }

    /// Whether `p` is also saved to a file the person chose.
    pub fn has_chosen_file(p: &Path) -> bool {
        let k = key(p);
        CHOSEN.plock().iter().any(|(q, _)| *q == k)
    }

    fn to_browser(p: &Path, bytes: &[u8]) {
        let k = key(p);
        let chosen = CHOSEN.plock().iter().find(|(q, _)| *q == k).map(|(_, id)| *id);
        if let Some(id) = chosen {
            crate::web::write_chosen_file(id, bytes);
        }
        if k.starts_with("/downloads/") && chosen.is_none() {
            let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "download".into());
            // into the save folder the person chose, if any; else the browser's downloads
            if !crate::web::write_to_save_folder(&name, bytes) {
                crate::web::download(&name, bytes);
            }
        }
        // every file is kept in the browser's storage, so it is still there after the tab closes
        crate::web::db_put(&k, bytes);
    }

    pub fn read<P: AsRef<Path>>(p: P) -> io::Result<Vec<u8>> {
        get(p.as_ref()).map(|b| b.to_vec())
    }
    pub fn read_to_string<P: AsRef<Path>>(p: P) -> io::Result<String> {
        String::from_utf8(read(p)?).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }
    pub fn write<P: AsRef<Path>, C: AsRef<[u8]>>(p: P, c: C) -> io::Result<()> {
        put(p.as_ref(), c.as_ref().to_vec());
        Ok(())
    }
    pub fn create_dir_all<P: AsRef<Path>>(_: P) -> io::Result<()> {
        Ok(())
    }
    pub fn remove_file<P: AsRef<Path>>(p: P) -> io::Result<()> {
        let k = key(p.as_ref());
        files().plock().remove(&k);
        if web_sys::window().is_some() {
            crate::web::db_delete(&k);
        } else {
            WAITING.plock().push((PathBuf::from(k), None));
        }
        Ok(())
    }
    pub fn remove_dir<P: AsRef<Path>>(_: P) -> io::Result<()> {
        Ok(())
    }
    #[allow(dead_code)]
    pub fn rename<P: AsRef<Path>, Q: AsRef<Path>>(a: P, b: Q) -> io::Result<()> {
        let v = files().plock().get(&key(a.as_ref())).cloned().ok_or_else(|| not_found(a.as_ref()))?;
        remove_file(a.as_ref())?;
        put(b.as_ref(), v.to_vec());
        Ok(())
    }
    pub fn canonicalize<P: AsRef<Path>>(p: P) -> io::Result<PathBuf> {
        Ok(PathBuf::from(key(p.as_ref())))
    }

    pub struct Metadata(u64);
    impl Metadata {
        pub fn len(&self) -> u64 {
            self.0
        }
    }
    pub fn metadata<P: AsRef<Path>>(p: P) -> io::Result<Metadata> {
        get(p.as_ref()).map(|b| Metadata(b.len() as u64))
    }

    pub struct DirEntry(PathBuf);
    impl DirEntry {
        pub fn path(&self) -> PathBuf {
            self.0.clone()
        }
    }
    pub type ReadDir = std::vec::IntoIter<io::Result<DirEntry>>;
    pub fn read_dir<P: AsRef<Path>>(p: P) -> io::Result<ReadDir> {
        let mut dir = key(p.as_ref());
        if !dir.ends_with('/') {
            dir.push('/');
        }
        let v: Vec<io::Result<DirEntry>> = files()
            .lock()
            .unwrap()
            .keys()
            .filter(|k| k.starts_with(&dir) && !k[dir.len()..].contains('/'))
            .map(|k| Ok(DirEntry(PathBuf::from(k))))
            .collect();
        Ok(v.into_iter())
    }

    /// A file being read or written; a written one is stored when it is dropped.
    pub struct File {
        path: PathBuf,
        buf: Cursor<Vec<u8>>,
        writing: bool,
    }
    impl File {
        pub fn create<P: AsRef<Path>>(p: P) -> io::Result<File> {
            Ok(File { path: p.as_ref().to_path_buf(), buf: Cursor::new(Vec::new()), writing: true })
        }
        pub fn open<P: AsRef<Path>>(p: P) -> io::Result<File> {
            let b = get(p.as_ref())?;
            Ok(File { path: p.as_ref().to_path_buf(), buf: Cursor::new(b.to_vec()), writing: false })
        }
    }
    impl Read for File {
        fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
            self.buf.read(out)
        }
    }
    impl Write for File {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.buf.write(b)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    impl Seek for File {
        fn seek(&mut self, s: SeekFrom) -> io::Result<u64> {
            self.buf.seek(s)
        }
    }
    impl Drop for File {
        fn drop(&mut self) {
            if self.writing {
                put(&self.path, std::mem::take(self.buf.get_mut()));
            }
        }
    }
}
