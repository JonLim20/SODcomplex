//! Making point features by clicking: Vector layers → New point layer… asks where to keep the
//! points (a GeoJSON file), then each click on the 2D map or the 3D model asks for the point's
//! name and class and adds it to the file. The layer is an ordinary vector layer, so its points
//! can be raised into 3D, labelled and coloured by class like any loaded file.

use super::JApp;
use crate::vector::{Crs, Feature, Kind, VectorData};
use eframe::egui::{self, Color32, RichText};
use std::path::PathBuf;
use std::sync::Arc;

/// A point layer being added to.
pub struct PointEdit {
    /// the file the points are kept in
    pub path: PathBuf,
    /// a clicked place waiting for its name and class: map coordinates in the file's system
    pub pending: Option<[f64; 2]>,
    pub name: String,
    pub class: String,
    /// the name box gets the keyboard when the window opens
    pub focus: bool,
}

impl JApp {
    /// The coordinate system new points are kept in: the elevation data's own.
    pub(super) fn point_crs(&self) -> Crs {
        match &self.geo {
            Some(g) if g.crs == Crs::Unknown => {
                let x1 = g.x0 + g.dx * g.w as f64;
                let y1 = g.y0 - g.dy * g.h as f64;
                if g.x0 >= -181.0 && x1 <= 361.0 && g.y0 <= 91.0 && y1 >= -91.0 {
                    Crs::Geographic
                } else {
                    Crs::Unknown
                }
            }
            Some(g) => g.crs,
            None => Crs::Cells,
        }
    }

    /// Vector layers → New point layer…: choose the file, then start adding points.
    pub(super) fn new_point_layer(&mut self) {
        // the browser keeps the points in its own storage (a download for every point added
        // would leave a new file on the computer each time); "Download points" saves a copy
        #[cfg(target_arch = "wasm32")]
        {
            // Chrome and Edge: the person chooses the file's name and place on their computer
            // once, and it is saved again there as each point is added
            if crate::web::can_pick_save_file() {
                crate::web::pick_save_file("my_points.geojson", |got| {
                    let Some((id, name)) = got else { return };
                    let p = PathBuf::from(format!("/local/points/{name}"));
                    crate::vfs::link_chosen_file(&p, id);
                    crate::dialog::queue_picked("New point layer", vec![p]);
                });
                return;
            }
            // other browsers (Safari, Firefox): ask for the file's name; the points are kept in
            // the browser while they are added, and the file is downloaded once with that name
            // when editing stops (or with "Download points" at any time)
            let asked = web_sys::window().and_then(|w| w.prompt_with_message_and_default("Name for the points file (it is downloaded when you press Stop editing):", "my_points").ok().flatten());
            let Some(asked) = asked else { return };
            let stem: String = asked.trim().trim_end_matches(".geojson").chars().map(|c| if "/\\:*?\"<>|".contains(c) { '_' } else { c }).collect();
            let stem = if stem.is_empty() { "my_points".to_string() } else { stem };
            let mut k = 1;
            let p = loop {
                let name = if k == 1 { format!("{stem}.geojson") } else { format!("{stem}_{k}.geojson") };
                let p = PathBuf::from(format!("/local/points/{name}"));
                let taken = crate::vfs::metadata(&p).is_ok() || self.map.vectors.iter().any(|l| l.data.path == p.display().to_string());
                if !taken {
                    break p;
                }
                k += 1;
            };
            self.start_point_layer(p);
            return;
        }
        #[allow(unreachable_code)]
        let Some(p) = crate::dialog::FileDialog::new().add_filter("GeoJSON points", &["geojson"]).set_file_name("my_points.geojson").save_file() else { return };
        self.start_point_layer(p);
    }

    /// In the browser, a point layer from anywhere else (an opened file, or one an older version
    /// of the page kept as a download) moves into the browser's storage before points are added,
    /// so that adding a point never downloads a new copy of the file.
    #[cfg(target_arch = "wasm32")]
    fn keep_points_in_browser(&mut self, path: &str) -> String {
        if path.starts_with("/local/") {
            return path.to_string();
        }
        let name = std::path::Path::new(path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "my_points.geojson".into());
        let to = format!("/local/points/{name}");
        let moved = crate::vfs::read(path).and_then(|b| crate::vfs::write(&to, b));
        if moved.is_err() {
            return path.to_string();
        }
        for l in self.map.vectors.iter_mut().filter(|l| l.data.path == path) {
            let mut d = (*l.data).clone();
            d.path = to.clone();
            l.data = Arc::new(d);
        }
        self.code = self.make_code();
        self.code_snapshot = self.code.clone();
        to
    }

    /// Tells the person the layer is ready for points (and, in the browser, where they are kept).
    fn points_ready_note(&mut self, path: &std::path::Path) {
        #[cfg(target_arch = "wasm32")]
        let msg = if crate::vfs::has_chosen_file(path) {
            format!("Ready: click the map to add points. Each point is saved to {} on your computer.", path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default())
        } else {
            "Ready: click the map to add points. They are kept in this browser while you add them (nothing is downloaded per point); Stop editing downloads the file once, and \"Download points\" does at any time.".to_string()
        };
        #[cfg(not(target_arch = "wasm32"))]
        let msg = {
            let _ = path;
            "Ready: click the map to add points. Each point is saved to the layer's file.".to_string()
        };
        self.output.push((msg.clone(), false));
        self.toast = Some((msg, web_time::Instant::now()));
    }

    /// Stop placing points. In a browser that can't keep a chosen file up to date, the points
    /// file is downloaded once now, so the person has it on their computer.
    pub(super) fn stop_point_edit(&mut self) {
        let Some(pe) = self.point_edit.take() else { return };
        #[cfg(target_arch = "wasm32")]
        {
            let p = pe.path.display().to_string();
            if p.starts_with("/local/") && !crate::vfs::has_chosen_file(&pe.path) {
                self.download_points(&p);
            }
        }
        let _ = pe;
    }

    /// The browser's "Download points": a copy of a point layer's file, as a download.
    #[cfg(target_arch = "wasm32")]
    pub(super) fn download_points(&mut self, path: &str) {
        let name = std::path::Path::new(path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "points.geojson".into());
        match crate::vfs::read(path).and_then(|b| crate::vfs::write(format!("/downloads/{name}"), b)) {
            Ok(()) => self.output.push((format!("Downloaded the points as {name}"), false)),
            Err(e) => self.output.push((format!("Could not download the points: {e}"), true)),
        }
    }

    /// For checking point layers without clicking (JT_POINT_TEST=<file.geojson>): make the layer,
    /// add three points of two classes through the same steps a click and the window take, and
    /// show the key.
    pub(super) fn point_test(&mut self, path: PathBuf) {
        self.start_point_layer(path);
        for (u, v, name, class) in [(0.3f32, 0.4f32, "Well A", "well"), (0.55, 0.5, "Village B", "village"), (0.7, 0.35, "Well C", "well")] {
            self.point_clicked(u, v);
            if let Some(p) = self.point_edit.as_mut().and_then(|pe| pe.pending.take()) {
                self.add_point(p, name.into(), class.into());
            }
        }
        self.legend.on_3d = true;
        self.legend.on_map = true;
    }

    /// Make a new, empty point file and start adding points to it.
    pub(super) fn start_point_layer(&mut self, mut p: PathBuf) {
        if p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()) != Some("geojson".into()) {
            p.set_extension("geojson");
        }
        let name = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "points".into());
        let d = VectorData { name, path: String::new(), fields: vec!["name".into(), "class".into()], features: Vec::new(), crs: self.point_crs() };
        if let Err(e) = crate::vector::write_points_geojson(&d, &p) {
            self.output.push((format!("Could not make the point file {}: {e}", p.display()), true));
            return;
        }
        self.add_vector_file(&p);
        // labels from the name and a colour for each class (each its own line in the key)
        // straight away
        let full = crate::vector::full_path(&p);
        let Some(l) = self.map.vectors.iter_mut().find(|l| l.data.path == full) else {
            self.output.push((format!("Could not add the point layer {} to the map.", p.display()), true));
            return;
        };
        l.style.label_field = Some("name".into());
        l.style.color_by = Some("class".into());
        let data = l.data.clone();
        l.style.refresh_categories(&data);
        self.output.push((format!("New point layer {}: click the 2D map or the 3D model to add points; Stop editing when done.", p.display()), false));
        self.points_ready_note(&p);
        self.point_edit = Some(PointEdit { path: p, pending: None, name: String::new(), class: String::new(), focus: false });
        self.tab = super::Tab::Map;
        // the new layer shows in the panel straight away, on the panel's map
        self.tab_vectors_open = true;
        self.custom_tex = None;
        self.map_override = None;
    }

    /// Start adding points to a layer already on the map (a GeoJSON point file).
    pub(super) fn edit_point_layer(&mut self, path: &str) {
        #[cfg(target_arch = "wasm32")]
        let path = &self.keep_points_in_browser(path);
        self.points_ready_note(std::path::Path::new(path));
        self.point_edit = Some(PointEdit { path: PathBuf::from(path), pending: None, name: String::new(), class: String::new(), focus: false });
        self.custom_tex = None;
        self.map_override = None;
    }

    /// A place on the shown map (u across, v down, 0..1 of the shown grid) → the original grid's
    /// fractions (undoing the panel's swap and flip) → map coordinates in the file's system.
    pub(super) fn point_at(&self, u: f32, v: f32) -> [f64; 2] {
        let (u, v) = (u.clamp(0.0, 1.0) as f64, v.clamp(0.0, 1.0) as f64);
        let v = if self.flip { 1.0 - v } else { v };
        let (uo, vo) = if self.swap { (v, u) } else { (u, v) };
        match &self.geo {
            Some(g) => [g.x0 + uo * g.dx * g.w as f64, g.y0 - vo * g.dy * g.h as f64],
            None => [uo * self.original.w as f64, -vo * self.original.h as f64],
        }
    }

    /// The click handler shared by the 2D map and the 3D view.
    pub(super) fn point_clicked(&mut self, u: f32, v: f32) {
        let p = self.point_at(u, v);
        if let Some(pe) = &mut self.point_edit {
            pe.pending = Some(p);
            pe.name.clear();
            pe.focus = true;
        }
    }

    /// The bar over the 2D map / 3D view while adding points.
    pub(super) fn point_hint(&mut self, painter: &egui::Painter, at: egui::Pos2) {
        if self.wizard_on() {
            painter.text(at, egui::Align2::LEFT_TOP, "Click a spot to name it", egui::FontId::proportional(14.0), Color32::from_rgb(20, 34, 43));
            return;
        }
        if let Some(pe) = &self.point_edit {
            let n = self.point_layer_index().map(|i| self.map.vectors[i].data.features.len()).unwrap_or(0);
            painter.text(
                at,
                egui::Align2::LEFT_TOP,
                format!("Adding points to {} ({n} so far): click to place a point", pe.path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()),
                egui::FontId::proportional(14.0),
                Color32::from_rgb(200, 90, 0),
            );
        }
    }

    /// The file being edited (as layers name their files), if any.
    pub(super) fn editing_file(&self) -> Option<String> {
        self.point_edit.as_ref().map(|pe| crate::vector::full_path(&pe.path))
    }

    /// Take a wrong point out of a layer and its file.
    pub(super) fn delete_point(&mut self, layer: usize, feature: usize) {
        let Some(l) = self.map.vectors.get(layer) else { return };
        if feature >= l.data.features.len() {
            return;
        }
        let mut d = (*l.data).clone();
        let gone = d.field_index("name").and_then(|i| d.features[feature].attrs.get(i).cloned()).unwrap_or_default();
        d.features.remove(feature);
        let path = std::path::PathBuf::from(&d.path);
        if let Err(e) = crate::vector::write_points_geojson(&d, &path) {
            self.output.push((format!("Could not save the points to {}: {e}", path.display()), true));
        }
        let placed = self.place_layer(&d);
        let l = &mut self.map.vectors[layer];
        l.data = Arc::new(d);
        l.placed = placed;
        let data = l.data.clone();
        l.style.refresh_categories(&data);
        self.custom_tex = None;
        self.map_override = None;
        self.output.push((format!("Deleted the point \"{gone}\"."), false));
    }

    fn point_layer_index(&self) -> Option<usize> {
        let pe = self.point_edit.as_ref()?;
        let full = crate::vector::full_path(&pe.path);
        self.map.vectors.iter().position(|l| l.data.path == full)
    }

    /// The window asking for a new point's name and class.
    pub(super) fn point_window(&mut self, ctx: &egui::Context) {
        let Some(pe) = &self.point_edit else { return };
        if pe.pending.is_none() {
            return;
        }
        // the classes used so far, to pick from
        let classes: Vec<String> = self
            .point_layer_index()
            .map(|i| self.map.vectors[i].data.unique_values("class").into_iter().filter(|c| !c.is_empty()).collect())
            .unwrap_or_default();
        let simple = self.wizard_on();
        let (mut add, mut cancel) = (false, false);
        let pe = self.point_edit.as_mut().unwrap();
        egui::Window::new(RichText::new(if simple { "What is here?" } else { "New point" }).strong())
            .id(egui::Id::new("point_window"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                egui::Grid::new("point_grid").num_columns(2).show(ui, |ui| {
                    ui.label("Name");
                    let r = ui.add(egui::TextEdit::singleline(&mut pe.name).desired_width(220.0).hint_text("e.g. Summit"));
                    if pe.focus {
                        r.request_focus();
                        pe.focus = false;
                    }
                    ui.end_row();
                    if !simple {
                        ui.label("Class");
                        ui.add(egui::TextEdit::singleline(&mut pe.class).desired_width(220.0).hint_text("e.g. peak, village, well"));
                        ui.end_row();
                    }
                });
                if !classes.is_empty() && !simple {
                    ui.horizontal_wrapped(|ui| {
                        ui.small("Used so far:");
                        for c in &classes {
                            if ui.small_button(c).clicked() {
                                pe.class = c.clone();
                            }
                        }
                    });
                }
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button(RichText::new(if simple { "Add name" } else { "Add point" }).strong()).clicked() || ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        add = true;
                    }
                    if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        cancel = true;
                    }
                });
            });
        if cancel {
            pe.pending = None;
        } else if add {
            let p = pe.pending.take().unwrap();
            let (name, class) = (pe.name.trim().to_string(), pe.class.trim().to_string());
            self.add_point(p, name, class);
        }
    }

    /// Add a point to the layer being edited, keep it in its file, and show it.
    fn add_point(&mut self, p: [f64; 2], name: String, class: String) {
        let Some(i) = self.point_layer_index() else {
            self.output.push(("The point layer isn't on the map any more; start a new one.".into(), true));
            self.point_edit = None;
            return;
        };
        let path = self.point_edit.as_ref().map(|pe| pe.path.clone()).unwrap();
        self.wiz_mark();
        let mut d = (*self.map.vectors[i].data).clone();
        for f in ["name", "class"] {
            if d.field_index(f).is_none() {
                d.fields.push(f.into());
                for ft in d.features.iter_mut() {
                    ft.attrs.push(String::new());
                }
            }
        }
        let mut attrs = vec![String::new(); d.fields.len()];
        attrs[d.field_index("name").unwrap()] = name.clone();
        attrs[d.field_index("class").unwrap()] = class;
        d.features.push(Feature { kind: Kind::Point, parts: vec![vec![p]], attrs });
        if let Err(e) = crate::vector::write_points_geojson(&d, &path) {
            self.output.push((format!("Could not save the points to {}: {e}", path.display()), true));
        }
        let placed = self.place_layer(&d);
        let l = &mut self.map.vectors[i];
        l.data = Arc::new(d);
        l.placed = placed;
        // a new class gets its own colour (and its own line in the key)
        let data = l.data.clone();
        l.style.refresh_categories(&data);
        // show the panel's map, where the points are drawn (not a picture the code made)
        self.custom_tex = None;
        self.map_override = None;
        self.output.push((format!("Added the point \"{name}\"."), false));
    }
}
