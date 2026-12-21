//! Loading elevation data and generating sample terrains.

use crate::clouds::Perlin;
use crate::grid::Grid;
use std::path::Path;

pub struct Loaded {
    pub grid: Grid,
    pub name: String,
    pub suggested_zscale: Option<f32>,
    pub info: String,
    /// where the grid sits on the map, when the file says
    pub geo: Option<crate::vector::GeoRef>,
}

/// The coordinate system from a .prj file beside the data, if there is one.
fn prj_crs(path: &Path) -> Option<crate::vector::Crs> {
    for e in ["prj", "PRJ"] {
        if let Ok(t) = crate::vfs::read_to_string(path.with_extension(e)) {
            return Some(crate::vector::Crs::from_wkt(&t));
        }
    }
    None
}

pub fn load(path: &Path) -> Result<Loaded, String> {
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let mut l = match ext.as_str() {
        "tif" | "tiff" => load_tiff(path)?,
        "asc" => load_asc(path)?,
        "csv" | "txt" => load_text(path)?,
        "png" | "jpg" | "jpeg" => load_picture(path)?,
        _ => return Err(format!("Unsupported file type '.{ext}'. Use GeoTIFF, ESRI .asc, CSV/TXT or PNG/JPG.")),
    };
    l.name = name;
    if let Some(g) = l.geo.as_mut() {
        if g.crs == crate::vector::Crs::Unknown {
            if let Some(c) = prj_crs(path) {
                g.crs = c;
            }
        }
    }
    if l.grid.w < 3 || l.grid.h < 3 {
        return Err("The elevation grid is too small (needs at least 3x3).".into());
    }
    Ok(l)
}

fn load_picture(path: &Path) -> Result<Loaded, String> {
    let img = crate::vfs::open_image(path).map_err(|e| e.to_string())?;
    let g16 = img.to_luma16();
    let (w, h) = g16.dimensions();
    let deep = matches!(img.color(), image::ColorType::L16 | image::ColorType::La16 | image::ColorType::Rgb16 | image::ColorType::Rgba16);
    let div = if deep { 1.0 } else { 257.0 };
    let data = g16.pixels().map(|p| p.0[0] as f32 / div).collect();
    Ok(Loaded {
        grid: Grid { w: w as usize, h: h as usize, data },
        name: String::new(),
        suggested_zscale: None,
        info: format!("{}-bit greyscale picture, brightness used as elevation", if deep { 16 } else { 8 }),
        geo: None,
    })
}

fn load_asc(path: &Path) -> Result<Loaded, String> {
    let text = crate::vfs::read_to_string(path).map_err(|e| e.to_string())?;
    let mut ncols = 0usize;
    let mut nrows = 0usize;
    let mut cellsize = None;
    let mut nodata = None;
    let mut xll: Option<(f64, bool)> = None;
    let mut yll: Option<(f64, bool)> = None;
    let mut values = Vec::new();
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let Some(first) = parts.next() else { continue };
        let key = first.to_ascii_lowercase();
        if key.chars().next().map(|c| c.is_ascii_alphabetic()).unwrap_or(false) {
            let v = parts.next().unwrap_or("0");
            match key.as_str() {
                "ncols" => ncols = v.parse().unwrap_or(0),
                "nrows" => nrows = v.parse().unwrap_or(0),
                "cellsize" => cellsize = v.parse::<f32>().ok(),
                "nodata_value" => nodata = v.parse::<f32>().ok(),
                "xllcorner" => xll = v.parse::<f64>().ok().map(|x| (x, false)),
                "yllcorner" => yll = v.parse::<f64>().ok().map(|y| (y, false)),
                "xllcenter" => xll = v.parse::<f64>().ok().map(|x| (x, true)),
                "yllcenter" => yll = v.parse::<f64>().ok().map(|y| (y, true)),
                _ => {}
            }
            continue;
        }
        for tok in std::iter::once(first).chain(parts) {
            values.push(tok.parse::<f32>().unwrap_or(f32::NAN));
        }
    }
    if ncols == 0 || nrows == 0 || values.len() < ncols * nrows {
        return Err("Could not read the ESRI ASCII grid header or values.".into());
    }
    values.truncate(ncols * nrows);
    if let Some(nd) = nodata {
        for v in values.iter_mut() {
            if (*v - nd).abs() < 1e-6 {
                *v = f32::NAN;
            }
        }
    }
    let zs = cellsize.map(cell_to_zscale);
    let geo = match (xll, yll, cellsize) {
        (Some((x, xc)), Some((y, yc)), Some(c)) => {
            let c = c as f64;
            let x0 = if xc { x - c / 2.0 } else { x };
            let ybot = if yc { y - c / 2.0 } else { y };
            Some(crate::vector::GeoRef { x0, y0: ybot + c * nrows as f64, dx: c, dy: c, w: ncols, h: nrows, crs: crate::vector::Crs::Unknown })
        }
        _ => None,
    };
    Ok(Loaded {
        grid: Grid { w: ncols, h: nrows, data: values },
        name: String::new(),
        suggested_zscale: zs,
        info: format!("ESRI ASCII grid, cell size {}", cellsize.map(|c| c.to_string()).unwrap_or("?".into())),
        geo,
    })
}

fn cell_to_zscale(c: f32) -> f32 {
    if c < 0.1 {
        c * 111_320.0 // degrees → metres (approximate)
    } else {
        c
    }
}

fn load_text(path: &Path) -> Result<Loaded, String> {
    let text = crate::vfs::read_to_string(path).map_err(|e| e.to_string())?;
    let mut rows: Vec<Vec<f32>> = Vec::new();
    for line in text.lines() {
        let vals: Vec<f32> = line
            .split(|c: char| c == ',' || c == ';' || c == '\t' || c == ' ')
            .filter(|t| !t.trim().is_empty())
            .map(|t| {
                let t = t.trim().trim_matches('"');
                if t.eq_ignore_ascii_case("na") || t.eq_ignore_ascii_case("nan") {
                    f32::NAN
                } else {
                    t.parse::<f32>().unwrap_or(f32::NAN)
                }
            })
            .collect();
        if vals.is_empty() {
            continue;
        }
        // skip a header line of words
        if rows.is_empty() && vals.iter().all(|v| v.is_nan()) {
            continue;
        }
        rows.push(vals);
    }
    let w = rows.iter().map(|r| r.len()).max().unwrap_or(0);
    let h = rows.len();
    if w < 3 || h < 3 {
        return Err("Could not find a grid of numbers in this file.".into());
    }
    let mut g = Grid::new(w, h, f32::NAN);
    for (y, r) in rows.iter().enumerate() {
        for (x, v) in r.iter().enumerate() {
            g.set(x, y, *v);
        }
    }
    Ok(Loaded { grid: g, name: String::new(), suggested_zscale: None, info: "Text grid of numbers".into(), geo: None })
}

fn load_tiff(path: &Path) -> Result<Loaded, String> {
    let f = crate::vfs::File::open(path).map_err(|e| e.to_string())?;
    tiff_from(std::io::BufReader::new(f))
}

/// Read a (Geo)TIFF from any source: a file, or one built into the program.
fn tiff_from<R: std::io::Read + std::io::Seek>(reader: R) -> Result<Loaded, String> {
    use tiff::decoder::{Decoder, DecodingResult};
    use tiff::tags::Tag;
    let mut dec = Decoder::new(reader).map_err(|e| e.to_string())?.with_limits(tiff::decoder::Limits::unlimited());
    let (w, h) = dec.dimensions().map_err(|e| e.to_string())?;
    let channels = match dec.colortype().map_err(|e| e.to_string())? {
        tiff::ColorType::Gray(_) => 1,
        tiff::ColorType::GrayA(_) => 2,
        tiff::ColorType::RGB(_) => 3,
        tiff::ColorType::RGBA(_) => 4,
        _ => 1,
    };
    let nodata: Option<f64> = dec
        .get_tag_ascii_string(Tag::from_u16_exhaustive(42113))
        .ok()
        .and_then(|s| s.trim().trim_end_matches('\0').parse::<f64>().ok());
    // look tags up by their own kind: GDAL_NODATA (42113), ModelPixelScale (33550), GeoAsciiParams (34737)
    let cell: Option<f32> = dec.get_tag_f64_vec(Tag::from_u16_exhaustive(33550)).ok().and_then(|v| v.first().map(|c| *c as f32));
    let crs: Option<String> = dec
        .get_tag_ascii_string(Tag::from_u16_exhaustive(34737))
        .ok()
        .and_then(|s| s.split('|').next().map(|t| t.trim_start_matches("PCS Name = ").trim().to_string()))
        .filter(|t| !t.is_empty());
    // ModelTiepoint (33922), GeoKeyDirectory (34735): where the grid sits and in what system
    let scale: Option<Vec<f64>> = dec.get_tag_f64_vec(Tag::from_u16_exhaustive(33550)).ok();
    let tie: Option<Vec<f64>> = dec.get_tag_f64_vec(Tag::from_u16_exhaustive(33922)).ok();
    let keys: Vec<u32> = dec.get_tag_u32_vec(Tag::from_u16_exhaustive(34735)).unwrap_or_default();
    let key = |id: u32| -> Option<u32> {
        if keys.len() < 4 {
            return None;
        }
        let n = keys[3] as usize;
        (0..n).find_map(|i| {
            let k = &keys.get(4 + i * 4..8 + i * 4)?;
            if k[0] == id && k[1] == 0 {
                Some(k[3])
            } else {
                None
            }
        })
    };
    let mut gcrs = crate::vector::Crs::Unknown;
    if let Some(p) = key(3072) {
        gcrs = crate::vector::Crs::from_epsg(p);
    }
    if gcrs == crate::vector::Crs::Unknown {
        if let Some(g) = key(2048) {
            if key(1024) == Some(2) || key(3072).is_none() {
                gcrs = crate::vector::Crs::from_epsg(g);
            }
        }
    }
    if gcrs == crate::vector::Crs::Unknown {
        if let Some(name) = &crs {
            gcrs = crate::vector::Crs::from_wkt(&format!("PROJCS[\"{name}\"]"));
        }
    }
    let pixel_is_point = key(1025) == Some(2);
    let int16 = matches!(dec.colortype(), Ok(tiff::ColorType::Gray(16)));
    let img = dec.read_image().map_err(|e| e.to_string())?;
    let raw: Vec<f64> = match img {
        DecodingResult::U8(v) => v.into_iter().map(|x| x as f64).collect(),
        DecodingResult::U16(v) => v.into_iter().map(|x| x as f64).collect(),
        DecodingResult::U32(v) => v.into_iter().map(|x| x as f64).collect(),
        DecodingResult::U64(v) => v.into_iter().map(|x| x as f64).collect(),
        DecodingResult::I8(v) => v.into_iter().map(|x| x as f64).collect(),
        DecodingResult::I16(v) => v.into_iter().map(|x| x as f64).collect(),
        DecodingResult::I32(v) => v.into_iter().map(|x| x as f64).collect(),
        DecodingResult::I64(v) => v.into_iter().map(|x| x as f64).collect(),
        DecodingResult::F32(v) => v.into_iter().map(|x| x as f64).collect(),
        DecodingResult::F64(v) => v,
        #[allow(unreachable_patterns)]
        _ => return Err("Unsupported TIFF sample format".into()),
    };
    let (w, h) = (w as usize, h as usize);
    let mut data = Vec::with_capacity(w * h);
    for i in 0..w * h {
        let v = raw.get(i * channels).copied().unwrap_or(f64::NAN);
        let bad = !v.is_finite()
            || v.abs() > 1e30
            || match nodata {
                Some(nd) => (v - nd).abs() < 1e-6,
                // no marker in the file: the usual missing-data values
                None => v == -9999.0 || v == -32768.0 || (int16 && v == 32767.0),
            };
        data.push(if bad { f32::NAN } else { v as f32 });
    }
    let geo = match (&scale, &tie) {
        (Some(s), Some(t)) if s.len() >= 2 && t.len() >= 6 && s[0] > 0.0 && s[1] != 0.0 => {
            let (dx, dy) = (s[0], s[1].abs());
            let mut x0 = t[3] - t[0] * dx;
            let mut y0 = t[4] + t[1] * dy;
            if pixel_is_point {
                x0 -= dx / 2.0;
                y0 += dy / 2.0;
            }
            Some(crate::vector::GeoRef { x0, y0, dx, dy, w, h, crs: gcrs })
        }
        _ => None,
    };
    // Web Mercator cells are stretched away from the equator: the true ground size is the
    // stated size times cos(latitude), taken at the grid's middle
    let mut mercator_note = String::new();
    let cell = match (&geo, cell) {
        (Some(g), Some(c)) if g.crs == crate::vector::Crs::WebMercator => {
            let ymid = g.y0 - g.dy * g.h as f64 / 2.0;
            let lat = (ymid / 6_378_137.0).sinh().atan();
            let true_c = c * lat.cos() as f32;
            mercator_note = format!(" (Web Mercator: about {:.1} m on the ground at latitude {:.1}°)", true_c, lat.to_degrees());
            Some(true_c)
        }
        _ => cell,
    };
    Ok(Loaded {
        geo,
        grid: Grid { w, h, data },
        name: String::new(),
        suggested_zscale: cell.map(cell_to_zscale),
        info: format!(
            "GeoTIFF {}x{}{}{}{}",
            w,
            h,
            cell.map(|c| format!(", cell size {}{mercator_note}", (c * 100.0).round() / 100.0)).unwrap_or_default(),
            nodata.map(|n| format!(", no-data value {n} hidden")).unwrap_or_default(),
            crs.map(|c| format!(", {c}")).unwrap_or_default()
        ),
    })
}

// ------------------------------------------------------------------ samples

/// The built-in elevation data: GeoTIFFs the person supplied, kept compactly in the program (see
/// `pack`) and read once. Kayira (Zambia), Ben MacDhui (Scotland) and Tasik Kenyir (Malaysia) are 30 m
/// models in their UTM zones; Red Lake, Qikertaq (Kodiak Island, Alaska) is 503 x 504 cells in Web
/// Mercator. (Monterey Bay and Dhar Tagant were taken out.)
/// The samples are kept compact (see `pack`): heights to the nearest 10 cm, as small differences
/// from the cell before, gzip-compressed, with the map position exactly as the file had it.
const KAYIRA: &[u8] = include_bytes!("../assets/kayira.sodem.gz");
const BEN_MACDHUI: &[u8] = include_bytes!("../assets/benmacdhui.sodem.gz");
const TASIK_KENYIR: &[u8] = include_bytes!("../assets/tasikkenyir.sodem.gz");
const RED_LAKE: &[u8] = include_bytes!("../assets/redlake.sodem.gz");
const SUUNGAACIQ: &[u8] = include_bytes!("../assets/suungaaciq.sodem.gz");

fn builtin(kind: &str) -> Option<&'static Loaded> {
    static K: std::sync::OnceLock<Option<Loaded>> = std::sync::OnceLock::new();
    static B: std::sync::OnceLock<Option<Loaded>> = std::sync::OnceLock::new();
    static T: std::sync::OnceLock<Option<Loaded>> = std::sync::OnceLock::new();
    static R: std::sync::OnceLock<Option<Loaded>> = std::sync::OnceLock::new();
    static S: std::sync::OnceLock<Option<Loaded>> = std::sync::OnceLock::new();
    match kind {
        "kayira" => K.get_or_init(|| unpack(KAYIRA)).as_ref(),
        "benmacdhui" => B.get_or_init(|| unpack(BEN_MACDHUI)).as_ref(),
        "tasikkenyir" => T.get_or_init(|| unpack(TASIK_KENYIR)).as_ref(),
        "redlake" => R.get_or_init(|| unpack(RED_LAKE)).as_ref(),
        "suungaaciq" => S.get_or_init(|| unpack(SUUNGAACIQ)).as_ref(),
        _ => None,
    }
}

/// Pack elevation data compactly: "SODEM1", size, map position, cell size and description, then
/// every height in decimetres as the zig-zag varint of its difference from the cell to its left
/// (the first of a row: from the first of the row above; missing cells as a marker), gzipped.
pub fn pack(l: &Loaded) -> Vec<u8> {
    use std::io::Write;
    let mut o: Vec<u8> = b"SODEM1".to_vec();
    let g = &l.grid;
    o.extend_from_slice(&(g.w as u32).to_le_bytes());
    o.extend_from_slice(&(g.h as u32).to_le_bytes());
    match &l.geo {
        None => o.push(0),
        Some(r) => {
            let (kind, zone, north) = match r.crs {
                crate::vector::Crs::Geographic => (1u8, 0u8, 0u8),
                crate::vector::Crs::Utm { zone, north } => (2, zone, north as u8),
                crate::vector::Crs::WebMercator => (3, 0, 0),
                _ => (4, 0, 0),
            };
            o.extend_from_slice(&[kind, zone, north]);
            for v in [r.x0, r.y0, r.dx, r.dy] {
                o.extend_from_slice(&v.to_le_bytes());
            }
            o.extend_from_slice(&(r.w as u32).to_le_bytes());
            o.extend_from_slice(&(r.h as u32).to_le_bytes());
        }
    }
    o.extend_from_slice(&l.suggested_zscale.unwrap_or(f32::NAN).to_le_bytes());
    let info = l.info.as_bytes();
    o.extend_from_slice(&(info.len() as u32).to_le_bytes());
    o.extend_from_slice(info);
    let dm = |v: f32| if v.is_finite() { (v * 10.0).round() as i64 } else { i64::MIN };
    let mut row_start = 0i64;
    for y in 0..g.h {
        let mut prev = row_start;
        for x in 0..g.w {
            let v = dm(g.get(x, y));
            // missing cells: 0 (real differences are their zig-zag code plus 1)
            let code: u64 = if v == i64::MIN {
                0
            } else {
                let d = v - prev;
                prev = v;
                (((d << 1) ^ (d >> 63)) as u64) + 1
            };
            if x == 0 && v != i64::MIN {
                row_start = v;
            }
            let mut c = code;
            loop {
                let b = (c & 0x7f) as u8;
                c >>= 7;
                if c == 0 {
                    o.push(b);
                    break;
                }
                o.push(b | 0x80);
            }
        }
    }
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    let _ = gz.write_all(&o);
    gz.finish().unwrap_or_default()
}

/// Read data made by `pack`.
pub fn unpack(gz: &[u8]) -> Option<Loaded> {
    use std::io::Read;
    let mut b = Vec::new();
    flate2::read::GzDecoder::new(gz).read_to_end(&mut b).ok()?;
    if !b.starts_with(b"SODEM1") {
        return None;
    }
    struct Rd<'a> {
        b: &'a [u8],
        p: usize,
    }
    impl<'a> Rd<'a> {
        fn take(&mut self, n: usize) -> Option<&'a [u8]> {
            let s = self.b.get(self.p..self.p + n)?;
            self.p += n;
            Some(s)
        }
        fn u32(&mut self) -> Option<usize> {
            self.take(4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]) as usize)
        }
        fn f64(&mut self) -> Option<f64> {
            self.take(8).map(|s| f64::from_le_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]]))
        }
    }
    let mut r = Rd { b: &b, p: 6 };
    let (w, h) = (r.u32()?, r.u32()?);
    let kind = r.take(1)?[0];
    let geo = if kind == 0 {
        None
    } else {
        let zn = r.take(2)?;
        let crs = match kind {
            1 => crate::vector::Crs::Geographic,
            2 => crate::vector::Crs::Utm { zone: zn[0], north: zn[1] != 0 },
            3 => crate::vector::Crs::WebMercator,
            _ => crate::vector::Crs::Unknown,
        };
        let (x0, y0, dx, dy) = (r.f64()?, r.f64()?, r.f64()?, r.f64()?);
        let (gw, gh) = (r.u32()?, r.u32()?);
        Some(crate::vector::GeoRef { x0, y0, dx, dy, w: gw, h: gh, crs })
    };
    let zs = r.take(4).map(|s| f32::from_le_bytes([s[0], s[1], s[2], s[3]]))?;
    let n = r.u32()?;
    let info = String::from_utf8_lossy(r.take(n)?).to_string();
    let mut g = Grid::new(w, h, f32::NAN);
    let mut row_start = 0i64;
    for y in 0..h {
        let mut prev = row_start;
        for x in 0..w {
            let mut code = 0u64;
            let mut shift = 0;
            loop {
                let byte = r.take(1)?[0];
                code |= ((byte & 0x7f) as u64) << shift;
                shift += 7;
                if byte & 0x80 == 0 {
                    break;
                }
            }
            if code == 0 {
                continue;
            }
            let z = code - 1;
            let d = ((z >> 1) as i64) ^ -((z & 1) as i64);
            let v = prev + d;
            prev = v;
            if x == 0 {
                row_start = v;
            }
            g.set(x, y, v as f32 / 10.0);
        }
    }
    Some(Loaded { grid: g, name: String::new(), suggested_zscale: zs.is_finite().then_some(zs), info, geo })
}

/// Where a sample lies on the earth (the built-in real data).
pub fn sample_geo(kind: &str) -> Option<crate::vector::GeoRef> {
    builtin(kind).and_then(|l| l.geo.clone())
}

/// The built-in elevation data use_heightmap(sample = ...) can name. (Projects saved earlier may
/// still name the old made-up landscapes "bay", "island", "alpine" and "canyon"; those still load.)
pub const SAMPLES: &[(&str, &str)] = &[
    ("kayira", "Kayira, Zambia"),
    ("benmacdhui", "Ben MacDhui, Scotland"),
    ("tasikkenyir", "Tasik Kenyir, Malaysia"),
    ("redlake", "Red Lake, Qikertaq"),
    ("suungaaciq", "Suungaaciq, Alaska"),
];

/// The sample presets in the panel and File menu: a built-in dataset with a whole project made
/// for it (the person's own project files), run as a project is when opened. The first opens
/// when the program starts.
pub const PRESETS: &[(&str, &str, &str)] = &[
    ("kayira_start", "Kayira (Starting Scene)", include_str!("../assets/presets/kayira_start.R")),
    ("kayira", "Kayira, Zambia", include_str!("../assets/presets/kayira.R")),
    ("benmacdhui", "Ben MacDhui, Scotland", include_str!("../assets/presets/benmacdhui.R")),
    ("tasikkenyir", "Tasik Kenyir, Malaysia", include_str!("../assets/presets/tasikkenyir.R")),
    ("redlake", "Red Lake, Qikertaq", include_str!("../assets/presets/redlake.R")),
    ("suungaaciq", "Suungaaciq, Alaska", include_str!("../assets/presets/suungaaciq.R")),
];

/// A few lines of verse shown under a sample's description in the panel (two different poems,
/// one per place): the lines, who wrote them (if credited) and a tooltip about them.
pub fn sample_flavour(kind: &str) -> Option<(&'static str, Option<&'static str>, &'static str)> {
    match kind {
        "tasikkenyir" => Some((
            "They drowned a forest here\nGhosts of kith and kin\nTwirling rapturously\njust beyond the slavering mist",
            None,
            "Tasik Kenyir is a man-made lake: the rainforest valleys here were flooded when the Kenyir Dam was built in the 1980s, and the old hilltops are now its islands.",
        )),
        "benmacdhui" => Some((
            "O, chì, chì mi na mòrbheanna;\nO, chì, chì mi na còrrbheanna;\nO, chì, chì mi na coireachan,\nChì mi na sgorran fo cheò.",
            Some("John Cameron, 1856"),
            "From the Scottish Gaelic song \"Chì mi na mòrbheanna\" (The Mist-Covered Mountains), by John Cameron, 1856. Roughly: O, I see, I see the great mountains; O, I see, I see the lofty mountains; O, I see, I see the corries; I see the peaks under the mist.",
        )),
        _ => None,
    }
}

/// A sample's description for the panel.
pub fn sample_info(kind: &str) -> String {
    let place = match kind {
        "kayira" => "Kayira, Zambia",
        "benmacdhui" => "Ben MacDhui, Cairngorms, Scotland",
        "tasikkenyir" => "Tasik Kenyir, Terengganu, Malaysia",
        "redlake" => "Red Lake, Qikertaq (Kodiak Island, Alaska)",
        "suungaaciq" => "Suungaaciq, Prince William Sound, Alaska (GMRT land and sea floor, 60 m)",
        _ => return "Made by SODcomplex (elevations in metres)".into(),
    };
    match builtin(kind) {
        Some(l) => {
            let (lo, hi) = l.grid.min_max();
            format!("{place}: heights {lo:.0}-{hi:.0} m, {} x {} cells. {}", l.grid.w, l.grid.h, l.info)
        }
        None => place.into(),
    }
}

fn fbm(p: &[Perlin], x: f32, y: f32, oct: usize) -> f32 {
    let mut v = 0.0;
    let mut amp = 1.0;
    let mut f = 1.0;
    for i in 0..oct {
        v += amp * p[i % p.len()].noise(x * f, y * f, 0.5 + i as f32 * 1.7);
        amp *= 0.5;
        f *= 2.0;
    }
    v
}

/// Procedural sample terrains (elevations in metres, cells about 30-200 m).
/// Returns the grid and a suggested zscale.
pub fn sample(kind: &str, size: usize, seed: u32) -> (Grid, f32) {
    if let Some(l) = builtin(kind) {
        return (l.grid.clone(), l.suggested_zscale.unwrap_or(30.0));
    }
    let n = size.clamp(32, 2000);
    let p: Vec<Perlin> = (0..8).map(|i| Perlin::new(seed.wrapping_mul(7).wrapping_add(i))).collect();
    let mut g = Grid::new(n, n, 0.0);
    let s = 1.0 / n as f32;
    let zs;
    match kind {
        "island" => {
            zs = 30.0;
            for y in 0..n {
                for x in 0..n {
                    let u = x as f32 * s - 0.5;
                    let v = y as f32 * s - 0.5;
                    let r = (u * u + v * v).sqrt();
                    let cone = (1.0 - r / 0.42).max(-0.6);
                    let crater = (-((r - 0.0) / 0.06).powi(2)).exp() * 0.55;
                    let n1 = fbm(&p, u * 6.0, v * 6.0, 6);
                    let ridge = (1.0 - (fbm(&p[2..], u * 9.0, v * 9.0, 4)).abs()) * 0.15;
                    let e = cone * 1.0 + n1 * 0.22 + ridge * cone.max(0.0) - crater;
                    g.set(x, y, e * 1400.0 - 150.0);
                }
            }
            // crater lake
            let cx = n / 2;
            let lake = g.get(cx, cx) + 40.0;
            for y in 0..n {
                for x in 0..n {
                    let u = x as f32 * s - 0.5;
                    let v = y as f32 * s - 0.5;
                    if (u * u + v * v).sqrt() < 0.08 && g.get(x, y) < lake {
                        g.set(x, y, lake);
                    }
                }
            }
        }
        "alpine" => {
            zs = 30.0;
            for y in 0..n {
                for x in 0..n {
                    let u = x as f32 * s;
                    let v = y as f32 * s;
                    let mut e = 0.0;
                    let mut amp = 1.0;
                    let mut f = 3.0;
                    let mut w = 1.0;
                    for i in 0..7 {
                        let r = 1.0 - p[i].noise(u * f, v * f, 3.3).abs();
                        let r = r * r * w;
                        w = r.clamp(0.0, 1.0);
                        e += r * amp;
                        amp *= 0.5;
                        f *= 2.0;
                    }
                    let valley = ((u - 0.5) * 3.0).powi(2).min(1.0);
                    g.set(x, y, 600.0 + e * 1500.0 * (0.35 + 0.65 * valley));
                }
            }
            // a lake in the valley floor
            let (lo, hi) = g.min_max();
            let level = lo + (hi - lo) * 0.12;
            for v in g.data.iter_mut() {
                if *v < level {
                    *v = level;
                }
            }
        }
        "canyon" => {
            zs = 30.0;
            for y in 0..n {
                for x in 0..n {
                    let u = x as f32 * s;
                    let v = y as f32 * s;
                    let base = fbm(&p, u * 3.0, v * 3.0, 5) * 0.5 + 0.5;
                    let river = (u - 0.5 - 0.12 * (v * 7.0).sin() - 0.05 * fbm(&p[3..], v * 4.0, 1.0, 3)).abs();
                    let cut = (river / 0.12).min(1.0);
                    let e = base * 0.6 + 0.4;
                    let e = e * cut.powf(0.6);
                    let terr = (e * 10.0).floor() / 10.0 + ((e * 10.0).fract()).powi(4) / 10.0;
                    g.set(x, y, 900.0 + terr * 900.0);
                }
            }
        }
        _ => {
            // coastal bay: land in the east, sea floor and a winding canyon in the west
            zs = 50.0;
            for y in 0..n {
                for x in 0..n {
                    let u = x as f32 * s;
                    let v = y as f32 * s;
                    let coast = 0.45 + 0.08 * (v * 5.0).sin() + 0.06 * fbm(&p, v * 3.0, 0.3, 4) - 0.18 * (-((v - 0.55) / 0.18).powi(2)).exp();
                    let d = u - coast;
                    let hills = fbm(&p[1..], u * 4.0, v * 4.0, 5);
                    let e = if d > 0.0 {
                        (d * 3.2).min(1.0).powf(0.8) * 1100.0 + hills * 350.0 * (d * 8.0).min(1.0) + 5.0
                    } else {
                        let shelf = d * 2600.0;
                        let canyon_line = 0.55 + 0.1 * (u * 9.0).sin() * (1.0 - u);
                        let cd = ((v - canyon_line) / 0.035).powi(2);
                        let canyon = -900.0 * (-cd).exp() * (-d * 6.0).min(1.0);
                        (shelf + canyon + hills * 120.0).max(-3200.0) - 10.0
                    };
                    g.set(x, y, e);
                }
            }
        }
    }
    (g, zs)
}

#[cfg(test)]
mod sample_tests {
    #[test]
    #[ignore]
    fn print_samples() {
        for (k, _) in super::SAMPLES {
            let (g, zs) = super::sample(k, 400, 1);
            let mut v: Vec<f32> = g.data.iter().cloned().filter(|x| x.is_finite()).collect();
            v.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let q = |p: f32| v[((v.len() - 1) as f32 * p) as usize];
            eprintln!("{k}: {}x{} zs {zs} min {} p5 {} p25 {} median {} p95 {} max {} | {}", g.w, g.h, q(0.0), q(0.05), q(0.25), q(0.5), q(0.95), q(1.0), super::sample_info(k));
        }
    }
}

#[cfg(test)]
mod pack_tests {
    use super::*;

    /// The original GeoTIFF of a sample (assets/<kind>.tif.gz), when it is there: the source
    /// code needs only the packed .sodem.gz files, so the originals may be left out.
    fn original(kind: &str) -> Option<Loaded> {
        use std::io::Read;
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets").join(format!("{kind}.tif.gz"));
        let f = crate::vfs::File::open(&p).ok()?;
        let mut raw = Vec::new();
        flate2::read::GzDecoder::new(f).read_to_end(&mut raw).unwrap();
        Some(tiff_from(std::io::Cursor::new(raw)).unwrap())
    }

    /// Makes assets/<kind>.sodem.gz from the person's GeoTIFFs (assets/<kind>.tif.gz), for each
    /// original that is there: `cargo test make_compact_samples -- --ignored`.
    #[test]
    #[ignore]
    fn make_compact_samples() {
        for (k, _) in SAMPLES {
            let Some(l) = original(k) else { continue };
            let packed = pack(&l);
            let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets").join(format!("{k}.sodem.gz"));
            crate::vfs::write(&out, &packed).unwrap();
            eprintln!("{k}: {} bytes", packed.len());
        }
    }

    #[test]
    fn samples_unpack_as_the_originals() {
        for (k, _) in SAMPLES {
            let Some(a) = original(k) else { continue };
            let b = builtin(k).expect("built-in sample");
            assert_eq!((a.grid.w, a.grid.h), (b.grid.w, b.grid.h), "{k}");
            assert_eq!(a.geo, b.geo, "{k}");
            assert_eq!(a.suggested_zscale, b.suggested_zscale, "{k}");
            for (x, y) in a.grid.data.iter().zip(&b.grid.data) {
                assert!(x.is_finite() == y.is_finite() && (!x.is_finite() || (x - y).abs() <= 0.05 + 1e-3), "{k}: {x} vs {y}");
            }
        }
    }
}
