//! Getting elevation and satellite imagery for a square of the earth (Get data): a square of
//! chosen size centred on a point, laid out in that point's UTM zone, is filled from web map
//! tiles and saved as GeoTIFFs that line up exactly (elevation at 30 m; imagery at 10 m, three
//! pixels to each elevation cell, coarser only for very large squares).
//!
//! Sources (as the TerraSlice workbench the person supplied uses them):
//! - elevation: AWS Terrain Tiles ("terrarium" PNGs: height = R x 256 + G + B / 256 - 32768 m),
//!   free and open (SRTM, ASTER, ETOPO1 and other public data);
//! - imagery: EOX Sentinel-2 cloudless mosaics (2024, CC BY-NC-SA 4.0; 2016, CC BY 4.0), or the
//!   USGS National Map orthoimagery (US public domain);
//! - place search: OpenStreetMap's Nominatim.
//! Tiles are fetched with Windows' own curl (no extra libraries), kept in a cache folder, and
//! decoded with the image library the program already uses. In the browser the page fetches
//! them first (`wanted`, then `web::fetch_all`) into the cache kept in the browser's storage, and the same steps
//! then run over what arrived.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

const EARTH: f64 = 40_075_016.685_578_49;
/// elevation cell size (m)
pub const DEM_RES: f64 = 30.0;
/// biggest imagery side in pixels (beyond it the imagery is coarser than 10 m)
const MAX_IMAGE_SIDE: usize = 4000;
/// biggest 30 m elevation side in cells (beyond it, about 120 km, the cells are coarser)
const MAX_DEM_SIDE: usize = 4000;
/// the largest sampling square (km a side)
pub const MAX_KM: f64 = 200.0;
/// GMRT grids at most this many cells a side
const MAX_GMRT_SIDE: usize = 2500;
pub const NODATA: f32 = -9999.0;
pub const USER_AGENT: &str = "SODcomplex/1.0 (desktop terrain studio)";

/// The sampling square: centre, UTM zone and its extent, and the grids it is cut into.
#[derive(Clone, Debug, PartialEq)]
pub struct Square {
    pub lat: f64,
    pub lon: f64,
    pub km: f64,
    pub zone: u8,
    pub north: bool,
    pub epsg: u32,
    pub min_e: f64,
    pub max_n: f64,
    /// side in metres (a whole number of elevation cells)
    pub extent: f64,
    /// elevation cells a side and their size (30 m; coarser beyond 120 km, to stay within 4000
    /// cells)
    pub dem_cells: usize,
    pub dem_res: f64,
    /// imagery pixels a side and their size (m)
    pub img_px: usize,
    pub img_res: f64,
}

impl Square {
    pub fn new(lat: f64, lon: f64, km: f64) -> Square {
        let lat = lat.clamp(-80.0, 84.0);
        let lon = ((lon + 180.0).rem_euclid(360.0)) - 180.0;
        let km = km.clamp(1.0, MAX_KM);
        let zone = (((lon + 180.0) / 6.0).floor() as i32 + 1).clamp(1, 60) as u8;
        let north = lat >= 0.0;
        let c = crate::vector::utm_forward(lon, lat, zone, north);
        let cells30 = ((km * 1000.0 / DEM_RES).round() as usize).max(33);
        let (dem_cells, dem_res) = if cells30 <= MAX_DEM_SIDE { (cells30, DEM_RES) } else { (MAX_DEM_SIDE, km * 1000.0 / MAX_DEM_SIDE as f64) };
        let extent = dem_cells as f64 * dem_res;
        // 10 m (3 pixels to an elevation cell) as long as the picture stays a sensible size
        let mut sub = 3usize;
        while sub > 1 && dem_cells * sub > MAX_IMAGE_SIDE {
            sub -= 1;
        }
        let (img_px, img_res) = if dem_cells * sub <= MAX_IMAGE_SIDE {
            (dem_cells * sub, dem_res / sub as f64)
        } else {
            (MAX_IMAGE_SIDE, extent / MAX_IMAGE_SIDE as f64)
        };
        Square {
            lat,
            lon,
            km,
            zone,
            north,
            epsg: if north { 32600 } else { 32700 } + zone as u32,
            min_e: c[0].round() - extent / 2.0,
            max_n: c[1].round() + extent / 2.0,
            extent,
            dem_cells,
            dem_res,
            img_px,
            img_res,
        }
    }

    /// A place in the square (u across from the west edge, v down from the north edge, 0..1) on
    /// the earth: (latitude, longitude).
    pub fn lat_lon(&self, u: f64, v: f64) -> (f64, f64) {
        let ll = crate::vector::utm_inverse(self.min_e + u * self.extent, self.max_n - v * self.extent, self.zone, self.north);
        (ll[1], ll[0])
    }

    /// The square's outline on the earth (latitude, longitude), 8 points an edge.
    pub fn outline(&self) -> Vec<(f64, f64)> {
        let mut r = Vec::with_capacity(32);
        for (u0, v0, u1, v1) in [(0.0, 0.0, 1.0, 0.0), (1.0, 0.0, 1.0, 1.0), (1.0, 1.0, 0.0, 1.0), (0.0, 1.0, 0.0, 0.0)] {
            for s in 0..8 {
                let t = s as f64 / 8.0;
                r.push(self.lat_lon(u0 + (u1 - u0) * t, v0 + (v1 - v0) * t));
            }
        }
        r
    }

    /// A short name for files: sod_15km_15.744S_29.199E_epsg32735.
    pub fn slug(&self) -> String {
        let km = if (self.km - self.km.round()).abs() < 1e-6 { format!("{}", self.km.round()) } else { format!("{:.1}", self.km).replace('.', "p") };
        format!(
            "sod_{km}km_{:.3}{}_{:.3}{}_epsg{}",
            self.lat.abs(),
            if self.lat >= 0.0 { "N" } else { "S" },
            self.lon.abs(),
            if self.lon >= 0.0 { "E" } else { "W" },
            self.epsg
        )
    }
}

// ------------------------------------------------------------------ web map tiles

pub fn lon_to_x(lon: f64, z: u32) -> f64 {
    (lon + 180.0) / 360.0 * (1u64 << z) as f64
}
pub fn lat_to_y(lat: f64, z: u32) -> f64 {
    let r = lat.clamp(-85.051_128_78, 85.051_128_78).to_radians();
    (1.0 - (r.tan() + 1.0 / r.cos()).ln() / std::f64::consts::PI) / 2.0 * (1u64 << z) as f64
}
pub fn x_to_lon(x: f64, z: u32) -> f64 {
    x / (1u64 << z) as f64 * 360.0 - 180.0
}
pub fn y_to_lat(y: f64, z: u32) -> f64 {
    let n = std::f64::consts::PI - 2.0 * std::f64::consts::PI * y / (1u64 << z) as f64;
    n.sinh().atan().to_degrees()
}

/// A web map tile source.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    /// AWS terrain tiles (elevation in the colours)
    Terrarium,
    /// EOX Sentinel-2 cloudless 2024 (falls back to 2023)
    S2_2024,
    /// EOX Sentinel-2 cloudless 2016
    S2_2016,
    /// USGS National Map orthoimagery (United States)
    Usgs,
    /// OpenTopoMap (browsing only)
    Topo,
    /// GMRT (Global Multi-Resolution Topography): land and sea floor in one grid, about 60-120 m,
    /// fetched whole for the square from its GridServer (not as tiles)
    Gmrt,
}

impl Source {
    /// Every source, for looking one up by name.
    pub const ALL: [Source; 6] = [Source::Terrarium, Source::S2_2024, Source::S2_2016, Source::Usgs, Source::Topo, Source::Gmrt];
    pub fn url(self, z: u32, x: u32, y: u32) -> String {
        match self {
            Source::Terrarium => format!("https://s3.amazonaws.com/elevation-tiles-prod/terrarium/{z}/{x}/{y}.png"),
            Source::S2_2024 => format!("https://tiles.maps.eox.at/wmts/1.0.0/s2cloudless-2024_3857/default/g/{z}/{y}/{x}.jpg"),
            Source::S2_2016 => format!("https://tiles.maps.eox.at/wmts/1.0.0/s2cloudless_3857/default/g/{z}/{y}/{x}.jpg"),
            Source::Usgs => format!("https://basemap.nationalmap.gov/arcgis/rest/services/USGSImageryOnly/MapServer/tile/{z}/{y}/{x}"),
            Source::Topo => format!("https://{}.tile.opentopomap.org/{z}/{x}/{y}.png", ["a", "b", "c"][((x + y) % 3) as usize]),
            Source::Gmrt => "https://www.gmrt.org/services/GridServer".into(),
        }
    }
    /// A second address to try when the first has no tile.
    pub fn fallback_url(self, z: u32, x: u32, y: u32) -> Option<String> {
        match self {
            Source::S2_2024 => Some(format!("https://tiles.maps.eox.at/wmts/1.0.0/s2cloudless-2023_3857/default/g/{z}/{y}/{x}.jpg")),
            Source::Topo => Some(format!("https://tiles.maps.eox.at/wmts/1.0.0/terrain_3857/default/g/{z}/{y}/{x}.jpg")),
            _ => None,
        }
    }
    pub fn max_zoom(self) -> u32 {
        match self {
            Source::Terrarium => 13,
            Source::Topo => 17,
            _ => 14,
        }
    }
    fn key(self) -> &'static str {
        match self {
            Source::Terrarium => "terrarium",
            Source::S2_2024 => "s2_2024",
            Source::S2_2016 => "s2_2016",
            Source::Usgs => "usgs",
            Source::Topo => "topo",
            Source::Gmrt => "gmrt",
        }
    }
    /// Its name, licence and credit line.
    pub fn about(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Source::Terrarium => ("AWS Terrain Tiles", "open data", "Terrain Tiles: Mapzen, AWS Open Data (SRTM, ASTER GDEM, ETOPO1, NED and others)"),
            Source::S2_2024 => ("Sentinel-2 cloudless 2024", "CC BY-NC-SA 4.0 (non-commercial)", "EOxCloudless https://cloudless.eox.at by EOX IT Services GmbH (Contains modified Copernicus Sentinel data 2024)"),
            Source::S2_2016 => ("Sentinel-2 cloudless 2016", "CC BY 4.0", "EOxCloudless https://cloudless.eox.at by EOX IT Services GmbH (Contains modified Copernicus Sentinel data 2016 & 2017)"),
            Source::Usgs => ("USGS orthoimagery (USA)", "US public domain", "USDA, USGS The National Map: Orthoimagery"),
            Source::Topo => ("OpenTopoMap", "CC-BY-SA", "Map data: © OpenStreetMap contributors, SRTM | Map style: © OpenTopoMap (CC-BY-SA) | Backup map: data © OpenStreetMap contributors and others, rendering © EOX"),
            Source::Gmrt => ("GMRT v4.5 (land and sea floor)", "CC BY 4.0", "Global Multi-Resolution Topography (GMRT) synthesis, Ryan et al. (2009), CC BY 4.0"),
        }
    }
}

/// Where tiles are kept between runs.
pub fn cache_dir() -> PathBuf {
    crate::vfs::temp_dir().join("sodcomplex_tiles")
}

pub fn tile_path(src: Source, z: u32, x: u32, y: u32) -> PathBuf {
    cache_dir().join(src.key()).join(z.to_string()).join(x.to_string()).join(format!("{y}.tile"))
}

/// Whether a file is there and not empty (`Path::exists` can't see the browser's files).
pub fn have(p: &Path) -> bool {
    crate::vfs::metadata(p).map(|m| m.len() > 0).unwrap_or(false)
}

/// Windows' own curl, without a console window flashing up.
#[cfg(not(target_arch = "wasm32"))]
fn curl() -> std::process::Command {
    let mut c = std::process::Command::new("curl.exe");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    c.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    c
}

/// Fetch one address to a file (true when it arrived).
pub fn fetch_one(url: &str, out: &Path) -> bool {
    // in the browser the page has fetched everything beforehand (see `wanted`)
    #[cfg(target_arch = "wasm32")]
    {
        let _ = url;
        return have(out);
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
    if let Some(d) = out.parent() {
        let _ = crate::vfs::create_dir_all(d);
    }
    let part = out.with_extension("part");
    let ok = curl()
        .args(["-s", "-f", "-L", "--connect-timeout", "15", "--max-time", "60", "-A", USER_AGENT, "-o"])
        .arg(&part)
        .arg(url)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if ok && crate::vfs::metadata(&part).map(|m| m.len() > 0).unwrap_or(false) {
        crate::vfs::rename(&part, out).is_ok()
    } else {
        let _ = crate::vfs::remove_file(&part);
        false
    }
    }
}

/// Fetch many tiles into the cache, eight at a time, skipping ones already there. `done` counts
/// tiles finished (arrived or not). Returns how many could not be had.
pub fn fetch_tiles(src: Source, tiles: &[(u32, u32, u32)], done: &AtomicUsize, cancel: &AtomicBool) -> usize {
    let todo: Vec<(u32, u32, u32)> = tiles.iter().copied().filter(|&(z, x, y)| !have(&tile_path(src, z, x, y))).collect();
    done.fetch_add(tiles.len() - todo.len(), Ordering::Relaxed);
    if todo.is_empty() {
        return 0;
    }
    // in the browser, tiles not fetched by the page beforehand could not be had
    #[cfg(target_arch = "wasm32")]
    {
        let _ = cancel;
        done.fetch_add(todo.len(), Ordering::Relaxed);
        return todo.len();
    }
    #[allow(unreachable_code)]
    let failed = AtomicUsize::new(0);
    let next = AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..8.min(todo.len()) {
            s.spawn(|| loop {
                if cancel.load(Ordering::Relaxed) {
                    return;
                }
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(&(z, x, y)) = todo.get(i) else { return };
                let out = tile_path(src, z, x, y);
                let ok = fetch_one(&src.url(z, x, y), &out) || src.fallback_url(z, x, y).map(|u| fetch_one(&u, &out)).unwrap_or(false);
                if !ok {
                    failed.fetch_add(1, Ordering::Relaxed);
                }
                done.fetch_add(1, Ordering::Relaxed);
            });
        }
    });
    failed.load(Ordering::Relaxed)
}

/// A cached tile as 256 x 256 RGBA.
pub fn read_tile(src: Source, z: u32, x: u32, y: u32) -> Option<Vec<u8>> {
    decode_tile(&crate::vfs::read(tile_path(src, z, x, y)).ok()?)
}

/// A tile's file (PNG or JPEG) as 256 x 256 RGBA.
pub fn decode_tile(bytes: &[u8]) -> Option<Vec<u8>> {
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let img = if img.width() != 256 || img.height() != 256 { image::imageops::resize(&img, 256, 256, image::imageops::FilterType::Triangle) } else { img };
    Some(img.into_raw())
}

/// The tiles at zoom z that cover the square (with a tile of margin).
fn tiles_for(sq: &Square, z: u32) -> Vec<(u32, u32, u32)> {
    let n = 1i64 << z;
    let (mut x0, mut x1, mut y0, mut y1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
    for (lat, lon) in sq.outline() {
        let lon = sq.lon + ((lon - sq.lon + 540.0).rem_euclid(360.0) - 180.0);
        let (x, y) = (lon_to_x(lon, z), lat_to_y(lat, z));
        x0 = x0.min(x);
        x1 = x1.max(x);
        y0 = y0.min(y);
        y1 = y1.max(y);
    }
    let mut out = Vec::new();
    for ty in (y0.floor() as i64 - 1).max(0)..=(y1.floor() as i64 + 1).min(n - 1) {
        for tx in (x0.floor() as i64 - 1)..=(x1.floor() as i64 + 1) {
            out.push((z, tx.rem_euclid(n) as u32, ty as u32));
        }
    }
    out
}

/// The zoom whose pixels are about `res` metres at the square's latitude, lowered until it needs
/// at most `max_tiles` tiles.
fn zoom_for(sq: &Square, res: f64, lo: u32, hi: u32, max_tiles: usize) -> u32 {
    let cos = sq.lat.to_radians().cos().max(0.15);
    let mut z = ((EARTH * cos / (256.0 * res)).log2().ceil() as u32).clamp(lo, hi);
    while z > lo && tiles_for(sq, z).len() > max_tiles {
        z -= 1;
    }
    z
}

/// Progress of a download, shared with the window.
#[derive(Default)]
pub struct Progress {
    pub done: AtomicUsize,
    pub total: AtomicUsize,
    pub stage: std::sync::Mutex<String>,
}

/// Fill a grid of `side` x `side` cells over the square from tiles, by bilinear sampling of the
/// tile pixels (the square's UTM cells mapped through a 33 x 33 control grid to tile pixels).
fn resample<F: Fn(&[u8], usize) -> [f32; 3] + Sync>(sq: &Square, z: u32, side: usize, tiles: &std::collections::HashMap<(u32, u32), Vec<u8>>, read: F) -> Vec<[f32; 3]> {
    use rayon::prelude::*;
    let n = 1i64 << z;
    let k = 32usize;
    let ctrl: Vec<(f64, f64)> = (0..=k)
        .flat_map(|r| (0..=k).map(move |c| (c, r)))
        .map(|(c, r)| {
            let (lat, lon) = sq.lat_lon(c as f64 / k as f64, r as f64 / k as f64);
            let lon = sq.lon + ((lon - sq.lon + 540.0).rem_euclid(360.0) - 180.0);
            (lon_to_x(lon, z) * 256.0, lat_to_y(lat, z) * 256.0)
        })
        .collect();
    let max_py = (n * 256) as f64 - 1.0001;
    let px = |ix: i64, iy: i64| -> Option<[f32; 3]> {
        let (tx, ty) = (ix.div_euclid(256), iy.div_euclid(256));
        let t = tiles.get(&(tx.rem_euclid(n) as u32, ty.clamp(0, n - 1) as u32))?;
        let (lx, ly) = (ix.rem_euclid(256) as usize, iy.rem_euclid(256).clamp(0, 255) as usize);
        Some(read(t, (ly * 256 + lx) * 4))
    };
    (0..side * side)
        .into_par_iter()
        .map(|i| {
            let (c, r) = (i % side, i / side);
            let (u, v) = ((c as f64 + 0.5) / side as f64 * k as f64, (r as f64 + 0.5) / side as f64 * k as f64);
            let (c0, r0) = ((u.floor() as usize).min(k - 1), (v.floor() as usize).min(k - 1));
            let (fu, fv) = (u - c0 as f64, v - r0 as f64);
            let at = |cc: usize, rr: usize| ctrl[rr * (k + 1) + cc];
            let (a, b, cc, d) = (at(c0, r0), at(c0 + 1, r0), at(c0, r0 + 1), at(c0 + 1, r0 + 1));
            let gx = a.0 * (1.0 - fu) * (1.0 - fv) + b.0 * fu * (1.0 - fv) + cc.0 * (1.0 - fu) * fv + d.0 * fu * fv;
            let gy = (a.1 * (1.0 - fu) * (1.0 - fv) + b.1 * fu * (1.0 - fv) + cc.1 * (1.0 - fu) * fv + d.1 * fu * fv).clamp(0.0, max_py);
            // (sampled as the TerraSlice workbench does, so its files and these match)
            let (ix, iy) = (gx.floor() as i64, gy.floor() as i64);
            let (fx, fy) = ((gx - ix as f64) as f32, (gy - iy as f64) as f32);
            match (px(ix, iy), px(ix + 1, iy), px(ix, iy + 1), px(ix + 1, iy + 1)) {
                (Some(p00), Some(p10), Some(p01), Some(p11)) => {
                    let mut o = [0.0f32; 3];
                    for ch in 0..3 {
                        o[ch] = (p00[ch] * (1.0 - fx) + p10[ch] * fx) * (1.0 - fy) + (p01[ch] * (1.0 - fx) + p11[ch] * fx) * fy;
                    }
                    o
                }
                (Some(p), ..) | (_, Some(p), ..) | (_, _, Some(p), _) | (.., Some(p)) => p,
                _ => [f32::NAN; 3],
            }
        })
        .collect()
}

fn load_tiles(src: Source, list: &[(u32, u32, u32)]) -> std::collections::HashMap<(u32, u32), Vec<u8>> {
    use rayon::prelude::*;
    list.par_iter().filter_map(|&(z, x, y)| read_tile(src, z, x, y).map(|t| ((x, y), t))).collect()
}

fn dem_zoom(sq: &Square) -> u32 {
    zoom_for(sq, sq.dem_res, 8, Source::Terrarium.max_zoom(), 420)
}

fn img_zoom(sq: &Square, src: Source) -> u32 {
    zoom_for(sq, sq.img_res, 8, src.max_zoom(), 700)
}

/// What a download needs fetched and not yet in the cache: (address, second address, file).
/// The browser version fetches these first, then runs the download over them.
pub fn wanted(job: &Job) -> Vec<(String, Option<String>, PathBuf)> {
    let tiles = |src: Source, z: u32, sq: &Square| -> Vec<(String, Option<String>, PathBuf)> {
        tiles_for(sq, z).into_iter().map(|(z, x, y)| (src.url(z, x, y), src.fallback_url(z, x, y), tile_path(src, z, x, y))).filter(|t| !have(&t.2)).collect()
    };
    match job {
        Job::Elevation { sq, src: Source::Gmrt, .. } => vec![(gmrt_url(sq), None, gmrt_tmp(sq))],
        Job::Elevation { sq, .. } => tiles(Source::Terrarium, dem_zoom(sq), sq),
        Job::Imagery { sq, src, .. } => tiles(*src, img_zoom(sq, *src), sq),
    }
}

/// Elevation for the square: `dem_cells`² heights in metres (row 0 north), from AWS terrain tiles.
pub fn fetch_elevation(sq: &Square, prog: &Progress, cancel: &AtomicBool) -> Result<Vec<f32>, String> {
    let z = dem_zoom(sq);
    let list = tiles_for(sq, z);
    prog.total.store(list.len(), Ordering::Relaxed);
    *prog.stage.lock().unwrap() = format!("Fetching elevation tiles (zoom {z})");
    let failed = fetch_tiles(Source::Terrarium, &list, &prog.done, cancel);
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled.".into());
    }
    if failed == list.len() {
        return Err("No elevation tiles could be fetched. Check the internet connection.".into());
    }
    *prog.stage.lock().unwrap() = format!("Laying out {0} x {0} cells of {1:.0} m", sq.dem_cells, sq.dem_res);
    let tiles = load_tiles(Source::Terrarium, &list);
    let decode = |t: &[u8], o: usize| [t[o] as f32 * 256.0 + t[o + 1] as f32 + t[o + 2] as f32 / 256.0 - 32768.0, 0.0, 0.0];
    let g = resample(sq, z, sq.dem_cells, &tiles, decode);
    Ok(g.into_iter().map(|p| if p[0].is_finite() { p[0] } else { NODATA }).collect())
}

/// The grid a GMRT download is laid out on: cells a side and their size (m). About 60 m (GMRT's
/// finest) up to 120 km, 120 m beyond, and never more than 2500 cells a side.
pub fn gmrt_grid(sq: &Square) -> (usize, f64) {
    let base = if sq.km <= 120.0 { 60.0 } else { 120.0 };
    let res = (sq.extent / MAX_GMRT_SIDE as f64).max(base);
    let cells = ((sq.extent / res).round() as usize).max(16);
    (cells, sq.extent / cells as f64)
}

/// The GMRT GridServer address for the square (with a little margin).
pub fn gmrt_url(sq: &Square) -> String {
    let (mut s, mut n, mut w, mut e) = (90.0f64, -90.0f64, 180.0f64, -180.0f64);
    for (lat, lon) in sq.outline() {
        let lon = sq.lon + ((lon - sq.lon + 540.0).rem_euclid(360.0) - 180.0);
        s = s.min(lat);
        n = n.max(lat);
        w = w.min(lon);
        e = e.max(lon);
    }
    let (mx, my) = ((e - w) * 0.02, (n - s) * 0.02);
    format!(
        "https://www.gmrt.org/services/GridServer?north={:.6}&west={:.6}&east={:.6}&south={:.6}&layer=topo&format=geotiff&resolution={}",
        (n + my).min(89.9),
        w - mx,
        e + mx,
        (s - my).max(-89.9),
        if sq.km <= 120.0 { "max" } else { "med" }
    )
}

fn gmrt_tmp(sq: &Square) -> PathBuf {
    crate::vfs::temp_dir().join(format!("sodcomplex_gmrt_{}_{}.tif", crate::vfs::pid(), sq.slug()))
}

/// Elevation for the square from GMRT: heights (row 0 north) on the `gmrt_grid` layout.
pub fn fetch_gmrt(sq: &Square, prog: &Progress, cancel: &AtomicBool) -> Result<(Vec<f32>, usize, f64), String> {
    use rayon::prelude::*;
    let (cells, res) = gmrt_grid(sq);
    prog.total.store(2, Ordering::Relaxed);
    *prog.stage.lock().unwrap() = format!("Fetching GMRT for {:.0} km (large squares take a minute)", sq.km);
    let tmp = gmrt_tmp(sq);
    #[cfg(target_arch = "wasm32")]
    let ok = have(&tmp);
    #[cfg(not(target_arch = "wasm32"))]
    let ok = curl()
        .args(["-s", "-f", "-L", "--connect-timeout", "20", "--max-time", "600", "-A", USER_AGENT, "-o"])
        .arg(&tmp)
        .arg(gmrt_url(sq))
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    prog.done.store(1, Ordering::Relaxed);
    if cancel.load(Ordering::Relaxed) {
        let _ = crate::vfs::remove_file(&tmp);
        return Err("Cancelled.".into());
    }
    if !ok {
        let _ = crate::vfs::remove_file(&tmp);
        return Err("GMRT couldn't be reached (gmrt.org). Check the internet connection, or try the 30 m source.".into());
    }
    let l = crate::terrain::load(&tmp);
    let _ = crate::vfs::remove_file(&tmp);
    let l = l.map_err(|e| format!("GMRT sent something that isn't elevation data: {e}"))?;
    let g = l.geo.ok_or("GMRT's file has no map position.")?;
    *prog.stage.lock().unwrap() = format!("Laying out {cells} x {cells} cells of {res:.0} m");
    let grid = &l.grid;
    let v: Vec<f32> = (0..cells * cells)
        .into_par_iter()
        .map(|i| {
            let (c, r) = (i % cells, i / cells);
            let (lat, lon) = sq.lat_lon((c as f64 + 0.5) / cells as f64, (r as f64 + 0.5) / cells as f64);
            // GMRT's pixels are areas: their centres sit half a pixel in
            let (x, y) = ((lon - g.x0) / g.dx - 0.5, (g.y0 - lat) / g.dy - 0.5);
            if x < -0.5 || y < -0.5 || x > grid.w as f64 - 0.5 || y > grid.h as f64 - 0.5 {
                return NODATA;
            }
            let z = grid.sample(x as f32, y as f32);
            if z.is_finite() {
                z
            } else {
                NODATA
            }
        })
        .collect();
    prog.done.store(2, Ordering::Relaxed);
    Ok((v, cells, res))
}

/// Imagery for the square: `img_px`² RGB pixels (row 0 north).
pub fn fetch_imagery(sq: &Square, src: Source, prog: &Progress, cancel: &AtomicBool) -> Result<Vec<u8>, String> {
    let z = img_zoom(sq, src);
    let list = tiles_for(sq, z);
    prog.total.store(list.len(), Ordering::Relaxed);
    *prog.stage.lock().unwrap() = format!("Fetching {} tiles (zoom {z})", src.about().0);
    let failed = fetch_tiles(src, &list, &prog.done, cancel);
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled.".into());
    }
    if failed == list.len() {
        return Err(format!("No {} tiles could be fetched here (outside its coverage, or no internet connection).", src.about().0));
    }
    *prog.stage.lock().unwrap() = format!("Laying out {0} x {0} pixels of {1:.1} m", sq.img_px, sq.img_res);
    let tiles = load_tiles(src, &list);
    let g = resample(sq, z, sq.img_px, &tiles, |t, o| [t[o] as f32, t[o + 1] as f32, t[o + 2] as f32]);
    Ok(g.into_iter().flat_map(|p| if p[0].is_finite() { [p[0].round() as u8, p[1].round() as u8, p[2].round() as u8] } else { [0, 0, 0] }).collect())
}

/// Look a place up by name (or "lat, lon"): up to six (name, latitude, longitude).
pub fn find_place(q: &str) -> Result<Vec<(String, f64, f64)>, String> {
    if let Some(p) = lat_lon_typed(q) {
        return Ok(vec![p]);
    }
    let out = crate::vfs::temp_dir().join(format!("sodcomplex_search_{}.json", crate::vfs::pid()));
    if !fetch_one(&place_url(q), &out) {
        return Err(SEARCH_FAILED.into());
    }
    let text = crate::vfs::read_to_string(&out).unwrap_or_default();
    let _ = crate::vfs::remove_file(&out);
    Ok(crate::vector::place_results(&text))
}

pub const SEARCH_FAILED: &str = "The place search couldn't be reached. Type a latitude and longitude instead (e.g. -15.744, 29.199).";

/// A typed "lat, lon" as a search result.
pub fn lat_lon_typed(q: &str) -> Option<(String, f64, f64)> {
    let q = q.trim();
    let nums: Vec<f64> = q.split(|c: char| c == ',' || c == ';' || c.is_whitespace()).filter(|s| !s.is_empty()).filter_map(|s| s.parse().ok()).collect();
    if nums.len() == 2 && q.split(|c: char| c == ',' || c == ';' || c.is_whitespace()).filter(|s| !s.is_empty()).count() == 2 && nums[0].abs() <= 85.0 && nums[1].abs() <= 180.0 {
        return Some((format!("{:.4}, {:.4}", nums[0], nums[1]), nums[0], nums[1]));
    }
    None
}

/// The place search's address (OpenStreetMap's Nominatim).
pub fn place_url(q: &str) -> String {
    let enc: String = q
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            b' ' => "+".into(),
            _ => format!("%{b:02X}"),
        })
        .collect();
    format!("https://nominatim.openstreetmap.org/search?format=json&limit=6&q={enc}")
}

// ------------------------------------------------------------------ GeoTIFF

/// Write a GeoTIFF in the square's UTM zone: one band of 32-bit floats (elevation, no-data
/// -9999) or three bands of bytes (RGB imagery), `side` pixels a side of `res` metres.
pub fn write_geotiff(path: &Path, sq: &Square, side: usize, res: f64, data: GeoData) -> Result<(), String> {
    let (bands, bits, format, photometric, pixels): (u16, u16, u16, u16, Vec<u8>) = match data {
        GeoData::Elevation(v) => (1, 32, 3, 1, v.iter().flat_map(|f| f.to_le_bytes()).collect()),
        GeoData::Rgb(v) => (3, 8, 1, 2, v.to_vec()),
    };
    let row_bytes = side * bands as usize * (bits as usize / 8);
    if pixels.len() != row_bytes * side {
        return Err("The picture's size doesn't match the square.".into());
    }
    // header, then the pixels, then the tag values, then the tag directory
    let mut out: Vec<u8> = Vec::with_capacity(pixels.len() + 1024);
    out.extend_from_slice(b"II");
    out.extend_from_slice(&42u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // directory offset, filled in below
    let pix_off = out.len() as u32;
    out.extend_from_slice(&pixels);
    let extra = |out: &mut Vec<u8>, bytes: &[u8]| -> u32 {
        while out.len() % 8 != 0 {
            out.push(0);
        }
        let o = out.len() as u32;
        out.extend_from_slice(bytes);
        o
    };
    let strip_offsets: Vec<u8> = (0..side).flat_map(|r| (pix_off + (r * row_bytes) as u32).to_le_bytes()).collect();
    let strip_counts: Vec<u8> = (0..side).flat_map(|_| (row_bytes as u32).to_le_bytes()).collect();
    let so = extra(&mut out, &strip_offsets);
    let sc = extra(&mut out, &strip_counts);
    let scale: Vec<u8> = [res, res, 0.0].iter().flat_map(|v| v.to_le_bytes()).collect();
    let tie: Vec<u8> = [0.0, 0.0, 0.0, sq.min_e, sq.max_n, 0.0].iter().flat_map(|v| v.to_le_bytes()).collect();
    let keys: Vec<u8> = [1u16, 1, 0, 4, 1024, 0, 1, 1, 1025, 0, 1, 1, 3072, 0, 1, sq.epsg as u16, 3076, 0, 1, 9001].iter().flat_map(|v| v.to_le_bytes()).collect();
    let sc_off = extra(&mut out, &scale);
    let tie_off = extra(&mut out, &tie);
    let key_off = extra(&mut out, &keys);
    let bps: Vec<u8> = (0..bands).flat_map(|_| bits.to_le_bytes()).collect();
    let bps_off = if bands > 1 { extra(&mut out, &bps) } else { 0 };
    let fmt: Vec<u8> = (0..bands).flat_map(|_| format.to_le_bytes()).collect();
    let fmt_off = if bands > 1 { extra(&mut out, &fmt) } else { 0 };
    let nodata = b"-9999\0";
    let nd_off = if bands == 1 { extra(&mut out, nodata) } else { 0 };
    // (tag, type, count, value or offset); types 2 ascii, 3 short, 4 long, 12 double
    let mut tags: Vec<(u16, u16, u32, u32)> = vec![
        (256, 4, 1, side as u32),
        (257, 4, 1, side as u32),
        (258, 3, bands as u32, if bands > 1 { bps_off } else { bits as u32 }),
        (259, 3, 1, 1),
        (262, 3, 1, photometric as u32),
        (273, 4, side as u32, so),
        (277, 3, 1, bands as u32),
        (278, 4, 1, 1),
        (279, 4, side as u32, sc),
        (284, 3, 1, 1),
        (339, 3, bands as u32, if bands > 1 { fmt_off } else { format as u32 }),
        (33550, 12, 3, sc_off),
        (33922, 12, 6, tie_off),
        (34735, 3, 20, key_off),
    ];
    if bands == 1 {
        tags.push((42113, 2, nodata.len() as u32, nd_off));
    }
    while out.len() % 2 != 0 {
        out.push(0);
    }
    let dir = out.len() as u32;
    out.extend_from_slice(&(tags.len() as u16).to_le_bytes());
    for (tag, ty, count, val) in tags {
        out.extend_from_slice(&tag.to_le_bytes());
        out.extend_from_slice(&ty.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        if ty == 3 && count == 1 {
            out.extend_from_slice(&(val as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
        } else {
            out.extend_from_slice(&val.to_le_bytes());
        }
    }
    out.extend_from_slice(&0u32.to_le_bytes());
    out[4..8].copy_from_slice(&dir.to_le_bytes());
    crate::vfs::write(path, out).map_err(|e| e.to_string())
}

pub enum GeoData<'a> {
    Elevation(&'a [f32]),
    Rgb(&'a [u8]),
}

/// One download, run on its own thread: what to fetch and where to save it.
pub enum Job {
    /// elevation from `src`: Terrarium (30 m tiles) or Gmrt (land and sea floor, coarser)
    Elevation { sq: Square, src: Source, path: PathBuf },
    Imagery { sq: Square, src: Source, path: PathBuf },
}

/// Run a download: fetch, lay out and save. Returns the saved file.
pub fn run(job: &Job, prog: &Progress, cancel: &AtomicBool) -> Result<PathBuf, String> {
    match job {
        Job::Elevation { sq, src: Source::Gmrt, path } => {
            let (v, cells, res) = fetch_gmrt(sq, prog, cancel)?;
            *prog.stage.lock().unwrap() = "Saving".into();
            write_geotiff(path, sq, cells, res, GeoData::Elevation(&v))?;
            write_attribution(path, sq, Source::Gmrt, cells, res)?;
            Ok(path.clone())
        }
        Job::Elevation { sq, path, .. } => {
            let v = fetch_elevation(sq, prog, cancel)?;
            *prog.stage.lock().unwrap() = "Saving".into();
            write_geotiff(path, sq, sq.dem_cells, sq.dem_res, GeoData::Elevation(&v))?;
            write_attribution(path, sq, Source::Terrarium, sq.dem_cells, sq.dem_res)?;
            Ok(path.clone())
        }
        Job::Imagery { sq, src, path } => {
            let v = fetch_imagery(sq, *src, prog, cancel)?;
            *prog.stage.lock().unwrap() = "Saving".into();
            write_geotiff(path, sq, sq.img_px, sq.img_res, GeoData::Rgb(&v))?;
            write_attribution(path, sq, *src, sq.img_px, sq.img_res)?;
            Ok(path.clone())
        }
    }
}

/// The attributions file saved with every download: `<name>_attribution.txt` beside `<name>.tif`.
pub fn attribution_path(path: &Path) -> PathBuf {
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "download".into());
    path.with_file_name(format!("{stem}_attribution.txt"))
}

/// Today's date (UTC) as YYYY-MM-DD.
fn today() -> String {
    let days = web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map(|d| d.as_secs() / 86_400).unwrap_or(0) as i64;
    // days since 1970-01-01 to a civil date (Howard Hinnant's algorithm)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02}")
}

/// The full citation of a source, as its providers ask to be credited.
pub fn citation(src: Source) -> &'static str {
    match src {
        Source::Terrarium => "Terrain Tiles, accessed via the Registry of Open Data on AWS (https://registry.opendata.aws/terrain-tiles/).\n\
Attribution required by the data's providers:\n\
* ArcticDEM terrain data DEM(s) were created from DigitalGlobe, Inc., imagery and funded under National Science Foundation awards 1043681, 1559691, and 1542736;\n\
* Australia terrain data (c) Commonwealth of Australia (Geoscience Australia) 2017;\n\
* Austria terrain data (c) offene Daten Österreichs - Digitales Geländemodell (DGM) Österreich;\n\
* Canada terrain data contains information licensed under the Open Government Licence - Canada;\n\
* Europe terrain data produced using Copernicus data and information funded by the European Union - EU-DEM layers;\n\
* Global ETOPO1 terrain data U.S. National Oceanic and Atmospheric Administration;\n\
* Mexico terrain data source: INEGI, Continental relief, 2016;\n\
* New Zealand terrain data Copyright 2011 Crown copyright (c) Land Information New Zealand and the New Zealand Government (All rights reserved);\n\
* Norway terrain data (c) Kartverket;\n\
* United Kingdom terrain data (c) Environment Agency copyright and/or database right 2015. All rights reserved;\n\
* United States 3DEP (formerly NED) and global GMTED2010 and SRTM terrain data courtesy of the U.S. Geological Survey.",
        Source::S2_2024 => "EOxCloudless https://cloudless.eox.at by EOX IT Services GmbH (Contains modified Copernicus Sentinel data 2024)\n\
Where the 2024 mosaic has gaps, tiles come from the 2023 mosaic (Contains modified Copernicus Sentinel data 2023).\n\
Licence: Creative Commons Attribution-NonCommercial-ShareAlike 4.0 International (CC BY-NC-SA 4.0), https://creativecommons.org/licenses/by-nc-sa/4.0/\n\
Free for non-commercial use with this credit; work made from it must be shared under the same licence.",
        Source::S2_2016 => "EOxCloudless https://cloudless.eox.at by EOX IT Services GmbH (Contains modified Copernicus Sentinel data 2016 & 2017)\n\
Licence: Creative Commons Attribution 4.0 International (CC BY 4.0), https://creativecommons.org/licenses/by/4.0/\n\
Free for any use with this credit.",
        Source::Usgs => "USDA, USGS The National Map: Orthoimagery. U.S. Geological Survey, https://www.usgs.gov/programs/national-geospatial-program/national-map\n\
U.S. public domain; credit requested. Terms outside the United States may differ.",
        Source::Topo => "Map data: (c) OpenStreetMap contributors, SRTM | Map style: (c) OpenTopoMap (CC-BY-SA)\n\
Backup map (when OpenTopoMap has no tile): Terrain by EOX::Maps (https://maps.eox.at). Data (c) OpenStreetMap contributors and others, Rendering (c) EOX",
        Source::Gmrt => "Ryan, W. B. F., S.M. Carbotte, J. Coplan, S. O'Hara, A. Melkonian, R. Arko, R.A. Weissel, V. Ferrini, A. Goodwillie, F. Nitsche, J. Bonczkowski, and R. Zemsky (2009), Global Multi-Resolution Topography (GMRT) synthesis data set, Geochem. Geophys. Geosyst., 10, Q03014, doi:10.1029/2008GC002332.\n\
Data obtained from the GMRT GridServer (GMRT v4.5, https://www.gmrt.org), Lamont-Doherty Earth Observatory, Columbia University.\n\
Licence: Creative Commons Attribution 4.0 International (CC BY 4.0), https://creativecommons.org/licenses/by/4.0/\n\
Not to be used for marine navigation.",
    }
}

/// Write the attributions file for a saved download: what it is, where, when, and the
/// citation its sources ask for.
pub fn write_attribution(path: &Path, sq: &Square, src: Source, side: usize, res: f64) -> Result<(), String> {
    let (name, licence, _) = src.about();
    let what = match src {
        Source::Terrarium => "Elevation (metres above sea level, 32-bit float, no-data -9999)",
        Source::Gmrt => "Elevation of land and sea floor (metres; below sea level negative; 32-bit float, no-data -9999)",
        _ => "Satellite imagery (8-bit RGB)",
    };
    let file = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let text = format!(
        "ATTRIBUTION for {file}\r\n\
         ======================================================================\r\n\
         {what}\r\n\
         Source: {name} ({licence})\r\n\
         Downloaded with SODcomplex on {date}\r\n\
         Area: {km} km square centred on {lat:.5}, {lon:.5} (latitude, longitude)\r\n\
         Grid: {side} x {side} pixels of {res} m, UTM zone {zone}{hemi}, EPSG:{epsg}\r\n\
         Top-left corner: easting {e:.1}, northing {n:.1}\r\n\
         \r\n\
         Citation\r\n\
         --------\r\n\
         {cite}\r\n\
         \r\n\
         Keep this file with the data, and give this credit wherever the data or work made from it is shown or shared.\r\n",
        date = today(),
        km = if sq.km.fract() == 0.0 { format!("{}", sq.km) } else { format!("{:.1}", sq.km) },
        lat = sq.lat,
        lon = sq.lon,
        res = if res.fract() == 0.0 { format!("{res}") } else { format!("{res:.2}") },
        zone = sq.zone,
        hemi = if sq.north { "N" } else { "S" },
        epsg = sq.epsg,
        e = sq.min_e,
        n = sq.max_n,
        cite = citation(src).replace('\n', "\r\n"),
    );
    crate::vfs::write(attribution_path(path), text).map_err(|e| format!("The data was saved, but its attributions file couldn't be: {e}"))
}

/// A running download as the window sees it.
pub struct Running {
    pub what: &'static str,
    pub prog: Arc<Progress>,
    pub cancel: Arc<AtomicBool>,
    pub rx: std::sync::mpsc::Receiver<Result<PathBuf, String>>,
    /// open it in the program when it is saved
    pub open: bool,
    pub elevation: bool,
}

pub fn start(job: Job, open: bool, ctx: eframe::egui::Context) -> Running {
    let elevation = matches!(job, Job::Elevation { .. });
    let prog = Arc::new(Progress::default());
    let cancel = Arc::new(AtomicBool::new(false));
    let (tx, rx) = std::sync::mpsc::channel();
    let (p2, c2) = (prog.clone(), cancel.clone());
    #[cfg(not(target_arch = "wasm32"))]
    std::thread::spawn(move || {
        let r = run(&job, &p2, &c2);
        let _ = tx.send(r);
        ctx.request_repaint();
    });
    // in the browser: the page fetches what is needed, then the rest runs in the background (the
    // window checks on it every few frames while it runs)
    #[cfg(target_arch = "wasm32")]
    {
        let _ = ctx;
        let want = wanted(&job);
        prog.total.store(want.len(), Ordering::Relaxed);
        *crate::threads::PLock::plock(&prog.stage) = match &job {
            Job::Elevation { src: Source::Gmrt, sq, .. } => format!("Fetching GMRT for {:.0} km (large squares take a minute)", sq.km),
            Job::Elevation { .. } => format!("Fetching {} elevation tiles", want.len()),
            Job::Imagery { src, .. } => format!("Fetching {} {} tiles", want.len(), src.about().0),
        };
        let p3 = prog.clone();
        crate::web::fetch_all(want, prog.clone(), cancel.clone(), move || {
            p3.done.store(0, Ordering::Relaxed);
            crate::vfs::spawn(move || {
                let r = run(&job, &p2, &c2);
                let _ = tx.send(r);
            });
        });
    }
    Running { what: if elevation { "elevation" } else { "imagery" }, prog, cancel, rx, open, elevation }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn square_is_whole_cells_in_utm() {
        let sq = Square::new(-15.744, 29.199, 15.0);
        assert_eq!((sq.zone, sq.north, sq.epsg), (35, false, 32735));
        assert_eq!(sq.dem_cells, 500);
        assert_eq!((sq.img_px, sq.img_res), (1500, 10.0));
        let (lat, lon) = sq.lat_lon(0.5, 0.5);
        assert!((lat + 15.744).abs() < 1e-3 && (lon - 29.199).abs() < 1e-3, "{lat} {lon}");
        // 100 km keeps the imagery within 4000 pixels
        let big = Square::new(57.06, -3.69, 100.0);
        assert_eq!(big.dem_cells, 3333);
        assert!(big.img_px <= 4000 && big.img_res > 10.0);
        assert_eq!(big.slug(), "sod_100km_57.060N_3.690W_epsg32630");
    }

    /// Online: a 150 km GMRT square over Kayira (land, the Zambezi and Lake Kariba).
    #[test]
    #[ignore]
    fn gmrt_large_square() {
        let sq = Square::new(-16.5, 28.5, 150.0);
        let prog = Progress::default();
        let t = web_time::Instant::now();
        let (v, cells, res) = fetch_gmrt(&sq, &prog, &AtomicBool::new(false)).expect("gmrt");
        let valid: Vec<f32> = v.iter().cloned().filter(|z| *z != NODATA).collect();
        let (lo, hi) = valid.iter().fold((f32::MAX, f32::MIN), |(a, b), z| (a.min(*z), b.max(*z)));
        eprintln!("GMRT {cells}x{cells} of {res:.1} m in {:?}; heights {lo}..{hi}; {} of {} valid", t.elapsed(), valid.len(), v.len());
        assert!(valid.len() == v.len() && lo > 200.0 && hi < 2500.0);
        let out = crate::vfs::temp_dir().join("sod_gmrt_test.tif");
        write_geotiff(&out, &sq, cells, res, GeoData::Elevation(&v)).unwrap();
        let l = crate::terrain::load(&out).unwrap();
        assert_eq!(l.grid.w, cells);
    }

    /// Online: the Kayira square fetched here against the one the TerraSlice workbench made
    /// (built in as the Kayira sample).
    #[test]
    #[ignore]
    fn kayira_matches_the_workbench() {
        let sq = Square::new(-15.744, 29.199, 15.0);
        let prog = Progress::default();
        let t = web_time::Instant::now();
        let dem = fetch_elevation(&sq, &prog, &AtomicBool::new(false)).expect("elevation");
        eprintln!("elevation: {} tiles in {:?}", prog.total.load(Ordering::Relaxed), t.elapsed());
        let (want, _) = crate::terrain::sample("kayira", 400, 1);
        assert_eq!((want.w, want.h), (sq.dem_cells, sq.dem_cells));
        let mut diff: Vec<f32> = dem.iter().zip(&want.data).map(|(a, b)| (a - b).abs()).collect();
        diff.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let (med, p99) = (diff[diff.len() / 2], diff[diff.len() * 99 / 100]);
        eprintln!("difference from the workbench's: median {med} m, 99th percentile {p99} m");
        assert!(med < 2.0 && p99 < 25.0);
        let prog = Progress::default();
        let t = web_time::Instant::now();
        let img = fetch_imagery(&sq, Source::S2_2024, &prog, &AtomicBool::new(false)).expect("imagery");
        eprintln!("imagery: {} tiles in {:?}", prog.total.load(Ordering::Relaxed), t.elapsed());
        let mean: f64 = img.iter().map(|v| *v as f64).sum::<f64>() / img.len() as f64;
        assert!(mean > 20.0 && mean < 235.0, "mean {mean}");
        let out = crate::vfs::temp_dir().join("sod_kayira_test.tif");
        write_geotiff(&out, &sq, sq.img_px, sq.img_res, GeoData::Rgb(&img)).unwrap();
        eprintln!("imagery saved to {}", out.display());
    }

    #[test]
    fn every_download_gets_its_attribution_file() {
        let dir = crate::vfs::temp_dir().join(format!("sod_attr_test_{}", std::process::id()));
        let _ = crate::vfs::create_dir_all(&dir);
        let sq = Square::new(-15.744, 29.199, 15.0);
        for (src, side, res) in [(Source::Terrarium, sq.dem_cells, DEM_RES), (Source::S2_2024, sq.img_px, sq.img_res), (Source::S2_2016, sq.img_px, sq.img_res), (Source::Usgs, sq.img_px, sq.img_res)] {
            let tif = dir.join(format!("{}_{:?}.tif", sq.slug(), src));
            write_attribution(&tif, &sq, src, side, res).unwrap();
            let a = attribution_path(&tif);
            assert_eq!(a.file_name().unwrap().to_string_lossy(), format!("{}_{:?}_attribution.txt", sq.slug(), src));
            let text = crate::vfs::read_to_string(&a).unwrap();
            assert!(text.contains("EPSG:32735") && text.contains(citation(src).lines().next().unwrap()), "{text}");
            let date = text.lines().find(|l| l.starts_with("Downloaded with SODcomplex on ")).unwrap();
            assert!(date.len() == "Downloaded with SODcomplex on ".len() + 10 && date.contains("-20") || date.contains(" 20"), "{date}");
        }
    }

    #[test]
    fn written_geotiffs_open_lined_up() {
        let dir = crate::vfs::temp_dir().join(format!("sod_fetch_test_{}", std::process::id()));
        let _ = crate::vfs::create_dir_all(&dir);
        let sq = Square::new(57.06, -3.69, 1.0);
        let n = sq.dem_cells;
        let dem: Vec<f32> = (0..n * n).map(|i| 400.0 + (i % n) as f32).collect();
        let f = dir.join("dem.tif");
        write_geotiff(&f, &sq, n, sq.dem_res, GeoData::Elevation(&dem)).unwrap();
        let l = crate::terrain::load(&f).expect("the elevation opens");
        assert_eq!((l.grid.w, l.grid.h), (n, n));
        assert!((l.grid.get(5, 3) - 405.0).abs() < 1e-3);
        let g = l.geo.expect("with its map position");
        assert_eq!(g.crs, crate::vector::Crs::Utm { zone: 30, north: true });
        assert!((g.x0 - sq.min_e).abs() < 1e-6 && (g.y0 - sq.max_n).abs() < 1e-6 && (g.dx - 30.0).abs() < 1e-9);
        let rgb: Vec<u8> = (0..sq.img_px * sq.img_px * 3).map(|i| (i % 251) as u8).collect();
        let fi = dir.join("img.tif");
        write_geotiff(&fi, &sq, sq.img_px, sq.img_res, GeoData::Rgb(&rgb)).unwrap();
        let r = crate::raster::load(&fi).expect("the imagery opens");
        let rg = r.geo.expect("imagery map position");
        assert!((rg.x0 - sq.min_e).abs() < 1e-6 && (rg.y0 - sq.max_n).abs() < 1e-6 && (rg.dx - 10.0).abs() < 1e-9);
    }
}

#[cfg(test)]
mod gmrt_probe {
    #[test]
    #[ignore]
    fn probe() {
        for r in ["max", "med"] {
            let p = crate::vfs::temp_dir().join("gmrt_probe").join(format!("{r}.tif"));
            match crate::terrain::load(&p) {
                Ok(l) => { let (lo, hi) = l.grid.min_max(); eprintln!("{r}: {}x{} {:?} range {lo}..{hi} | {}", l.grid.w, l.grid.h, l.geo, l.info) }
                Err(e) => eprintln!("{r}: {e}"),
            }
        }
    }
}
