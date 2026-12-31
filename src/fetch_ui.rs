//! The Get data view: a web map to browse the earth, a sampling square to place on it, and
//! downloads of 30 m elevation and satellite imagery for that square (each asks where to save).
//! The work itself is in fetch.rs.

use super::{JApp, Tab};
use crate::fetch::{self, Source, Square};
use eframe::egui::{self, Color32, RichText, Vec2};
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};

/// The light green of the Get data button and its download buttons.
pub const GET_GREEN: Color32 = Color32::from_rgb(150, 222, 150);

type TileKey = (Source, u32, u32, u32);

enum TileState {
    Loading,
    Ready(egui::TextureHandle),
    Missing,
}

/// The Get data view's state.
pub struct FetchUi {
    view_lat: f64,
    view_lon: f64,
    zoom: f64,
    basemap: Source,
    /// the sampling square's centre (latitude, longitude)
    centre: Option<(f64, f64)>,
    km: f64,
    unlocked: bool,
    imagery: Source,
    /// where elevation comes from: Terrarium (30 m) or Gmrt (low resolution, large scenes)
    dem_source: Source,
    open_elevation: bool,
    use_imagery: bool,
    search: String,
    results: Vec<(String, f64, f64)>,
    searching: Option<Receiver<Result<Vec<(String, f64, f64)>, String>>>,
    pub(super) running: Option<fetch::Running>,
    note: (String, bool),
    started: bool,
    tiles: HashMap<TileKey, TileState>,
    want: Option<Sender<TileKey>>,
    got: Option<Receiver<(TileKey, Option<egui::ColorImage>)>>,
    /// in the browser: the tiles asked for, where they go when fetched, and how many are on
    /// their way
    #[cfg(target_arch = "wasm32")]
    web: Option<(Receiver<TileKey>, Sender<(TileKey, Option<egui::ColorImage>)>, std::rc::Rc<std::cell::Cell<usize>>)>,
}

impl Default for FetchUi {
    fn default() -> Self {
        FetchUi {
            view_lat: 0.0,
            view_lon: 20.0,
            zoom: 2.0,
            basemap: Source::Topo,
            centre: None,
            km: 15.0,
            unlocked: false,
            imagery: Source::S2_2024,
            dem_source: Source::Terrarium,
            open_elevation: true,
            use_imagery: true,
            search: String::new(),
            results: Vec::new(),
            searching: None,
            running: None,
            note: (String::new(), false),
            started: false,
            tiles: HashMap::new(),
            want: None,
            got: None,
            #[cfg(target_arch = "wasm32")]
            web: None,
        }
    }
}

impl FetchUi {
    /// Background loaders for the map's tiles (six at a time; tiles are kept in the cache folder).
    fn loaders(&mut self, ctx: &egui::Context) {
        if self.want.is_some() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel::<TileKey>();
        let (gtx, grx) = std::sync::mpsc::channel();
        // in the browser the page fetches them itself (`web_tiles`)
        #[cfg(target_arch = "wasm32")]
        {
            let _ = ctx;
            self.web = Some((rx, gtx, Default::default()));
            self.want = Some(tx);
            self.got = Some(grx);
            return;
        }
        #[allow(unreachable_code)]
        let rx = Arc::new(Mutex::new(rx));
        for _ in 0..6 {
            let (rx, gtx, ctx) = (rx.clone(), gtx.clone(), ctx.clone());
            std::thread::spawn(move || loop {
                let Ok(k) = rx.lock().unwrap().recv() else { return };
                let (src, z, x, y) = k;
                let path = fetch::tile_path(src, z, x, y);
                if !fetch::have(&path) {
                    let _ = fetch::fetch_one(&src.url(z, x, y), &path) || src.fallback_url(z, x, y).map(|u| fetch::fetch_one(&u, &path)).unwrap_or(false);
                }
                let img = fetch::read_tile(src, z, x, y).map(|px| egui::ColorImage::from_rgba_unmultiplied([256, 256], &px));
                if gtx.send((k, img)).is_err() {
                    return;
                }
                ctx.request_repaint();
            });
        }
        self.want = Some(tx);
        self.got = Some(grx);
    }

    /// In the browser: start fetching asked-for map tiles, eight at a time (each frame).
    #[cfg(target_arch = "wasm32")]
    fn web_tiles(&mut self) {
        let Some((rx, gtx, busy)) = &self.web else { return };
        while busy.get() < 8 {
            let Ok(k) = rx.try_recv() else { return };
            busy.set(busy.get() + 1);
            let (gtx, busy) = (gtx.clone(), busy.clone());
            wasm_bindgen_futures::spawn_local(async move {
                let (src, z, x, y) = k;
                let mut got = crate::web::get(&src.url(z, x, y)).await;
                if got.is_none() {
                    if let Some(u) = src.fallback_url(z, x, y) {
                        got = crate::web::get(&u).await;
                    }
                }
                let img = got.and_then(|b| fetch::decode_tile(&b)).map(|px| egui::ColorImage::from_rgba_unmultiplied([256, 256], &px));
                let _ = gtx.send((k, img));
                busy.set(busy.get() - 1);
                crate::web::repaint();
            });
        }
    }

    pub(super) fn square(&self) -> Option<Square> {
        self.centre.map(|(lat, lon)| Square::new(lat, lon, self.km))
    }
    pub(super) fn centre(&self) -> Option<(f64, f64)> {
        self.centre
    }
    /// The name of the search result the square is on (None: not on one, or found by coordinates).
    pub(super) fn found_here(&self) -> Option<String> {
        let name = &self.results.iter().find(|r| Some((r.1, r.2)) == self.centre)?.0;
        let short = name.split(',').next().unwrap_or("").trim();
        (!short.is_empty() && short.parse::<f64>().is_err()).then(|| short.to_string())
    }
    pub(super) fn km(&self) -> f64 {
        self.km
    }
    pub(super) fn set_km(&mut self, km: f64) {
        self.km = km;
    }
}

impl JApp {
    /// For checks (JT_FETCH_TEST=<folder>): download the elevation of a 15 km square over Ben
    /// MacDhui into that folder and open it, through the same steps as the buttons.
    pub(super) fn fetch_test(&mut self, dir: std::path::PathBuf) {
        let _ = crate::vfs::create_dir_all(&dir);
        let sq = Square::new(57.07, -3.67, 15.0);
        let path = dir.join(format!("{}_dem_30m.tif", sq.slug()));
        self.fetch.centre = Some((sq.lat, sq.lon));
        self.fetch.running = Some(fetch::start(fetch::Job::Elevation { sq, src: Source::Terrarium, path }, true, self.fetch_ctx.clone()));
    }

    /// Check on downloads from anywhere (not only while the view is open).
    pub(super) fn fetch_tick(&mut self) {
        self.fetch_poll();
    }

    /// The Get data view.
    pub(super) fn fetch_view(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.fetch_prepare(&ctx, true);
        ui.horizontal_top(|ui| {
            let h = ui.available_height();
            ui.allocate_ui_with_layout(Vec2::new(300.0, h), egui::Layout::top_down(egui::Align::Min), |ui| {
                egui::ScrollArea::vertical().id_salt("fetch_controls").show(ui, |ui| {
                    ui.set_width(290.0);
                    self.fetch_controls(ui);
                });
            });
            ui.separator();
            self.fetch_map(ui);
        });
    }

    /// The map's loaders, and (`over_data`) where it opens: over the current elevation data.
    pub(super) fn fetch_prepare(&mut self, ctx: &egui::Context, over_data: bool) {
        self.fetch.loaders(ctx);
        #[cfg(target_arch = "wasm32")]
        self.fetch.web_tiles();
        // first visit: the map opens over the current elevation data, if it has a map position
        if over_data && !self.fetch.started {
            self.fetch.started = true;
            if let Some(g) = &self.geo {
                let c = crate::vector::reproject([g.x0 + g.dx * g.w as f64 / 2.0, g.y0 - g.dy * g.h as f64 / 2.0], g.crs, crate::vector::Crs::Geographic);
                if c[0].is_finite() && c[1].is_finite() && c[1].abs() < 85.0 {
                    self.fetch.view_lat = c[1];
                    self.fetch.view_lon = c[0];
                    self.fetch.zoom = 10.0;
                    self.fetch.centre = Some((c[1], c[0]));
                }
            }
        }
    }

    /// Searches and downloads that have finished.
    fn fetch_poll(&mut self) {
        if let Some(rx) = &self.fetch.searching {
            if let Ok(r) = rx.try_recv() {
                self.fetch.searching = None;
                match r {
                    Ok(v) if v.is_empty() => self.fetch.note = ("No place by that name was found.".into(), true),
                    Ok(v) => {
                        if v.len() == 1 {
                            let (_, lat, lon) = v[0].clone();
                            self.fetch_go_to(lat, lon);
                        }
                        self.fetch.results = v;
                        self.fetch.note = (String::new(), false);
                    }
                    Err(e) => self.fetch.note = (e, true),
                }
            }
        }
        let done = self.fetch.running.as_ref().and_then(|r| r.rx.try_recv().ok());
        if let Some(result) = done {
            let r = self.fetch.running.take().unwrap();
            if self.wiz_fetched(&result) {
                return;
            }
            match result {
                Ok(path) => {
                    self.output.push((format!("Saved the {} {}", r.what, path.display()), false));
                    self.fetch.note = (format!("Saved {}", path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()), false);
                    if r.open && r.elevation {
                        self.open_new_data(&path);
                        self.tab = Tab::View3D;
                    } else if r.open {
                        self.load_raster(&path);
                        self.tab = Tab::View3D;
                    }
                }
                Err(e) => {
                    self.fetch.note = (e.clone(), true);
                    self.output.push((format!("The {} download stopped: {e}", r.what), true));
                }
            }
        }
    }

    pub(super) fn fetch_go_to(&mut self, lat: f64, lon: f64) {
        let f = &mut self.fetch;
        f.view_lat = lat;
        f.view_lon = lon;
        f.zoom = f.zoom.max(10.0);
        f.centre = Some((lat, lon));
    }

    /// The search box and what it found. Returns the name of a result that was just chosen.
    pub(super) fn fetch_find(&mut self, ui: &mut egui::Ui, width: f32) -> Option<String> {
        let f = &mut self.fetch;
        ui.horizontal(|ui| {
            let r = ui.add(egui::TextEdit::singleline(&mut f.search).desired_width(width).hint_text("name, or latitude, longitude"));
            let go = ui.add_enabled(f.searching.is_none() && !f.search.trim().is_empty(), egui::Button::new("Search")).clicked() || (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
            if go && f.searching.is_none() && !f.search.trim().is_empty() {
                let (tx, rx) = std::sync::mpsc::channel();
                let (q, ctx) = (f.search.clone(), ui.ctx().clone());
                #[cfg(not(target_arch = "wasm32"))]
                std::thread::spawn(move || {
                    let _ = tx.send(fetch::find_place(&q));
                    ctx.request_repaint();
                });
                #[cfg(target_arch = "wasm32")]
                {
                    let _ = ctx;
                    match fetch::lat_lon_typed(&q) {
                        Some(p) => {
                            let _ = tx.send(Ok(vec![p]));
                        }
                        None => wasm_bindgen_futures::spawn_local(async move {
                            let r = match crate::web::get(&fetch::place_url(&q)).await {
                                Some(b) => Ok(crate::vector::place_results(&String::from_utf8_lossy(&b))),
                                None => Err(fetch::SEARCH_FAILED.to_string()),
                            };
                            let _ = tx.send(r);
                            crate::web::repaint();
                        }),
                    }
                }
                f.searching = Some(rx);
                f.results.clear();
            }
        });
        ui.small(RichText::new("Place search: © OpenStreetMap contributors (Nominatim)").weak()).on_hover_text(
            "Place names come from OpenStreetMap's Nominatim search service. The data is © OpenStreetMap contributors, under the Open Database License (ODbL). \
             The app searches only when you press Search or Enter, as Nominatim's usage policy asks.",
        );
        if f.searching.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.small("Searching…");
            });
        }
        let mut go: Option<(f64, f64, String)> = None;
        for (name, lat, lon) in &f.results {
            if ui.selectable_label(false, RichText::new(name).small()).on_hover_text(format!("{lat:.4}, {lon:.4}")).clicked() {
                go = Some((*lat, *lon, name.clone()));
            }
        }
        go.map(|(lat, lon, name)| {
            self.fetch.results.clear();
            self.fetch_go_to(lat, lon);
            name.split(',').next().unwrap_or("").trim().to_string()
        })
    }

    fn fetch_controls(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new("Get elevation and imagery").strong().size(16.0));
        ui.small("Click the map to place the square; drag to move around, scroll to zoom.");
        ui.add_space(6.0);

        // ---- find a place
        ui.label(RichText::new("Find a place").strong());
        self.fetch_find(ui, 200.0);
        let f = &mut self.fetch;
        ui.add_space(6.0);

        // ---- map and square
        ui.horizontal(|ui| {
            ui.label("Basemap:");
            ui.selectable_value(&mut f.basemap, Source::Topo, "Topographic").on_hover_text(
                "OpenTopoMap's topographic map (CC-BY-SA, map data © OpenStreetMap contributors). Where it has no tile, EOX's terrain map stands in. Their credit is shown in the map's corner.",
            );
            ui.selectable_value(&mut f.basemap, Source::S2_2024, "Satellite").on_hover_text(
                "EOxCloudless Sentinel-2 cloud-free satellite mosaic, 2024, by EOX IT Services GmbH (CC BY-NC-SA 4.0: non-commercial use only). Its credit is shown in the map's corner.",
            );
        });
        ui.add_space(4.0);
        ui.label(RichText::new("Sampling square").strong());
        ui.horizontal(|ui| {
            for (km, tip) in [
                (5.0, "A 5 km square: a small, detailed area such as a single hill, valley or town. Quick to download"),
                (15.0, "A 15 km square: a mountain range section, a lake with its shores or a city and its surroundings"),
                (100.0, "A 100 km square: a whole region. Larger download; GMRT (below) is the lighter, quicker elevation source at this size"),
            ] {
                let tip = if f.unlocked { format!("{tip}. Untick \"Unlock the size\" to use this preset") } else { tip.to_string() };
                if ui
                    .add_enabled(!f.unlocked, egui::SelectableLabel::new((f.km - km).abs() < 1e-6, format!("{km} km")))
                    .on_hover_text(&tip)
                    .on_disabled_hover_text(&tip)
                    .clicked()
                {
                    f.km = km;
                }
            }
        });
        ui.checkbox(&mut f.unlocked, "Unlock the size").on_hover_text(format!(
            "Choose any size from 1 to {:.0} km a side. For squares of about 100 km or more, GMRT (below) is the lighter, quicker elevation source",
            fetch::MAX_KM
        ));
        if f.unlocked {
            ui.add(egui::Slider::new(&mut f.km, 1.0..=fetch::MAX_KM).step_by(0.5).suffix(" km"));
        }
        match f.square() {
            Some(sq) => {
                ui.small(format!(
                    "Centre {:.4}°{}, {:.4}°{}   ·   UTM zone {}{} (EPSG {})",
                    sq.lat.abs(),
                    if sq.lat >= 0.0 { "N" } else { "S" },
                    sq.lon.abs(),
                    if sq.lon >= 0.0 { "E" } else { "W" },
                    sq.zone,
                    if sq.north { "N" } else { "S" },
                    sq.epsg
                ));
                let (cells, res) = if f.dem_source == Source::Gmrt { fetch::gmrt_grid(&sq) } else { (sq.dem_cells, sq.dem_res) };
                ui.small(format!("Elevation: {0} × {0} cells of {1:.0} m", cells, res));
                ui.small(format!("Imagery: {0} × {0} pixels of {1:.0} m", sq.img_px, sq.img_res));
            }
            None => {
                ui.small(RichText::new("Click the map to place the square.").color(Color32::from_rgb(200, 120, 0)));
            }
        }
        ui.add_space(8.0);
        let busy = f.running.is_some();
        let have = f.centre.is_some();

        // ---- elevation
        ui.label(RichText::new("Elevation").strong());
        ui.horizontal(|ui| {
            ui.selectable_value(&mut f.dem_source, Source::Terrarium, "30 m (detailed)").on_hover_text(
                "AWS Terrain Tiles: open elevation data for the whole earth at 30 m. Best up to about 100 km; larger squares are laid out coarser (within 4000 cells a side) and take many tiles",
            );
            ui.selectable_value(&mut f.dem_source, Source::Gmrt, "GMRT (low resolution)").on_hover_text(
                "GMRT: land and sea floor in one contiguous grid (about 60 m, 120 m beyond 120 km a side), fetched in one piece. \
                 Lighter and quicker for large scenes of about 100 km or more, up to 200 km, and shows the sea bed too. CC BY 4.0",
            );
        });
        ui.small(if f.dem_source == Source::Gmrt {
            "GMRT: contiguous land and sea-floor heights, low resolution; allows large scenes of ~100 km or more."
        } else {
            "AWS Terrain Tiles: open 30 m elevation for the whole earth (land and sea floor)."
        });
        // in the browser: where the downloads go (a folder of the person's choosing, or the manual save location)
        #[cfg(target_arch = "wasm32")]
        crate::web::save_folder_ui(ui);
        ui.checkbox(&mut f.open_elevation, "Open it when it's saved").on_hover_text("Make it the elevation data in SODcomplex as soon as it is saved");
        let mut start: Option<bool> = None;
        if ui
            .add_enabled(have && !busy, egui::Button::new(RichText::new("Download elevation…").strong().color(Color32::BLACK)).fill(GET_GREEN).min_size(Vec2::new(200.0, 28.0)))
            .on_hover_text("Choose where to save it, then fetch it: a GeoTIFF of heights in metres, in the square's UTM zone, with an attributions file of the same name giving its sources' citation")
            .clicked()
        {
            start = Some(true);
        }
        ui.add_space(8.0);

        // ---- imagery
        ui.label(RichText::new("Satellite imagery").strong());
        egui::ComboBox::from_id_salt("fetch_imagery")
            .selected_text(f.imagery.about().0)
            .width(260.0)
            .show_ui(ui, |ui| {
                for s in [Source::S2_2024, Source::S2_2016, Source::Usgs] {
                    let (name, licence, _) = s.about();
                    ui.selectable_value(&mut f.imagery, s, format!("{name} ({licence})"));
                }
            });
        ui.small(match f.imagery {
            Source::S2_2024 => "Cloud-free 10 m mosaic of the whole earth. Free for non-commercial use, with credit.",
            Source::S2_2016 => "Cloud-free 10 m mosaic of the whole earth (older). Free for any use, with credit.",
            _ => "Sharp aerial photos of the United States only. Public domain.",
        });
        ui.checkbox(&mut f.use_imagery, "Use it as the surface colour").on_hover_text("Lay it over the current elevation data as soon as it is saved (lined up by its map position)");
        if ui
            .add_enabled(have && !busy, egui::Button::new(RichText::new("Download imagery…").strong().color(Color32::BLACK)).fill(GET_GREEN).min_size(Vec2::new(200.0, 28.0)))
            .on_hover_text("Choose where to save it, then fetch it: an RGB GeoTIFF lined up exactly with the elevation (three pixels to each elevation cell), with an attributions file of the same name giving its citation and licence")
            .clicked()
        {
            start = Some(false);
        }
        ui.add_space(8.0);

        // ---- progress
        if let Some(r) = &f.running {
            let (done, total) = (r.prog.done.load(std::sync::atomic::Ordering::Relaxed), r.prog.total.load(std::sync::atomic::Ordering::Relaxed).max(1));
            ui.label(crate::threads::PLock::plock(&r.prog.stage).clone());
            ui.add(egui::ProgressBar::new(done as f32 / total as f32).show_percentage().desired_width(260.0));
            if ui.button("Cancel").clicked() {
                r.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(150));
        }
        if !f.note.0.is_empty() {
            let c = if f.note.1 { Color32::from_rgb(200, 60, 40) } else { Color32::from_rgb(40, 120, 60) };
            ui.label(RichText::new(&f.note.0).color(c));
        }
        ui.add_space(10.0);
        ui.small(RichText::new(format!("Map: {}", f.basemap.about().2)).weak());

        // ---- start a download: always ask where to save
        if let (Some(elevation), Some(sq)) = (start, f.square()) {
            let (name, filter) = if elevation {
                let name = if f.dem_source == Source::Gmrt {
                    format!("{}_gmrt_{:.0}m.tif", sq.slug(), fetch::gmrt_grid(&sq).1)
                } else {
                    format!("{}_dem_{:.0}m.tif", sq.slug(), sq.dem_res)
                };
                (name, "Elevation GeoTIFF")
            } else {
                let tag = match f.imagery {
                    Source::S2_2016 => "s2cloudless2016",
                    Source::Usgs => "usgs",
                    _ => "s2cloudless2024",
                };
                (format!("{}_{tag}_{:.0}m_rgb.tif", sq.slug(), sq.img_res), "Imagery GeoTIFF")
            };
            if let Some(mut path) = crate::dialog::FileDialog::new().add_filter(filter, &["tif", "tiff"]).set_file_name(&name).save_file() {
                if path.extension().is_none() {
                    path.set_extension("tif");
                }
                let job = if elevation { fetch::Job::Elevation { sq, src: f.dem_source, path } } else { fetch::Job::Imagery { sq, src: f.imagery, path } };
                let open = if elevation { f.open_elevation } else { f.use_imagery };
                f.note = (String::new(), false);
                f.running = Some(fetch::start(job, open, ui.ctx().clone()));
            }
        }
    }

    /// The web map with the sampling square (and the current elevation data's outline).
    pub(super) fn fetch_map(&mut self, ui: &mut egui::Ui) {
        let (rect, resp) = ui.allocate_exact_size(ui.available_size(), egui::Sense::click_and_drag());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, Color32::from_rgb(222, 228, 232));
        let f = &mut self.fetch;
        // tiles that arrived
        if let Some(rx) = &f.got {
            while let Ok((k, img)) = rx.try_recv() {
                let st = match img {
                    Some(img) => TileState::Ready(ui.ctx().load_texture(format!("tile_{:?}", k), img, egui::TextureOptions::LINEAR)),
                    None => TileState::Missing,
                };
                f.tiles.insert(k, st);
            }
        }
        // pan and zoom
        let zi_of = |zoom: f64, src: Source| (zoom.floor() as u32).clamp(1, src.max_zoom());
        if resp.dragged() {
            let d = resp.drag_delta();
            let z = f.zoom;
            let world = 256.0 * 2f64.powf(z);
            let cx = fetch::lon_to_x(f.view_lon, 0) * world - d.x as f64;
            let cy = (fetch::lat_to_y(f.view_lat, 0) * world - d.y as f64).clamp(0.0, world);
            f.view_lon = fetch::x_to_lon(cx / world, 0);
            f.view_lat = fetch::y_to_lat(cy / world, 0);
        }
        let to_screen = |lat: f64, lon: f64, f: &FetchUi| -> egui::Pos2 {
            let world = 256.0 * 2f64.powf(f.zoom);
            let dx = (fetch::lon_to_x(lon, 0) - fetch::lon_to_x(f.view_lon, 0)) * world;
            let dy = (fetch::lat_to_y(lat, 0) - fetch::lat_to_y(f.view_lat, 0)) * world;
            rect.center() + Vec2::new(dx as f32, dy as f32)
        };
        let from_screen = |p: egui::Pos2, f: &FetchUi| -> (f64, f64) {
            let world = 256.0 * 2f64.powf(f.zoom);
            let x = fetch::lon_to_x(f.view_lon, 0) + (p.x - rect.center().x) as f64 / world;
            let y = fetch::lat_to_y(f.view_lat, 0) + (p.y - rect.center().y) as f64 / world;
            (fetch::y_to_lat(y.clamp(0.0, 1.0), 0), fetch::x_to_lon(x, 0))
        };
        if resp.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                // zoom about the mouse
                let at = resp.hover_pos().unwrap_or(rect.center());
                let before = from_screen(at, f);
                f.zoom = (f.zoom + scroll as f64 * 0.004).clamp(1.0, 17.0);
                let after = from_screen(at, f);
                f.view_lat = (f.view_lat + before.0 - after.0).clamp(-85.0, 85.0);
                f.view_lon += before.1 - after.1;
            }
        }
        if resp.clicked() {
            if let Some(p) = resp.interact_pointer_pos() {
                let (lat, lon) = from_screen(p, f);
                f.centre = Some((lat.clamp(-80.0, 84.0), ((lon + 180.0).rem_euclid(360.0)) - 180.0));
            }
        }
        // draw the tiles (a coarser tile stands in while a finer one loads)
        let src = f.basemap;
        let zi = zi_of(f.zoom, src);
        let n = 1i64 << zi;
        let scale = 2f64.powf(f.zoom - zi as f64);
        let size = 256.0 * scale;
        let cx = fetch::lon_to_x(f.view_lon, zi) * 256.0;
        let cy = fetch::lat_to_y(f.view_lat, zi) * 256.0;
        let (half_w, half_h) = (rect.width() as f64 / 2.0, rect.height() as f64 / 2.0);
        let (tx0, tx1) = (((cx - half_w / scale) / 256.0).floor() as i64, ((cx + half_w / scale) / 256.0).floor() as i64);
        let (ty0, ty1) = ((((cy - half_h / scale) / 256.0).floor() as i64).max(0), (((cy + half_h / scale) / 256.0).floor() as i64).min(n - 1));
        let mut wanted: Vec<TileKey> = Vec::new();
        for ty in ty0..=ty1 {
            for tx in tx0..=tx1 {
                let (x, y) = (tx.rem_euclid(n) as u32, ty as u32);
                let min = rect.center() + Vec2::new(((tx as f64 * 256.0 - cx) * scale) as f32, ((ty as f64 * 256.0 - cy) * scale) as f32);
                let r = egui::Rect::from_min_size(min, Vec2::splat(size as f32 + 0.5));
                let key = (src, zi, x, y);
                match f.tiles.get(&key) {
                    Some(TileState::Ready(t)) => {
                        painter.image(t.id(), r, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
                        continue;
                    }
                    Some(TileState::Missing) => {}
                    Some(TileState::Loading) => {}
                    None => wanted.push(key),
                }
                // a parent tile, cut to this one's part
                for up in 1..=4u32 {
                    if zi < up {
                        break;
                    }
                    let (pz, px, py) = (zi - up, x >> up, y >> up);
                    if let Some(TileState::Ready(t)) = f.tiles.get(&(src, pz, px, py)) {
                        let k = (1u32 << up) as f32;
                        let (sx, sy) = ((x - (px << up)) as f32 / k, (y - (py << up)) as f32 / k);
                        painter.image(t.id(), r, egui::Rect::from_min_max(egui::pos2(sx, sy), egui::pos2(sx + 1.0 / k, sy + 1.0 / k)), Color32::WHITE);
                        break;
                    }
                }
            }
        }
        // ask for the visible tiles nearest the middle first
        wanted.sort_by_key(|k| {
            let (dx, dy) = (k.2 as f64 * 256.0 + 128.0 - cx, k.3 as f64 * 256.0 + 128.0 - cy);
            (dx * dx + dy * dy) as i64
        });
        if let Some(tx) = &f.want {
            for k in wanted {
                f.tiles.insert(k, TileState::Loading);
                let _ = tx.send(k);
            }
        }
        // keep the memory in check: drop tiles far from this zoom
        if f.tiles.len() > 900 {
            f.tiles.retain(|k, s| matches!(s, TileState::Loading) || (k.1 as i64 - zi as i64).abs() <= 1);
        }
        // the current elevation data's outline
        if let Some(g) = &self.geo {
            let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0), (0.0, 0.0)];
            let pts: Vec<egui::Pos2> = corners
                .iter()
                .map(|(u, v)| {
                    let p = crate::vector::reproject([g.x0 + u * g.dx * g.w as f64, g.y0 - v * g.dy * g.h as f64], g.crs, crate::vector::Crs::Geographic);
                    to_screen(p[1], p[0], &self.fetch)
                })
                .collect();
            if g.crs != crate::vector::Crs::Unknown {
                painter.add(egui::Shape::dashed_line(&pts, egui::Stroke::new(1.5, Color32::from_rgb(230, 120, 30)), 6.0, 4.0));
            }
        }
        // the sampling square
        let f = &self.fetch;
        if let Some(sq) = f.square() {
            let pts: Vec<egui::Pos2> = sq.outline().iter().map(|(lat, lon)| to_screen(*lat, sq.lon + ((lon - sq.lon + 540.0).rem_euclid(360.0) - 180.0), f)).collect();
            painter.add(egui::Shape::convex_polygon(pts.clone(), Color32::from_rgba_unmultiplied(120, 190, 240, 50), egui::Stroke::new(2.0, Color32::from_rgb(30, 120, 200))));
            let c = to_screen(sq.lat, sq.lon, f);
            painter.line_segment([c - Vec2::new(7.0, 0.0), c + Vec2::new(7.0, 0.0)], egui::Stroke::new(1.5, Color32::from_rgb(30, 120, 200)));
            painter.line_segment([c - Vec2::new(0.0, 7.0), c + Vec2::new(0.0, 7.0)], egui::Stroke::new(1.5, Color32::from_rgb(30, 120, 200)));
            painter.text(pts[0] + Vec2::new(4.0, -4.0), egui::Align2::LEFT_BOTTOM, format!("{} km", if f.km.fract() == 0.0 { format!("{}", f.km) } else { format!("{:.1}", f.km) }), egui::FontId::proportional(13.0), Color32::from_rgb(20, 80, 150));
        }
        // where the mouse is, and the credit
        if let Some(p) = resp.hover_pos() {
            let (lat, lon) = from_screen(p, f);
            painter.text(rect.right_bottom() + Vec2::new(-8.0, -22.0), egui::Align2::RIGHT_BOTTOM, format!("{:.4}°{}, {:.4}°{}", lat.abs(), if lat >= 0.0 { "N" } else { "S" }, lon.abs(), if lon >= 0.0 { "E" } else { "W" }), egui::FontId::monospace(12.0), Color32::from_black_alpha(190));
        }
        painter.text(rect.right_bottom() + Vec2::new(-8.0, -6.0), egui::Align2::RIGHT_BOTTOM, f.basemap.about().2, egui::FontId::proportional(10.0), Color32::from_black_alpha(160));
    }
}
