//! Data credits: which downloaded data the scene uses now, so every export can carry the
//! credit its providers ask for.
//!
//! Opening a file notes its source from the attributions file saved beside it by Get data
//! (`<name>_attribution.txt`), or from the built-in sample it came from. Saving a picture,
//! video or web page then writes `<name>_credits.txt` beside it (on the desktop; in the browser,
//! where every file becomes a download, the credit goes in the Output panel instead).

use crate::fetch::Source;
use crate::threads::PLock;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// What a credit is for: the elevation data, or the imagery laid over it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Elevation = 0,
    Imagery = 1,
}

static NOW: Mutex<[Option<Source>; 2]> = Mutex::new([None, None]);

/// Set (or clear) the source behind the elevation or the imagery.
pub fn set(role: Role, src: Option<Source>) {
    NOW.plock()[role as usize] = src;
}

/// The source named in a Get data attributions file ("Source: <name> (<licence>)").
pub fn source_in(attribution: &str) -> Option<Source> {
    let line = attribution.lines().find(|l| l.starts_with("Source: "))?;
    Source::ALL.into_iter().find(|s| line.starts_with(&format!("Source: {} (", s.about().0)))
}

/// A file was just opened as the elevation or the imagery: note its source, read from the
/// attributions file beside it (none: nothing to credit for that role).
pub fn note_file(path: &Path, role: Role) {
    let src = crate::vfs::read_to_string(crate::fetch::attribution_path(path)).ok().and_then(|t| source_in(&t));
    set(role, src);
}

/// A built-in sample was just loaded as the elevation.
pub fn note_sample(kind: &str) {
    set(Role::Elevation, if kind == "suungaaciq" { Some(Source::Gmrt) } else { None });
}

/// The credit lines the scene needs now (none when it uses no downloaded data).
pub fn lines() -> Vec<&'static str> {
    let now = *NOW.plock();
    let mut out: Vec<&'static str> = Vec::new();
    for s in now.into_iter().flatten() {
        let c = s.about().2;
        if !out.contains(&c) {
            out.push(c);
        }
    }
    out
}

/// Whether the scene uses non-commercial (share-alike) data.
pub fn non_commercial() -> bool {
    NOW.plock().iter().flatten().any(|s| *s == Source::S2_2024)
}

/// The credits file for an export: `<name>_credits.txt` beside a file, or CREDITS.txt in a folder.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub fn credits_path(export: &Path, folder: bool) -> PathBuf {
    if folder {
        return export.join("CREDITS.txt");
    }
    let stem = export.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "export".into());
    export.with_file_name(format!("{stem}_credits.txt"))
}

/// The text of the credits file for an export.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub fn file_text(export: &Path) -> Option<String> {
    let now = *NOW.plock();
    let used: Vec<Source> = now.into_iter().flatten().collect();
    if used.is_empty() {
        return None;
    }
    let name = export.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let mut t = format!("DATA CREDITS for {name}\r\n======================================================================\r\nThis was made with SODcomplex from the data below. Give this credit wherever you show or share it.\r\n");
    for &s in &used {
        let (n, licence, _) = s.about();
        t.push_str(&format!("\r\n{n} ({licence})\r\n{}\r\n", crate::fetch::citation(s).replace('\n', "\r\n")));
    }
    if used.contains(&Source::S2_2024) {
        t.push_str("\r\nThe 2024 imagery is licensed for non-commercial use only: share work made with it under CC BY-NC-SA 4.0 too.\r\n");
    }
    Some(t)
}

/// After an export is saved: write its credits file (desktop) and return a line for the Output
/// panel giving the credit (None when the scene uses no downloaded data).
pub fn after_export(export: &Path, folder: bool) -> Option<String> {
    let lines = lines();
    if lines.is_empty() {
        return None;
    }
    let credit = lines.join("; ");
    let nc = if non_commercial() { " Non-commercial use only (CC BY-NC-SA 4.0)." } else { "" };
    #[cfg(not(target_arch = "wasm32"))]
    {
        let p = credits_path(export, folder);
        if let Some(t) = file_text(export) {
            if crate::vfs::write(&p, t).is_ok() {
                return Some(format!("Data credit (saved in {}; give it wherever you share this): {credit}.{nc}", p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()));
            }
        }
    }
    let _ = (export, folder);
    Some(format!("Data credit (give it wherever you share this): {credit}.{nc}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credits_follow_the_opened_files() {
        let dir = crate::vfs::temp_dir().join(format!("sod_credit_test_{}", std::process::id()));
        let _ = crate::vfs::create_dir_all(&dir);
        let sq = crate::fetch::Square::new(-15.744, 29.199, 15.0);
        let img = dir.join("img.tif");
        crate::fetch::write_attribution(&img, &sq, Source::S2_2024, 10, 10.0).unwrap();
        let dem = dir.join("dem.tif");
        crate::fetch::write_attribution(&dem, &sq, Source::Terrarium, 10, 30.0).unwrap();
        note_file(&dem, Role::Elevation);
        note_file(&img, Role::Imagery);
        let l = lines();
        assert_eq!(l.len(), 2);
        assert!(l[1].starts_with("EOxCloudless"));
        assert!(non_commercial());
        let out = dir.join("render.png");
        let msg = after_export(&out, false).unwrap();
        assert!(msg.contains("EOxCloudless") && msg.contains("Non-commercial"), "{msg}");
        let t = crate::vfs::read_to_string(credits_path(&out, false)).unwrap();
        assert!(t.contains("Terrain Tiles") && t.contains("CC BY-NC-SA 4.0"), "{t}");
        // a file with no attributions file clears its role
        note_file(&dir.join("plain.png"), Role::Imagery);
        assert!(!non_commercial() && lines().len() == 1);
        note_sample("kayira");
        assert!(lines().is_empty() && after_export(&out, false).is_none());
    }
}
