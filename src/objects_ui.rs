//! The "3D objects" panel section and placing and moving objects in the 3D view: add sample
//! models or OBJ files, click on the ground to place them, drag them to move them, and set each
//! one's position, size, turn, height above the ground and colour.

use super::{color_row, limits_editor, reset_button, JApp};
use std::sync::Arc;
use crate::objects::{self, Object3D};
use crate::render3d;
use eframe::egui::{self, Color32, RichText};

impl JApp {
    /// The objects every forest places on the current ground (kept until the ground, the cell
    /// size or a forest's settings change).
    pub(super) fn scattered_objects(&mut self) -> Arc<Vec<Object3D>> {
        if self.scatters.iter().all(|s| !s.on) {
            if self.scatter_cache.is_some() {
                self.scatter_cache = None;
            }
            return Arc::new(Vec::new());
        }
        // (nothing grows under the 3D view's water)
        let water = if self.view.water { self.view.waterdepth } else { f32::NEG_INFINITY };
        let key = (Arc::as_ptr(&self.hm_base) as usize, self.map.cell_size.to_bits() ^ water.to_bits().rotate_left(16), self.scatters.clone());
        if let Some((k, v, _)) = &self.scatter_cache {
            if *k == key {
                return v.clone();
            }
        }
        let ground = self.hm_base.clone();
        let cell = self.map.cell_size;
        let (gw, gh) = ((ground.w.max(2) - 1) as f32, (ground.h.max(2) - 1) as f32);
        let mut all = Vec::new();
        let mut counts = Vec::new();
        for s in &self.scatters {
            let mut placed = s.place(&ground, cell);
            if water.is_finite() {
                placed.retain(|o| ground.sample(o.u * gw, o.v * gh) > water);
            }
            counts.push(placed.len());
            all.extend(placed);
        }
        let v = Arc::new(all);
        self.scatter_cache = Some((key, v.clone(), counts));
        v
    }

    /// The map's area in square kilometres.
    fn map_area_km2(&self) -> f32 {
        let c = self.map.cell_size.abs().max(1e-6);
        (self.hm.w.max(2) - 1) as f32 * c * (self.hm.h.max(2) - 1) as f32 * c / 1.0e6
    }

    /// Forests and other spreads of one model: add one, and each one's settings.
    fn forests_ui(&mut self, ui: &mut egui::Ui) {
        ui.add_space(4.0);
        ui.label(RichText::new("Forests and scattered objects").strong());
        ui.small("Spread many of one model over the land by itself: so many per km² where the altitude, slope and facing suit them, in groves or evenly, each a different height.");
        let area = self.map_area_km2();
        ui.horizontal_wrapped(|ui| {
            let mut add: Option<(&str, crate::beta::Limits)> = None;
            if ui.button("Add a forest").on_hover_text("Trees of the model chosen above (broadleaf trees if it isn't a tree, pine or boulder) on slopes gentler than 35°").clicked() {
                let kind = if ["tree", "pine", "rock", "file"].contains(&self.obj_kind.as_str()) { self.obj_kind.as_str() } else { "tree" };
                add = Some((if kind == "file" && !self.objects.iter().any(|o| o.kind == "file") { "tree" } else { kind }, crate::beta::Limits { max_slope: Some([35.0, 10.0]), ..Default::default() }));
            }
            let (alo, ahi) = self.hm_base.min_max();
            let span = (ahi - alo).abs().max(1.0);
            if ui.small_button("Woodland in the valleys").on_hover_text("Broadleaf trees on the lower half of the heights, on gentle slopes").clicked() {
                add = Some(("tree", crate::beta::Limits { max_alt: Some([alo + span * 0.5, span * 0.1]), max_slope: Some([25.0, 10.0]), ..Default::default() }));
            }
            if ui.small_button("Pines on the hillsides").on_hover_text("Conifers between a quarter and three quarters of the heights, on slopes from 8° to 40°").clicked() {
                add = Some(("pine", crate::beta::Limits { min_alt: Some([alo + span * 0.25, span * 0.08]), max_alt: Some([alo + span * 0.75, span * 0.08]), min_slope: Some([8.0, 6.0]), max_slope: Some([40.0, 8.0]), ..Default::default() }));
            }
            if ui.small_button("Boulders on steep ground").on_hover_text("Boulders on slopes steeper than 25°").clicked() {
                add = Some(("rock", crate::beta::Limits { min_slope: Some([25.0, 10.0]), ..Default::default() }));
            }
            if let Some((kind, limits)) = add {
                let n = if kind == "rock" { 600.0 } else { 1500.0 };
                let size = objects::visible_size(kind, self.map_width_m()) * if kind == "rock" { 0.5 } else { 0.6 };
                let mut s = crate::objects::Scatter::new(kind, crate::objects::Scatter::density_for(n, area), size.round().max(1.0));
                if kind == "file" {
                    if let Some(f) = self.objects.iter().rev().find(|o| o.kind == "file") {
                        s.file = f.file.clone();
                        s.name = format!("{}s", f.name);
                    }
                }
                s.limits = limits;
                s.seed = self.scatters.len() as u32 + 1;
                self.scatters.push(s);
            }
        });
        let counts = self.scatter_cache.as_ref().map(|c| c.2.clone()).unwrap_or_default();
        let (alo, ahi) = self.hm_base.min_max();
        let span = (ahi - alo).abs().max(1.0);
        let fz_speed = (span / 300.0).max(0.1);
        let max_size = (self.map_width_m() / 4.0).max(10.0);
        let mut remove: Option<usize> = None;
        for i in 0..self.scatters.len() {
            let placed = if self.scatters[i].on { counts.get(i).copied() } else { None };
            let s = &mut self.scatters[i];
            egui::Frame::group(ui.style()).inner_margin(egui::Margin::same(6.0)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.checkbox(&mut s.on, "").on_hover_text("Show this forest");
                    ui.add(egui::TextEdit::singleline(&mut s.name).desired_width(140.0));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Remove").on_hover_text("Take this forest off the map").clicked() {
                            remove = Some(i);
                        }
                        if let Some(n) = placed {
                            ui.small(format!("{n} placed"));
                        }
                    });
                });
                if !s.on {
                    return;
                }
                ui.horizontal(|ui| {
                    ui.label("Model");
                    let cur = if s.kind == "file" { "Your OBJ model" } else { objects::SAMPLES.iter().find(|x| x.0 == s.kind).map(|x| x.1).unwrap_or("Tree") };
                    egui::ComboBox::from_id_salt(("scatter_kind", i)).selected_text(cur).width(130.0).show_ui(ui, |ui| {
                        for (k, label, about, _) in objects::SAMPLES {
                            if ui.selectable_label(s.kind == k, label).on_hover_text(about).clicked() {
                                s.kind = k.to_string();
                                s.file.clear();
                            }
                        }
                    });
                });
                ui.add(egui::Slider::new(&mut s.density, 0.01..=5000.0).logarithmic(true).text("Per km²"))
                    .on_hover_text(format!("How many per square kilometre where the ground fully suits them (this map is {area:.1} km²). At most {} are placed", crate::objects::MAX_SCATTER));
                ui.add(egui::Slider::new(&mut s.size, 1.0..=max_size).logarithmic(true).text("Height (m)"))
                    .on_hover_text("Their average height in metres. Real trees are tiny on a whole landscape, so forests start larger");
                ui.add(egui::Slider::new(&mut s.size_var, 0.0..=0.9).text("Height variation"))
                    .on_hover_text("How much their heights differ: 0 = all the same, 0.5 = from half to one and a half times the height");
                ui.add(egui::Slider::new(&mut s.clumping, 0.0..=1.0).text("Clumping"))
                    .on_hover_text("0 = spread evenly; higher = gathered into groves with clearings between, as real woods grow");
                ui.add_enabled(s.clumping > 0.0, egui::Slider::new(&mut s.clump_fuzz, 0.0..=1.0).text("Clumping fuzziness"))
                    .on_hover_text("0 = clean grove edges and empty clearings; higher = softer edges and lone ones (outliers) scattered out into the clearings");
                ui.horizontal(|ui| {
                    ui.label("Seed");
                    ui.add(egui::DragValue::new(&mut s.seed).range(0..=100000)).on_hover_text("Each number places them differently");
                    if ui.small_button("New pattern").on_hover_text("Another random arrangement").clicked() {
                        s.seed = s.seed.wrapping_mul(1103515245).wrapping_add(12345) % 100000;
                    }
                });
                let mut own = s.color.is_empty();
                if ui.checkbox(&mut own, "The model's own colours").on_hover_text("Off: give their main part (crowns, needles...) a colour of your own").changed() {
                    s.color = if own { String::new() } else { "#3d6b2a".into() };
                }
                if !own {
                    color_row(ui, "Main colour", &mut s.color);
                    second_colour(ui, &mut s.color2, &s.color, "Each one takes a shade somewhere between the two colours (8 shades, spread at random), so a forest isn't all one green");
                }
                limits_editor(ui, &mut s.limits, alo, span, fz_speed, ("scatter_where", i), "the forest");
            });
        }
        if let Some(i) = remove {
            self.scatters.remove(i);
        }
    }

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
        let total = n + self.scattered_objects().len();
        let title = if total == 0 { "3D objects".to_string() } else { format!("3D objects ({total})") };
        let mut header = egui::CollapsingHeader::new(self.hdr(&title)).id_salt("objects3d").default_open(false);
        // (JT_OPEN=objects opens it for automatic checks, with the first object chosen)
        if self.shot.is_some() && std::env::var("JT_OPEN").as_deref() == Ok("objects") {
            header = header.open(Some(true));
            ui.scroll_to_cursor(Some(egui::Align::TOP));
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
                if total > 0 && ui.button("Remove all").on_hover_text("Take every object and forest off the map").clicked() {
                    self.objects.clear();
                    self.scatters.clear();
                    self.obj_selected = None;
                }
            });
            if self.custom_hm.is_some() {
                ui.small(RichText::new("The view shows elevation made by code, so the objects are hidden; Back to panel settings shows them.").color(Color32::from_rgb(200, 120, 0)));
            }
            self.forests_ui(ui);
            if !self.objects.is_empty() {
                ui.add_space(4.0);
                ui.label(RichText::new("Objects placed one by one").strong());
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
                        second_colour(ui, &mut o.color2, &o.color, "Its main part takes a shade between the two colours, picked by where it stands (copies placed elsewhere take other shades)");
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
}
/// "Second colour": a tick box and, when on, its colour (starting a little lighter than the first).
fn second_colour(ui: &mut egui::Ui, color2: &mut String, first: &str, tip: &str) {
    let mut two = !color2.is_empty();
    if ui.checkbox(&mut two, "Second colour (vary between the two)").on_hover_text(tip).changed() {
        *color2 = if two {
            let c = crate::grid::parse_color(first).unwrap_or([0.4, 0.6, 0.3]);
            let l = |v: f32| ((v + 0.12) * 255.0).round().clamp(0.0, 255.0) as u8;
            format!("#{:02x}{:02x}{:02x}", l(c[0]), l(c[1] + 0.04), l(c[2]))
        } else {
            String::new()
        };
    }
    if two {
        color_row(ui, "Second colour", color2);
    }
}

impl JApp {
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