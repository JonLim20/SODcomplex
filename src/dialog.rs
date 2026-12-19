//! File dialogs, on the desktop and in the browser.
//!
//! On the desktop this is `rfd::FileDialog`. In the browser it has the same builder methods:
//!
//! - `save_file` / `pick_folder` answer at once with a path under `/downloads/`; whatever is
//!   written there is downloaded by the browser (see `vfs`);
//! - `pick_file` / `pick_files` open the browser's file chooser and answer `None` straight away,
//!   because the browser hands the files over later. When they arrive they are put under
//!   `/uploads/` and queued with the dialog's key (its title, or else its first filter's name);
//!   the app collects them each frame with `take_picked` and does what the button would have.

#[cfg(not(target_arch = "wasm32"))]
pub use rfd::FileDialog;

/// Files the browser has handed over since the last call: (dialog key, paths). Always empty on
/// the desktop, where the dialogs answer straight away.
#[cfg(not(target_arch = "wasm32"))]
pub fn take_picked() -> Vec<(String, Vec<std::path::PathBuf>)> {
    Vec::new()
}

#[cfg(target_arch = "wasm32")]
pub use web::*;

#[cfg(target_arch = "wasm32")]
mod web {
    use crate::threads::PLock;
    use std::path::PathBuf;
    use std::sync::Mutex;

    static PICKED: Mutex<Vec<(String, Vec<PathBuf>)>> = Mutex::new(Vec::new());

    pub fn take_picked() -> Vec<(String, Vec<PathBuf>)> {
        // the page also hands over the downloads that workers saved since the last frame
        crate::vfs::flush();
        crate::web::show_waiting_files();
        std::mem::take(&mut *PICKED.plock())
    }

    /// Queue paths for `take_picked`, as if a dialog with this key had answered.
    pub fn queue_picked(key: &str, paths: Vec<PathBuf>) {
        PICKED.plock().push((key.to_string(), paths));
    }

    #[derive(Default)]
    pub struct FileDialog {
        title: Option<String>,
        first_filter: Option<String>,
        extensions: Vec<String>,
        file_name: Option<String>,
    }

    impl FileDialog {
        pub fn new() -> Self {
            Self::default()
        }
        pub fn add_filter(mut self, name: impl Into<String>, extensions: &[impl ToString]) -> Self {
            if self.first_filter.is_none() {
                self.first_filter = Some(name.into());
            }
            self.extensions.extend(extensions.iter().map(|e| e.to_string()));
            self
        }
        pub fn set_title(mut self, t: impl Into<String>) -> Self {
            self.title = Some(t.into());
            self
        }
        pub fn set_file_name(mut self, n: impl Into<String>) -> Self {
            self.file_name = Some(n.into());
            self
        }
        fn key(&self) -> String {
            self.title.clone().or_else(|| self.first_filter.clone()).unwrap_or_default()
        }
        pub fn save_file(self) -> Option<PathBuf> {
            let name = self.file_name.unwrap_or_else(|| "sodcomplex_file".into());
            Some(PathBuf::from(format!("/downloads/{name}")))
        }
        pub fn pick_folder(self) -> Option<PathBuf> {
            Some(PathBuf::from("/downloads"))
        }
        pub fn pick_file(self) -> Option<PathBuf> {
            self.choose(false);
            None
        }
        pub fn pick_files(self) -> Option<Vec<PathBuf>> {
            self.choose(true);
            None
        }
        fn choose(self, multiple: bool) {
            let key = self.key();
            let accept: Vec<String> = self.extensions.iter().map(|e| format!(".{e}")).collect();
            crate::web::choose_files(&accept.join(","), multiple, move |got| {
                let paths: Vec<PathBuf> = got.into_iter().map(|(name, bytes)| crate::vfs::add_upload(&name, bytes)).collect();
                if !paths.is_empty() {
                    PICKED.plock().push((key, paths));
                }
            });
        }
    }
}
