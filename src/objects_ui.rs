//! The "3D objects" panel section and placing and moving objects in the 3D view: add sample
//! models or OBJ files, click on the ground to place them, drag them to move them, and set each
//! one's position, size, turn, height above the ground and colour.

use super::{color_row, reset_button, JApp};
use crate::objects::{self, Object3D};
use crate::render3d;
use eframe::egui::{self, Color32, RichText};

impl JApp {
    /// The map's width in metres (for sizes that show on a whole-landscape view).
    fn map_width_m(&self) -> f32 {
        (self.hm.w.max(2) - 1) as f32 * self.map.cell_size.abs().max(1e-6)
    }

    /// The grid spot (column, row) of the ground under a point of the 3D view.
    fn ground_at(&mut self, rect: egui::Rect, pos: egui::Pos2) -> Option<(f32, f32)> {
        let hm = self.scene_hm();
        let scene = self.scene_fine.as_ref()?;
        let (w, h) = (rect.width().max(1.0) as usize, rect.height().max(1.0) as usize);
        render3d::pick_ground(scene, &self.cam, w, h, pos.x - rect.min.x, pos.y - rect.min.y, &hm, self.view.zscale)
    }

    /// Clicks and drags on the 3D view while placing or moving objects.
    pub(super) fn object_mouse(&mut self, ui: &egui::Ui, rect: egui::Rect, resp: &egui::Response) {
        let hm = self.scene_hm();
        let (gw, gh) = ((hm.w.max(2) - 1) as f32, (hm.h.max(2) - 1) as f32);
        // place: a click on the ground puts down the chosen kind there
        if self.obj_mode == 1 && resp.clicked() {
            if let Some(pos) = resp.interact_pointer_pos() {
                if let Some((gx, gy)) = self.ground_at(rect, pos) {
                    let kind = self.obj_kind.clone();
                    let size = objects::visible_size(&kind, self.map_width_m());
                    let mut o = Object3D::new(&kind, (gx / gw).clamp(0.0, 1.0), (gy / gh).clamp(0.0, 1.0), size);
                    // a little variety in how each one is turned
                    o.rotation = ((o.u * 997.0 + o.v * 577.0) * 360.0).rem_euclid(360.0).round();
                    if kind == "file" {
                        if let Some(f) = self.objects.iter().rev().find(|x| x.kind == "file").map(|x| x.file.clone()) {
                            o.file = f;
                            o.name = "Model".into();
                        } else {
                            return;
                        }
                    }
                    self.objects.push(o);
                    self.obj_selected = Some(self.objects.len() - 1);
                }
            }
        }
        // move: pressing on an object picks it up, and it follows the mouse until let go
        if self.obj_mode == 2 {
            if resp.drag_started_by(egui::PointerButton::Primary) {
                let press = ui.input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos());
                if let Some((gx, gy)) = press.and_then(|p| self.ground_at(rect, p)) {
                    let cell = self.map.cell_size.abs().max(1e-6);
                    let near = (hm.w.max(hm.h) as f32 * 0.03).max(2.0);
                    let mut best: Option<(usize, f32)> = None;
                    for (i, o) in self.objects.iter().enumerate() {
                        let d = ((o.u * gw - gx).powi(2) + (o.v * gh - gy).powi(2)).sqrt();
                        let reach = objects::mesh_for(o).reach() * o.size / cell;
                        if d <= reach.max(near) && best.map(|b| d < b.1).unwrap_or(true) {
                            best = Some((i, d));
                        }
                    }
                    if let Some((i, _)) = best {
                        self.obj_drag = Some(i);
                        self.obj_selected = Some(i);
                    }
                }
            }
            if let Some(i) = self.obj_drag {
                if resp.dragged() {
                    if let Some((gx, gy)) = resp.interact_pointer_pos().and_then(|p| self.ground_at(rect, p)) {
                        if let Some(o) = self.objects.get_mut(i) {
                            o.u = (gx / gw).clamp(0.0, 1.0);
                            o.v = (gy / gh).clamp(0.0, 1.0);
                        }
                    }
                    ui.ctx().request_repaint();
                }
                if !resp.dragged() || resp.drag_stopped() {
                    self.obj_drag = None;
                }
            }
        }
    }

    /// Rings on the objects in the 3D view while editing them, and on the chosen one.
    pub(super) fn object_overlay(&mut self, painter: &egui::Painter, rect: egui::Rect, hint: Color32) {
        if self.objects.is_empty() && self.obj_mode == 0 {
            return;
        }
        let hm = self.scene_hm();
        let Some(scene) = self.scene_fine.as_ref() else { return };
        let (w, h) = (rect.width().max(1.0) as usize, rect.height().max(1.0) as usize);
        let (ox, oy) = ((hm.w.max(2) - 1) as f32 / 2.0, (hm.h.max(2) - 1) as f32 / 2.0);
        let zs = self.view.zscale.max(1e-9);
        for (i, o) in self.objects.iter().enumerate() {
            let chosen = self.obj_selected == Some(i);
            if self.obj_mode == 0 && !chosen {
                continue;
            }
            let (gx, gy) = (o.u * (hm.w.max(2) - 1) as f32, o.v * (hm.h.max(2) - 1) as f32);
            let z = hm.sample(gx, gy);
            if !z.is_finite() {
                continue;
            }
            if let Some((sx, sy)) = render3d::screen_point(scene, &self.cam, w, h, [gx - ox, (z + o.offset) / zs, gy - oy]) {
                let p = rect.min + egui::vec2(sx, sy);
                let col = if chosen { Color32::from_rgb(255, 140, 0) } else { Color32::from_rgba_unmultiplied(255, 255, 255, 200) };
                painter.circle_stroke(p, if chosen { 9.0 } else { 6.0 }, egui::Stroke::new(2.0f32, col));
            }
        }
        if self.obj_mode > 0 {
            let what = if self.obj_mode == 1 {
                let name = objects::SAMPLES.iter().find(|s| s.0 == self.obj_kind).map(|s| s.1).unwrap_or("model");
                format!("Click on the ground to place a {}", name.to_lowercase())
            } else {
                "Drag an object to move it (elsewhere, drag turns the view)".to_string()
            };
            painter.text(rect.left_top() + egui::vec2(10.0, 10.0), egui::Align2::LEFT_TOP, what, egui::FontId::proportional(15.0), hint);
        }
    }

    /// The "3D objects" panel section.
    pub(super) fn objects_section(&mut self, ui: &mut egui::Ui) {
        let n = self.objects.len();
        let title = if n == 0 { "3D objects".to_string() } else { format!("3D objects ({n})") };
        let mut header = egui::CollapsingHeader::new(self.hdr(&title)).id_salt("objects3d").default_open(false);
        // (JT_OPEN=objects opens it for automatic checks, with the first object chosen)
        if self.shot.is_some() && std::env::var("JT_OPEN").as_deref() == Ok("objects") {
            header = header.open(Some(true));
            if self.obj_selected.is_none() && !self.objects.is_empty() {
                self.obj_selected = Some(0);
            }
        }
        header.show(ui, |ui| {
            reset_button(ui, &mut self.reset_ask, "3D objects");
            ui.small("Buildings, trees and other models standing on the terrain. They show in the 3D view, snapshots, renders, films and web pages.");
            // what to add
            ui.horizontal_wrapped(|ui| {
                ui.label("Model");
                let cur = objects::SAMPLES.iter().find(|s| s.0 == self.obj_kind).map(|s| s.1).unwrap_or("Your OBJ model");
                egui::ComboBox::from_id_salt("obj_kind").selected_text(cur).width(140.0).show_ui(ui, |ui| {
                    for (k, label, about, _) in objects::SAMPLES {
                        ui.selectable_value(&mut self.obj_kind, k.to_string(), label).on_hover_text(about);
                    }
                });
                if ui.button("Add").on_hover_text("Put one in the middle of the map (then drag it where you want it)").clicked() {
                    let size = objects::visible_size(&self.obj_kind, self.map_width_m());
                    self.objects.push(Object3D::new(&self.obj_kind, 0.5, 0.5, size));
                    self.obj_selected = Some(self.objects.len() - 1);
                }
                if ui.button("Load OBJ model…").on_hover_text("A 3D model of your own (Wavefront .obj), shown in one colour; it is set standing upright, the size you choose").clicked() {
                    if let Some(p) = crate::platform::FileDialog::new().add_filter("OBJ model", &["obj"]).pick_file() {
                        self.load_obj_file(&p);
                    }
                }
            });
            // what clicks in the 3D view do
            ui.horizontal_wrapped(|ui| {
                ui.label("In the 3D view:");
                ui.radio_value(&mut self.obj_mode, 0, "Turn the view").on_hover_text("Clicks and drags turn the view as usual");
                ui.radio_value(&mut self.obj_mode, 1, "Click to place").on_hover_text("Each click on the ground places the model chosen above");
                ui.radio_value(&mut self.obj_mode, 2, "Drag to move").on_hover_text("Drag an object to move it across the terrain; dragging elsewhere still turns the view");
            });
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button("Add sample objects")
                    .on_hover_text("A test scene: a hamlet of houses and a barn on gentle low ground, trees and pines, wind turbines and a mast on the high ground, a lighthouse at the lowest point and a few boulders")
                    .clicked()
                {
                    let hm = self.scene_hm();
                    let added = objects::sample_scene(&hm, self.map_width_m());
                    self.output.push((format!("Added {} sample objects.", added.len()), false));
                    self.objects.extend(added);
                }
                if n > 0 && ui.button("Remove all").on_hover_text("Take every object off the map").clicked() {
                    self.objects.clear();
                    self.obj_selected = None;
                }
            });
            if self.custom_hm.is_some() {
                ui.small(RichText::new("The view shows elevation made by code, so the objects are hidden; Back to panel settings shows them.").color(Color32::from_rgb(200, 120, 0)));
            }
            // the list
            let mut action: Option<(usize, u8)> = None;
            let count = self.objects.len();
            let span = self.map_width_m();
            for i in 0..count {
                let chosen = self.obj_selected == Some(i);
                let o = &mut self.objects[i];
                let frame = egui::Frame::group(ui.style()).inner_margin(egui::Margin::same(6.0));
                let frame = if chosen { frame.stroke(egui::Stroke::new(1.5f32, Color32::from_rgb(255, 140, 0))) } else { frame };
                frame.show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if ui.selectable_label(chosen, RichText::new(format!("{}. {}", i + 1, o.name)).strong()).on_hover_text("Choose it: it is ringed in the 3D view").clicked() {
                            action = Some((i, 3));
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("Remove").on_hover_text("Take it off the map").clicked() {
                                action = Some((i, 0));
                            }
                            if ui.small_button("Copy").on_hover_text("Another one beside it").clicked() {
                                action = Some((i, 1));
                            }
                        });
                    });
                    if !chosen {
                        return;
                    }
                    ui.horizontal(|ui| {
                        ui.label("Name");
                        ui.add(egui::TextEdit::singleline(&mut o.name).desired_width(150.0));
                    });
                    ui.add(egui::Slider::new(&mut o.u, 0.0..=1.0).text("West → east")).on_hover_text("Where it stands across the map: 0 = the west edge, 1 = the east edge");
                    ui.add(egui::Slider::new(&mut o.v, 0.0..=1.0).text("North → south")).on_hover_text("Where it stands down the map: 0 = the north edge, 1 = the south edge");
                    ui.add(egui::Slider::new(&mut o.size, 1.0..=(span / 4.0).max(10.0)).logarithmic(true).text("Height (m)"))
                        .on_hover_text("How tall it is, in metres; its other sizes follow its shape. Real sizes are tiny on a whole landscape, so the samples start larger");
                    ui.add(egui::Slider::new(&mut o.rotation, 0.0..=359.0).text("Turn (°)")).on_hover_text("Turned clockwise, seen from above");
                    ui.add(egui::Slider::new(&mut o.offset, -(span / 50.0)..=(span / 20.0)).text("Above the ground (m)"))
                        .on_hover_text("Raise it above the ground (or sink it into it), in metres. 0 = standing on the lowest ground under it");
                    let mut own = o.color.is_empty();
                    if ui.checkbox(&mut own, "The model's own colours").on_hover_text("Off: give its main part (walls, crown, tower...) a colour of your own").changed() {
                        o.color = if own { String::new() } else { "#c0a080".into() };
                    }
                    if !own {
                        color_row(ui, "Main colour", &mut o.color);
                    }
                    if o.kind == "file" {
                        ui.small(format!("Model file: {}", o.file));
                    }
                });
            }
            if let Some((i, what)) = action {
                match what {
                    0 => {
                        self.objects.remove(i);
                        self.obj_selected = None;
                    }
                    1 => {
                        let mut c = self.objects[i].clone();
                        c.u = (c.u + 0.03).min(1.0);
                        c.v = (c.v + 0.03).min(1.0);
                        self.objects.insert(i + 1, c);
                        self.obj_selected = Some(i + 1);
                    }
                    _ => self.obj_selected = if self.obj_selected == Some(i) { None } else { Some(i) },
                }
            }
        });
    }

    /// Add an object from a Wavefront OBJ file, in the middle of the map.
    pub(super) fn load_obj_file(&mut self, p: &std::path::Path) {
        let f = crate::vector::full_path(p);
        match objects::load_obj(&f) {
            Ok(m) => {
                let mut o = Object3D::new("file", 0.5, 0.5, objects::visible_size("file", self.map_width_m()));
                o.file = f;
                o.name = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "Model".into());
                self.output.push((format!("Loaded the 3D model {} ({} triangles).", crate::platform::describe(p), m.tris.len()), false));
                self.objects.push(o);
                self.obj_selected = Some(self.objects.len() - 1);
                self.obj_kind = "file".into();
            }
            Err(e) => self.output.push((format!("Could not load the model: {e}"), true)),
        }
    }
}
