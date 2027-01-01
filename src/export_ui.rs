//! The Export menu: each item opens a window with its options, and only then asks where to
//! save. Also the project and autosave helpers the File menu and the panel use.

use super::{color_row, reset_button, JApp};
use eframe::egui::{self, Color32, RichText};
use std::path::Path;

/// What the Export menu can make.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportKind {
    Map,
    Snapshot,
    HighQuality,
    Turntable,
    Obj,
    Stl,
    Html,
}

impl ExportKind {
    pub const ALL: [ExportKind; 7] = [ExportKind::Map, ExportKind::Snapshot, ExportKind::HighQuality, ExportKind::Turntable, ExportKind::Html, ExportKind::Obj, ExportKind::Stl];

    pub fn title(self) -> &'static str {
        match self {
            ExportKind::Map => "2D map as PNG",
            ExportKind::Snapshot => "3D snapshot as PNG",
            ExportKind::HighQuality => "High-quality render",
            ExportKind::Turntable => "Turntable animation",
            ExportKind::Obj => "3D model (OBJ + texture)",
            ExportKind::Stl => "3D print file (STL)",
            ExportKind::Html => "Export as HTML (web page)",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            ExportKind::Map => "save_png(): the flat shaded map at full resolution.",
            ExportKind::Snapshot => "render_snapshot(): the 3D view as a picture, as it looks now.",
            ExportKind::HighQuality => "render_highquality(): ray-traced sun and sky light, soft shadows on a lit ground, deep water. Takes a little while.",
            ExportKind::Turntable => "render_movie(): the camera circles the model, saved as an MP4 video, an animated GIF or numbered PNG frames.",
            ExportKind::Obj => "save_obj(): the 3D model with the map as its texture, for other 3D programs.",
            ExportKind::Stl => "save_3dprint(): a closed solid for 3D printing.",
            ExportKind::Html => "save_html(): the 3D scene as one web page anyone can turn and zoom in a browser. Double-click the file to open it, or put it online (GitHub Pages, Google Sites...). It starts from the view as it is now.",
        }
    }

    pub fn go_label(self) -> &'static str {
        match self {
            ExportKind::HighQuality => "Render…",
            ExportKind::Turntable => "Make the film…",
            _ => "Save…",
        }
    }
}

impl JApp {
    /// File → Open project: load a saved project into the code box and run it.
    pub(super) fn open_project_dialog(&mut self) {
        if let Some(p) = crate::dialog::FileDialog::new().add_filter("SODcomplex project", &["R", "r", "txt"]).pick_file() {
            self.open_project_path(&p);
        }
    }

    pub(super) fn open_project_path(&mut self, p: &std::path::Path) {
        if self.wizard_on() {
            self.wiz_open_project(p);
            return;
        }
        match crate::vfs::read_to_string(p) {
            Ok(code) => {
                // (only a project with a title names one)
                self.extras = Default::default();
                self.output.push((format!("Opened project {}", p.display()), false));
                // in the browser, saving goes to a download rather than back over the opened file
                if !cfg!(target_arch = "wasm32") {
                    self.project_path = Some(p.to_path_buf());
                }
                self.last_saved_code = String::new();
                self.code = code;
                self.run_code();
            }
            Err(e) => self.output.push((format!("Could not open {}: {e}", p.display()), true)),
        }
    }

    pub(super) fn open_last_autosave(&mut self) {
        let p = Self::autosave_file();
        match crate::vfs::read_to_string(&p) {
            Ok(code) => {
                self.output.push((format!("Opened the autosave {}", p.display()), false));
                self.code = code;
                self.run_code();
            }
            Err(_) => self.output.push(("There is no autosave yet.".into(), false)),
        }
    }

    /// The autosave line at the top of the panel.
    pub(super) fn autosave_row(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            let tip = if cfg!(target_arch = "wasm32") {
                "Save the project by itself every few minutes when something has changed. Off at first: tick it to turn it on. \
                 In the browser the autosave is kept in this browser's storage, which lasts after the tab is closed or reloaded (File → Open the last autosave brings it back). \
                 If you try to close the tab with changes not yet kept, the browser asks first. Save project still downloads a copy you can keep or share"
            } else {
                "Save the project by itself every few minutes when something has changed: to the project's file once it has one, \
                 otherwise to Documents\\SODcomplex\\autosave_sodcomplex.R (File → Open the last autosave brings it back). \
                 Off at first: tick it to turn it on"
            };
            ui.checkbox(&mut self.autosave, "Autosave every").on_hover_text(tip);
            ui.add_enabled(self.autosave, egui::DragValue::new(&mut self.autosave_minutes).range(0.5..=60.0).speed(0.1).suffix(" min"))
                .on_hover_text("How often to autosave, from 0.5 to 60 minutes (drag or type a number). Shorter means less to redo if something goes wrong");
            if !self.save_note.is_empty() {
                let mins = (self.last_autosave.elapsed().as_secs() / 60) as u64;
                ui.small(format!("{} ({})", self.save_note, if mins == 0 { "just now".to_string() } else { format!("{mins} min ago") }))
                    .on_hover_text(match &self.project_path {
                        Some(p) => format!("Project file: {}", p.display()),
                        None => "Not saved to a project file yet".to_string(),
                    });
            }
        });
    }

    /// Picture size (snapshots, renders, turntables): any width, a shape (the 3D view's, a ratio,
    /// paper, or a height of its own), and the Export preview.
    fn width_row(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Picture width");
            grey_box(ui, egui::DragValue::new(&mut self.snap_width).range(64..=12000).speed(20).suffix(" px"))
                .on_hover_text("Width of the saved picture, in pixels (any size)");
            for w in [1280usize, 1920, 3840] {
                if ui.small_button(format!("{w}")).clicked() {
                    self.snap_width = w;
                }
            }
        });
        self.shape_row(ui);
        let (w, h) = self.snapshot_size();
        ui.horizontal(|ui| {
            ui.small(format!("{w} x {h} px"));
            let label = if self.preview_open { "Preview is open" } else { "Preview…" };
            if ui
                .button(RichText::new(label).strong())
                .on_hover_text(
                    "A window showing exactly how the picture will be framed at this size (with its title, overlay, vignette and depth of field). \
                     Resize it, turn and zoom the camera in it, or set the picture's shape from it.",
                )
                .clicked()
            {
                self.preview_open = true;
            }
        });
    }

    /// The picture's shape: the 3D view's, a ratio, ISO paper, or a height of its own.
    fn shape_row(&mut self, ui: &mut egui::Ui) {
        const SHAPES: [(&str, &str); 8] = [
            ("view", "Same as the 3D view"),
            ("16:9", "16:9 (widescreen)"),
            ("3:2", "3:2"),
            ("4:3", "4:3"),
            ("1:1", "Square"),
            ("a4l", "Paper, landscape (A4, A3...)"),
            ("a4p", "Paper, portrait (A4, A3...)"),
            ("custom", "Height of its own"),
        ];
        let (w, h) = self.snapshot_size();
        ui.horizontal(|ui| {
            ui.label("Shape");
            let cur = SHAPES.iter().find(|(k, _)| *k == self.snap_shape).map(|(_, l)| *l).unwrap_or("Same as the 3D view");
            egui::ComboBox::from_id_salt("snap_shape")
                .selected_text(cur)
                .width(190.0)
                .show_ui(ui, |ui| {
                    for (k, l) in SHAPES {
                        if ui.selectable_label(self.snap_shape == k, l).clicked() {
                            if k == "custom" {
                                // start from the height it has now
                                self.snap_height = h;
                            }
                            self.snap_shape = k.to_string();
                        }
                    }
                })
                .response
                .on_hover_text("The saved picture's shape. \"Height of its own\" lets you type any height");
            if self.snap_shape == "custom" {
                ui.label("Height");
                grey_box(ui, egui::DragValue::new(&mut self.snap_height).range(64..=12000).speed(20).suffix(" px")).on_hover_text("Height of the saved picture, in pixels");
            }
        });
        let _ = w;
    }

    /// The Export preview: a resizable window showing the saved picture's exact framing (the
    /// same camera at the same shape gives the same picture), with the camera controls of the 3D
    /// view, and the picture's size set by numbers or by the window's own shape.
    pub(super) fn export_preview(&mut self, ctx: &egui::Context) {
        if !self.preview_open {
            return;
        }
        self.ensure_scene();
        let mut open = true;
        let (w, h) = self.snapshot_size();
        egui::Window::new(RichText::new(format!("Export preview: {w} × {h} px")).strong())
            .id(egui::Id::new("export_preview"))
            .open(&mut open)
            .resizable(true)
            .collapsible(false)
            .default_size([760.0, 560.0])
            .min_size([340.0, 280.0])
            .show(ctx, |ui| {
                // the size, by numbers
                ui.horizontal_wrapped(|ui| {
                    ui.label("Width");
                    ui.add(egui::DragValue::new(&mut self.snap_width).range(64..=12000).speed(10).suffix(" px")).on_hover_text("Width of the saved picture");
                    ui.label("Height");
                    let mut hh = h;
                    if ui.add(egui::DragValue::new(&mut hh).range(64..=12000).speed(10).suffix(" px")).on_hover_text("Height of the saved picture (gives it a shape of its own)").changed() {
                        self.snap_shape = "custom".into();
                        self.snap_height = hh;
                    }
                });
                self.shape_row(ui);
                let mut use_window = false;
                ui.horizontal_wrapped(|ui| {
                    use_window = ui
                        .button("Use this window's shape")
                        .on_hover_text("Make the saved picture the shape of the preview area: resize this window to the shape you want, then press this")
                        .clicked();
                    if ui.button("Close").clicked() {
                        self.preview_open = false;
                    }
                    ui.small("Drag to turn · scroll to zoom · right-drag for perspective · Ctrl + right-drag to move");
                });
                // the preview area, and the picture fitted into it at the saved shape
                let avail = ui.available_size() - egui::vec2(0.0, 22.0);
                let (area, _) = ui.allocate_exact_size(avail.max(egui::vec2(120.0, 80.0)), egui::Sense::hover());
                if use_window && area.width() > 10.0 {
                    self.snap_shape = "custom".into();
                    self.snap_height = ((self.snap_width as f32 * area.height() / area.width()).round() as usize).max(64);
                }
                let (w, h) = self.snapshot_size();
                let aspect = w as f32 / h.max(1) as f32;
                let fit = if area.width() / area.height().max(1.0) > aspect {
                    egui::Rect::from_center_size(area.center(), egui::vec2(area.height() * aspect, area.height()))
                } else {
                    egui::Rect::from_center_size(area.center(), egui::vec2(area.width(), area.width() / aspect))
                };
                let painter = ui.painter_at(area);
                painter.rect_filled(area, 0.0, Color32::from_gray(60));
                // the camera, as in the 3D view (it is the same camera)
                let resp = ui.interact(fit, egui::Id::new("export_preview_area"), egui::Sense::click_and_drag());
                if resp.dragged() {
                    let d = resp.drag_delta();
                    let (secondary, ctrl) = ui.input(|i| (i.pointer.secondary_down(), i.modifiers.ctrl || i.modifiers.command));
                    if secondary && ctrl {
                        let radius = self.scene_fine.as_ref().map(|s| s.radius()).unwrap_or(100.0);
                        let k = radius * self.cam.zoom / (fit.width().min(fit.height()) / 2.0).max(1.0);
                        let (st, ct) = self.cam.theta.to_radians().sin_cos();
                        let sp = self.cam.phi.to_radians().sin().abs().max(0.25);
                        let (mx, my) = (-d.x * k, -d.y * k / sp);
                        self.cam.pan[0] += mx * ct + my * st;
                        self.cam.pan[1] += -mx * st + my * ct;
                    } else if secondary {
                        self.cam.fov = (self.cam.fov + d.y * 0.3).clamp(0.0, 120.0);
                    } else {
                        self.cam.theta = (self.cam.theta - d.x * 0.4).rem_euclid(360.0);
                        self.cam.phi = (self.cam.phi + d.y * 0.3).clamp(-89.0, 89.0);
                    }
                }
                let scroll = if resp.hovered() { ui.input(|i| i.smooth_scroll_delta.y) } else { 0.0 };
                if scroll != 0.0 {
                    self.cam.zoom = (self.cam.zoom * (-scroll * 0.002).exp()).clamp(0.05, 4.0);
                }
                let interacting = resp.dragged() || scroll != 0.0;
                // render at the shown size (at most 1000 px across), quicker while moving
                let ppp = ctx.pixels_per_point();
                let mut pw = (fit.width() * ppp) as usize;
                let mut ph = (fit.height() * ppp) as usize;
                let cap = if interacting { 500 } else { 1000 };
                if pw.max(ph) > cap {
                    let k = cap as f32 / pw.max(ph) as f32;
                    pw = ((pw as f32 * k) as usize).max(16);
                    ph = ((ph as f32 * k) as usize).max(16);
                }
                if pw >= 16 && ph >= 16 {
                    // the tilt-shift look belongs to the high-quality render only
                    let tilt = (self.export_dialog == Some(ExportKind::HighQuality) && self.tilt_shift.enabled).then(|| self.tilt_shift.clone());
                    let key = (self.cam, [pw, ph], interacting, self.scene_gen, self.extras.clone(), self.dof.clone(), tilt.clone());
                    if self.preview_key.as_ref() != Some(&key) {
                        let scene = if interacting { self.scene_coarse.as_ref() } else { self.scene_fine.as_ref() };
                        if let Some(scene) = scene {
                            let (mut img, depth) = crate::render3d::render_with_depth(scene, &self.cam, pw, ph, if interacting { 1 } else { 2 });
                            if !interacting && self.dof.enabled {
                                img = crate::hq::apply_dof(&img, &depth, &self.dof);
                            }
                            if let Some(t) = tilt.as_ref().filter(|_| !interacting) {
                                img = crate::hq::apply_tilt_shift(&img, t);
                            }
                            // titles and vignettes scale with the picture, so they show as saved
                            crate::hq::apply_extras(&mut img, &self.extras);
                            let ci = egui::ColorImage::from_rgba_unmultiplied([img.w, img.h], &crate::render3d::to_srgb_bytes(&img));
                            match &mut self.preview_tex {
                                Some(t) => t.set(ci, egui::TextureOptions::LINEAR),
                                None => self.preview_tex = Some(ctx.load_texture("export_preview", ci, egui::TextureOptions::LINEAR)),
                            }
                            self.preview_key = Some(key);
                            if interacting {
                                ctx.request_repaint_after(std::time::Duration::from_millis(120));
                            }
                        }
                    }
                }
                match &self.preview_tex {
                    Some(t) => {
                        painter.image(t.id(), fit, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
                    }
                    None => {
                        painter.text(fit.center(), egui::Align2::CENTER_CENTER, "Preparing the scene…", egui::FontId::proportional(16.0), Color32::LIGHT_GRAY);
                    }
                }
                painter.rect_stroke(fit, 0.0, egui::Stroke::new(1.0f32, Color32::from_gray(200)));
                ui.small(
                    "Exactly what will be saved, at the saved shape. A high-quality render's sunlight and soft shadows are traced when it is made, \
                     so they don't show here.",
                );
            });
        if !open {
            self.preview_open = false;
        }
    }

    fn open_after_row(&mut self, ui: &mut egui::Ui) {
        ui.checkbox(&mut self.open_after_save, "Open it after saving")
            .on_hover_text("Show the saved picture, render or video in your computer's viewer as soon as it is written");
    }

    /// Title, overlay picture and vignette for saved pictures.
    fn extras_ui(&mut self, ui: &mut egui::Ui) {
        egui::CollapsingHeader::new(RichText::new("Title, overlay picture and vignette").strong()).id_salt("ex_extras").default_open(false).show(ui, |ui| {
            let x = &mut self.extras;
            ui.horizontal(|ui| {
                ui.label("Title");
                ui.add(egui::TextEdit::singleline(&mut x.title).desired_width(180.0).hint_text("no title"))
                    .on_hover_text("Text written across the top of snapshots, renders and turntables");
            });
            if !x.title.trim().is_empty() {
                ui.horizontal(|ui| {
                    ui.label("Font");
                    egui::ComboBox::from_id_salt("titlefont")
                        .selected_text(x.title_font.clone())
                        .width(140.0)
                        .show_ui(ui, |ui| {
                            for (name, _) in crate::text::FONT_CHOICES {
                                ui.selectable_value(&mut x.title_font, name.to_string(), *name);
                            }
                        })
                        .response
                        .on_hover_text("Font of the title");
                });
                ui.add(egui::Slider::new(&mut x.title_size, 8.0..=120.0).text("Title size"))
                    .on_hover_text("Size of the title (30 = default) for a 600-pixel-wide picture");
                ui.horizontal(|ui| {
                    ui.label("Align");
                    for j in ["left", "center", "right"] {
                        ui.selectable_value(&mut x.title_just, j.to_string(), j).on_hover_text("Where the title sits across the top");
                    }
                });
                ui.add(egui::Slider::new(&mut x.title_offset[0], 0.0..=200.0).text("Title from side"))
                    .on_hover_text("Distance of the title from the side edge");
                ui.add(egui::Slider::new(&mut x.title_offset[1], 0.0..=200.0).text("Title from top"))
                    .on_hover_text("Distance of the title from the top edge");
                color_row(ui, "Title colour", &mut x.title_color);
                ui.checkbox(&mut x.title_bar, "Title bar").on_hover_text("A see-through band behind the title");
                if x.title_bar {
                    color_row(ui, "Bar colour", &mut x.title_bar_color);
                    ui.add(egui::Slider::new(&mut x.title_bar_alpha, 0.0..=1.0).text("Bar opacity")).on_hover_text("How solid the title bar is");
                }
            }
            ui.horizontal(|ui| {
                if ui.button("Picture on top…").on_hover_text("Lay a picture (e.g. a PNG logo or frame with transparency) over the whole picture").clicked() {
                    if let Some(p) = crate::dialog::FileDialog::new().set_title("Picture on top").add_filter("Picture", &["png", "jpg", "jpeg"]).pick_file() {
                        x.overlay_path = Some(p.display().to_string());
                    }
                }
                if x.overlay_path.is_some() && ui.button("Remove").on_hover_text("Take the overlay picture off").clicked() {
                    x.overlay_path = None;
                }
            });
            if let Some(p) = &x.overlay_path {
                ui.small(format!("Overlay: {}", Path::new(p).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()));
                ui.add(egui::Slider::new(&mut x.overlay_alpha, 0.0..=1.0).text("Overlay opacity")).on_hover_text("How solid the overlay picture is");
            }
            ui.add(egui::Slider::new(&mut x.vignette, 0.0..=1.0).text("Vignette")).on_hover_text("Darken the edges of the picture: 0 = off");
            if x.vignette > 0.0 {
                color_row(ui, "Vignette colour", &mut x.vignette_color);
                ui.add(egui::Slider::new(&mut x.vignette_radius, 0.5..=3.0).text("Vignette radius"))
                    .on_hover_text("Smaller = the darkening reaches further into the picture (default 1.3)");
            }
        });
    }

    /// Depth of field (render_depth) for saved pictures.
    fn dof_ui(&mut self, ui: &mut egui::Ui) {
        egui::CollapsingHeader::new(RichText::new("Depth of field").strong()).id_salt("ex_dof").default_open(self.dof.enabled).show(ui, |ui| {
            let d = &mut self.dof;
            ui.checkbox(&mut d.enabled, "Use depth of field").on_hover_text("Keep one distance sharp and blur nearer and farther parts like a camera lens");
            if d.enabled {
                let mut auto = d.focus.is_none();
                if ui.checkbox(&mut auto, "Focus on the centre").on_hover_text("Focus on whatever is in the middle of the picture").changed() {
                    d.focus = if auto { None } else { Some(0.5) };
                }
                if let Some(f) = &mut d.focus {
                    ui.add(egui::Slider::new(f, 0.0..=1.0).text("Focus distance")).on_hover_text("0 = the nearest part of the scene, 1 = the farthest");
                }
                ui.add(egui::Slider::new(&mut d.blur, 0.0..=1.0).text("Blur amount")).on_hover_text("How blurry the out-of-focus parts get, like a lower f-stop");
                ui.add(egui::Slider::new(&mut d.bokeh_intensity, 0.0..=5.0).text("Bokeh brightness"))
                    .on_hover_text("How strongly bright spots bloom into soft discs");
                ui.add(egui::Slider::new(&mut d.bokeh_limit, 0.3..=0.99).text("Bokeh threshold")).on_hover_text("Only spots brighter than this bloom");
            }
        });
    }

    /// Tilt-shift (miniature) look for the high-quality render.
    fn tilt_shift_ui(&mut self, ui: &mut egui::Ui) {
        egui::CollapsingHeader::new(RichText::new("Tilt-shift").strong())
            .id_salt("ex_tilt")
            .default_open(self.tilt_shift.enabled)
            .show(ui, |ui| {
                let t = &mut self.tilt_shift;
                ui.checkbox(&mut t.enabled, "Use tilt-shift").on_hover_text(
                    "Make the landscape look like a small model (the \"miniature\" look of tilt-shift photos).\n\
                     One band across the picture stays sharp, the rest blurs more and more away from it, and colours get a little richer.\n\
                     Works best looking down on the terrain at an angle, with the band over the part you want people to look at.\n\
                     Applied after depth of field; titles and the vignette stay sharp.",
                );
                if t.enabled {
                    ui.add(egui::Slider::new(&mut t.center, 0.0..=1.0).text("Band position")).on_hover_text(
                        "Where the sharp band runs across the picture.\n0 = along the top edge, 0.5 = through the middle, 1 = along the bottom edge.\n\
                         Tip: put it a little below the middle, over the main subject, for the strongest miniature effect.",
                    );
                    ui.add(egui::Slider::new(&mut t.band, 0.0..=0.6).text("Sharp band height")).on_hover_text(
                        "How tall the fully sharp strip is, as a share of the picture height.\n0 = only a thin line is fully sharp, 0.6 = most of the picture stays sharp.\n\
                         Narrower bands make the scene look smaller.",
                    );
                    ui.add(egui::Slider::new(&mut t.falloff, 0.02..=1.0).text("Blur fade")).on_hover_text(
                        "How gradually the blur builds up beyond the sharp band, as a share of the picture height.\n\
                         Small = sharp and blurred parts meet suddenly; large = a long, gentle change, like a real lens.",
                    );
                    ui.add(egui::Slider::new(&mut t.angle, -90.0..=90.0).text("Band angle").suffix("°")).on_hover_text(
                        "Tilt the sharp band.\n0° = level, straight across the picture; positive turns it anticlockwise, negative clockwise; ±90° = upright.\n\
                         Useful to follow a ridge, river or road that runs diagonally.",
                    );
                    ui.add(egui::Slider::new(&mut t.blur, 0.0..=1.0).text("Blur amount")).on_hover_text(
                        "How blurry the picture gets furthest from the band.\n0 = no blur (only the colour and contrast changes), 1 = very soft.\n\
                         The blur scales with the picture size, so it looks the same at any resolution.",
                    );
                    ui.add(egui::Slider::new(&mut t.saturation, 0.5..=2.5).text("Colour boost")).on_hover_text(
                        "How strong the colours are.\n1 = unchanged, below 1 = more muted, above 1 = brighter, toy-like colours typical of tilt-shift photos (1.2 to 1.5 works well).",
                    );
                    ui.add(egui::Slider::new(&mut t.contrast, 0.5..=2.0).text("Contrast")).on_hover_text(
                        "Difference between light and dark parts.\n1 = unchanged, below 1 = flatter, above 1 = punchier. A small lift (about 1.1) helps the miniature look.",
                    );
                    if ui.small_button("Reset tilt-shift").on_hover_text("Put every tilt-shift slider back to its starting value (tilt-shift stays on)").clicked() {
                        *t = crate::hq::TiltShiftSettings { enabled: true, ..Default::default() };
                    }
                    ui.small("The preview shows the effect once the camera stops moving.");
                }
            })
            .header_response
            .on_hover_text("Optional miniature-model look for the high-quality render: a sharp band with blur either side and richer colours. Click to show or hide the settings.");
    }

    /// The high-quality render's light, quality and size.
    fn hq_ui(&mut self, ui: &mut egui::Ui) {
        {
            let s = &mut self.hq_settings;
            ui.label(RichText::new("Look").strong());
            ui.horizontal_wrapped(|ui| {
                ui.radio_value(&mut s.match_view, true, "Like the 3D view").on_hover_text(
                    "The render keeps the colours, light, water and ground shadow you see in the 3D view, and adds soft traced sun shadows and sky shading on top \
                     (as much as Traced light says). Best for a first render that looks like your scene",
                );
                ui.radio_value(&mut s.match_view, false, "Fully re-lit").on_hover_text(
                    "The surface is lit again from scratch by the traced sun and sky, with the exposure curve, water that darkens with depth and its own ground shadow: \
                     a different, more photographic look than the 3D view",
                );
            });
            ui.small("The sun's direction, height and size come from Sun and shadows, cloud shadows from Clouds, and the water from Water.");
            if s.match_view {
                let mut auto = !s.relight.is_finite();
                ui.horizontal(|ui| {
                    if ui.checkbox(&mut auto, "Traced light: automatic").on_hover_text("Chosen when the render starts: a touch (0.25) when the map already has its own sun shading, more (0.6) when it is flat-coloured").changed() {
                        s.relight = if auto { f32::NAN } else { 0.35 };
                    }
                });
                if s.relight.is_finite() {
                    ui.add(egui::Slider::new(&mut s.relight, 0.0..=1.0).text("Traced light")).on_hover_text(
                        "How much the traced sun and sky reshape the map's own light: 0 = exactly the 3D view's colours (only the extras and smoother edges), 1 = the full traced shading",
                    );
                }
            }
            ui.label(RichText::new("Light").strong());
            ui.add(egui::Slider::new(&mut s.sun_strength, 0.0..=4.0).text("Sun strength")).on_hover_text("Brightness of direct sunlight");
            ui.add(egui::Slider::new(&mut s.sky_strength, 0.0..=2.0).text("Sky light")).on_hover_text("Soft light from the whole sky that fills in shadows");
            ui.add_enabled(!s.match_view, egui::Slider::new(&mut s.exposure, 0.2..=4.0).text("Exposure"))
                .on_hover_text("Overall brightness of the picture (Fully re-lit; Like the 3D view keeps the 3D view's brightness)");
            color_row(ui, "Sunlight colour", &mut s.sun_color);
            color_row(ui, "Sky colour", &mut s.sky_color);
            ui.add_enabled(!s.match_view, egui::Slider::new(&mut s.water_absorption, 0.0..=5.0).text("Water depth darkening"))
                .on_hover_text("How quickly deeper water hides the bottom and takes on the water colour (Fully re-lit; Like the 3D view uses the 3D view's water)");
            if s.match_view {
                ui.small("Shadow on the ground: as the 3D view's (Change 3D scene and camera), in its colour and darkness.");
            } else {
                ui.checkbox(&mut s.ground, "Shadow on the ground").on_hover_text(
                    "The model casts its shadow onto the ground around it. The ground itself takes the background colour, so only the shadow shows",
                );
            }
            ui.label(RichText::new("Quality").strong());
            ui.add(egui::Slider::new(&mut s.samples, 4..=96).text("Sky samples")).on_hover_text("More sky directions = smoother shading but slower");
            ui.label(RichText::new("Size").strong());
            ui.horizontal(|ui| {
                ui.label("DPI");
                grey_box(ui, egui::DragValue::new(&mut s.dpi).range(10.0..=2400.0).speed(5.0))
                    .on_hover_text("Print resolution in dots per inch, written into the PNG so print and layout programs size it correctly (300 is usual for print)");
                for d in [72.0f32, 150.0, 300.0, 600.0] {
                    if ui.small_button(format!("{d}")).on_hover_text("Use this DPI").clicked() {
                        s.dpi = d;
                    }
                }
            });
            let mut by_print = s.print_width_in > 0.0;
            if ui
                .checkbox(&mut by_print, "Set the print width")
                .on_hover_text("Choose how wide the print should be; the picture gets print width × DPI pixels. Off = the picture width in pixels.")
                .changed()
            {
                s.print_width_in = if by_print { 8.0 } else { 0.0 };
            }
            if s.print_width_in > 0.0 {
                ui.horizontal(|ui| {
                    let mut cm = s.print_width_in * 2.54;
                    if ui.add(egui::DragValue::new(&mut cm).range(1.0..=500.0).speed(0.5).suffix(" cm")).on_hover_text("Print width in centimetres").changed() {
                        s.print_width_in = cm / 2.54;
                    }
                    ui.label("=");
                    ui.add(egui::DragValue::new(&mut s.print_width_in).range(0.4..=200.0).speed(0.2).suffix(" in")).on_hover_text("Print width in inches");
                });
            }
        }
        if self.hq_settings.print_width_in <= 0.0 {
            self.width_row(ui);
        }
        let s = &self.hq_settings;
        let px = s.pixel_width(self.snap_width);
        ui.small(format!("Output: {} px wide ({:.1} cm / {:.1} in at {:.0} dpi).", px, px as f32 / s.dpi * 2.54, px as f32 / s.dpi, s.dpi));
    }

    /// The Export menu's options window, shown while an export is being set up.
    pub(super) fn export_window(&mut self, ctx: &egui::Context) {
        let Some(kind) = self.export_dialog else { return };
        let mut open = true;
        let (mut go, mut cancel) = (false, false);
        let max_h = ctx.screen_rect().height() * 0.7;
        egui::Window::new(RichText::new(kind.title()).strong())
            .id(egui::Id::new("export_window"))
            .collapsible(false)
            .resizable(true)
            .default_width(440.0)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(kind.about());
                let credit = crate::credits::lines();
                if !credit.is_empty() {
                    let nc = if crate::credits::non_commercial() { " Non-commercial use only." } else { "" };
                    ui.small(RichText::new(format!("Data credit: {}.{nc}", credit.join("; "))).color(Color32::from_rgb(40, 90, 140))).on_hover_text(
                        "This scene uses downloaded data whose providers ask to be credited. Give this credit wherever you show or share the result. \
                         It is also saved beside the export as a _credits.txt file (CREDITS.txt in a folder); in the browser, when saving to the manual save location, \
                         the export and its credits file come together as one .zip, so you are asked only once. \
                         Work made with the 2024 satellite imagery may only be used non-commercially, and must be shared under the same licence (CC BY-NC-SA 4.0).",
                    );
                }
                ui.separator();
                egui::ScrollArea::vertical().max_height(max_h).auto_shrink([false, true]).show(ui, |ui| {
                    // white value boxes, so the numbers to type stand out
                    {
                        let wv = &mut ui.visuals_mut().widgets;
                        wv.inactive.weak_bg_fill = Color32::WHITE;
                        wv.inactive.bg_stroke = egui::Stroke::new(1.0f32, Color32::from_gray(175));
                        wv.hovered.weak_bg_fill = Color32::WHITE;
                        wv.active.weak_bg_fill = Color32::WHITE;
                    }
                    match kind {
                        ExportKind::Map => {
                            ui.horizontal(|ui| {
                                ui.label("DPI");
                                ui.add(egui::DragValue::new(&mut self.map_dpi).range(10.0..=2400.0).speed(5.0))
                                    .on_hover_text("Print resolution written into the PNG, so print and layout programs size it correctly");
                                for d in [72.0f32, 150.0, 300.0, 600.0] {
                                    if ui.small_button(format!("{d}")).clicked() {
                                        self.map_dpi = d;
                                    }
                                }
                            });
                            let (w, h) = self.map_override.as_ref().or(self.map_img.as_ref()).map(|m| (m.w, m.h)).unwrap_or((0, 0));
                            ui.small(format!(
                                "The map at full resolution: {w} x {h} px ({:.1} x {:.1} cm at {:.0} dpi).",
                                w as f32 / self.map_dpi * 2.54,
                                h as f32 / self.map_dpi * 2.54,
                                self.map_dpi
                            ));
                            self.open_after_row(ui);
                        }
                        ExportKind::Snapshot => {
                            self.width_row(ui);
                            ui.add(egui::Slider::new(&mut self.snap_smooth, 1..=6).text("Edge smoothing"))
                                .on_hover_text("Samples per pixel across each edge (3 = smooth; higher is slower)");
                            self.extras_ui(ui);
                            self.dof_ui(ui);
                            self.open_after_row(ui);
                        }
                        ExportKind::HighQuality => {
                            self.hq_ui(ui);
                            self.extras_ui(ui);
                            self.dof_ui(ui);
                            self.tilt_shift_ui(ui);
                            self.open_after_row(ui);
                        }
                        ExportKind::Turntable => {
                            ui.horizontal(|ui| {
                                ui.label("Format");
                                egui::ComboBox::from_id_salt("moviekind")
                                    .selected_text(self.movie_kind.clone())
                                    .width(140.0)
                                    .show_ui(ui, |ui| {
                                        for k in ["MP4 video", "Animated GIF", "PNG frames"] {
                                            ui.selectable_value(&mut self.movie_kind, k.to_string(), k);
                                        }
                                    })
                                    .response
                                    .on_hover_text("MP4 (H.264) plays almost anywhere and stays small; GIFs are limited to 800 px wide and 256 colours");
                            });
                            ui.add(egui::Slider::new(&mut self.movie_frames, 4..=3600).logarithmic(true).text("Frames"))
                                .on_hover_text("Number of pictures for the whole animation (360 = 12 s at 30 fps)");
                            ui.add(egui::Slider::new(&mut self.movie_fps, 1.0..=120.0).text("Frames per second")).on_hover_text("Frames per second of the video");
                            ui.small(format!("Length: {:.1} s", self.movie_frames as f32 / self.movie_fps.max(1.0)));
                            ui.checkbox(&mut self.movie_oscillate, "Swing back and forth")
                                .on_hover_text("Swing back and forth instead of a full circle");
                            if self.clouds3d {
                                ui.add(egui::Slider::new(&mut self.movie_cloud_time, 0.0..=200.0).text("Cloud time over the film")).on_hover_text(
                                    "How far Cloud time moves from the first frame to the last, so the clouds evolve and drift (with the Drift speed and direction from Clouds). \
                                     0 = still clouds. Moving clouds make the film slower to render.",
                                );
                            }
                            self.width_row(ui);
                            if self.movie_kind == "Animated GIF" {
                                ui.small("GIFs are made at most 800 px wide.");
                            }
                            self.extras_ui(ui);
                            self.dof_ui(ui);
                            self.open_after_row(ui);
                        }
                        ExportKind::Obj => {
                            ui.small("The model is written as it is shown: the same vertical scale and base depth, with the map's colours as a PNG texture beside the OBJ.");
                        }
                        ExportKind::Stl => {
                            ui.add(egui::Slider::new(&mut self.stl_width_mm, 20.0..=600.0).logarithmic(true).text("Print width (mm)"))
                                .on_hover_text("How wide the printed model is; its height follows the vertical scale shown");
                            ui.small("A closed solid with the base shown in the 3D view, ready for slicing software.");
                        }
                        ExportKind::Html => self.html_ui(ui),
                    }
                });
                ui.separator();
                // in the browser: where it will be saved (a folder of the person's choosing, or the manual save location)
                #[cfg(target_arch = "wasm32")]
                crate::web::save_folder_ui(ui);
                ui.horizontal(|ui| {
                    if ui.button(RichText::new(kind.go_label()).strong()).on_hover_text("Choose where to save it, then make it").clicked() {
                        go = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                    if kind != ExportKind::Obj {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            reset_button(ui, &mut self.reset_ask, "Export options");
                        });
                    }
                });
            });
        if !open || cancel {
            self.export_dialog = None;
        }
        if go {
            self.export_dialog = None;
            self.run_export(kind);
        }
    }

    /// Make an export once its options are set: ask where, then save.
    pub(super) fn run_export(&mut self, kind: ExportKind) {
        if self.export_rx.is_some() && matches!(kind, ExportKind::HighQuality | ExportKind::Turntable) {
            self.output.push(("Please wait for the current export to finish.".into(), true));
            return;
        }
        match kind {
            ExportKind::Map => {
                let img = self.map_override.clone().or_else(|| self.map_img.clone());
                if let Some(img) = img {
                    if let Some(p) = crate::dialog::FileDialog::new().add_filter("PNG", &["png"]).set_file_name("sodcomplex_map.png").save_file() {
                        match crate::export::save_png_dpi(&img, &p, self.map_dpi) {
                            Ok(()) => {
                                self.output.push((format!("Saved map {}", p.display()), false));
                                self.credit_note(&p, false);
                                self.show_saved(&p);
                            }
                            Err(e) => self.output.push((format!("Could not save: {e}"), true)),
                        }
                    }
                } else {
                    self.output.push(("The map isn't ready yet.".into(), true));
                }
            }
            ExportKind::Snapshot => self.snapshot_dialog(),
            ExportKind::HighQuality => {
                if let Some(p) = crate::dialog::FileDialog::new().add_filter("PNG", &["png"]).set_file_name("sodcomplex_highquality.png").save_file() {
                    self.start_highquality(p, None, None, self.hq_settings.clone(), None);
                }
            }
            ExportKind::Turntable => {
                let target = match self.movie_kind.as_str() {
                    "MP4 video" => crate::dialog::FileDialog::new().add_filter("MP4 video", &["mp4"]).set_file_name("sodcomplex_turntable.mp4").save_file(),
                    "Animated GIF" => crate::dialog::FileDialog::new().add_filter("GIF", &["gif"]).set_file_name("sodcomplex_turntable.gif").save_file(),
                    _ => crate::dialog::FileDialog::new().set_title("Folder for the animation frames").pick_folder(),
                };
                if let Some(t) = target {
                    self.start_movie(t, self.movie_frames, self.movie_fps, self.movie_oscillate);
                }
            }
            ExportKind::Obj => {
                if let Some(p) = crate::dialog::FileDialog::new().add_filter("OBJ model", &["obj"]).set_file_name("sodcomplex_model.obj").save_file() {
                    self.save_obj(&p);
                }
            }
            ExportKind::Stl => {
                if let Some(p) = crate::dialog::FileDialog::new().add_filter("STL", &["stl"]).set_file_name("sodcomplex_print.stl").save_file() {
                    self.save_stl(&p, self.stl_width_mm);
                }
            }
            ExportKind::Html => {
                let title = if self.html_settings.title.trim().is_empty() { self.html_title() } else { self.html_settings.title.clone() };
                let name = crate::export_html::slug(&title);
                if self.html_settings.folder {
                    // a new folder named after the scene, inside the folder chosen
                    if let Some(parent) = crate::dialog::FileDialog::new().set_title("Choose where to make the website folder").pick_folder() {
                        let mut dir = parent.join(format!("{name}_3d"));
                        let mut k = 2;
                        while dir.exists() && crate::vfs::read_dir(&dir).map(|mut d| d.next().is_some()).unwrap_or(true) {
                            dir = parent.join(format!("{name}_3d_{k}"));
                            k += 1;
                        }
                        self.save_html(&dir);
                    }
                } else if let Some(p) = crate::dialog::FileDialog::new().add_filter("Web page", &["html", "htm"]).set_file_name(format!("{name}_3d.html")).save_file() {
                    self.save_html(&p);
                }
            }
        }
    }

    /// Export as HTML: title, detail and picture size, and what the page offers.
    fn html_ui(&mut self, ui: &mut egui::Ui) {
        let hint = self.html_title();
        let s = &mut self.html_settings;
        ui.horizontal(|ui| {
            ui.label("Page title");
            ui.add(egui::TextEdit::singleline(&mut s.title).desired_width(220.0).hint_text(hint))
                .on_hover_text("The name at the top of the page's settings and in the browser tab. Empty = the data's name");
        });
        ui.add(egui::Slider::new(&mut s.mesh, 150..=1200).logarithmic(true).text("Model detail"))
            .on_hover_text("Cells along the model's longer side (the 3D view uses 700). More = finer hills and valleys, but a bigger file that opens more slowly");
        ui.horizontal(|ui| {
            ui.label("Map picture");
            for (px, what) in [(1024usize, "small"), (2048, "standard"), (4096, "sharp")] {
                ui.selectable_value(&mut s.texture, px, format!("{px} px ({what})"))
                    .on_hover_text("Longest side of the map picture draped over the model. 4096 is sharpest but makes a bigger file");
            }
        });
        ui.checkbox(&mut s.auto_turn, "Start turning slowly").on_hover_text("The model turns by itself when the page opens (visitors can stop it)");
        ui.checkbox(&mut s.panel, "Show the settings panel").on_hover_text(
            "Off: the page opens with only the 3D scene and a small ☰ button in the corner that brings the settings back (good for embedding). \
             Either way, visitors can hide the panel with its ✕ or the H key. Adding #nopanel to the page's address also hides it",
        );
        ui.horizontal(|ui| {
            ui.label("Save as");
            ui.radio_value(&mut s.folder, true, "Website folder (index.html)").on_hover_text(
                "A new folder named after the scene, holding index.html (the whole scene), .nojekyll and HOW_TO_PUT_ONLINE.txt. \
                 Upload the folder's files as they are: GitHub Pages and most web hosts open index.html at the site's address, so there's no 404",
            );
            ui.radio_value(&mut s.folder, false, "One .html file").on_hover_text(
                "Just the page, under a name you choose. Online, its name must be added to the end of the site's address (or rename it index.html)",
            );
        });
        let (w, h) = (self.hm.w, self.hm.h);
        ui.small(format!("About {:.0} MB, all in the one file: no internet connection or other files needed.", self.html_settings.estimate_mb(w, h).max(1.0)));
        ui.add_space(4.0);
        ui.label(RichText::new("What the page offers").strong());
        ui.small(
            "The view starts exactly as the 3D view shows it now. Visitors can turn, zoom and move the camera (or let it turn slowly), \
             change the light (extra sunlight, its direction and height, brightness), and switch the 3D points and labels on or off.",
        );
        ui.small("Points and labels drawn on the map itself stay part of the map picture.");
        ui.label(RichText::new("Sharing it").strong()).on_hover_text(
            "GitHub: upload the website folder's files (index.html and .nojekyll) to the top of a repository, then Settings > Pages: \
             Deploy from a branch, main, / (root). After a minute the page is at https://<user>.github.io/<repository>/. \
             A 404 means the page isn't called index.html, isn't in the folder Pages publishes, or isn't published yet.\n\
             Google Sites: Insert > Embed > By URL with the page's web address (for example from GitHub Pages), \
             or Embed code with the file's contents for a small scene.",
        );
        ui.small("Double-click index.html (or the file) to open it in your browser. To put it online, upload the website folder's files to any web host such as GitHub Pages, then share or embed its address (Google Sites: Insert > Embed). Hover \"Sharing it\" for the steps; the folder also has HOW_TO_PUT_ONLINE.txt.");
    }
}

/// A value box drawn grey (the export windows' other boxes are white): the picture width and
/// height, and the high-quality render's DPI.
fn grey_box(ui: &mut egui::Ui, w: impl egui::Widget) -> egui::Response {
    ui.scope(|ui| {
        let wv = &mut ui.visuals_mut().widgets;
        for (st, g) in [(&mut wv.inactive, 222u8), (&mut wv.hovered, 212), (&mut wv.active, 202)] {
            st.weak_bg_fill = Color32::from_gray(g);
            st.bg_fill = Color32::from_gray(g);
        }
        ui.add(w)
    })
    .inner
}