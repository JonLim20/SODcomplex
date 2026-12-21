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
//! - a file written under `/downloads/` (where the web "save" dialog points) is also written to
//!   the save folder the person chose, or else handed to the browser (the "manual save
//!   location"); a file and its credits or attribution file go there together as one .zip;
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

/// The companion text files written straight after a file: `<stem>_attribution.txt` (Get data)
/// and `<stem>_credits.txt` (exports).
const COMPANIONS: [&str; 2] = ["_attribution.txt", "_credits.txt"];

/// Group files saved together: a file and its companion (credits or attribution) file become one
/// group named `<stem>.zip`; every other file is a group of its own, under its own name.
/// Order is kept (by each group's first file).
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) fn pair_companions(files: Vec<(String, Vec<u8>)>) -> Vec<(String, Vec<(String, Vec<u8>)>)> {
    let stem = |n: &str| n.rsplit_once('.').map(|(a, _)| a.to_string()).unwrap_or_else(|| n.to_string());
    let companion_of = |n: &str| COMPANIONS.iter().find_map(|c| n.strip_suffix(c).map(|s| s.to_string()));
    let mut groups: Vec<(String, Vec<(String, Vec<u8>)>)> = Vec::new();
    // the main files first, so a companion finds its file whichever was written first
    let (comps, mains): (Vec<_>, Vec<_>) = files.into_iter().partition(|(n, _)| companion_of(n).is_some());
    for f in mains {
        groups.push((f.0.clone(), vec![f]));
    }
    for c in comps {
        let s = companion_of(&c.0).unwrap_or_default();
        match groups.iter_mut().find(|(_, g)| g.len() == 1 && companion_of(&g[0].0).is_none() && stem(&g[0].0) == s) {
            Some(g) => {
                g.0 = format!("{s}.zip");
                g.1.push(c);
            }
            None => groups.push((c.0.clone(), vec![c])),
        }
    }
    groups
}

/// A .zip of `files` (stored, not compressed: pictures and GeoTIFFs are compressed already).
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) fn zip_stored(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    let le16 = |v: &mut Vec<u8>, x: u16| v.extend_from_slice(&x.to_le_bytes());
    let le32 = |v: &mut Vec<u8>, x: u32| v.extend_from_slice(&x.to_le_bytes());
    for (name, bytes) in files {
        let mut crc = flate2::Crc::new();
        crc.update(bytes);
        let crc = crc.sum();
        let offset = out.len() as u32;
        let n = name.as_bytes();
        // local header: version 2.0, UTF-8 names, stored, DOS date 1 Jan 1980
        le32(&mut out, 0x0403_4b50);
        for x in [20u16, 0x0800, 0, 0, 0x21] {
            le16(&mut out, x);
        }
        for x in [crc, bytes.len() as u32, bytes.len() as u32] {
            le32(&mut out, x);
        }
        le16(&mut out, n.len() as u16);
        le16(&mut out, 0);
        out.extend_from_slice(n);
        out.extend_from_slice(bytes);
        le32(&mut central, 0x0201_4b50);
        for x in [20u16, 20, 0x0800, 0, 0, 0x21] {
            le16(&mut central, x);
        }
        for x in [crc, bytes.len() as u32, bytes.len() as u32] {
            le32(&mut central, x);
        }
        for x in [n.len() as u16, 0, 0, 0, 0] {
            le16(&mut central, x);
        }
        le32(&mut central, 0);
        le32(&mut central, offset);
        central.extend_from_slice(n);
    }
    let start = out.len() as u32;
    out.extend_from_slice(&central);
    le32(&mut out, 0x0605_4b50);
    for x in [0u16, 0, files.len() as u16, files.len() as u16] {
        le16(&mut out, x);
    }
    le32(&mut out, central.len() as u32);
    le32(&mut out, start);
    le16(&mut out, 0);
    out
}

#[cfg(test)]
mod zip_tests {
    use super::*;

    fn f(n: &str) -> (String, Vec<u8>) {
        (n.to_string(), n.as_bytes().to_vec())
    }

    #[test]
    fn pairs_a_file_with_its_credits() {
        let g = pair_companions(vec![f("a_dem_30m.tif"), f("a_dem_30m_attribution.txt"), f("pic.png"), f("pic_credits.txt"), f("lone.txt")]);
        let names: Vec<_> = g.iter().map(|(n, p)| (n.as_str(), p.len())).collect();
        assert_eq!(names, vec![("a_dem_30m.zip", 2), ("pic.zip", 2), ("lone.txt", 1)]);
        // a companion with no file beside it goes on its own
        let g = pair_companions(vec![f("x_credits.txt")]);
        assert_eq!(g[0].0, "x_credits.txt");
    }

    #[test]
    fn zip_is_readable() {
        let z = zip_stored(&[f("a.png"), f("a_credits.txt")]);
        if let Ok(out) = std::env::var("SOD_ZIP_TEST_OUT") {
            std::fs::write(out, &z).unwrap();
        }
        // end record says two files, and each name and its bytes are in the archive
        assert_eq!(&z[z.len() - 22..z.len() - 18], &[0x50, 0x4b, 5, 6]);
        assert_eq!(u16::from_le_bytes([z[z.len() - 12], z[z.len() - 11]]), 2);
        assert!(z.windows(13).any(|w| w == b"a_credits.txt"));
    }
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
            // into the save folder the person chose, if any; else the manual save location
            // (handed to the browser a moment later, so a file and its credits come as one)
            if !crate::web::write_to_save_folder(&name, bytes) {
                to_manual(name, bytes.to_vec());
            }
        }
        // every file is kept in the browser's storage, so it is still there after the tab closes
        crate::web::db_put(&k, bytes);
    }

    /// Files for the manual save location, waiting a moment so that a picture or data file and
    /// its credits or attribution file (written straight after it) go to the browser together.
    static MANUAL: Mutex<Vec<(String, Vec<u8>)>> = Mutex::new(Vec::new());

    fn to_manual(name: String, bytes: Vec<u8>) {
        let mut m = MANUAL.plock();
        m.retain(|(n, _)| *n != name);
        m.push((name, bytes));
        if m.len() == 1 {
            drop(m);
            crate::web::after(300, hand_over_manual);
        }
    }

    fn hand_over_manual() {
        // take in any file a worker saved since the last frame (an attribution file written just
        // after its data, say), so it goes with its file
        flush();
        let files = std::mem::take(&mut *MANUAL.plock());
        for (name, parts) in super::pair_companions(files) {
            if parts.len() == 1 {
                crate::web::download(&parts[0].0, &parts[0].1);
            } else {
                crate::web::download(&name, &super::zip_stored(&parts));
            }
        }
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
