//! Colouring the elevation data from another raster (a satellite picture, a land-cover or
//! vegetation grid...), lined up by map position, mixed in with the blend modes of the
//! blend_modes library (W3C compositing; formulas from its blending_functions.py).

use crate::grid::{linear_to_srgb, srgb_to_lab, lab_to_srgb, srgb_to_linear, Img};
use crate::vector::{reproject, Crs, GeoRef};
use std::path::Path;
use std::sync::Arc;

pub struct Raster {
    pub name: String,
    pub path: String,
    pub w: usize,
    pub h: usize,
    /// one Vec per band; missing values are NaN. Colour rasters hold their raw values
    /// (R, G, B, [A]) on a scale of 0..full_scale.
    pub bands: Vec<Vec<f32>>,
    pub colour: bool,
    pub geo: Option<GeoRef>,
    /// value range of the first band (single-band rasters)
    pub min: f32,
    pub max: f32,
    pub info: String,
    /// the value of full brightness (255 for 8-bit, 65535 for 16-bit, 1 for floating point)
    pub full_scale: f32,
    /// per colour band: lowest and highest value, and the 2 % and 98 % points (for stretching
    /// dark 16-bit satellite pictures)
    pub band_min: Vec<f32>,
    pub band_max: Vec<f32>,
    pub band_lo: Vec<f32>,
    pub band_hi: Vec<f32>,
    /// per band (the colour bands, or the single band): spread and histogram for the stretches
    pub stats: Vec<BandStats>,
    /// the raster's distinct values (single band: [v, 0, 0]) or colours, when there are few enough
    /// (up to 32) for a key that lists them; None for continuous data
    pub classes: Option<Vec<[f32; 3]>>,
}

/// What the colour stretches need to know about a band, worked out once when it loads.
#[derive(Clone, Debug, Default)]
pub struct BandStats {
    pub min: f32,
    pub max: f32,
    pub mean: f32,
    pub sd: f32,
    /// the band's values at 0, 1/2048 ... 2048/2048 of the way through (for percent clips and
    /// histogram equalisation)
    pub q: Vec<f32>,
    /// 96 bins from min to max (for the preview)
    pub hist: Vec<u32>,
}

impl BandStats {
    pub fn of(b: &[f32]) -> BandStats {
        let step = (b.len() / 250_000).max(1);
        let mut v: Vec<f32> = b.iter().step_by(step).copied().filter(|x| x.is_finite()).collect();
        if v.is_empty() {
            return BandStats { min: 0.0, max: 1.0, mean: 0.5, sd: 0.25, q: vec![0.0, 1.0], hist: vec![0; 96] };
        }
        v.sort_by(|a, c| a.partial_cmp(c).unwrap_or(std::cmp::Ordering::Equal));
        let n = v.len();
        let mean = v.iter().map(|x| *x as f64).sum::<f64>() / n as f64;
        let sd = (v.iter().map(|x| (*x as f64 - mean).powi(2)).sum::<f64>() / n as f64).sqrt();
        let q: Vec<f32> = (0..=2048).map(|k| v[((n - 1) as f64 * k as f64 / 2048.0).round() as usize]).collect();
        let (mn, mx) = (v[0], v[n - 1]);
        let mut hist = vec![0u32; 96];
        let span = (mx - mn).max(1e-12);
        for x in &v {
            let k = (((x - mn) / span) * 96.0) as usize;
            hist[k.min(95)] += 1;
        }
        BandStats { min: mn, max: mx, mean: mean as f32, sd: sd as f32, q, hist }
    }
    /// The value at a fraction p (0..1) of the way through the band.
    pub fn quantile(&self, p: f32) -> f32 {
        let k = (p.clamp(0.0, 1.0) * (self.q.len() - 1) as f32).round() as usize;
        self.q[k.min(self.q.len() - 1)]
    }
    /// The fraction of the band at or below v (histogram equalisation).
    pub fn rank(&self, v: f32) -> f32 {
        let i = self.q.partition_point(|x| *x < v);
        i as f32 / (self.q.len() - 1).max(1) as f32
    }
}

/// Lowest, highest, 2 % and 98 % values of a band (from up to 250 000 samples).
fn band_stats(b: &[f32]) -> (f32, f32, f32, f32) {
    let step = (b.len() / 250_000).max(1);
    let mut v: Vec<f32> = b.iter().step_by(step).copied().filter(|x| x.is_finite()).collect();
    if v.is_empty() {
        return (0.0, 1.0, 0.0, 1.0);
    }
    v.sort_by(|a, c| a.partial_cmp(c).unwrap_or(std::cmp::Ordering::Equal));
    let q = |p: f32| v[((v.len() - 1) as f32 * p).round() as usize];
    (v[0], v[v.len() - 1], q(0.02), q(0.98))
}

/// The map position from GeoTIFF tags: ModelPixelScale, ModelTiepoint, GeoKeyDirectory and
/// GeoAsciiParams.
fn georef_from(scale: Option<Vec<f64>>, tie: Option<Vec<f64>>, keys: &[u32], crs_name: Option<String>, w: usize, h: usize) -> Option<GeoRef> {
    let key = |id: u32| -> Option<u32> {
        if keys.len() < 4 {
            return None;
        }
        (0..keys[3] as usize).find_map(|i| {
            let k = keys.get(4 + i * 4..8 + i * 4)?;
            if k[0] == id && k[1] == 0 {
                Some(k[3])
            } else {
                None
            }
        })
    };
    let mut crs = key(3072).map(Crs::from_epsg).unwrap_or(Crs::Unknown);
    if crs == Crs::Unknown {
        if let Some(g) = key(2048) {
            crs = Crs::from_epsg(g);
        }
    }
    if crs == Crs::Unknown {
        if let Some(n) = &crs_name {
            crs = Crs::from_wkt(&format!("PROJCS[\"{n}\"]"));
        }
    }
    let point = key(1025) == Some(2);
    match (&scale, &tie) {
        (Some(s), Some(t)) if s.len() >= 2 && t.len() >= 6 && s[0] > 0.0 && s[1] != 0.0 => {
            let (dx, dy) = (s[0], s[1].abs());
            let mut x0 = t[3] - t[0] * dx;
            let mut y0 = t[4] + t[1] * dy;
            if point {
                x0 -= dx / 2.0;
                y0 += dy / 2.0;
            }
            Some(GeoRef { x0, y0, dx, dy, w, h, crs })
        }
        _ => None,
    }
}

/// A plain TIFF reader for files the tiff decoder refuses (such as three 16-bit bands marked
/// greyscale): classic TIFF, strips or tiles, no / LZW / Deflate compression, the horizontal
/// predictor, interleaved or separate bands, whole or floating-point samples.
fn raw_tiff(path: &Path) -> Result<Raster, String> {
    use std::collections::HashMap;
    let b = crate::vfs::read(path).map_err(|e| e.to_string())?;
    if b.len() < 8 {
        return Err("not a TIFF file".into());
    }
    let le = match &b[0..2] {
        b"II" => true,
        b"MM" => false,
        _ => return Err("not a TIFF file".into()),
    };
    let u16_at = |o: usize| -> Option<u16> { b.get(o..o + 2).map(|s| if le { u16::from_le_bytes([s[0], s[1]]) } else { u16::from_be_bytes([s[0], s[1]]) }) };
    let u32_at = |o: usize| -> Option<u32> { b.get(o..o + 4).map(|s| if le { u32::from_le_bytes([s[0], s[1], s[2], s[3]]) } else { u32::from_be_bytes([s[0], s[1], s[2], s[3]]) }) };
    let u64_at = |o: usize| -> Option<u64> {
        b.get(o..o + 8).map(|s| {
            let a = [s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]];
            if le {
                u64::from_le_bytes(a)
            } else {
                u64::from_be_bytes(a)
            }
        })
    };
    if u16_at(2) != Some(42) {
        return Err("BigTIFF files are not supported; save it as a classic GeoTIFF".into());
    }
    let ifd = u32_at(4).ok_or("bad TIFF header")? as usize;
    let n = u16_at(ifd).ok_or("bad TIFF directory")? as usize;
    let mut nums: HashMap<u16, Vec<f64>> = HashMap::new();
    let mut texts: HashMap<u16, String> = HashMap::new();
    for i in 0..n {
        let e = ifd + 2 + i * 12;
        let (Some(tag), Some(ty), Some(cnt)) = (u16_at(e), u16_at(e + 2), u32_at(e + 4)) else { break };
        let cnt = cnt as usize;
        let size = match ty {
            1 | 2 | 6 | 7 => 1,
            3 | 8 => 2,
            4 | 9 | 11 => 4,
            5 | 10 | 12 | 16 | 17 => 8,
            _ => continue,
        };
        let at = if size * cnt <= 4 { e + 8 } else { u32_at(e + 8).unwrap_or(0) as usize };
        if ty == 2 {
            let s = b.get(at..at + cnt).map(|s| String::from_utf8_lossy(s).trim_end_matches('\0').to_string()).unwrap_or_default();
            texts.insert(tag, s);
            continue;
        }
        let mut v = Vec::with_capacity(cnt);
        for k in 0..cnt {
            let o = at + k * size;
            let x = match ty {
                1 | 7 => b.get(o).map(|x| *x as f64),
                6 => b.get(o).map(|x| *x as i8 as f64),
                3 => u16_at(o).map(|x| x as f64),
                8 => u16_at(o).map(|x| x as i16 as f64),
                4 => u32_at(o).map(|x| x as f64),
                9 => u32_at(o).map(|x| x as i32 as f64),
                5 => u32_at(o).zip(u32_at(o + 4)).map(|(a, c)| a as f64 / c.max(1) as f64),
                11 => u32_at(o).map(|x| f32::from_bits(x) as f64),
                12 => u64_at(o).map(f64::from_bits),
                16 => u64_at(o).map(|x| x as f64),
                _ => None,
            };
            v.push(x.unwrap_or(0.0));
        }
        nums.insert(tag, v);
    }
    let one = |t: u16, d: f64| nums.get(&t).and_then(|v| v.first().copied()).unwrap_or(d);
    let w = one(256, 0.0) as usize;
    let h = one(257, 0.0) as usize;
    if w == 0 || h == 0 {
        return Err("the TIFF has no picture size".into());
    }
    let bits = one(258, 8.0) as usize;
    let spp = one(277, 1.0) as usize;
    let comp = one(259, 1.0) as u32;
    let photometric = one(262, 1.0) as u32;
    let planar = one(284, 1.0) as u32;
    let predictor = one(317, 1.0) as u32;
    let fmt = one(339, 1.0) as u32;
    if ![8, 16, 32, 64].contains(&bits) {
        return Err(format!("{bits}-bit samples are not supported"));
    }
    let bps = bits / 8;
    let (cw, ch, offs, counts) = if nums.contains_key(&322) {
        (one(322, 256.0) as usize, one(323, 256.0) as usize, nums.get(&324).cloned().unwrap_or_default(), nums.get(&325).cloned().unwrap_or_default())
    } else {
        (w, one(278, h as f64).min(h as f64) as usize, nums.get(&273).cloned().unwrap_or_default(), nums.get(&279).cloned().unwrap_or_default())
    };
    let across = (w + cw - 1) / cw;
    let down = (h + ch - 1) / ch;
    let per_band = across * down;
    let chunk_spp = if planar == 2 { 1 } else { spp };
    let mut bands = vec![vec![f64::NAN; w * h]; spp];
    for (ci, (&o, &c)) in offs.iter().zip(counts.iter()).enumerate() {
        let (band0, idx) = if planar == 2 { (ci / per_band, ci % per_band) } else { (0, ci) };
        if band0 >= spp {
            break;
        }
        let (tx, ty) = (idx % across, idx / across);
        let raw = b.get(o as usize..(o + c) as usize).ok_or("a TIFF block lies outside the file")?;
        let mut data: Vec<u8> = match comp {
            1 => raw.to_vec(),
            5 => weezl::decode::Decoder::with_tiff_size_switch(weezl::BitOrder::Msb, 8).decode(raw).map_err(|e| format!("LZW: {e}"))?,
            8 | 32946 => {
                use std::io::Read;
                let mut out = Vec::new();
                flate2::read::ZlibDecoder::new(raw).read_to_end(&mut out).map_err(|e| format!("Deflate: {e}"))?;
                out
            }
            _ => return Err(format!("TIFF compression {comp} is not supported (use none, LZW or Deflate)")),
        };
        let row_bytes = cw * chunk_spp * bps;
        data.resize(row_bytes * ch, 0);
        if predictor == 2 {
            // horizontal differencing, per sample, in whole numbers
            for r in 0..ch {
                let row = &mut data[r * row_bytes..(r + 1) * row_bytes];
                for x in 1..cw {
                    for s in 0..chunk_spp {
                        let cur = (x * chunk_spp + s) * bps;
                        let prev = ((x - 1) * chunk_spp + s) * bps;
                        match bps {
                            1 => row[cur] = row[cur].wrapping_add(row[prev]),
                            2 => {
                                let rd = |o: usize| if le { u16::from_le_bytes([row[o], row[o + 1]]) } else { u16::from_be_bytes([row[o], row[o + 1]]) };
                                let v = rd(cur).wrapping_add(rd(prev));
                                let bytes = if le { v.to_le_bytes() } else { v.to_be_bytes() };
                                row[cur..cur + 2].copy_from_slice(&bytes);
                            }
                            4 => {
                                let rd = |o: usize| {
                                    let a = [row[o], row[o + 1], row[o + 2], row[o + 3]];
                                    if le {
                                        u32::from_le_bytes(a)
                                    } else {
                                        u32::from_be_bytes(a)
                                    }
                                };
                                let v = rd(cur).wrapping_add(rd(prev));
                                let bytes = if le { v.to_le_bytes() } else { v.to_be_bytes() };
                                row[cur..cur + 4].copy_from_slice(&bytes);
                            }
                            _ => {}
                        }
                    }
                }
            }
        } else if predictor == 3 {
            return Err("floating-point predictor TIFFs are not supported".into());
        }
        let val = |o: usize| -> f64 {
            let s = &data[o..o + bps];
            match (bps, fmt) {
                (1, 2) => s[0] as i8 as f64,
                (1, _) => s[0] as f64,
                (2, 2) => (if le { i16::from_le_bytes([s[0], s[1]]) } else { i16::from_be_bytes([s[0], s[1]]) }) as f64,
                (2, _) => (if le { u16::from_le_bytes([s[0], s[1]]) } else { u16::from_be_bytes([s[0], s[1]]) }) as f64,
                (4, f) => {
                    let a = [s[0], s[1], s[2], s[3]];
                    let u = if le { u32::from_le_bytes(a) } else { u32::from_be_bytes(a) };
                    match f {
                        3 => f32::from_bits(u) as f64,
                        2 => u as i32 as f64,
                        _ => u as f64,
                    }
                }
                (8, f) => {
                    let a = [s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]];
                    let u = if le { u64::from_le_bytes(a) } else { u64::from_be_bytes(a) };
                    match f {
                        3 => f64::from_bits(u),
                        2 => u as i64 as f64,
                        _ => u as f64,
                    }
                }
                _ => f64::NAN,
            }
        };
        for yy in 0..ch {
            let y = ty * ch + yy;
            if y >= h {
                break;
            }
            for xx in 0..cw {
                let x = tx * cw + xx;
                if x >= w {
                    break;
                }
                for s in 0..chunk_spp {
                    let o = (yy * cw + xx) * chunk_spp * bps + s * bps;
                    bands[band0 + s][y * w + x] = val(o);
                }
            }
        }
    }
    let nodata: Option<f64> = texts.get(&42113).and_then(|s| s.trim().parse::<f64>().ok());
    let colour = spp >= 3;
    let nb = if colour { spp.min(4) } else { 1 };
    // a 4th band is transparency only when the file says so (ExtraSamples 1 or 2)
    let has_alpha = spp >= 4 && nums.get(&338).map(|v| v.iter().any(|x| *x == 1.0 || *x == 2.0)).unwrap_or(photometric == 2 && spp == 4);
    let nb = if colour && !has_alpha { 3 } else { nb };
    let out_bands: Vec<Vec<f32>> = bands
        .into_iter()
        .take(nb)
        .map(|band| band.into_iter().map(|v| if !v.is_finite() || v.abs() > 1e30 || nodata.map(|nd| (v - nd).abs() < 1e-6).unwrap_or(false) { f32::NAN } else { v as f32 }).collect())
        .collect();
    let keys: Vec<u32> = nums.get(&34735).map(|v| v.iter().map(|x| *x as u32).collect()).unwrap_or_default();
    let crs_name = texts.get(&34737).and_then(|s| s.split('|').next().map(|t| t.trim_start_matches("PCS Name = ").trim().to_string())).filter(|t| !t.is_empty());
    let geo = georef_from(nums.get(&33550).cloned(), nums.get(&33922).cloned(), &keys, crs_name, w, h).or_else(|| world_file(path, w, h));
    let full_scale = if fmt == 3 { 1.0 } else { ((1u64 << bits.min(32)) - 1) as f32 };
    let what = if colour { format!("{spp} bands of {bits}-bit colour") } else { format!("{bits}-bit, single band") };
    Ok(Raster {
        name: String::new(),
        path: String::new(),
        w,
        h,
        bands: out_bands,
        colour,
        geo,
        min: 0.0,
        max: 1.0,
        info: format!("GeoTIFF {w}x{h}, {what}"),
        full_scale,
        band_min: Vec::new(),
        band_max: Vec::new(),
        band_lo: Vec::new(),
        band_hi: Vec::new(),
        stats: Vec::new(), classes: None,
    })
}

pub const RASTER_EXTENSIONS: &[&str] = &["tif", "tiff", "png", "jpg", "jpeg", "bmp", "gif"];

/// A world file beside a picture (.pgw, .jgw, .tfw, .wld...): its map position.
fn world_file(path: &Path, w: usize, h: usize) -> Option<GeoRef> {
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let short: String = if ext.len() >= 3 { format!("{}{}w", &ext[..1], &ext[ext.len() - 1..]) } else { "wld".into() };
    for e in [short.clone(), short.to_ascii_uppercase(), format!("{ext}w"), "wld".into(), "WLD".into()] {
        if let Ok(t) = crate::vfs::read_to_string(path.with_extension(&e)) {
            let v: Vec<f64> = t.split_whitespace().filter_map(|s| s.parse().ok()).collect();
            if v.len() >= 6 && v[0] > 0.0 && v[3] != 0.0 {
                let (dx, dy) = (v[0], v[3].abs());
                let crs = ["prj", "PRJ"].iter().find_map(|p| crate::vfs::read_to_string(path.with_extension(p)).ok()).map(|w| Crs::from_wkt(&w)).unwrap_or(Crs::Unknown);
                return Some(GeoRef { x0: v[4] - dx / 2.0, y0: v[5] + dy / 2.0, dx, dy, w, h, crs });
            }
        }
    }
    None
}

fn tiff_raster(path: &Path) -> Result<Raster, String> {
    match tiff_raster_decoder(path) {
        Ok(r) => Ok(r),
        // layouts the tiff decoder refuses (e.g. 3 x 16-bit bands marked greyscale): read plainly
        Err(e) => raw_tiff(path).map_err(|e2| format!("{e}; the plain reader also failed: {e2}")),
    }
}

fn tiff_raster_decoder(path: &Path) -> Result<Raster, String> {
    use tiff::decoder::{Decoder, DecodingResult};
    use tiff::tags::Tag;
    let f = crate::vfs::File::open(path).map_err(|e| e.to_string())?;
    let mut dec = Decoder::new(std::io::BufReader::new(f)).map_err(|e| e.to_string())?.with_limits(tiff::decoder::Limits::unlimited());
    let (w, h) = dec.dimensions().map_err(|e| e.to_string())?;
    let (w, h) = (w as usize, h as usize);
    let ct = dec.colortype().map_err(|e| e.to_string())?;
    let (channels, colour, bits) = match ct {
        tiff::ColorType::Gray(b) => (1, false, b),
        tiff::ColorType::GrayA(b) => (2, false, b),
        tiff::ColorType::RGB(b) => (3, true, b),
        tiff::ColorType::RGBA(b) => (4, true, b),
        _ => (1, false, 8),
    };
    let nodata: Option<f64> = dec.get_tag_ascii_string(Tag::from_u16_exhaustive(42113)).ok().and_then(|s| s.trim().trim_end_matches('\0').parse::<f64>().ok());
    let crs_name: Option<String> = dec
        .get_tag_ascii_string(Tag::from_u16_exhaustive(34737))
        .ok()
        .and_then(|s| s.split('|').next().map(|t| t.trim_start_matches("PCS Name = ").trim().to_string()))
        .filter(|t| !t.is_empty());
    let scale: Option<Vec<f64>> = dec.get_tag_f64_vec(Tag::from_u16_exhaustive(33550)).ok();
    let tie: Option<Vec<f64>> = dec.get_tag_f64_vec(Tag::from_u16_exhaustive(33922)).ok();
    let keys: Vec<u32> = dec.get_tag_u32_vec(Tag::from_u16_exhaustive(34735)).unwrap_or_default();
    let img = dec.read_image().map_err(|e| e.to_string())?;
    let (raw, max_int): (Vec<f64>, f64) = match img {
        DecodingResult::U8(v) => (v.into_iter().map(|x| x as f64).collect(), 255.0),
        DecodingResult::U16(v) => (v.into_iter().map(|x| x as f64).collect(), 65535.0),
        DecodingResult::U32(v) => (v.into_iter().map(|x| x as f64).collect(), u32::MAX as f64),
        DecodingResult::U64(v) => (v.into_iter().map(|x| x as f64).collect(), 1.0),
        DecodingResult::I8(v) => (v.into_iter().map(|x| x as f64).collect(), 127.0),
        DecodingResult::I16(v) => (v.into_iter().map(|x| x as f64).collect(), 32767.0),
        DecodingResult::I32(v) => (v.into_iter().map(|x| x as f64).collect(), 1.0),
        DecodingResult::I64(v) => (v.into_iter().map(|x| x as f64).collect(), 1.0),
        DecodingResult::F32(v) => (v.into_iter().map(|x| x as f64).collect(), 1.0),
        DecodingResult::F64(v) => (v, 1.0),
        #[allow(unreachable_patterns)]
        _ => return Err("Unsupported TIFF sample format".into()),
    };
    let _ = bits;
    let nb = if colour { channels } else { 1 };
    let mut bands = vec![Vec::with_capacity(w * h); nb];
    for i in 0..w * h {
        for (b, band) in bands.iter_mut().enumerate() {
            let v = raw.get(i * channels + b).copied().unwrap_or(f64::NAN);
            let bad = !v.is_finite() || v.abs() > 1e30 || nodata.map(|nd| (v - nd).abs() < 1e-6).unwrap_or(false);
            band.push(if bad { f32::NAN } else { v as f32 });
        }
    }
    let geo = georef_from(scale, tie, &keys, crs_name, w, h).or_else(|| world_file(path, w, h));
    let what = if colour { format!("{channels}-band {bits}-bit colour") } else if channels > 1 { format!("first of {channels} bands") } else { "single band".into() };
    Ok(Raster {
        name: String::new(),
        path: String::new(),
        w,
        h,
        bands,
        colour,
        geo,
        min: 0.0,
        max: 1.0,
        info: format!("GeoTIFF {w}x{h}, {what}"),
        full_scale: max_int as f32,
        band_min: Vec::new(),
        band_max: Vec::new(),
        band_lo: Vec::new(),
        band_hi: Vec::new(),
        stats: Vec::new(), classes: None,
    })
}

fn picture_raster(path: &Path) -> Result<Raster, String> {
    let img = crate::vfs::open_image(path).map_err(|e| e.to_string())?;
    let (w, h) = (img.width() as usize, img.height() as usize);
    let deep = matches!(img.color(), image::ColorType::L16 | image::ColorType::La16 | image::ColorType::Rgb16 | image::ColorType::Rgba16);
    let grey = matches!(img.color(), image::ColorType::L8 | image::ColorType::L16 | image::ColorType::La8 | image::ColorType::La16);
    let geo = world_file(path, w, h);
    let mk = |bands: Vec<Vec<f32>>, colour: bool, full: f32, info: String| Raster {
        name: String::new(),
        path: String::new(),
        w,
        h,
        bands,
        colour,
        geo: geo.clone(),
        min: 0.0,
        max: 1.0,
        info,
        full_scale: full,
        band_min: Vec::new(),
        band_max: Vec::new(),
        band_lo: Vec::new(),
        band_hi: Vec::new(),
        stats: Vec::new(), classes: None,
    };
    if grey {
        let g = img.to_luma16();
        let div = if deep { 1.0 } else { 257.0 };
        let band = g.pixels().map(|p| p.0[0] as f32 / div).collect();
        return Ok(mk(vec![band], false, if deep { 65535.0 } else { 255.0 }, format!("greyscale picture {w}x{h}")));
    }
    // keep the raw values: 16-bit pictures often use only a small part of their range
    let mut bands = vec![Vec::with_capacity(w * h); 4];
    if deep {
        for p in img.to_rgba16().pixels() {
            for b in 0..4 {
                bands[b].push(p.0[b] as f32);
            }
        }
    } else {
        for p in img.to_rgba8().pixels() {
            for b in 0..4 {
                bands[b].push(p.0[b] as f32);
            }
        }
    }
    Ok(mk(bands, true, if deep { 65535.0 } else { 255.0 }, format!("{} colour picture {w}x{h}", if deep { "16-bit" } else { "8-bit" })))
}

pub fn load(path: &Path) -> Result<Raster, String> {
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let mut r = match ext.as_str() {
        "tif" | "tiff" => tiff_raster(path)?,
        "png" | "jpg" | "jpeg" | "bmp" | "gif" => picture_raster(path)?,
        _ => return Err(format!("'.{ext}' is not a raster SODcomplex reads (GeoTIFF, PNG, JPEG)")),
    };
    r.name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    r.path = crate::vector::full_path(path);
    if !r.colour {
        let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
        for v in r.bands[0].iter().filter(|v| v.is_finite()) {
            lo = lo.min(*v);
            hi = hi.max(*v);
        }
        if lo.is_finite() {
            r.min = lo;
            r.max = if hi > lo { hi } else { lo + 1.0 };
        }
    }
    if r.colour {
        for b in r.bands.iter().take(3) {
            let (mn, mx, lo, hi) = band_stats(b);
            r.band_min.push(mn);
            r.band_max.push(mx);
            r.band_lo.push(lo);
            r.band_hi.push(if hi > lo { hi } else { lo + 1.0 });
        }
        while r.band_lo.len() < 3 {
            r.band_min.push(0.0);
            r.band_max.push(r.full_scale);
            r.band_lo.push(0.0);
            r.band_hi.push(r.full_scale);
        }
        let used = r.band_max.iter().cloned().fold(0.0, f32::max) / r.full_scale.max(1e-9);
        if used < 0.6 {
            r.info.push_str(&format!(", uses {:.1}% of its brightness range", used * 100.0));
        }
    }
    r.classes = distinct(&r);
    r.stats = if r.colour { r.bands.iter().take(3).map(|b| BandStats::of(b)).collect() } else { vec![BandStats::of(&r.bands[0])] };
    if let Some(g) = &r.geo {
        r.info.push_str(&format!(", on the map ({})", g.crs.name()));
    }
    Ok(r)
}

// ------------------------------------------------------------------ blend modes

/// (code name, label) for each blend mode.
pub const BLEND_MODES: &[(&str, &str)] = &[
    ("normal", "Normal"),
    ("multiply", "Multiply"),
    ("screen", "Screen"),
    ("overlay", "Overlay"),
    ("soft_light", "Soft light"),
    ("hard_light", "Hard light"),
    ("colour", "Colour (keep the shading)"),
    ("lighten_only", "Lighten only"),
    ("darken_only", "Darken only"),
    ("dodge", "Dodge"),
    ("color_burn", "Colour burn"),
    ("linear_burn", "Linear burn"),
    ("addition", "Addition"),
    ("subtract", "Subtract"),
    ("difference", "Difference"),
    ("exclusion", "Exclusion"),
    ("divide", "Divide"),
    ("grain_extract", "Grain extract"),
    ("grain_merge", "Grain merge"),
    ("linear_light", "Linear light"),
    ("vivid_light", "Vivid light"),
    ("pin_light", "Pin light"),
];

pub fn mode_label(m: &str) -> &'static str {
    BLEND_MODES.iter().find(|(k, _)| *k == m).map(|(_, l)| *l).unwrap_or("Normal")
}

/// One channel of a blend (base b, layer s, both display values 0..1).
#[inline]
fn comp(mode: &str, b: f32, s: f32) -> f32 {
    match mode {
        "multiply" => (b * s).clamp(0.0, 1.0),
        "screen" => 1.0 - (1.0 - b) * (1.0 - s),
        "overlay" => {
            if b < 0.5 {
                2.0 * b * s
            } else {
                1.0 - 2.0 * (1.0 - b) * (1.0 - s)
            }
        }
        "soft_light" => (1.0 - b) * b * s + b * (1.0 - (1.0 - b) * (1.0 - s)),
        "hard_light" => {
            if s > 0.5 {
                (1.0 - (1.0 - b) * (1.0 - (s - 0.5) * 2.0)).min(1.0)
            } else {
                (b * s * 2.0).min(1.0)
            }
        }
        "lighten_only" => b.max(s),
        "darken_only" => b.min(s),
        "dodge" => {
            if s >= 1.0 {
                1.0
            } else {
                (b / (1.0 - s)).min(1.0)
            }
        }
        "color_burn" => (1.0 - (1.0f32).min((1.0 - b) / (s + 1e-6))).clamp(0.0, 1.0),
        "linear_burn" => (b + s - 1.0).clamp(0.0, 1.0),
        "addition" => (b + s).clamp(0.0, 1.0),
        "subtract" => (b - s).clamp(0.0, 1.0),
        "difference" => (b - s).abs(),
        "exclusion" => b + s - 2.0 * b * s,
        "divide" => ((256.0 / 255.0 * b) / (1.0 / 255.0 + s)).min(1.0),
        "grain_extract" => (b - s + 0.5).clamp(0.0, 1.0),
        "grain_merge" => (b + s - 0.5).clamp(0.0, 1.0),
        "linear_light" => (b + 2.0 * s - 1.0).clamp(0.0, 1.0),
        "vivid_light" => {
            if s < 0.5 {
                1.0 - (1.0 - b) / (2.0 * s + 1e-6)
            } else {
                b / (2.0 * (1.0 - s) + 1e-6)
            }
        }
        .clamp(0.0, 1.0),
        "pin_light" => {
            if s < 0.5 {
                b.min(2.0 * s)
            } else {
                b.max(2.0 * s - 1.0)
            }
        }
        _ => s,
    }
}

/// Lay `ov` (linear colour with alpha) over `base` with a blend mode, in display colours (as
/// image editors do). Sizes may differ: the overlay is sampled to the base.
pub fn blend(base: &mut Img, ov: &Img, mode: &str, opacity: f32) {
    let same = ov.w == base.w && ov.h == base.h;
    let (bw, bh) = (base.w, base.h);
    for y in 0..bh {
        for x in 0..bw {
            let o = if same { ov.get(x, y) } else { ov.sample_uv(x as f32 / (bw - 1).max(1) as f32, y as f32 / (bh - 1).max(1) as f32) };
            let a = (o[3] * opacity).clamp(0.0, 1.0);
            if a <= 0.0 {
                continue;
            }
            let p = base.get(x, y);
            let b = [linear_to_srgb(p[0]), linear_to_srgb(p[1]), linear_to_srgb(p[2])];
            let s = [linear_to_srgb(o[0]), linear_to_srgb(o[1]), linear_to_srgb(o[2])];
            let c = if mode == "colour" {
                // the layer's hue and saturation with the base's lightness
                let lb = srgb_to_lab(b);
                let ls = srgb_to_lab(s);
                lab_to_srgb([lb[0], ls[1], ls[2]])
            } else {
                [comp(mode, b[0], s[0]), comp(mode, b[1], s[1]), comp(mode, b[2], s[2])]
            };
            let mut out = [0.0f32; 4];
            for k in 0..3 {
                out[k] = srgb_to_linear((b[k] * (1.0 - a) + c[k].clamp(0.0, 1.0) * a).clamp(0.0, 1.0));
            }
            out[3] = p[3];
            base.set(x, y, out);
        }
    }
}

// ------------------------------------------------------------------ on the elevation grid

#[derive(Clone, Debug, PartialEq)]
pub struct RasterStyle {
    pub show: bool,
    pub mode: String,
    pub opacity: f32,
    /// single-band rasters: colours from low to high values (height palettes)
    pub palette: String,
    pub min: f32,
    pub max: f32,
    /// blend in before the shadows (shading stays on top) or on top of the finished shading
    pub before_shadows: bool,
    /// ignore the map position and stretch the raster over the whole elevation grid
    pub stretch: bool,
    /// smooth (bilinear) sampling; off = nearest cell (for classes like land cover)
    pub smooth: bool,
    /// how values become brightness (or palette position): "none" (as stored, or the value range
    /// above for single bands), "minmax" (lowest to highest), "percent" (between two percentiles),
    /// "stddev" (mean ± n standard deviations) or "equalize" (histogram equalisation)
    pub color_stretch: String,
    /// the percentiles for "percent" (default 2 and 98)
    pub stretch_low: f32,
    pub stretch_high: f32,
    /// standard deviations either side of the mean for "stddev"
    pub stddev_n: f32,
    /// brightness curve after the stretch: above 1 brightens the middle tones, below 1 darkens
    pub gamma: f32,
    /// added to the displayed colour (-1..1; 0 = as it is)
    pub brightness: f32,
    /// spread of the displayed colours around mid-grey (0..3; 1 = as it is)
    pub contrast: f32,
    /// how much a colour picture is sharpened on the map (0..`SHARPEN_MAX`; 0 = as it is)
    pub sharpen: f32,
    /// the size of the details the sharpening brings out, in picture pixels or map cells,
    /// whichever are larger (see `sharpen`)
    pub sharpen_radius: f32,
    /// show the raster in the key, as "auto", "continuous" (a colour bar) or "discrete" (one entry
    /// per value or colour), with its title and your labels (automatic label, your label)
    pub legend: bool,
    pub legend_type: String,
    pub legend_title: String,
    pub legend_labels: Vec<(String, String)>,
}

impl RasterStyle {
    pub fn for_raster(r: &Raster) -> Self {
        RasterStyle {
            show: true,
            mode: if r.colour { "normal".into() } else { "multiply".into() },
            opacity: 1.0,
            palette: "viridis".into(),
            min: r.min,
            max: r.max,
            before_shadows: true,
            stretch: false,
            smooth: true,
            color_stretch: {
                let used = r.band_max.iter().cloned().fold(0.0, f32::max) / r.full_scale.max(1e-9);
                if r.colour && (r.full_scale > 255.0 || used < 0.6) { "percent".into() } else { "none".into() }
            },
            stretch_low: 2.0,
            stretch_high: 98.0,
            stddev_n: 2.0,
            gamma: 1.0,
            brightness: 0.0,
            contrast: 1.0,
            sharpen: 0.0,
            sharpen_radius: 1.0,
            legend: false,
            legend_type: "auto".into(),
            legend_title: String::new(),
            legend_labels: Vec::new(),
        }
    }
}

#[derive(Clone)]
pub struct RasterLayer {
    pub data: Arc<Raster>,
    pub style: RasterStyle,
}

impl PartialEq for RasterLayer {
    fn eq(&self, o: &Self) -> bool {
        Arc::ptr_eq(&self.data, &o.data) && self.style == o.style
    }
}

impl std::fmt::Debug for RasterLayer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "RasterLayer({}, {:?})", self.data.name, self.style)
    }
}

/// Where the elevation grid sits: its map position, the original grid's size, and whether its
/// rows and columns were swapped or flipped since.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Placement {
    pub geo: Option<GeoRef>,
    pub grid: (usize, usize),
    pub swap: bool,
    pub flip: bool,
}

fn band_at(band: &[f32], w: usize, h: usize, x: f32, y: f32, smooth: bool) -> f32 {
    if x < -0.5 || y < -0.5 || x > w as f32 - 0.5 || y > h as f32 - 0.5 {
        return f32::NAN;
    }
    if !smooth {
        let xi = (x.round().max(0.0) as usize).min(w - 1);
        let yi = (y.round().max(0.0) as usize).min(h - 1);
        return band[yi * w + xi];
    }
    let x = x.clamp(0.0, (w - 1) as f32);
    let y = y.clamp(0.0, (h - 1) as f32);
    let (x0, y0) = (x.floor() as usize, y.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let (a, b, c, d) = (band[y0 * w + x0], band[y0 * w + x1], band[y1 * w + x0], band[y1 * w + x1]);
    if !(a.is_finite() && b.is_finite() && c.is_finite() && d.is_finite()) {
        // next to missing data: the nearest value
        let xi = if fx < 0.5 { x0 } else { x1 };
        let yi = if fy < 0.5 { y0 } else { y1 };
        return band[yi * w + xi];
    }
    (a * (1.0 - fx) + b * fx) * (1.0 - fy) + (c * (1.0 - fx) + d * fx) * fy
}

/// The raster's colours on a `w` x `h` elevation grid (linear colour; alpha 0 where the raster
/// has no data or doesn't reach).
pub fn resample(r: &Raster, st: &RasterStyle, w: usize, h: usize, pl: &Placement) -> Img {
    let mut out = Img::new(w, h, [0.0, 0.0, 0.0, 0.0]);
    let pal = crate::shade::height_palette(&st.palette);
    let use_geo = match (&pl.geo, &r.geo) {
        (Some(_), Some(_)) => !st.stretch,
        _ => false,
    };
    let fix = |g: &GeoRef| {
        let x1 = g.x0 + g.dx * g.w as f64;
        let y1 = g.y0 - g.dy * g.h as f64;
        if g.crs == Crs::Unknown && g.x0 >= -181.0 && x1 <= 361.0 && g.y0 <= 91.0 && y1 >= -91.0 {
            Crs::Geographic
        } else {
            g.crs
        }
    };
    let (gcrs, rcrs) = match (&pl.geo, &r.geo) {
        (Some(g), Some(rg)) => (fix(g), fix(rg)),
        _ => (Crs::Unknown, Crs::Unknown),
    };
    let span = (st.max - st.min).abs().max(1e-12);
    let rows: Vec<Vec<[f32; 4]>> = {
        use rayon::prelude::*;
        (0..h)
            .into_par_iter()
            .map(|y| {
                let mut row = vec![[0.0f32; 4]; w];
                for (x, px) in row.iter_mut().enumerate() {
                    let mut cu = (x as f64 + 0.5) / w as f64;
                    let mut cv = (y as f64 + 0.5) / h as f64;
                    if pl.flip {
                        cv = 1.0 - cv;
                    }
                    if pl.swap {
                        std::mem::swap(&mut cu, &mut cv);
                    }
                    let (rx, ry) = if use_geo {
                        let g = pl.geo.as_ref().unwrap();
                        let rg = r.geo.as_ref().unwrap();
                        let wx = g.x0 + cu * g.dx * g.w as f64;
                        let wy = g.y0 - cv * g.dy * g.h as f64;
                        let q = reproject([wx, wy], gcrs, rcrs);
                        (((q[0] - rg.x0) / rg.dx - 0.5) as f32, ((rg.y0 - q[1]) / rg.dy - 0.5) as f32)
                    } else {
                        ((cu * r.w as f64 - 0.5) as f32, (cv * r.h as f64 - 0.5) as f32)
                    };
                    if r.colour {
                        let c: Vec<f32> = r.bands.iter().map(|b| band_at(b, r.w, r.h, rx, ry, st.smooth)).collect();
                        if c.iter().take(3).any(|v| !v.is_finite()) {
                            continue;
                        }
                        let a = c.get(3).map(|a| a / r.full_scale.max(1e-9)).unwrap_or(1.0);
                        let rgb = colour_of(r, st, [c[0], c.get(1).copied().unwrap_or(c[0]), c.get(2).copied().unwrap_or(c[0])]);
                        *px = [rgb[0], rgb[1], rgb[2], a.clamp(0.0, 1.0)];
                    } else {
                        let v = band_at(&r.bands[0], r.w, r.h, rx, ry, st.smooth);
                        if !v.is_finite() {
                            continue;
                        }
                        let t = value_place(r, st, v, span);
                        let c = adjust_lin(st, palette_at(&pal, gamma(t, st.gamma)));
                        *px = [c[0], c[1], c[2], 1.0];
                    }
                }
                row
            })
            .collect()
    };
    for (y, row) in rows.into_iter().enumerate() {
        out.data[y * w..(y + 1) * w].copy_from_slice(&row);
    }
    out
}

/// Whether a raster can be sharpened: colour pictures, but not values (they pass through a
/// palette) or a few flat colours (classes such as land cover, which would stop matching the key).
pub fn can_sharpen(r: &Raster) -> bool {
    r.colour && r.classes.is_none()
}

/// How many map cells one pixel of the raster covers (at least 1).
fn cells_per_pixel(r: &Raster, st: &RasterStyle, w: usize, h: usize, pl: &Placement) -> f32 {
    let (gw, gh) = if pl.swap { (h, w) } else { (w, h) };
    let by_size = (gw as f64 / r.w.max(1) as f64).max(gh as f64 / r.h.max(1) as f64);
    let k = match (&pl.geo, &r.geo) {
        (Some(g), Some(rg)) if !st.stretch => {
            // metres to a unit of each map, so a raster in degrees measures up to one in metres
            let unit = |g: &GeoRef| if g.crs == Crs::Geographic || (g.crs == Crs::Unknown && g.x0.abs() <= 361.0 && g.y0.abs() <= 91.0) { 110_574.0 } else { 1.0 };
            (rg.dy * unit(rg)) / (g.dy * unit(g) * g.h as f64 / gh.max(1) as f64)
        }
        _ => by_size,
    };
    if k.is_finite() { k.clamp(1.0, 12.0) as f32 } else { 1.0 }
}

/// The strongest sharpening (1 is as strong as it gets without halos).
pub const SHARPEN_MAX: f32 = 4.0;

/// Sharpen a raster's colours on the map (the picture `resample` made), as its settings ask.
///
/// An unsharp mask: each cell moves away from the average of its surroundings. It works on
/// brightness alone, so colours keep their hue, and a cell may pass the darkest and brightest of
/// its neighbours only by a little, so strong edges get no halos. Above 1 that limit loosens step
/// by step: it is what holds the effect back there, more strength alone hardly shows. It works on the map's cells
/// rather than the file's pixels: the map usually has fewer cells, and detail finer than a cell
/// would only turn into speckle.
pub fn sharpen(img: &Img, r: &Raster, st: &RasterStyle, pl: &Placement) -> Img {
    if st.sharpen <= 0.0 || !can_sharpen(r) || img.w < 3 || img.h < 3 {
        return img.clone();
    }
    let sigma = (st.sharpen_radius.clamp(0.5, 5.0) * cells_per_pixel(r, st, img.w, img.h, pl)).min(20.0);
    unsharp(img, st.sharpen, sigma, sigma)
}

/// The mask itself: `amount` is 0..`SHARPEN_MAX`, and the surroundings reach about `across` and
/// `down` cells (standard deviations of a Gaussian).
pub fn unsharp(img: &Img, amount: f32, across: f32, down: f32) -> Img {
    use rayon::prelude::*;
    let (w, h) = (img.w, img.h);
    /// how strong the mask is at a sharpening of 1
    const GAIN: f32 = 3.0;
    /// how far past its neighbours a cell may go, as a share of their own range (up to 1), and
    /// how much further for each 1 above that
    const SLACK: f32 = 0.25;
    const LOOSER: f32 = 0.5;
    let amount = amount.min(SHARPEN_MAX);
    let gain = amount * GAIN;
    let slack = SLACK + LOOSER * (amount - 1.0).max(0.0);
    // brightness as displayed, and where there is a picture at all
    let (y, seen): (Vec<f32>, Vec<f32>) = img
        .data
        .par_iter()
        .map(|p| if p[3] > 0.0 { (0.2126 * linear_to_srgb(p[0]) + 0.7152 * linear_to_srgb(p[1]) + 0.0722 * linear_to_srgb(p[2]), 1.0) } else { (0.0, 0.0) })
        .unzip();
    let weights = |sigma: f32| {
        let reach = (sigma * 3.0).ceil() as usize;
        let mut weights: Vec<f32> = (0..=2 * reach).map(|i| (-0.5 * ((i as f32 - reach as f32) / sigma).powi(2)).exp()).collect();
        let sum: f32 = weights.iter().sum();
        weights.iter_mut().for_each(|v| *v /= sum);
        (reach, weights)
    };
    let ((rx, wx), (ry, wy)) = (weights(across), weights(down));
    // (cells outside the map or the picture have no say: their weight is left out below)
    let blur = |v: &[f32]| {
        window(&window(v, w, h, true, rx, 0.0, |a, b, k| a + b * wx[k]), w, h, false, ry, 0.0, |a, b, k| a + b * wy[k])
    };
    let (mean, weight) = (blur(&y), blur(&seen));
    let (nx, ny) = (across.ceil() as usize, down.ceil() as usize);
    let extreme = |gone: f32, f: fn(f32, f32) -> f32| {
        let v: Vec<f32> = y.iter().zip(&seen).map(|(y, s)| if *s > 0.0 { *y } else { gone }).collect();
        window(&window(&v, w, h, true, nx, gone, |a, b, _| f(a, b)), w, h, false, ny, gone, |a, b, _| f(a, b))
    };
    let (lo, hi) = (extreme(f32::INFINITY, f32::min), extreme(f32::NEG_INFINITY, f32::max));
    let mut out = img.clone();
    out.data.par_iter_mut().enumerate().for_each(|(i, p)| {
        if p[3] <= 0.0 || weight[i] <= 0.0 {
            return;
        }
        let room = slack * (hi[i] - lo[i]);
        let to = (y[i] + gain * (y[i] - mean[i] / weight[i])).clamp(lo[i] - room, hi[i] + room);
        let c = [linear_to_srgb(p[0]), linear_to_srgb(p[1]), linear_to_srgb(p[2])];
        // the same step for red, green and blue, and no further than the first to reach black or white
        let (least, most) = (c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]));
        let d = (to - y[i]).clamp(-least.max(0.0), (1.0 - most).max(0.0));
        for k in 0..3 {
            p[k] = srgb_to_linear(c[k] + d);
        }
    });
    out
}

/// Each cell's `reach` neighbours either side along its row or column (and itself) folded into
/// one value: `f(so far, neighbour, its place 0..=2*reach)`, starting from `start`.
fn window(v: &[f32], w: usize, h: usize, along_row: bool, reach: usize, start: f32, f: impl Fn(f32, f32, usize) -> f32 + Sync) -> Vec<f32> {
    use rayon::prelude::*;
    let mut out = vec![start; w * h];
    out.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        for k in 0..=2 * reach {
            if along_row {
                let from = &v[y * w..(y + 1) * w];
                // neighbour = x + k - reach
                for x in reach.saturating_sub(k)..w.min((w + reach).saturating_sub(k)) {
                    row[x] = f(row[x], from[x + k - reach], k);
                }
            } else if y + k >= reach && y + k - reach < h {
                let n = y + k - reach;
                for (o, b) in row.iter_mut().zip(&v[n * w..(n + 1) * w]) {
                    *o = f(*o, *b, k);
                }
            }
        }
    });
    out
}

/// Brightness and contrast on a displayed (sRGB) channel.
pub fn adjust(st: &RasterStyle, c: f32) -> f32 {
    if st.brightness == 0.0 && st.contrast == 1.0 {
        return c;
    }
    ((c - 0.5) * st.contrast.max(0.0) + 0.5 + st.brightness).clamp(0.0, 1.0)
}

/// Brightness and contrast on a linear colour.
fn adjust_lin(st: &RasterStyle, c: [f32; 3]) -> [f32; 3] {
    if st.brightness == 0.0 && st.contrast == 1.0 {
        return c;
    }
    let f = |v: f32| srgb_to_linear(adjust(st, linear_to_srgb(v)));
    [f(c[0]), f(c[1]), f(c[2])]
}

fn palette_at(pal: &[[f32; 3]], t: f32) -> [f32; 3] {
    pal[((t.clamp(0.0, 1.0) * (pal.len() - 1) as f32).round() as usize).min(pal.len() - 1)]
}

/// A single-band value's place (0..1) along the palette, before gamma.
fn value_place(r: &Raster, st: &RasterStyle, v: f32, span: f32) -> f32 {
    match r.stats.first() {
        Some(bs) if st.color_stretch != "none" => stretch(st, bs, v),
        _ => {
            let t = ((v - st.min.min(st.max)) / span).clamp(0.0, 1.0);
            if st.max < st.min {
                1.0 - t
            } else {
                t
            }
        }
    }
}

/// The linear colour a colour raster's raw (R, G, B) values are shown with.
fn colour_of(r: &Raster, st: &RasterStyle, c: [f32; 3]) -> [f32; 3] {
    let s = |k: usize| -> f32 {
        let t = match r.stats.get(k) {
            Some(bs) if st.color_stretch != "none" => stretch(st, bs, c[k]),
            _ => (c[k] / r.full_scale.max(1e-9)).clamp(0.0, 1.0),
        };
        srgb_to_linear(adjust(st, gamma(t, st.gamma)))
    };
    [s(0), s(1), s(2)]
}

/// The linear colour a single-band value is shown with.
pub fn value_colour(r: &Raster, st: &RasterStyle, v: f32) -> [f32; 3] {
    let pal = crate::shade::height_palette(&st.palette);
    let span = (st.max - st.min).abs().max(1e-12);
    adjust_lin(st, palette_at(&pal, gamma(value_place(r, st, v, span), st.gamma)))
}

/// The distinct values (single band) or colours of a raster, when there are 32 or fewer.
fn distinct(r: &Raster) -> Option<Vec<[f32; 3]>> {
    let mut out: Vec<[f32; 3]> = Vec::new();
    let n = r.w * r.h;
    let mut last = [f32::NAN; 3];
    for i in 0..n {
        let v = if r.colour {
            [r.bands[0][i], r.bands.get(1).map(|b| b[i]).unwrap_or(r.bands[0][i]), r.bands.get(2).map(|b| b[i]).unwrap_or(r.bands[0][i])]
        } else {
            [r.bands[0][i], 0.0, 0.0]
        };
        if !(v[0].is_finite() && v[1].is_finite() && v[2].is_finite()) || v == last {
            continue;
        }
        // fully see-through pixels of a colour picture aren't a class
        if r.colour && r.bands.len() > 3 && r.bands[3][i] <= 0.0 {
            continue;
        }
        last = v;
        if !out.contains(&v) {
            if out.len() >= 32 {
                return None;
            }
            out.push(v);
        }
    }
    if out.is_empty() {
        return None;
    }
    out.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    Some(out)
}

/// "#rrggbb" for a linear colour.
pub fn hex_of(c: [f32; 3]) -> String {
    let b = |v: f32| (linear_to_srgb(v).clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", b(c[0]), b(c[1]), b(c[2]))
}

/// A number for a key label: whole numbers plainly, others with up to 3 significant decimals.
pub fn num_label(v: f32) -> String {
    if (v - v.round()).abs() < 1e-4 * v.abs().max(1.0) {
        format!("{}", v.round() as i64)
    } else {
        let a = v.abs();
        let d = if a >= 100.0 { 1 } else if a >= 1.0 { 2 } else { 3 };
        let s = format!("{:.*}", d, v);
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

/// Which kind of key the raster gets: "continuous", "discrete" or "" (none possible).
pub fn legend_kind(r: &Raster, st: &RasterStyle) -> &'static str {
    let has_classes = r.classes.is_some();
    match st.legend_type.as_str() {
        "discrete" if has_classes => "discrete",
        "continuous" if !r.colour => "continuous",
        _ if has_classes => "discrete",
        _ if !r.colour => "continuous",
        _ => "",
    }
}

/// The raster's guide in the key: a colour bar for continuous values, or one square per value
/// (or per colour of a classed colour picture).
pub fn legend_guide(l: &RasterLayer) -> Option<crate::vector::LegendGuide> {
    let r = &l.data;
    let st = &l.style;
    let auto_title = r.name.rsplit_once('.').map(|(a, _)| a.to_string()).unwrap_or_else(|| r.name.clone());
    let title = if st.legend_title.is_empty() { auto_title.clone() } else { st.legend_title.clone() };
    let label_for = |auto: String| st.legend_labels.iter().find(|(k, _)| *k == auto).map(|(_, v)| v.clone()).unwrap_or(auto);
    match legend_kind(r, st) {
        "discrete" => {
            let classes = r.classes.as_ref()?;
            let items = classes
                .iter()
                .map(|c| {
                    let (fill, auto) = if r.colour {
                        let lin = colour_of(r, st, *c);
                        (hex_of(lin), hex_of(lin))
                    } else {
                        (hex_of(value_colour(r, st, c[0])), num_label(c[0]))
                    };
                    crate::vector::LegendItem::area(fill, label_for(auto.clone()), auto)
                })
                .collect();
            Some(crate::vector::LegendGuide { title, auto_title, items, bar: None })
        }
        "continuous" => {
            let pal = crate::shade::height_palette(&st.palette);
            let span = (st.max - st.min).abs().max(1e-12);
            // the value at each place along the bar, for placing round numbers on it
            let (v0, v1) = match (st.color_stretch.as_str(), r.stats.first()) {
                ("none", _) | (_, None) => (st.min, st.max),
                ("equalize", Some(bs)) => (bs.min, bs.max),
                (_, Some(bs)) => stretch_range(st, bs, r.full_scale).unwrap_or((bs.min, bs.max)),
            };
            let place = |v: f32| match (st.color_stretch.as_str(), r.stats.first()) {
                ("equalize", Some(bs)) => bs.rank(v),
                _ => value_place(r, st, v, span),
            };
            let colors: Vec<[f32; 3]> = (0..64).map(|i| adjust_lin(st, palette_at(&pal, gamma(i as f32 / 63.0, st.gamma)))).collect();
            let ticks = crate::vector::nice_ticks(v0.min(v1), v0.max(v1)).into_iter().map(|v| (place(v), label_for(num_label(v)), num_label(v))).collect();
            Some(crate::vector::LegendGuide { title, auto_title, items: Vec::new(), bar: Some(crate::vector::ColorBar { colors, ticks }) })
        }
        _ => None,
    }
}

/// A value's place (0..1) after the chosen stretch.
pub fn stretch(st: &RasterStyle, bs: &BandStats, v: f32) -> f32 {
    let (lo, hi) = match st.color_stretch.as_str() {
        "minmax" => (bs.min, bs.max),
        "percent" => (bs.quantile(st.stretch_low.min(st.stretch_high) / 100.0), bs.quantile(st.stretch_high.max(st.stretch_low) / 100.0)),
        "stddev" => (bs.mean - st.stddev_n * bs.sd, bs.mean + st.stddev_n * bs.sd),
        "equalize" => return bs.rank(v).clamp(0.0, 1.0),
        _ => (bs.min, bs.max),
    };
    ((v - lo) / (hi - lo).max(1e-9)).clamp(0.0, 1.0)
}

/// Brightness curve: gamma above 1 lifts the middle tones.
pub fn gamma(t: f32, g: f32) -> f32 {
    if (g - 1.0).abs() < 1e-4 {
        t
    } else {
        t.clamp(0.0, 1.0).powf(1.0 / g.max(0.05))
    }
}

/// The lowest and highest values the stretch maps to dark and bright (for the preview).
pub fn stretch_range(st: &RasterStyle, bs: &BandStats, full: f32) -> Option<(f32, f32)> {
    Some(match st.color_stretch.as_str() {
        "minmax" => (bs.min, bs.max),
        "percent" => (bs.quantile(st.stretch_low.min(st.stretch_high) / 100.0), bs.quantile(st.stretch_high.max(st.stretch_low) / 100.0)),
        "stddev" => (bs.mean - st.stddev_n * bs.sd, bs.mean + st.stddev_n * bs.sd),
        "none" => (0.0, full),
        _ => return None,
    })
}

pub const STRETCHES: &[(&str, &str)] = &[
    ("none", "None (as stored)"),
    ("minmax", "Lowest to highest"),
    ("percent", "Percent clip"),
    ("stddev", "Standard deviations"),
    ("equalize", "Histogram equalise"),
];

/// The code arguments for the stretch settings.
fn stretch_args(s: &RasterStyle) -> String {
    let n = |v: f32| {
        let r = (v * 1000.0).round() / 1000.0;
        if r == r.trunc() {
            format!("{}", r as i64)
        } else {
            format!("{r}")
        }
    };
    let mut a = format!(", color_stretch = \"{}\"", s.color_stretch);
    match s.color_stretch.as_str() {
        "percent" => a += &format!(", stretch_percent = c({}, {})", n(s.stretch_low), n(s.stretch_high)),
        "stddev" => a += &format!(", stddev = {}", n(s.stddev_n)),
        _ => {}
    }
    if (s.gamma - 1.0).abs() > 1e-4 {
        a += &format!(", gamma = {}", n(s.gamma));
    }
    if s.brightness != 0.0 {
        a += &format!(", brightness = {}", n(s.brightness));
    }
    if s.contrast != 1.0 {
        a += &format!(", contrast = {}", n(s.contrast));
    }
    a
}

/// The code arguments for the sharpening (none when it is off).
fn sharpen_args(s: &RasterStyle) -> String {
    let n = |v: f32| format!("{}", (v * 1000.0).round() / 1000.0);
    if s.sharpen <= 0.0 {
        return String::new();
    }
    let mut a = format!(", sharpen = {}", n(s.sharpen));
    if s.sharpen_radius != 1.0 {
        a += &format!(", sharpen_radius = {}", n(s.sharpen_radius));
    }
    a
}

/// The code line that puts the raster, with its settings, in the panel's Surface colour section.
pub fn to_code_layer(l: &RasterLayer) -> String {
    let s = &l.style;
    let n = |v: f32| {
        let r = (v * 1000.0).round() / 1000.0;
        if r == r.trunc() {
            format!("{}", r as i64)
        } else {
            format!("{r}")
        }
    };
    let b = |v: bool| if v { "TRUE" } else { "FALSE" };
    let mut a = format!("\"{}\", blend_mode = \"{}\", alphalayer = {}", l.data.path, s.mode, n(s.opacity));
    if !l.data.colour {
        a += &format!(", palette = \"{}\", range = c({}, {})", s.palette, n(s.min), n(s.max));
    }
    a += &stretch_args(s);
    a += &sharpen_args(s);
    a += &format!(", before_shadows = {}, stretch = {}, smooth = {}", b(s.before_shadows), b(s.stretch), b(s.smooth));
    if !s.show {
        a += ", show = FALSE";
    }
    if s.legend {
        let q = |t: &str| format!("\"{}\"", t.replace('"', "'"));
        a += &format!(",\n    legend = TRUE, legend_type = {}, legend_title = {}", q(&s.legend_type), q(&s.legend_title));
        if !s.legend_labels.is_empty() {
            let k: Vec<String> = s.legend_labels.iter().map(|(k, _)| q(k)).collect();
            let v: Vec<String> = s.legend_labels.iter().map(|(_, v)| q(v)).collect();
            a += &format!(", legend_keys = c({}), legend_labels = c({})", k.join(", "), v.join(", "));
        }
    }
    format!("add_raster_layer({a})")
}

/// The script line that blends a raster in.
pub fn to_code(l: &RasterLayer) -> String {
    let s = &l.style;
    let n = |v: f32| {
        let r = (v * 1000.0).round() / 1000.0;
        if r == r.trunc() {
            format!("{}", r as i64)
        } else {
            format!("{r}")
        }
    };
    let mut a = format!("\"{}\", heightmap = hm", l.data.path);
    if !l.data.colour {
        a += &format!(", palette = \"{}\", range = c({}, {})", s.palette, n(s.min), n(s.max));
    }
    if s.stretch {
        a += ", stretch = TRUE";
    }
    if !s.smooth {
        a += ", smooth = FALSE";
    }
    if s.color_stretch != "none" || (s.gamma - 1.0).abs() > 1e-4 || s.brightness != 0.0 || s.contrast != 1.0 {
        a += &stretch_args(s);
    }
    a += &sharpen_args(s);
    format!("add_overlay(generate_raster_overlay({a}), alphalayer = {}, blend_mode = \"{}\")", n(s.opacity), s.mode)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn picture(w: usize, h: usize, px: impl Fn(usize, usize) -> [f32; 4]) -> (Raster, Img) {
        let mut img = Img::new(w, h, [0.0; 4]);
        for y in 0..h {
            for x in 0..w {
                let c = px(x, y);
                img.set(x, y, [srgb_to_linear(c[0]), srgb_to_linear(c[1]), srgb_to_linear(c[2]), c[3]]);
            }
        }
        let r = Raster {
            name: String::new(), path: String::new(), w, h, bands: vec![], colour: true, geo: None, min: 0.0, max: 1.0, info: String::new(), full_scale: 255.0,
            band_min: vec![], band_max: vec![], band_lo: vec![], band_hi: vec![], stats: vec![], classes: None,
        };
        (r, img)
    }
    fn shown(i: &Img, x: usize, y: usize) -> [f32; 3] {
        let p = i.get(x, y);
        [linear_to_srgb(p[0]), linear_to_srgb(p[1]), linear_to_srgb(p[2])]
    }

    #[test]
    fn sharpening_steepens_edges_without_halos_or_colour_shifts() {
        // a soft edge between two greens, and a hole with no picture
        let (r, img) = picture(40, 20, |x, y| {
            let t = ((x as f32 - 17.0) / 6.0).clamp(0.0, 1.0);
            [0.2 + 0.2 * t, 0.4 + 0.2 * t, 0.1 + 0.2 * t, if x < 4 && y < 4 { 0.0 } else { 1.0 }]
        });
        let mut st = RasterStyle::for_raster(&r);
        let pl = Placement::default();
        assert_eq!(sharpen(&img, &r, &st, &pl).data, img.data, "off leaves the picture alone");
        st.sharpen = 1.0;
        let s = sharpen(&img, &r, &st, &pl);
        let slope = |i: &Img| (1..40).map(|x| shown(i, x, 10)[1] - shown(i, x - 1, 10)[1]).fold(0.0, f32::max);
        assert!(slope(&s) > slope(&img) * 1.1, "{} {}", slope(&s), slope(&img));
        for x in 0..40 {
            let (a, b) = (shown(&img, x, 10), shown(&s, x, 10));
            // red, green and blue move together, and hardly past the two sides of the edge
            assert!(((b[0] - a[0]) - (b[1] - a[1])).abs() < 2e-3 && ((b[2] - a[2]) - (b[1] - a[1])).abs() < 2e-3);
            assert!(b[1] > 0.4 - 0.03 && b[1] < 0.6 + 0.03, "{x} {b:?}");
        }
        // flat ground stays as it is, beside the hole and at the map's edge too
        for (x, y) in [(4, 0), (4, 3), (0, 4), (0, 19), (39, 0)] {
            assert!((shown(&s, x, y)[1] - shown(&img, x, y)[1]).abs() < 2e-3, "{x} {y}");
        }
        assert_eq!(s.get(1, 1)[3], 0.0);
        // above 1 each step shows
        let steps: Vec<f32> = [1.0, 2.0, 3.0, SHARPEN_MAX].iter().map(|a| slope(&sharpen(&img, &r, &RasterStyle { sharpen: *a, ..st.clone() }, &pl))).collect();
        assert!(steps.windows(2).all(|w| w[1] > w[0] * 1.1), "{steps:?}");
    }

    #[test]
    fn projects_keep_the_sharpening() {
        let (r, _) = picture(8, 8, |_, _| [0.5, 0.5, 0.5, 1.0]);
        let mut l = RasterLayer { style: RasterStyle::for_raster(&r), data: Arc::new(r) };
        assert!(!to_code_layer(&l).contains("sharpen") && !to_code(&l).contains("sharpen"));
        (l.style.sharpen, l.style.sharpen_radius) = (0.45, 2.5);
        for code in [to_code_layer(&l), to_code(&l)] {
            assert!(code.contains(", sharpen = 0.45, sharpen_radius = 2.5"), "{code}");
        }
    }

    #[test]
    fn only_pictures_are_sharpened() {
        let (mut r, img) = picture(8, 8, |x, _| [x as f32 / 8.0, 0.5, 0.5, 1.0]);
        let st = RasterStyle { sharpen: 1.0, ..RasterStyle::for_raster(&r) };
        assert_ne!(sharpen(&img, &r, &st, &Placement::default()).data, img.data);
        r.classes = Some(vec![[0.0; 3]]);
        assert_eq!(sharpen(&img, &r, &st, &Placement::default()).data, img.data);
    }

    #[test]
    fn coarse_pictures_are_sharpened_over_more_cells() {
        let (mut r, _) = picture(10, 10, |_, _| [0.5, 0.5, 0.5, 1.0]);
        let st = RasterStyle::for_raster(&r);
        assert_eq!(cells_per_pixel(&r, &st, 40, 40, &Placement::default()), 4.0);
        assert_eq!(cells_per_pixel(&r, &st, 5, 5, &Placement::default()), 1.0);
        let at = |d: f64, n: usize| GeoRef { x0: 5e5, y0: 6e6, dx: d, dy: d, w: n, h: n, crs: Crs::Utm { zone: 30, north: true } };
        r.geo = Some(at(10.0, 300));
        // 30 m cells, then made ten times finer: 3 m cells under 10 m pixels
        let pl = Placement { geo: Some(at(30.0, 100)), grid: (100, 100), swap: false, flip: false };
        assert_eq!(cells_per_pixel(&r, &st, 100, 100, &pl), 1.0);
        assert!((cells_per_pixel(&r, &st, 1000, 1000, &pl) - 10.0 / 3.0).abs() < 1e-3);
    }

    #[test]
    fn blend_formulas() {
        assert!((comp("multiply", 0.5, 0.5) - 0.25).abs() < 1e-6);
        assert!((comp("screen", 0.5, 0.5) - 0.75).abs() < 1e-6);
        assert!((comp("overlay", 0.25, 0.5) - 0.25).abs() < 1e-6);
        assert!((comp("grain_merge", 0.5, 0.5) - 0.5).abs() < 1e-6);
        assert_eq!(comp("normal", 0.2, 0.7), 0.7);
    }
}
