//! Vector layers: points, lines and polygons read from GeoJSON, shapefiles, KML and GPX, lined
//! up with the elevation data and drawn onto the map like rayshader's generate_point_overlay,
//! generate_line_overlay, generate_polygon_overlay and generate_label_overlay.

use crate::grid::{lin3, parse_color, Img};
use std::path::Path;
use std::sync::Arc;

// ------------------------------------------------------------------ coordinate systems

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Crs {
    /// longitude / latitude in degrees
    Geographic,
    Utm { zone: u8, north: bool },
    WebMercator,
    Unknown,
    /// points made on elevation data with no map position: columns east and rows north (negative
    /// down the map) of the grid itself
    Cells,
}

impl Crs {
    pub fn from_epsg(code: u32) -> Crs {
        match code {
            4326 | 4269 | 4258 | 4283 | 4617 | 4152 | 4167 | 4230 | 4267 | 4322 | 4612 | 4979 | 4019 | 4047 => Crs::Geographic,
            32601..=32660 => Crs::Utm { zone: (code - 32600) as u8, north: true },
            32701..=32760 => Crs::Utm { zone: (code - 32700) as u8, north: false },
            26901..=26923 => Crs::Utm { zone: (code - 26900) as u8, north: true },
            26701..=26722 => Crs::Utm { zone: (code - 26700) as u8, north: true },
            25801..=25860 => Crs::Utm { zone: (code - 25800) as u8, north: true },
            28348..=28358 => Crs::Utm { zone: (code - 28300) as u8, north: false },
            3857 | 900913 | 3785 | 102100 | 102113 => Crs::WebMercator,
            _ => Crs::Unknown,
        }
    }

    /// From a .prj file or other WKT text.
    pub fn from_wkt(w: &str) -> Crs {
        let u = w.to_ascii_uppercase();
        // the outermost AUTHORITY comes last in WKT1
        for (pat, skip) in [("AUTHORITY[\"EPSG\",\"", 18usize), ("ID[\"EPSG\",", 10usize)] {
            if let Some(i) = u.rfind(pat) {
                let digits: String = u[i + skip..].chars().take_while(|c| c.is_ascii_digit()).collect();
                if let Ok(c) = digits.parse::<u32>() {
                    let crs = Crs::from_epsg(c);
                    if crs != Crs::Unknown {
                        return crs;
                    }
                }
            }
        }
        if u.contains("MERCATOR_AUXILIARY_SPHERE") || u.contains("PSEUDO-MERCATOR") || u.contains("PSEUDO_MERCATOR") || u.contains("POPULAR VISUALISATION") {
            return Crs::WebMercator;
        }
        let projected = u.contains("PROJCS[") || u.contains("PROJCRS[");
        if projected {
            if let Some(i) = u.find("UTM") {
                let rest = &u[i..];
                if let Some(z) = rest.find("ZONE") {
                    let after: String = rest[z + 4..].chars().skip_while(|c| !c.is_ascii_digit()).collect();
                    let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
                    let letter = after.chars().nth(digits.len()).unwrap_or(' ');
                    if let Ok(zone) = digits.parse::<u8>() {
                        if (1..=60).contains(&zone) {
                            let north = if letter == 'S' {
                                false
                            } else if letter == 'N' {
                                true
                            } else {
                                !(u.contains("SOUTH") || u.contains("10000000"))
                            };
                            return Crs::Utm { zone, north };
                        }
                    }
                }
            }
            return Crs::Unknown;
        }
        if u.contains("GEOGCS[") || u.contains("GEOGCRS[") || u.contains("GEODCRS[") {
            return Crs::Geographic;
        }
        Crs::Unknown
    }

    pub fn name(&self) -> String {
        match self {
            Crs::Geographic => "longitude/latitude".into(),
            Crs::Utm { zone, north } => format!("UTM zone {zone}{}", if *north { "N" } else { "S" }),
            Crs::WebMercator => "Web Mercator".into(),
            Crs::Unknown => "unknown coordinate system".into(),
            Crs::Cells => "the elevation grid's own cells".into(),
        }
    }
}

const WGS_A: f64 = 6378137.0;
const WGS_F: f64 = 1.0 / 298.257223563;

pub(crate) fn utm_forward(lon: f64, lat: f64, zone: u8, north: bool) -> [f64; 2] {
    let k0 = 0.9996;
    let e2 = WGS_F * (2.0 - WGS_F);
    let ep2 = e2 / (1.0 - e2);
    let lon0 = ((zone as f64 - 1.0) * 6.0 - 180.0 + 3.0).to_radians();
    let phi = lat.to_radians();
    let lam = lon.to_radians();
    let (s, c) = phi.sin_cos();
    let n = WGS_A / (1.0 - e2 * s * s).sqrt();
    let t = (s / c).powi(2);
    let cc = ep2 * c * c;
    let a = c * (lam - lon0);
    let m = WGS_A
        * ((1.0 - e2 / 4.0 - 3.0 * e2 * e2 / 64.0 - 5.0 * e2.powi(3) / 256.0) * phi
            - (3.0 * e2 / 8.0 + 3.0 * e2 * e2 / 32.0 + 45.0 * e2.powi(3) / 1024.0) * (2.0 * phi).sin()
            + (15.0 * e2 * e2 / 256.0 + 45.0 * e2.powi(3) / 1024.0) * (4.0 * phi).sin()
            - (35.0 * e2.powi(3) / 3072.0) * (6.0 * phi).sin());
    let x = k0 * n * (a + (1.0 - t + cc) * a.powi(3) / 6.0 + (5.0 - 18.0 * t + t * t + 72.0 * cc - 58.0 * ep2) * a.powi(5) / 120.0) + 500000.0;
    let mut y = k0
        * (m + n * (s / c) * (a * a / 2.0 + (5.0 - t + 9.0 * cc + 4.0 * cc * cc) * a.powi(4) / 24.0 + (61.0 - 58.0 * t + t * t + 600.0 * cc - 330.0 * ep2) * a.powi(6) / 720.0));
    if !north {
        y += 10_000_000.0;
    }
    [x, y]
}

pub(crate) fn utm_inverse(x: f64, y: f64, zone: u8, north: bool) -> [f64; 2] {
    let k0 = 0.9996;
    let e2 = WGS_F * (2.0 - WGS_F);
    let ep2 = e2 / (1.0 - e2);
    let lon0 = ((zone as f64 - 1.0) * 6.0 - 180.0 + 3.0).to_radians();
    let x = x - 500000.0;
    let y = if north { y } else { y - 10_000_000.0 };
    let m = y / k0;
    let mu = m / (WGS_A * (1.0 - e2 / 4.0 - 3.0 * e2 * e2 / 64.0 - 5.0 * e2.powi(3) / 256.0));
    let e1 = (1.0 - (1.0 - e2).sqrt()) / (1.0 + (1.0 - e2).sqrt());
    let phi1 = mu
        + (3.0 * e1 / 2.0 - 27.0 * e1.powi(3) / 32.0) * (2.0 * mu).sin()
        + (21.0 * e1 * e1 / 16.0 - 55.0 * e1.powi(4) / 32.0) * (4.0 * mu).sin()
        + (151.0 * e1.powi(3) / 96.0) * (6.0 * mu).sin()
        + (1097.0 * e1.powi(4) / 512.0) * (8.0 * mu).sin();
    let (s1, c1) = phi1.sin_cos();
    let n1 = WGS_A / (1.0 - e2 * s1 * s1).sqrt();
    let t1 = (s1 / c1).powi(2);
    let cc1 = ep2 * c1 * c1;
    let r1 = WGS_A * (1.0 - e2) / (1.0 - e2 * s1 * s1).powf(1.5);
    let d = x / (n1 * k0);
    let lat = phi1
        - (n1 * (s1 / c1) / r1)
            * (d * d / 2.0 - (5.0 + 3.0 * t1 + 10.0 * cc1 - 4.0 * cc1 * cc1 - 9.0 * ep2) * d.powi(4) / 24.0
                + (61.0 + 90.0 * t1 + 298.0 * cc1 + 45.0 * t1 * t1 - 252.0 * ep2 - 3.0 * cc1 * cc1) * d.powi(6) / 720.0);
    let lon = lon0 + (d - (1.0 + 2.0 * t1 + cc1) * d.powi(3) / 6.0 + (5.0 - 2.0 * cc1 + 28.0 * t1 - 3.0 * cc1 * cc1 + 8.0 * ep2 + 24.0 * t1 * t1) * d.powi(5) / 120.0) / c1;
    [lon.to_degrees(), lat.to_degrees()]
}

fn to_lonlat(p: [f64; 2], from: Crs) -> [f64; 2] {
    match from {
        Crs::Geographic | Crs::Unknown | Crs::Cells => p,
        Crs::Utm { zone, north } => utm_inverse(p[0], p[1], zone, north),
        Crs::WebMercator => [(p[0] / WGS_A).to_degrees(), (2.0 * (p[1] / WGS_A).exp().atan() - std::f64::consts::FRAC_PI_2).to_degrees()],
    }
}

fn from_lonlat(p: [f64; 2], to: Crs) -> [f64; 2] {
    match to {
        Crs::Geographic | Crs::Unknown | Crs::Cells => p,
        Crs::Utm { zone, north } => utm_forward(p[0], p[1], zone, north),
        Crs::WebMercator => {
            let lat = p[1].clamp(-85.05, 85.05).to_radians();
            [WGS_A * p[0].to_radians(), WGS_A * (std::f64::consts::FRAC_PI_4 + lat / 2.0).tan().ln()]
        }
    }
}

/// Move a point from one coordinate system to another (unchanged when either is unknown).
pub fn reproject(p: [f64; 2], from: Crs, to: Crs) -> [f64; 2] {
    if from == to || from == Crs::Unknown || to == Crs::Unknown {
        return p;
    }
    from_lonlat(to_lonlat(p, from), to)
}

/// Where the elevation grid sits on the earth: the outer top-left corner, the cell size and the
/// grid's size as read from the file.
#[derive(Clone, Debug, PartialEq)]
pub struct GeoRef {
    pub x0: f64,
    pub y0: f64,
    /// map units per column (east)
    pub dx: f64,
    /// map units per row (south; positive)
    pub dy: f64,
    pub w: usize,
    pub h: usize,
    pub crs: Crs,
}

impl GeoRef {
    pub fn describe(&self) -> String {
        format!("{}, top-left corner ({:.5}, {:.5}), cell {:.6} x {:.6}", self.crs.name(), self.x0, self.y0, self.dx, self.dy)
    }
    /// Coordinates that look like degrees (for a grid with no stated system).
    fn looks_geographic(&self) -> bool {
        let x1 = self.x0 + self.dx * self.w as f64;
        let y1 = self.y0 - self.dy * self.h as f64;
        self.x0 >= -181.0 && x1 <= 361.0 && self.y0 <= 91.0 && y1 >= -91.0
    }
}

// ------------------------------------------------------------------ features

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Point,
    Line,
    Polygon,
}

#[derive(Clone, Debug)]
pub struct Feature {
    pub kind: Kind,
    /// points: one point per part; lines: one line per part; polygons: rings (filled even-odd)
    pub parts: Vec<Vec<[f64; 2]>>,
    pub attrs: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct VectorData {
    pub name: String,
    pub path: String,
    pub fields: Vec<String>,
    pub features: Vec<Feature>,
    pub crs: Crs,
}

impl VectorData {
    pub fn counts(&self) -> (usize, usize, usize) {
        let mut c = (0, 0, 0);
        for f in &self.features {
            match f.kind {
                Kind::Point => c.0 += 1,
                Kind::Line => c.1 += 1,
                Kind::Polygon => c.2 += 1,
            }
        }
        c
    }
    pub fn field_index(&self, name: &str) -> Option<usize> {
        self.fields.iter().position(|f| f == name)
    }
    /// The distinct values of a field, in order of first appearance.
    pub fn unique_values(&self, field: &str) -> Vec<String> {
        let Some(i) = self.field_index(field) else { return Vec::new() };
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for f in &self.features {
            let v = f.attrs.get(i).cloned().unwrap_or_default();
            if seen.insert(v.clone()) {
                out.push(v);
            }
        }
        out
    }
    fn bbox(&self) -> Option<[f64; 4]> {
        let mut b = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
        for f in &self.features {
            for part in &f.parts {
                for p in part {
                    if p[0].is_finite() && p[1].is_finite() {
                        b[0] = b[0].min(p[0]);
                        b[1] = b[1].min(p[1]);
                        b[2] = b[2].max(p[0]);
                        b[3] = b[3].max(p[1]);
                    }
                }
            }
        }
        if b[0].is_finite() {
            Some(b)
        } else {
            None
        }
    }
}

pub const VECTOR_EXTENSIONS: &[&str] = &["geojson", "json", "shp", "kml", "gpx"];
/// Files that belong to a shapefile and are read along with its .shp.
pub const SHAPEFILE_PARTS: &[&str] = &["dbf", "shx", "prj", "cpg", "sbn", "sbx", "qix", "xml"];

/// A file's full path with forward slashes, so saved projects find it from anywhere.
pub fn full_path(p: &Path) -> String {
    let abs = crate::vfs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let s = abs.display().to_string();
    let s = s.strip_prefix(r"\\?\").unwrap_or(&s).to_string();
    s.replace('\\', "/")
}

pub fn is_vector_file(p: &Path) -> bool {
    let ext = p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    VECTOR_EXTENSIONS.contains(&ext.as_str())
}

pub fn is_shapefile_part(p: &Path) -> bool {
    let ext = p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    SHAPEFILE_PARTS.contains(&ext.as_str())
}

pub fn load(path: &Path) -> Result<VectorData, String> {
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let mut d = match ext.as_str() {
        "geojson" | "json" => load_geojson(path)?,
        "shp" => load_shapefile(path)?,
        "kml" => load_kml(path)?,
        "gpx" => load_gpx(path)?,
        _ => return Err(format!("'.{ext}' is not a vector file SODcomplex reads (GeoJSON, shapefile .shp, KML or GPX).")),
    };
    d.name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    d.path = full_path(path);
    // an empty GeoJSON collection is fine (a point layer just made, with nothing added yet)
    if d.features.is_empty() && !matches!(ext.as_str(), "geojson" | "json") {
        return Err("The file has no points, lines or polygons in it.".into());
    }
    // a file that claims degrees but holds big numbers is really in some projected system
    if d.crs == Crs::Geographic {
        if let Some(b) = d.bbox() {
            if b[0] < -361.0 || b[2] > 361.0 || b[1] < -91.0 || b[3] > 91.0 {
                d.crs = Crs::Unknown;
            }
        }
    }
    Ok(d)
}

fn num_text(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        let s = format!("{:.6}", v);
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

// ------------------------------------------------------------------ GeoJSON

#[derive(Debug, Clone)]
enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    fn get(&self, k: &str) -> Option<&Json> {
        match self {
            Json::Obj(v) => v.iter().find(|(n, _)| n == k).map(|(_, j)| j),
            _ => None,
        }
    }
    fn str(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s),
            _ => None,
        }
    }
    fn arr(&self) -> &[Json] {
        match self {
            Json::Arr(v) => v,
            _ => &[],
        }
    }
    fn text(&self) -> String {
        match self {
            Json::Null => String::new(),
            Json::Bool(b) => {
                if *b {
                    "TRUE".into()
                } else {
                    "FALSE".into()
                }
            }
            Json::Num(n) => num_text(*n),
            Json::Str(s) => s.clone(),
            Json::Arr(_) | Json::Obj(_) => String::new(),
        }
    }
}

struct JsonParser<'a> {
    s: &'a [u8],
    i: usize,
}

impl<'a> JsonParser<'a> {
    fn ws(&mut self) {
        while self.i < self.s.len() && (self.s[self.i] as char).is_ascii_whitespace() {
            self.i += 1;
        }
    }
    fn err(&self, m: &str) -> String {
        format!("Not valid JSON near byte {}: {m}", self.i)
    }
    fn value(&mut self, depth: usize) -> Result<Json, String> {
        if depth > 200 {
            return Err(self.err("nested too deeply"));
        }
        self.ws();
        let Some(&c) = self.s.get(self.i) else { return Err(self.err("unexpected end")) };
        match c {
            b'{' => {
                self.i += 1;
                let mut v = Vec::new();
                self.ws();
                if self.s.get(self.i) == Some(&b'}') {
                    self.i += 1;
                    return Ok(Json::Obj(v));
                }
                loop {
                    self.ws();
                    let k = self.string()?;
                    self.ws();
                    if self.s.get(self.i) != Some(&b':') {
                        return Err(self.err("expected ':'"));
                    }
                    self.i += 1;
                    let val = self.value(depth + 1)?;
                    v.push((k, val));
                    self.ws();
                    match self.s.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b'}') => {
                            self.i += 1;
                            return Ok(Json::Obj(v));
                        }
                        _ => return Err(self.err("expected ',' or '}'")),
                    }
                }
            }
            b'[' => {
                self.i += 1;
                let mut v = Vec::new();
                self.ws();
                if self.s.get(self.i) == Some(&b']') {
                    self.i += 1;
                    return Ok(Json::Arr(v));
                }
                loop {
                    v.push(self.value(depth + 1)?);
                    self.ws();
                    match self.s.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b']') => {
                            self.i += 1;
                            return Ok(Json::Arr(v));
                        }
                        _ => return Err(self.err("expected ',' or ']'")),
                    }
                }
            }
            b'"' => Ok(Json::Str(self.string()?)),
            b't' if self.s[self.i..].starts_with(b"true") => {
                self.i += 4;
                Ok(Json::Bool(true))
            }
            b'f' if self.s[self.i..].starts_with(b"false") => {
                self.i += 5;
                Ok(Json::Bool(false))
            }
            b'n' if self.s[self.i..].starts_with(b"null") => {
                self.i += 4;
                Ok(Json::Null)
            }
            b'N' if self.s[self.i..].starts_with(b"NaN") => {
                self.i += 3;
                Ok(Json::Null)
            }
            _ => {
                let st = self.i;
                while self.i < self.s.len() && matches!(self.s[self.i], b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9') {
                    self.i += 1;
                }
                let t = std::str::from_utf8(&self.s[st..self.i]).unwrap_or("");
                t.parse::<f64>().map(Json::Num).map_err(|_| self.err("unexpected character"))
            }
        }
    }
    fn string(&mut self) -> Result<String, String> {
        if self.s.get(self.i) != Some(&b'"') {
            return Err(self.err("expected a string"));
        }
        self.i += 1;
        let mut out: Vec<u8> = Vec::new();
        loop {
            let Some(&c) = self.s.get(self.i) else { return Err(self.err("unfinished string")) };
            self.i += 1;
            match c {
                b'"' => break,
                b'\\' => {
                    let Some(&e) = self.s.get(self.i) else { return Err(self.err("unfinished string")) };
                    self.i += 1;
                    match e {
                        b'n' => out.push(b'\n'),
                        b't' => out.push(b'\t'),
                        b'r' => out.push(b'\r'),
                        b'b' | b'f' => {}
                        b'u' => {
                            let mut cp = self.hex4()?;
                            if (0xD800..0xDC00).contains(&cp) && self.s.get(self.i) == Some(&b'\\') && self.s.get(self.i + 1) == Some(&b'u') {
                                self.i += 2;
                                let lo = self.hex4()?;
                                cp = 0x10000 + ((cp - 0xD800) << 10) + (lo.wrapping_sub(0xDC00) & 0x3FF);
                            }
                            let ch = char::from_u32(cp).unwrap_or('\u{fffd}');
                            let mut buf = [0u8; 4];
                            out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                        }
                        other => out.push(other),
                    }
                }
                _ => out.push(c),
            }
        }
        Ok(String::from_utf8_lossy(&out).into_owned())
    }
    fn hex4(&mut self) -> Result<u32, String> {
        let h = self.s.get(self.i..self.i + 4).ok_or_else(|| self.err("bad \\u escape"))?;
        self.i += 4;
        u32::from_str_radix(std::str::from_utf8(h).unwrap_or("x"), 16).map_err(|_| self.err("bad \\u escape"))
    }
}

fn parse_json(text: &str) -> Result<Json, String> {
    let text = text.trim_start_matches('\u{feff}');
    let mut p = JsonParser { s: text.as_bytes(), i: 0 };
    p.value(0)
}

fn json_point(j: &Json) -> Option<[f64; 2]> {
    let a = j.arr();
    match (a.first(), a.get(1)) {
        (Some(Json::Num(x)), Some(Json::Num(y))) => Some([*x, *y]),
        _ => None,
    }
}

fn json_line(j: &Json) -> Vec<[f64; 2]> {
    j.arr().iter().filter_map(json_point).collect()
}

type Geoms = Vec<(Kind, Vec<Vec<[f64; 2]>>)>;

/// Geometry → (kind, parts) pieces.
fn json_geometry(g: &Json, out: &mut Geoms) {
    let c = g.get("coordinates").unwrap_or(&Json::Null);
    match g.get("type").and_then(|t| t.str()).unwrap_or("") {
        "Point" => {
            if let Some(p) = json_point(c) {
                out.push((Kind::Point, vec![vec![p]]));
            }
        }
        "MultiPoint" => {
            let parts: Vec<Vec<[f64; 2]>> = c.arr().iter().filter_map(json_point).map(|p| vec![p]).collect();
            if !parts.is_empty() {
                out.push((Kind::Point, parts));
            }
        }
        "LineString" => out.push((Kind::Line, vec![json_line(c)])),
        "MultiLineString" => out.push((Kind::Line, c.arr().iter().map(json_line).collect())),
        "Polygon" => out.push((Kind::Polygon, c.arr().iter().map(json_line).collect())),
        "MultiPolygon" => out.push((Kind::Polygon, c.arr().iter().flat_map(|poly| poly.arr().iter().map(json_line)).collect())),
        "GeometryCollection" => {
            for g2 in g.get("geometries").map(|x| x.arr()).unwrap_or(&[]) {
                json_geometry(g2, out);
            }
        }
        _ => {}
    }
}

fn assemble(fields: &[String], raw: Vec<(Geoms, Vec<(String, String)>)>) -> Vec<Feature> {
    let mut features = Vec::new();
    for (geoms, props) in raw {
        let attrs: Vec<String> = fields.iter().map(|f| props.iter().find(|(k, _)| k == f).map(|(_, v)| v.clone()).unwrap_or_default()).collect();
        for (kind, parts) in geoms {
            let parts: Vec<Vec<[f64; 2]>> = parts.into_iter().filter(|p| !p.is_empty()).collect();
            if !parts.is_empty() {
                features.push(Feature { kind, parts, attrs: attrs.clone() });
            }
        }
    }
    features
}

fn load_geojson(path: &Path) -> Result<VectorData, String> {
    let text = crate::vfs::read_to_string(path).map_err(|e| e.to_string())?;
    let root = parse_json(&text)?;
    let mut crs = Crs::Geographic;
    if let Some(name) = root.get("crs").and_then(|c| c.get("properties")).and_then(|p| p.get("name")).and_then(|n| n.str()) {
        if name.to_ascii_uppercase().contains("CRS84") {
            crs = Crs::Geographic;
        } else if name.to_ascii_uppercase().contains("MAP-CELLS") {
            crs = Crs::Cells;
        } else {
            let digits: String = name.rsplit(|c: char| !c.is_ascii_digit()).find(|s| !s.is_empty()).unwrap_or("").to_string();
            crs = digits.parse::<u32>().map(Crs::from_epsg).unwrap_or(Crs::Unknown);
        }
    }
    let feats: Vec<&Json> = match root.get("type").and_then(|t| t.str()).unwrap_or("") {
        "FeatureCollection" => root.get("features").map(|f| f.arr().iter().collect()).unwrap_or_default(),
        "Feature" => vec![&root],
        _ => Vec::new(),
    };
    let mut fields: Vec<String> = Vec::new();
    let mut raw: Vec<(Geoms, Vec<(String, String)>)> = Vec::new();
    if feats.is_empty() {
        // a bare geometry
        let mut g = Vec::new();
        json_geometry(&root, &mut g);
        raw.push((g, Vec::new()));
    }
    for f in feats {
        let mut g = Vec::new();
        if let Some(geom) = f.get("geometry") {
            json_geometry(geom, &mut g);
        }
        let mut props = Vec::new();
        if let Some(Json::Obj(p)) = f.get("properties") {
            for (k, v) in p {
                if !fields.contains(k) {
                    fields.push(k.clone());
                }
                props.push((k.clone(), v.text()));
            }
        }
        raw.push((g, props));
    }
    let features = assemble(&fields, raw);
    Ok(VectorData { name: String::new(), path: String::new(), fields, features, crs })
}

// ------------------------------------------------------------------ shapefile

fn le_i32(b: &[u8], o: usize) -> Option<i32> {
    b.get(o..o + 4).map(|s| i32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}
fn be_i32(b: &[u8], o: usize) -> Option<i32> {
    b.get(o..o + 4).map(|s| i32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}
fn le_f64(b: &[u8], o: usize) -> Option<f64> {
    b.get(o..o + 8).map(|s| f64::from_le_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]]))
}

fn sibling(path: &Path, ext: &str) -> Option<std::path::PathBuf> {
    for e in [ext.to_string(), ext.to_ascii_uppercase()] {
        let p = path.with_extension(&e);
        if p.exists() {
            return Some(p);
        }
    }
    None
}

fn load_shapefile(path: &Path) -> Result<VectorData, String> {
    let b = crate::vfs::read(path).map_err(|e| e.to_string())?;
    if b.len() < 100 || be_i32(&b, 0) != Some(9994) {
        return Err("This is not a valid shapefile (.shp).".into());
    }
    let mut shapes: Vec<Option<(Kind, Vec<Vec<[f64; 2]>>)>> = Vec::new();
    let mut o = 100usize;
    while o + 8 <= b.len() {
        let len = be_i32(&b, o + 4).unwrap_or(0).max(0) as usize * 2;
        let c = o + 8;
        let end = (c + len).min(b.len());
        o = c + len;
        let rec = &b[c..end];
        let st = le_i32(rec, 0).unwrap_or(0);
        let shape = match st {
            1 | 11 | 21 => match (le_f64(rec, 4), le_f64(rec, 12)) {
                (Some(x), Some(y)) => Some((Kind::Point, vec![vec![[x, y]]])),
                _ => None,
            },
            8 | 18 | 28 => {
                let n = le_i32(rec, 36).unwrap_or(0).max(0) as usize;
                let pts: Vec<Vec<[f64; 2]>> = (0..n).filter_map(|i| Some(vec![[le_f64(rec, 40 + i * 16)?, le_f64(rec, 48 + i * 16)?]])).collect();
                Some((Kind::Point, pts))
            }
            3 | 13 | 23 | 5 | 15 | 25 => {
                let np = le_i32(rec, 36).unwrap_or(0).max(0) as usize;
                let n = le_i32(rec, 40).unwrap_or(0).max(0) as usize;
                let starts: Vec<usize> = (0..np).map(|i| le_i32(rec, 44 + i * 4).unwrap_or(0).max(0) as usize).collect();
                let p0 = 44 + np * 4;
                let pts: Vec<[f64; 2]> = (0..n).filter_map(|i| Some([le_f64(rec, p0 + i * 16)?, le_f64(rec, p0 + 8 + i * 16)?])).collect();
                let mut parts = Vec::new();
                for (k, &s) in starts.iter().enumerate() {
                    let e = starts.get(k + 1).copied().unwrap_or(pts.len()).min(pts.len());
                    if s < e {
                        parts.push(pts[s..e].to_vec());
                    }
                }
                let kind = if matches!(st, 5 | 15 | 25) { Kind::Polygon } else { Kind::Line };
                Some((kind, parts))
            }
            _ => None,
        };
        shapes.push(shape);
    }
    // attributes
    let (fields, rows) = match sibling(path, "dbf") {
        Some(p) => read_dbf(&p)?,
        None => (Vec::new(), Vec::new()),
    };
    let crs = match sibling(path, "prj").and_then(|p| crate::vfs::read_to_string(p).ok()) {
        Some(w) => Crs::from_wkt(&w),
        None => Crs::Geographic, // checked against the numbers after loading
    };
    let mut features = Vec::new();
    for (i, s) in shapes.into_iter().enumerate() {
        if let Some((kind, parts)) = s {
            if parts.is_empty() {
                continue;
            }
            let attrs = rows.get(i).cloned().unwrap_or_else(|| vec![String::new(); fields.len()]);
            features.push(Feature { kind, parts, attrs });
        }
    }
    Ok(VectorData { name: String::new(), path: String::new(), fields, features, crs })
}

fn decode_text(b: &[u8]) -> String {
    match std::str::from_utf8(b) {
        Ok(s) => s.to_string(),
        // Latin-1
        Err(_) => b.iter().map(|&c| c as char).collect(),
    }
}

fn read_dbf(path: &Path) -> Result<(Vec<String>, Vec<Vec<String>>), String> {
    let b = crate::vfs::read(path).map_err(|e| e.to_string())?;
    if b.len() < 32 {
        return Ok((Vec::new(), Vec::new()));
    }
    let n = u32::from_le_bytes([b[4], b[5], b[6], b[7]]) as usize;
    let hlen = u16::from_le_bytes([b[8], b[9]]) as usize;
    let rlen = u16::from_le_bytes([b[10], b[11]]) as usize;
    let mut fields = Vec::new();
    let mut o = 32;
    while o + 32 <= b.len() && b[o] != 0x0D && o < hlen {
        let name_end = b[o..o + 11].iter().position(|&c| c == 0).unwrap_or(11);
        let name = decode_text(&b[o..o + name_end]).trim().to_string();
        let ty = b[o + 11] as char;
        let len = b[o + 16] as usize;
        fields.push((name, ty, len));
        o += 32;
    }
    let mut rows = Vec::with_capacity(n);
    for r in 0..n {
        let s = hlen + r * rlen;
        if s + rlen > b.len() {
            break;
        }
        let mut p = s + 1;
        let mut row = Vec::with_capacity(fields.len());
        for (_, ty, len) in &fields {
            let raw = decode_text(&b[p..(p + len).min(b.len())]);
            let t = raw.trim().trim_end_matches('\0').trim().to_string();
            let v = if matches!(ty, 'N' | 'F') { t.parse::<f64>().map(num_text).unwrap_or(t) } else { t };
            row.push(v);
            p += len;
        }
        rows.push(row);
    }
    Ok((fields.into_iter().map(|f| f.0).collect(), rows))
}

// ------------------------------------------------------------------ KML and GPX

/// Every `<tag ...>inner</tag>` (or self-closed tag) in `s`: (attributes, inner text).
fn blocks<'a>(s: &'a str, tag: &str) -> Vec<(&'a str, &'a str)> {
    let mut out = Vec::new();
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut i = 0;
    while let Some(k) = s[i..].find(&open) {
        let st = i + k;
        let after = st + open.len();
        let next = s[after..].chars().next().unwrap_or('>');
        if !(next == '>' || next == '/' || next.is_whitespace()) {
            i = after;
            continue;
        }
        let Some(gt) = s[after..].find('>') else { break };
        let attrs = &s[after..after + gt];
        let body = after + gt + 1;
        if attrs.trim_end().ends_with('/') {
            out.push((attrs.trim_end().trim_end_matches('/'), ""));
            i = body;
            continue;
        }
        match s[body..].find(&close) {
            Some(e) => {
                out.push((attrs, &s[body..body + e]));
                i = body + e + close.len();
            }
            None => break,
        }
    }
    out
}

fn attr(attrs: &str, name: &str) -> Option<String> {
    let pat = format!("{name}=");
    let mut i = 0;
    while let Some(k) = attrs[i..].find(&pat) {
        let st = i + k;
        // whole attribute names only
        let before = attrs[..st].chars().last().unwrap_or(' ');
        let q = attrs[st + pat.len()..].chars().next().unwrap_or('"');
        if before.is_whitespace() && (q == '"' || q == '\'') {
            let v0 = st + pat.len() + 1;
            let e = attrs[v0..].find(q)?;
            return Some(xml_text(&attrs[v0..v0 + e]));
        }
        i = st + pat.len();
    }
    None
}

fn xml_text(s: &str) -> String {
    let s = s.trim();
    let s = s.strip_prefix("<![CDATA[").and_then(|x| x.strip_suffix("]]>")).unwrap_or(s);
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&").trim().to_string()
}

fn kml_coords(s: &str) -> Vec<[f64; 2]> {
    s.split_whitespace()
        .filter_map(|t| {
            let mut it = t.split(',');
            let x = it.next()?.parse::<f64>().ok()?;
            let y = it.next()?.parse::<f64>().ok()?;
            Some([x, y])
        })
        .collect()
}

fn load_kml(path: &Path) -> Result<VectorData, String> {
    let text = crate::vfs::read_to_string(path).map_err(|e| e.to_string())?;
    let mut fields: Vec<String> = vec!["name".into()];
    let mut raw: Vec<(Geoms, Vec<(String, String)>)> = Vec::new();
    for (_, pm) in blocks(&text, "Placemark") {
        let mut props = vec![("name".to_string(), blocks(pm, "name").first().map(|(_, t)| xml_text(t)).unwrap_or_default())];
        for (a, inner) in blocks(pm, "Data") {
            if let Some(n) = attr(a, "name") {
                props.push((n, blocks(inner, "value").first().map(|(_, t)| xml_text(t)).unwrap_or_default()));
            }
        }
        for (a, inner) in blocks(pm, "SimpleData") {
            if let Some(n) = attr(a, "name") {
                props.push((n, xml_text(inner)));
            }
        }
        for (k, _) in &props {
            if !fields.contains(k) {
                fields.push(k.clone());
            }
        }
        let mut geoms: Geoms = Vec::new();
        let mut rest = pm.to_string();
        for (_, poly) in blocks(pm, "Polygon") {
            let rings: Vec<Vec<[f64; 2]>> = blocks(poly, "coordinates").iter().map(|(_, c)| kml_coords(c)).filter(|r| r.len() >= 3).collect();
            if !rings.is_empty() {
                geoms.push((Kind::Polygon, rings));
            }
            rest = rest.replacen(poly, "", 1);
        }
        for (_, ls) in blocks(&rest, "LineString") {
            for (_, c) in blocks(ls, "coordinates") {
                let l = kml_coords(c);
                if l.len() >= 2 {
                    geoms.push((Kind::Line, vec![l]));
                }
            }
        }
        for (_, pt) in blocks(&rest, "Point") {
            for (_, c) in blocks(pt, "coordinates") {
                if let Some(p) = kml_coords(c).first() {
                    geoms.push((Kind::Point, vec![vec![*p]]));
                }
            }
        }
        raw.push((geoms, props));
    }
    let features = assemble(&fields, raw);
    Ok(VectorData { name: String::new(), path: String::new(), fields, features, crs: Crs::Geographic })
}

fn gpx_point(attrs: &str) -> Option<[f64; 2]> {
    Some([attr(attrs, "lon")?.parse().ok()?, attr(attrs, "lat")?.parse().ok()?])
}

fn load_gpx(path: &Path) -> Result<VectorData, String> {
    let text = crate::vfs::read_to_string(path).map_err(|e| e.to_string())?;
    let name_of = |inner: &str| blocks(inner, "name").first().map(|(_, t)| xml_text(t)).unwrap_or_default();
    let mut features = Vec::new();
    for (a, inner) in blocks(&text, "wpt") {
        if let Some(p) = gpx_point(a) {
            features.push(Feature { kind: Kind::Point, parts: vec![vec![p]], attrs: vec![name_of(inner), "waypoint".into()] });
        }
    }
    for (_, trk) in blocks(&text, "trk") {
        let parts: Vec<Vec<[f64; 2]>> = blocks(trk, "trkseg")
            .iter()
            .map(|(_, seg)| blocks(seg, "trkpt").iter().filter_map(|(a, _)| gpx_point(a)).collect::<Vec<_>>())
            .filter(|l| l.len() >= 2)
            .collect();
        if !parts.is_empty() {
            features.push(Feature { kind: Kind::Line, parts, attrs: vec![name_of(trk.split("<trkseg").next().unwrap_or("")), "track".into()] });
        }
    }
    for (_, rte) in blocks(&text, "rte") {
        let l: Vec<[f64; 2]> = blocks(rte, "rtept").iter().filter_map(|(a, _)| gpx_point(a)).collect();
        if l.len() >= 2 {
            features.push(Feature { kind: Kind::Line, parts: vec![l], attrs: vec![name_of(rte.split("<rtept").next().unwrap_or("")), "route".into()] });
        }
    }
    Ok(VectorData { name: String::new(), path: String::new(), fields: vec!["name".into(), "type".into()], features, crs: Crs::Geographic })
}

/// Place-search answers (OpenStreetMap's Nominatim, format=json): each place's name, latitude
/// and longitude.
pub fn place_results(text: &str) -> Vec<(String, f64, f64)> {
    let Ok(root) = parse_json(text) else { return Vec::new() };
    root.arr()
        .iter()
        .filter_map(|p| {
            let name = p.get("display_name")?.text();
            let lat = p.get("lat")?.text().parse::<f64>().ok()?;
            let lon = p.get("lon")?.text().parse::<f64>().ok()?;
            Some((name, lat, lon))
        })
        .collect()
}

// ------------------------------------------------------------------ writing

fn json_text(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// Write a layer's points as GeoJSON (the format most mapping programs open), with its
/// coordinate system named so the file lines up again when reopened.
pub fn write_points_geojson(d: &VectorData, path: &Path) -> Result<(), String> {
    let crs_name = match d.crs {
        Crs::Geographic => "urn:ogc:def:crs:OGC:1.3:CRS84".to_string(),
        Crs::WebMercator => "urn:ogc:def:crs:EPSG::3857".to_string(),
        Crs::Utm { zone, north } => format!("urn:ogc:def:crs:EPSG::{}", if north { 32600 } else { 32700 } + zone as u32),
        Crs::Cells => "SODcomplex:map-cells".to_string(),
        Crs::Unknown => "unknown".to_string(),
    };
    let mut o = format!("{{\n\"type\": \"FeatureCollection\",\n\"name\": {},\n\"crs\": {{ \"type\": \"name\", \"properties\": {{ \"name\": {} }} }},\n\"features\": [", json_text(&d.name), json_text(&crs_name));
    let mut first = true;
    for f in &d.features {
        if f.kind != Kind::Point {
            continue;
        }
        for part in &f.parts {
            for p in part {
                let props: Vec<String> = d.fields.iter().enumerate().map(|(i, k)| format!("{}: {}", json_text(k), json_text(f.attrs.get(i).map(|s| s.as_str()).unwrap_or("")))).collect();
                o.push_str(if first { "\n" } else { ",\n" });
                first = false;
                o.push_str(&format!("{{ \"type\": \"Feature\", \"properties\": {{ {} }}, \"geometry\": {{ \"type\": \"Point\", \"coordinates\": [{}, {}] }} }}", props.join(", "), p[0], p[1]));
            }
        }
    }
    o.push_str("\n]\n}\n");
    crate::vfs::write(path, o).map_err(|e| e.to_string())
}

// ------------------------------------------------------------------ placing on the map

/// How a layer without matching coordinates was fitted to the map, shared by later layers in the
/// same system so they stay lined up with each other.
#[derive(Clone, Debug, PartialEq)]
pub struct FitFrame {
    pub crs: Crs,
    pub cx: f64,
    pub cy: f64,
    pub coslat: f64,
    /// grid cells per map unit
    pub s: f64,
}

/// Features in map fractions: u across the original grid's columns (0 = west edge, 1 = east
/// edge), v down its rows (0 = north edge).
pub struct Placed {
    pub features: Vec<Feature>,
    pub note: String,
}

/// Line a layer up with the elevation grid. `grid` is the original grid's columns and rows.
pub fn place(d: &VectorData, geo: Option<&GeoRef>, grid: (usize, usize), frame: &mut Option<FitFrame>) -> Placed {
    let (gw, gh) = (grid.0.max(1) as f64, grid.1.max(1) as f64);
    let map_pts = |f: &dyn Fn([f64; 2]) -> [f64; 2]| -> Vec<Feature> {
        d.features
            .iter()
            .map(|ft| Feature { kind: ft.kind, parts: ft.parts.iter().map(|p| p.iter().map(|q| f(*q)).collect()).collect(), attrs: ft.attrs.clone() })
            .collect()
    };
    // points made on the grid itself (data with no map position)
    if d.crs == Crs::Cells {
        return Placed { features: map_pts(&|p| [p[0] / gw, -p[1] / gh]), note: "made on this elevation grid".into() };
    }
    if let Some(g) = geo {
        let mut gcrs = g.crs;
        if gcrs == Crs::Unknown && g.looks_geographic() {
            gcrs = Crs::Geographic;
        }
        let vcrs = d.crs;
        let note = if vcrs != gcrs && vcrs != Crs::Unknown && gcrs != Crs::Unknown {
            format!("moved from {} to the elevation data's {}", vcrs.name(), gcrs.name())
        } else {
            format!("in the elevation data's coordinates ({})", gcrs.name())
        };
        let (gw0, gh0) = (g.w.max(1) as f64, g.h.max(1) as f64);
        let feats = map_pts(&|p| {
            let q = reproject(p, vcrs, gcrs);
            [(q[0] - g.x0) / (g.dx * gw0), (g.y0 - q[1]) / (g.dy * gh0)]
        });
        // anything on the map at all?
        let mut inside = 0usize;
        let mut total = 0usize;
        for f in &feats {
            for part in &f.parts {
                for p in part {
                    total += 1;
                    if (0.0..=1.0).contains(&p[0]) && (0.0..=1.0).contains(&p[1]) {
                        inside += 1;
                    }
                }
            }
        }
        let note = if total > 0 && inside == 0 {
            format!("{note}; nothing in this layer lies on the elevation data, check that both files cover the same place")
        } else {
            note
        };
        return Placed { features: feats, note };
    }
    // no georeference: stretch the layer (keeping its shape) to fit the map, or reuse the frame
    // an earlier layer in the same system set
    let fr = match frame {
        Some(f) if f.crs == d.crs => f.clone(),
        _ => {
            let b = d.bbox().unwrap_or([0.0, 0.0, 1.0, 1.0]);
            let coslat = if d.crs == Crs::Geographic { ((b[1] + b[3]) / 2.0).to_radians().cos().max(0.05) } else { 1.0 };
            let bw = ((b[2] - b[0]) * coslat).max(1e-12);
            let bh = (b[3] - b[1]).max(1e-12);
            let s = (gw / bw).min(gh / bh) * 0.94;
            let f = FitFrame { crs: d.crs, cx: (b[0] + b[2]) / 2.0, cy: (b[1] + b[3]) / 2.0, coslat, s };
            *frame = Some(f.clone());
            f
        }
    };
    let feats = map_pts(&|p| [(gw / 2.0 + (p[0] - fr.cx) * fr.coslat * fr.s) / gw, (gh / 2.0 - (p[1] - fr.cy) * fr.s) / gh]);
    Placed { features: feats, note: "stretched to fit the map (the elevation data has no map coordinates)".into() }
}

// ------------------------------------------------------------------ styles

pub const PALETTES: &[(&str, &[&str])] = &[
    ("Set2", &["#66c2a5", "#fc8d62", "#8da0cb", "#e78ac3", "#a6d854", "#ffd92f", "#e5c494", "#b3b3b3"]),
    ("Set1", &["#e41a1c", "#377eb8", "#4daf4a", "#984ea3", "#ff7f00", "#ffff33", "#a65628", "#f781bf", "#999999"]),
    ("Dark2", &["#1b9e77", "#d95f02", "#7570b3", "#e7298a", "#66a61e", "#e6ab02", "#a6761d", "#666666"]),
    ("Pastel", &["#fbb4ae", "#b3cde3", "#ccebc5", "#decbe4", "#fed9a6", "#ffffcc", "#e5d8bd", "#fddaec", "#f2f2f2"]),
    ("Earth", &["#8c510a", "#bf812d", "#dfc27d", "#80cdc1", "#35978f", "#01665e", "#c7a76c", "#5e3c99"]),
    ("Bright", &["#4477aa", "#ee6677", "#228833", "#ccbb44", "#66ccee", "#aa3377", "#bbbbbb"]),
    ("Rainbow", &[]),
];

/// Colour number `i` of a palette (evenly spread hues after the palette runs out).
pub fn palette_color(palette: &str, i: usize, n: usize) -> String {
    if CRAMERI.iter().any(|(c, _)| *c == palette) {
        // a continuous map: the values spread evenly along it
        return ramp_color(palette, if n > 1 { i as f32 / (n - 1) as f32 } else { 0.5 });
    }
    let list = PALETTES.iter().find(|(p, _)| *p == palette).map(|(_, l)| *l).unwrap_or(PALETTES[0].1);
    if i < list.len() {
        return list[i].to_string();
    }
    let h = if list.is_empty() { i as f32 / n.max(1) as f32 * 0.85 } else { (i as f32 * 0.618034).fract() };
    crate::grid::color_to_hex(crate::grid::hsv(h * 360.0, 0.55, 0.85))
}

#[derive(Clone, Debug, PartialEq)]
pub struct VectorStyle {
    pub visible: bool,
    /// None = everything in one colour; Some(field) = a colour per unique value of the field
    pub color_by: Option<String>,
    pub palette: String,
    /// value → colour for unique values
    pub categories: Vec<(String, String)>,
    /// fill colour (polygons, points) or line colour (lines) when there is one colour
    pub color: String,
    /// polygon outlines and point borders
    pub outline_color: String,
    pub fill_opacity: f32,
    pub line_opacity: f32,
    /// line width, in points (1 point = 1/500 of the map's longer side)
    pub line_width: f32,
    pub outline_width: f32,
    pub point_size: f32,
    pub point_shape: String,
    /// fuzzy polygon edges: width of the soft edge as a percentage of the map's longer side
    pub fuzz: f32,
    /// 0 = a smooth soft edge; 1 = a ragged, uncertain one
    pub fuzz_irregular: f32,
    pub label_field: Option<String>,
    pub label_font: String,
    pub label_bold: bool,
    pub label_italic: bool,
    pub label_size: f32,
    pub label_color: String,
    pub label_halo: bool,
    pub label_halo_color: String,
    pub label_avoid_overlap: bool,
    /// "map" = labels drawn into the map picture; "3d" = floating billboards on leader lines
    /// above the model (rayshader render_label)
    pub label_mode: String,
    /// top of the leader line above the ground, in elevation units
    pub label_height: f32,
    pub label_line_color: String,
    pub label_line_width: f32,
    pub label_line_alpha: f32,
    pub label_dashed: bool,
    pub label_box: bool,
    pub label_box_color: String,
    pub label_box_opacity: f32,
    /// "map" = symbols in the map picture, "3d" = small spheres on the model, "both"
    pub point_mode: String,
    /// sphere radius as a percentage of the map's longer side
    pub point3d_size: f32,
    /// height of the sphere's bottom above the ground, in elevation units (negative = below)
    pub point3d_offset: f32,
    /// classified symbols: colours (and sizes) by classes of a numeric field
    pub classify: Option<Classify>,
    /// in the legend at all, its title (empty = automatic) and edited entry labels
    /// (automatic label → your label)
    pub legend_show: bool,
    pub legend_title: String,
    pub legend_labels: Vec<(String, String)>,
}

/// Classes of a numeric field (graduated colours, optionally graduated sizes).
#[derive(Clone, Debug, PartialEq)]
pub struct Classify {
    pub field: String,
    /// "jenks", "quantile", "equal", "pretty", "stddev" or "manual"
    pub method: String,
    pub n: usize,
    /// class edges, n + 1 of them, lowest first
    pub breaks: Vec<f64>,
    pub ramp: String,
    /// one colour per class
    pub colors: Vec<String>,
    /// bigger symbols for higher classes (points and lines)
    pub graduated: bool,
    /// symbol size multipliers for the lowest and highest classes
    pub size_min: f32,
    pub size_max: f32,
}

pub const CLASS_METHODS: &[(&str, &str)] = &[
    ("jenks", "Natural breaks (Jenks)"),
    ("quantile", "Quantile (equal counts)"),
    ("equal", "Equal interval"),
    ("pretty", "Pretty (round numbers)"),
    ("stddev", "Standard deviation"),
    ("manual", "Manual breaks"),
];

/// Colour ramps for classes (ColorBrewer and viridis families), low to high.
pub const RAMPS: &[(&str, &[&str])] = &[
    ("YlOrRd", &["#ffffcc", "#fed976", "#fd8d3c", "#e31a1c", "#800026"]),
    ("Blues", &["#f7fbff", "#c6dbef", "#6baed6", "#2171b5", "#08306b"]),
    ("Greens", &["#f7fcf5", "#c7e9c0", "#74c476", "#238b45", "#00441b"]),
    ("Reds", &["#fff5f0", "#fcbba1", "#fb6a4a", "#cb181d", "#67000d"]),
    ("Purples", &["#fcfbfd", "#dadaeb", "#9e9ac8", "#6a51a3", "#3f007d"]),
    ("Greys", &["#ffffff", "#d9d9d9", "#969696", "#525252", "#000000"]),
    ("YlGnBu", &["#ffffd9", "#c7e9b4", "#41b6c4", "#225ea8", "#081d58"]),
    ("RdYlBu", &["#a50026", "#f46d43", "#ffffbf", "#74add1", "#313695"]),
    ("Spectral", &["#9e0142", "#f46d43", "#ffffbf", "#66c2a5", "#5e4fa2"]),
    ("BrBG", &["#543005", "#bf812d", "#f5f5f5", "#35978f", "#003c30"]),
    ("Viridis", &["#440154", "#3b528b", "#21908c", "#5dc863", "#fde725"]),
    ("Magma", &["#000004", "#51127c", "#b73779", "#fc8961", "#fcfdbf"]),
];

/// Fabio Crameri's Scientific Colour Maps 7.0 (perceptually uniform and colour-blind friendly),
/// 9 stops each, read from CrameriColourMaps7.0.mat.
pub const CRAMERI: &[(&str, &[&str])] = &[
    ("acton", &["#2e214d", "#503e6a", "#775a86", "#9f6593", "#c46e9b", "#d58cb1", "#d4a6c4", "#dac5d9", "#e6e6f0"]),
    ("bam", &["#65024b", "#a5438c", "#d17fbc", "#ecc6e2", "#f6f1f0", "#d8e8c2", "#8db565", "#4c812f", "#0d4c00"]),
    ("bamako", &["#00404d", "#154c41", "#2b5a34", "#436a25", "#617e14", "#878e03", "#b9a525", "#e3c961", "#ffe599"]),
    ("bamo", &["#4f3043", "#8f4f80", "#c285b2", "#dac0cc", "#cecdbb", "#96a578", "#696f4e", "#4e463c", "#4e3042"]),
    ("batlow", &["#011959", "#0f3b5f", "#235c60", "#4e734c", "#818233", "#bf9038", "#f49e71", "#fdb4b5", "#faccfa"]),
    ("batlowK", &["#030405", "#1a333d", "#3c5851", "#606b43", "#908032", "#c99142", "#f3a27b", "#fdb6ba", "#faccfa"]),
    ("batlowW", &["#011959", "#114360", "#205f61", "#497451", "#7e8737", "#bd9d44", "#e7ab84", "#fed1cd", "#fffefe"]),
    ("berlin", &["#9eb0ff", "#519fd3", "#286886", "#14303e", "#190c09", "#3f1201", "#7b321c", "#bc6d61", "#ffadad"]),
    ("bilbao", &["#ffffff", "#d3d3d2", "#c1bba5", "#b4a87a", "#ab8b67", "#a26e5b", "#984e4c", "#742827", "#4d0001"]),
    ("broc", &["#2c1a4c", "#294c7e", "#5e84aa", "#aabfd3", "#eff1ed", "#dadaac", "#9f9f66", "#5f5e30", "#262701"]),
    ("broco", &["#372f38", "#3a476c", "#617fa5", "#a1b5c9", "#cfd3c5", "#b3b284", "#777646", "#484329", "#372f37"]),
    ("buda", &["#b301b3", "#b32f9c", "#bc4e90", "#c56a87", "#cd857e", "#d4a077", "#dbbd70", "#e3db69", "#ffff66"]),
    ("bukavu", &["#1a3333", "#235786", "#3f92c8", "#7ac7cc", "#014026", "#476c19", "#9a7d42", "#ceb99c", "#ededfc"]),
    ("cork", &["#2c1a4c", "#294b7e", "#5c83a9", "#a7bcd1", "#e7efed", "#afd0b2", "#6ca971", "#3f782f", "#434d02"]),
    ("corko", &["#3f3e3a", "#3f4864", "#5f7a9f", "#97afc3", "#afcbbc", "#86b285", "#557f45", "#43522c", "#3f3e3a"]),
    ("davos", &["#2c1a4c", "#274578", "#366ab0", "#5a84c0", "#7d9cb5", "#a2b4aa", "#c8ce9e", "#e7e7c0", "#ffffff"]),
    ("devon", &["#2b1a4c", "#28396c", "#27598f", "#3d70bb", "#798cdb", "#ada7ee", "#c8c3f4", "#e3e1f9", "#ffffff"]),
    ("fes", &["#0d0d0d", "#464646", "#777777", "#ababab", "#024026", "#5c5d26", "#a8763c", "#d0ba9c", "#ededfc"]),
    ("grayC", &["#ffffff", "#dbdbdb", "#b8b8b8", "#979797", "#767676", "#595959", "#3c3c3c", "#212121", "#000000"]),
    ("hawaii", &["#8c0273", "#922e55", "#974e3e", "#9b6f28", "#9c961c", "#8abc48", "#6cd48c", "#66e8d3", "#b3f2fd"]),
    ("imola", &["#1a33b3", "#2549a8", "#305e9d", "#3f718e", "#54867f", "#70a377", "#91c36f", "#bde667", "#ffff66"]),
    ("lajolla", &["#ffffcc", "#fae98e", "#f2c659", "#e99d53", "#e1744f", "#c44d4a", "#893f3b", "#4d2b1c", "#1a1a00"]),
    ("lapaz", &["#1a0c65", "#223783", "#2c5c9a", "#3f7da6", "#6699a4", "#96a495", "#c6ac8a", "#f9d0b7", "#fff3f3"]),
    ("lisbon", &["#e6e5ff", "#90a7cc", "#416a97", "#16334f", "#171919", "#433f28", "#7f784c", "#c1ba87", "#ffffd9"]),
    ("nuuk", &["#04598c", "#2b6381", "#537784", "#809193", "#a5a899", "#b7b790", "#c4c483", "#dddd87", "#fefeb2"]),
    ("oleron", &["#1a2659", "#4c598c", "#8390c3", "#bcc9f3", "#1a4c00", "#606309", "#a88f4e", "#ecc79a", "#fdfde6"]),
    ("oslo", &["#000100", "#0c1e30", "#163d61", "#285d96", "#4e7dc7", "#7797ca", "#9fafc9", "#cbcdd0", "#ffffff"]),
    ("roma", &["#7e1a01", "#a2631d", "#c2a63b", "#e3e289", "#d1edca", "#7bd6da", "#489cc6", "#3266af", "#1b3399"]),
    ("romaO", &["#733957", "#8b4433", "#aa752f", "#cfbc66", "#cbe1b3", "#8dcccf", "#5495c0", "#585993", "#723959"]),
    ("tofino", &["#ded9ff", "#889dd9", "#3e5e9a", "#1d2d4a", "#0d1613", "#1c3b1f", "#37733c", "#7cb369", "#dbe69b"]),
    ("tokyo", &["#1a0e33", "#4f2151", "#7c4870", "#8b6c7e", "#908c87", "#95ac90", "#a0cf9a", "#d3f7ba", "#ffffd9"]),
    ("turku", &["#000000", "#282826", "#4c493f", "#716b52", "#9c8d67", "#c99f7e", "#eba597", "#fec4c3", "#ffe6e6"]),
    ("vanimo", &["#ffcdfd", "#cd78bd", "#923e80", "#401b37", "#1a1513", "#293516", "#517026", "#7eac45", "#befda5"]),
    ("vik", &["#011261", "#024481", "#2f7da6", "#93bed2", "#ebede9", "#d5c197", "#b08a3e", "#864c01", "#611200"]),
    ("vikO", &["#4f1a3d", "#383b6e", "#4575a1", "#93b1c5", "#d5beb3", "#d0916f", "#a34d2d", "#6c1b21", "#50193c"]),
];

/// Colour at t (0..1) along a ramp, as #rrggbb.
pub fn ramp_color(ramp: &str, t: f32) -> String {
    let stops: Vec<[f32; 3]> = RAMPS.iter().chain(CRAMERI.iter()).find(|(r, _)| *r == ramp).map(|(_, s)| *s).unwrap_or(RAMPS[0].1).iter().filter_map(|c| parse_color(c)).collect();
    let t = t.clamp(0.0, 1.0) * (stops.len() - 1) as f32;
    let k = (t.floor() as usize).min(stops.len() - 2);
    let f = t - k as f32;
    let (a, b) = (stops[k], stops[k + 1]);
    crate::grid::color_to_hex([a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f, a[2] + (b[2] - a[2]) * f])
}

/// R's pretty-number step: 1, 2, 5 or 10 times a power of ten.
fn nice_step(x: f64) -> f64 {
    if !(x > 0.0) {
        return 1.0;
    }
    let p = 10f64.powf(x.log10().floor());
    let f = x / p;
    p * if f <= 1.0 {
        1.0
    } else if f <= 2.0 {
        2.0
    } else if f <= 5.0 {
        5.0
    } else {
        10.0
    }
}

/// Fisher–Jenks natural breaks of sorted data into k classes (k + 1 edges).
fn jenks(data: &[f64], k: usize) -> Vec<f64> {
    let n = data.len();
    let mut lower = vec![vec![0usize; k + 1]; n + 1];
    let mut var = vec![vec![f64::INFINITY; k + 1]; n + 1];
    for j in 1..=k {
        lower[1][j] = 1;
        var[1][j] = 0.0;
    }
    for l in 2..=n {
        let (mut s1, mut s2, mut w) = (0.0f64, 0.0f64, 0.0f64);
        let mut v = 0.0;
        for m in 1..=l {
            let i3 = l - m + 1;
            let val = data[i3 - 1];
            s2 += val * val;
            s1 += val;
            w += 1.0;
            v = s2 - s1 * s1 / w;
            let i4 = i3 - 1;
            if i4 != 0 {
                for j in 2..=k {
                    if var[l][j] >= v + var[i4][j - 1] {
                        lower[l][j] = i3;
                        var[l][j] = v + var[i4][j - 1];
                    }
                }
            }
        }
        lower[l][1] = 1;
        var[l][1] = v;
    }
    let mut out = vec![0.0; k + 1];
    out[0] = data[0];
    out[k] = data[n - 1];
    let (mut count, mut kk) = (k, n);
    while count >= 2 {
        let id = lower[kk][count].saturating_sub(2);
        out[count - 1] = data[id];
        kk = lower[kk][count].saturating_sub(1).max(1);
        count -= 1;
    }
    out
}

impl Classify {
    pub fn new(field: &str, d: &VectorData) -> Classify {
        let mut c = Classify {
            field: field.to_string(),
            method: "jenks".into(),
            n: 5,
            breaks: Vec::new(),
            ramp: "YlOrRd".into(),
            colors: Vec::new(),
            graduated: false,
            size_min: 0.6,
            size_max: 2.0,
        };
        c.rebreak(d);
        c
    }

    /// The field's numbers (sorted).
    pub fn values(&self, d: &VectorData) -> Vec<f64> {
        let Some(i) = d.field_index(&self.field) else { return Vec::new() };
        let mut v: Vec<f64> = d.features.iter().filter_map(|f| f.attrs.get(i).and_then(|s| s.trim().parse::<f64>().ok())).filter(|x| x.is_finite()).collect();
        v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        v
    }

    /// Work out the class edges with the chosen method, then the colours.
    pub fn rebreak(&mut self, d: &VectorData) {
        let v = self.values(d);
        self.n = self.n.clamp(1, 12);
        if v.is_empty() {
            self.breaks = (0..=self.n).map(|i| i as f64).collect();
            self.recolor();
            return;
        }
        let (lo, hi) = (v[0], v[v.len() - 1]);
        let n = self.n;
        let b: Vec<f64> = match self.method.as_str() {
            "manual" if self.breaks.len() == n + 1 => self.breaks.clone(),
            "quantile" => (0..=n)
                .map(|i| {
                    let p = i as f64 / n as f64 * (v.len() - 1) as f64;
                    let k = (p.floor() as usize).min(v.len() - 1);
                    let f = p - k as f64;
                    v[k] + (v[(k + 1).min(v.len() - 1)] - v[k]) * f
                })
                .collect(),
            "jenks" => {
                let mut uniq = v.clone();
                uniq.dedup();
                if uniq.len() <= n {
                    // fewer distinct values than classes: one class each
                    let mut b = vec![uniq[0]];
                    b.extend(uniq.iter().skip(1));
                    while b.len() < n + 1 {
                        b.push(hi);
                    }
                    b
                } else {
                    // at most 1500 evenly spread values keep it quick
                    let sample: Vec<f64> = if v.len() > 1500 { (0..1500).map(|i| v[i * (v.len() - 1) / 1499]).collect() } else { v.clone() };
                    let mut b = jenks(&sample, n);
                    b[0] = lo;
                    b[n] = hi;
                    b
                }
            }
            "pretty" => {
                let step = nice_step((hi - lo) / n as f64);
                let start = (lo / step).floor() * step;
                let mut b = vec![start];
                while *b.last().unwrap() < hi - step * 1e-9 && b.len() < 40 {
                    b.push(b.last().unwrap() + step);
                }
                if b.len() < 2 {
                    b.push(start + step);
                }
                self.n = b.len() - 1;
                b
            }
            "stddev" => {
                let mean = v.iter().sum::<f64>() / v.len() as f64;
                let sd = (v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / v.len() as f64).sqrt().max(1e-12);
                let mut b = vec![lo];
                for j in 1..n {
                    let x = mean + sd * (j as f64 - n as f64 / 2.0);
                    b.push(x.clamp(lo, hi));
                }
                b.push(hi);
                b
            }
            _ => (0..=n).map(|i| lo + (hi - lo) * i as f64 / n as f64).collect(),
        };
        self.breaks = b;
        for i in 1..self.breaks.len() {
            if self.breaks[i] < self.breaks[i - 1] {
                self.breaks[i] = self.breaks[i - 1];
            }
        }
        self.recolor();
    }

    /// Colours from the ramp, one per class.
    pub fn recolor(&mut self) {
        let n = self.breaks.len().saturating_sub(1).max(1);
        self.n = n;
        self.colors = (0..n).map(|i| ramp_color(&self.ramp, if n > 1 { i as f32 / (n - 1) as f32 } else { 0.5 })).collect();
    }

    /// The class of a value (None for a missing value).
    pub fn class_of(&self, v: f64) -> Option<usize> {
        if !v.is_finite() || self.breaks.len() < 2 {
            return None;
        }
        let n = self.breaks.len() - 1;
        for k in 0..n {
            if v <= self.breaks[k + 1] {
                return Some(k);
            }
        }
        Some(n - 1)
    }

    pub fn size_of(&self, k: usize) -> f32 {
        if !self.graduated || self.n < 2 {
            return 1.0;
        }
        self.size_min + (self.size_max - self.size_min) * k as f32 / (self.n - 1) as f32
    }

    /// "a – b" labels for the classes.
    pub fn labels(&self) -> Vec<String> {
        let span = (self.breaks.last().copied().unwrap_or(1.0) - self.breaks.first().copied().unwrap_or(0.0)).abs() / self.n.max(1) as f64;
        let dec = if span > 0.0 { (2.0 - span.log10().floor()).clamp(0.0, 6.0) as usize } else { 0 };
        let f = |x: f64| {
            let s = format!("{:.*}", dec, x);
            if s.contains('.') {
                s.trim_end_matches('0').trim_end_matches('.').to_string()
            } else {
                s
            }
        };
        self.breaks.windows(2).map(|w| format!("{} – {}", f(w[0]), f(w[1]))).collect()
    }
}

/// Fields that hold numbers (for classes).
pub fn numeric_fields(d: &VectorData) -> Vec<String> {
    d.fields
        .iter()
        .enumerate()
        .filter(|(i, _)| {
            let mut n = 0;
            let mut num = 0;
            for f in &d.features {
                if let Some(s) = f.attrs.get(*i).filter(|s| !s.trim().is_empty()) {
                    n += 1;
                    if s.trim().parse::<f64>().is_ok() {
                        num += 1;
                    }
                }
            }
            n > 0 && num * 10 >= n * 9
        })
        .map(|(_, f)| f.clone())
        .collect()
}

pub const MISSING_COLOR: &str = "#bdbdbd";

/// How many colour groups a layer's symbology has (classes have one more for missing values).
pub fn group_count(st: &VectorStyle) -> usize {
    match (&st.classify, &st.color_by) {
        (Some(c), _) => c.n + 1,
        (None, Some(_)) => st.categories.len().max(1),
        _ => 1,
    }
}

/// A feature's colour group.
pub fn group_of(st: &VectorStyle, d: &VectorData, f: &Feature) -> usize {
    if let Some(c) = &st.classify {
        let v = d.field_index(&c.field).and_then(|i| f.attrs.get(i)).and_then(|s| s.trim().parse::<f64>().ok()).unwrap_or(f64::NAN);
        return c.class_of(v).unwrap_or(c.n);
    }
    if let Some(i) = st.color_by.as_ref().and_then(|c| d.field_index(c)) {
        let v = f.attrs.get(i).map(|s| s.as_str()).unwrap_or("");
        return st.categories.iter().position(|(k, _)| k == v).unwrap_or(0);
    }
    0
}

/// A colour group's colour.
pub fn group_color(st: &VectorStyle, g: usize) -> String {
    if let Some(c) = &st.classify {
        return c.colors.get(g).cloned().unwrap_or_else(|| MISSING_COLOR.to_string());
    }
    if st.color_by.is_some() {
        if let Some((_, c)) = st.categories.get(g) {
            return c.clone();
        }
    }
    st.color.clone()
}

/// A colour group's symbol size multiplier (graduated symbols).
pub fn group_size(st: &VectorStyle, g: usize) -> f32 {
    st.classify.as_ref().map(|c| if g < c.n { c.size_of(g) } else { 1.0 }).unwrap_or(1.0)
}

/// Opacity of point symbols: solid until the fill opacity drops below 0.6.
pub fn point_alpha(st: &VectorStyle) -> f32 {
    (st.fill_opacity / 0.6).clamp(0.0, 1.0)
}

impl Default for VectorStyle {
    fn default() -> Self {
        VectorStyle {
            visible: true,
            color_by: None,
            palette: "Set2".into(),
            categories: Vec::new(),
            color: "#d7301f".into(),
            outline_color: "#333333".into(),
            fill_opacity: 0.6,
            line_opacity: 1.0,
            line_width: 1.5,
            outline_width: 1.0,
            point_size: 8.0,
            point_shape: "circle".into(),
            fuzz: 0.0,
            fuzz_irregular: 0.0,
            label_field: None,
            label_font: "Arial".into(),
            label_bold: false,
            label_italic: false,
            label_size: 1.0,
            label_color: "black".into(),
            label_halo: true,
            label_halo_color: "white".into(),
            label_avoid_overlap: true,
            label_mode: "map".into(),
            label_height: 0.0,
            label_line_color: "black".into(),
            label_line_width: 1.5,
            label_line_alpha: 1.0,
            label_dashed: false,
            label_box: true,
            label_box_color: "white".into(),
            label_box_opacity: 0.85,
            point_mode: "map".into(),
            point3d_size: 0.6,
            point3d_offset: 0.0,
            classify: None,
            legend_show: true,
            legend_title: String::new(),
            legend_labels: Vec::new(),
        }
    }
}

impl VectorStyle {
    /// Fill in colours for every value of the field the layer is coloured by, keeping colours
    /// already chosen.
    pub fn refresh_categories(&mut self, d: &VectorData) {
        let Some(field) = &self.color_by else {
            self.categories.clear();
            return;
        };
        let vals = d.unique_values(field);
        let n = vals.len();
        let old = std::mem::take(&mut self.categories);
        for (i, v) in vals.into_iter().enumerate() {
            let c = old.iter().find(|(k, _)| *k == v).map(|(_, c)| c.clone()).unwrap_or_else(|| palette_color(&self.palette, i, n));
            self.categories.push((v, c));
        }
    }
    /// New colours from the palette for every value.
    pub fn recolor(&mut self, d: &VectorData) {
        self.categories.clear();
        self.refresh_categories(d);
    }
}

/// One layer on the map: its data, where it sits on the grid, and how it looks.
#[derive(Clone)]
pub struct VectorLayer {
    pub data: Arc<VectorData>,
    pub placed: Arc<Placed>,
    pub style: VectorStyle,
}

impl PartialEq for VectorLayer {
    fn eq(&self, o: &Self) -> bool {
        Arc::ptr_eq(&self.placed, &o.placed) && self.style == o.style
    }
}

impl std::fmt::Debug for VectorLayer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "VectorLayer({}, {} features, {:?})", self.data.name, self.data.features.len(), self.style)
    }
}

// ------------------------------------------------------------------ drawing

/// Map fractions → overlay pixels for a grid of `gw` x `gh` cells drawn at `detail` pixels per
/// cell (image (gw-1)*detail+1 wide), after the panel's swap/flip of rows and columns.
#[derive(Clone, Copy)]
pub struct Frame {
    pub gw: usize,
    pub gh: usize,
    pub detail: f32,
    pub swap: bool,
    pub flip: bool,
    /// drawing onto the map itself (its transparency, where data is missing, stays); otherwise
    /// onto a transparent overlay that gains opacity where something is drawn
    pub keep_alpha: bool,
}

/// Lay colour `c` with coverage `a` over a pixel.
#[inline]
fn blend_px(p: [f32; 4], c: [f32; 3], a: f32, keep_alpha: bool) -> [f32; 4] {
    if keep_alpha {
        return [p[0] + (c[0] - p[0]) * a, p[1] + (c[1] - p[1]) * a, p[2] + (c[2] - p[2]) * a, p[3]];
    }
    let na = a + p[3] * (1.0 - a);
    if na <= 1e-6 {
        return [0.0, 0.0, 0.0, 0.0];
    }
    let k = p[3] * (1.0 - a);
    [(c[0] * a + p[0] * k) / na, (c[1] * a + p[1] * k) / na, (c[2] * a + p[2] * k) / na, na]
}

impl Frame {
    fn px(&self, p: [f64; 2]) -> [f32; 2] {
        let (mut u, mut v) = (p[0], p[1]);
        if self.swap {
            std::mem::swap(&mut u, &mut v);
        }
        if self.flip {
            v = 1.0 - v;
        }
        // cell i covers fractions [i, i+1)/n with its centre on texture pixel i*detail
        let x = (u * self.gw as f64 - 0.5) * self.detail as f64 + 0.5;
        let y = (v * self.gh as f64 - 0.5) * self.detail as f64 + 0.5;
        [x as f32, y as f32]
    }
}

fn col(s: &str) -> [f32; 3] {
    lin3(parse_color(s).unwrap_or([0.5, 0.5, 0.5]))
}

/// Coverage buffer for one colour group, limited to a box.
struct Mask {
    x0: usize,
    y0: usize,
    w: usize,
    h: usize,
    a: Vec<f32>,
}

impl Mask {
    fn new(x0: usize, y0: usize, x1: usize, y1: usize) -> Mask {
        let w = x1.saturating_sub(x0);
        let h = y1.saturating_sub(y0);
        Mask { x0, y0, w, h, a: vec![0.0; w * h] }
    }
    fn clamp(&mut self) {
        for a in self.a.iter_mut() {
            *a = a.min(1.0);
        }
    }
}

fn bbox_px(parts: &[Vec<[f32; 2]>], pad: f32, iw: usize, ih: usize) -> Option<(usize, usize, usize, usize)> {
    let mut b = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
    for p in parts {
        for q in p {
            b[0] = b[0].min(q[0]);
            b[1] = b[1].min(q[1]);
            b[2] = b[2].max(q[0]);
            b[3] = b[3].max(q[1]);
        }
    }
    if !b[0].is_finite() {
        return None;
    }
    let x0 = (b[0] - pad).floor().max(0.0) as usize;
    let y0 = (b[1] - pad).floor().max(0.0) as usize;
    let x1 = ((b[2] + pad).ceil().max(0.0) as usize).min(iw);
    let y1 = ((b[3] + pad).ceil().max(0.0) as usize).min(ih);
    if x0 >= x1 || y0 >= y1 {
        return None;
    }
    Some((x0, y0, x1, y1))
}

/// Even-odd polygon coverage with 4 sub-rows per pixel and exact horizontal coverage, added
/// into the mask (sums are clamped later).
fn fill_polygon(m: &mut Mask, rings: &[Vec<[f32; 2]>]) {
    const SUB: usize = 4;
    let mut edges: Vec<([f32; 2], [f32; 2])> = Vec::new();
    for r in rings {
        if r.len() < 3 {
            continue;
        }
        for i in 0..r.len() {
            let a = r[i];
            let b = r[(i + 1) % r.len()];
            if a[1] != b[1] {
                edges.push(if a[1] < b[1] { (a, b) } else { (b, a) });
            }
        }
    }
    if edges.is_empty() || m.w == 0 {
        return;
    }
    edges.sort_by(|a, b| a.0[1].partial_cmp(&b.0[1]).unwrap_or(std::cmp::Ordering::Equal));
    let mut next = 0usize;
    let mut active: Vec<usize> = Vec::new();
    let mut xs: Vec<f32> = Vec::new();
    for row in 0..m.h {
        for s in 0..SUB {
            let yc = (m.y0 + row) as f32 + (s as f32 + 0.5) / SUB as f32;
            while next < edges.len() && edges[next].0[1] <= yc {
                active.push(next);
                next += 1;
            }
            active.retain(|&e| edges[e].1[1] > yc);
            xs.clear();
            for &e in &active {
                let (a, b) = edges[e];
                if a[1] <= yc && b[1] > yc {
                    xs.push(a[0] + (yc - a[1]) * (b[0] - a[0]) / (b[1] - a[1]));
                }
            }
            xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            let base = row * m.w;
            for pair in xs.chunks(2) {
                if pair.len() < 2 {
                    break;
                }
                let xa = (pair[0] - m.x0 as f32).max(0.0);
                let xb = (pair[1] - m.x0 as f32).min(m.w as f32);
                if xb <= xa {
                    continue;
                }
                let pa = xa.floor() as usize;
                let pb = (xb.ceil() as usize).min(m.w);
                for px in pa..pb {
                    let cov = (xb.min(px as f32 + 1.0) - xa.max(px as f32)).max(0.0);
                    m.a[base + px] += cov / SUB as f32;
                }
            }
        }
    }
}

/// A thick line with round ends and joins (max-combined into the mask).
fn stroke(m: &mut Mask, line: &[[f32; 2]], width: f32, closed: bool) {
    let hw = (width / 2.0).max(0.35);
    let n = line.len();
    if n == 0 || m.w == 0 || m.h == 0 {
        return;
    }
    let segs = if closed { n } else { n.saturating_sub(1).max(1) };
    let (mx1, my1) = ((m.x0 + m.w) as f32, (m.y0 + m.h) as f32);
    for i in 0..segs {
        let a = line[i];
        let b = if n == 1 { a } else { line[(i + 1) % n] };
        let fx0 = (a[0].min(b[0]) - hw - 1.0).floor().max(m.x0 as f32);
        let fy0 = (a[1].min(b[1]) - hw - 1.0).floor().max(m.y0 as f32);
        let fx1 = (a[0].max(b[0]) + hw + 2.0).ceil().min(mx1);
        let fy1 = (a[1].max(b[1]) + hw + 2.0).ceil().min(my1);
        if fx0 >= fx1 || fy0 >= fy1 {
            continue;
        }
        let (x0, y0, x1, y1) = (fx0 as usize, fy0 as usize, fx1 as usize, fy1 as usize);
        let d = [b[0] - a[0], b[1] - a[1]];
        let l2 = d[0] * d[0] + d[1] * d[1];
        for y in y0..y1 {
            for x in x0..x1 {
                let p = [x as f32 + 0.5 - a[0], y as f32 + 0.5 - a[1]];
                let t = if l2 > 0.0 { ((p[0] * d[0] + p[1] * d[1]) / l2).clamp(0.0, 1.0) } else { 0.0 };
                let q = [p[0] - d[0] * t, p[1] - d[1] * t];
                let dist = (q[0] * q[0] + q[1] * q[1]).sqrt();
                let cov = (hw + 0.5 - dist).clamp(0.0, 1.0);
                if cov > 0.0 {
                    let k = (y - m.y0) * m.w + (x - m.x0);
                    if cov > m.a[k] {
                        m.a[k] = cov;
                    }
                }
            }
        }
    }
}

pub const POINT_SHAPES: &[&str] = &["circle", "square", "triangle", "diamond"];

fn shape_points(shape: &str, c: [f32; 2], r: f32) -> Vec<[f32; 2]> {
    match shape {
        "square" => vec![[c[0] - r, c[1] - r], [c[0] + r, c[1] - r], [c[0] + r, c[1] + r], [c[0] - r, c[1] + r]],
        "triangle" => {
            let k = r * 1.25;
            vec![[c[0], c[1] - k], [c[0] + k * 0.866, c[1] + k * 0.5], [c[0] - k * 0.866, c[1] + k * 0.5]]
        }
        "diamond" => vec![[c[0], c[1] - r * 1.3], [c[0] + r * 1.3, c[1]], [c[0], c[1] + r * 1.3], [c[0] - r * 1.3, c[1]]],
        _ => (0..32)
            .map(|i| {
                let a = i as f32 / 32.0 * std::f32::consts::TAU;
                [c[0] + r * a.cos(), c[1] + r * a.sin()]
            })
            .collect(),
    }
}

/// Squared distance transform of one row/column (Felzenszwalb & Huttenlocher).
fn dt1(src: &[f32], out: &mut [f32], v: &mut [usize], z: &mut [f32]) {
    const INF: f32 = 1e20;
    let n = src.len();
    if n == 0 {
        return;
    }
    let mut k = 0usize;
    v[0] = 0;
    z[0] = -INF;
    z[1] = INF;
    for q in 1..n {
        let qf = q as f32;
        loop {
            let p = v[k];
            let pf = p as f32;
            let s = ((src[q] + qf * qf) - (src[p] + pf * pf)) / (2.0 * qf - 2.0 * pf);
            if s <= z[k] {
                if k == 0 {
                    v[0] = q;
                    z[0] = -INF;
                    z[1] = INF;
                    break;
                }
                k -= 1;
                continue;
            }
            k += 1;
            v[k] = q;
            z[k] = s;
            z[k + 1] = INF;
            break;
        }
    }
    k = 0;
    for q in 0..n {
        while z[k + 1] < q as f32 {
            k += 1;
        }
        let p = v[k];
        let d = q as f32 - p as f32;
        out[q] = d * d + src[p];
    }
}

/// Exact Euclidean distance (in pixels) from each cell to the nearest `target` cell.
fn distance_to(target: &[bool], w: usize, h: usize) -> Vec<f32> {
    const INF: f32 = 1e20;
    let mut f: Vec<f32> = target.iter().map(|&t| if t { 0.0 } else { INF }).collect();
    let n = w.max(h);
    let mut src = vec![0.0f32; n];
    let mut out = vec![0.0f32; n];
    let mut v = vec![0usize; n];
    let mut z = vec![0.0f32; n + 1];
    for x in 0..w {
        for y in 0..h {
            src[y] = f[y * w + x];
        }
        dt1(&src[..h], &mut out[..h], &mut v, &mut z);
        for y in 0..h {
            f[y * w + x] = out[y];
        }
    }
    for y in 0..h {
        src[..w].copy_from_slice(&f[y * w..(y + 1) * w]);
        dt1(&src[..w], &mut out[..w], &mut v, &mut z);
        for x in 0..w {
            f[y * w + x] = out[x].sqrt();
        }
    }
    f
}

/// Soften a coverage mask's edge over `fz` pixels each side of the edge, optionally ragged.
fn fuzz_mask(m: &mut Mask, fz: f32, irregular: f32, seed: u32) {
    if fz < 0.5 || m.w == 0 || m.h == 0 {
        return;
    }
    let inside: Vec<bool> = m.a.iter().map(|&a| a >= 0.5).collect();
    if !inside.iter().any(|&b| b) {
        return;
    }
    let outside: Vec<bool> = inside.iter().map(|&b| !b).collect();
    let d_out = distance_to(&inside, m.w, m.h); // outside cells: distance to the shape
    let d_in = distance_to(&outside, m.w, m.h); // inside cells: distance to the outside
    let noise = crate::clouds::Perlin::new(seed);
    let freq = 1.0 / (fz * 1.2).max(2.0);
    for y in 0..m.h {
        for x in 0..m.w {
            let k = y * m.w + x;
            let mut s = if inside[k] { d_in[k] - 0.5 } else { -(d_out[k] - 0.5) };
            if irregular > 0.0 {
                let gx = (m.x0 + x) as f32 * freq;
                let gy = (m.y0 + y) as f32 * freq;
                let n = noise.noise(gx, gy, 0.37) + 0.5 * noise.noise(gx * 2.1, gy * 2.1, 3.1);
                s += n * fz * irregular * 1.4;
            }
            let t = ((s + fz) / (2.0 * fz)).clamp(0.0, 1.0);
            m.a[k] = t * t * (3.0 - 2.0 * t);
        }
    }
}

/// Soften a mask by three box blurs of radius r (thin lines fade with it).
fn blur_mask(m: &mut Mask, r: usize) {
    if r == 0 || m.w == 0 || m.h == 0 {
        return;
    }
    let (w, h) = (m.w, m.h);
    let mut tmp = vec![0.0f32; w * h];
    for _ in 0..3 {
        for y in 0..h {
            let row = y * w;
            let mut acc: f32 = m.a[row..row + (r + 1).min(w)].iter().sum();
            for x in 0..w {
                let n = (x + r + 1).min(w) - x.saturating_sub(r);
                tmp[row + x] = acc / n as f32;
                if x + r + 1 < w {
                    acc += m.a[row + x + r + 1];
                }
                if x >= r {
                    acc -= m.a[row + x - r];
                }
            }
        }
        for x in 0..w {
            let mut acc: f32 = (0..(r + 1).min(h)).map(|y| tmp[y * w + x]).sum();
            for y in 0..h {
                let n = (y + r + 1).min(h) - y.saturating_sub(r);
                m.a[y * w + x] = acc / n as f32;
                if y + r + 1 < h {
                    acc += tmp[(y + r + 1) * w + x];
                }
                if y >= r {
                    acc -= tmp[(y - r) * w + x];
                }
            }
        }
    }
}

fn composite(img: &mut Img, m: &Mask, c: [f32; 3], opacity: f32, keep_alpha: bool) {
    if opacity <= 0.0 {
        return;
    }
    for y in 0..m.h {
        for x in 0..m.w {
            let a = m.a[y * m.w + x].clamp(0.0, 1.0) * opacity;
            if a <= 0.0 {
                continue;
            }
            let (ix, iy) = (m.x0 + x, m.y0 + y);
            let p = img.get(ix, iy);
            img.set(ix, iy, blend_px(p, c, a, keep_alpha));
        }
    }
}

/// Draw every visible layer onto `img` (an image (gw-1)*detail+1 wide).
pub fn draw_layers(img: &mut Img, layers: &[VectorLayer], fr: Frame) {
    let (iw, ih) = (img.w, img.h);
    let pt = iw.max(ih) as f32 / 500.0;
    let ka = fr.keep_alpha;
    for (li, layer) in layers.iter().enumerate() {
        let st = &layer.style;
        if !st.visible {
            continue;
        }
        let d = &layer.data;
        let feats = &layer.placed.features;
        // colour groups: one per unique value or class, or one for everything
        let ngroups = group_count(st);
        let group_color = |g: usize| -> [f32; 3] { col(&group_color(st, g)) };
        let px: Vec<Vec<Vec<[f32; 2]>>> = feats.iter().map(|f| f.parts.iter().map(|p| p.iter().map(|q| fr.px(*q)).collect()).collect()).collect();
        let fz = st.fuzz / 100.0 * iw.max(ih) as f32;
        let pad_fz = if fz > 0.0 { fz * (1.0 + st.fuzz_irregular * 1.5) + 2.0 } else { 0.0 };
        let lw0 = (st.line_width * pt).max(0.5);
        let ow = st.outline_width * pt;
        let pr0 = (st.point_size * pt * 0.5).max(0.8);
        let groups: Vec<usize> = feats.iter().map(|f| group_of(st, d, f)).collect();
        for kind in [Kind::Polygon, Kind::Line, Kind::Point] {
            if kind == Kind::Point && st.point_mode == "3d" {
                // drawn as spheres on the model instead
                continue;
            }
            for g in 0..ngroups {
                let members: Vec<usize> = (0..feats.len()).filter(|&i| feats[i].kind == kind && groups[i] == g).collect();
                if members.is_empty() {
                    continue;
                }
                let c = group_color(g);
                // graduated symbols: bigger points and wider lines for higher classes
                let gs = group_size(st, g);
                let (lw, pr) = (lw0 * gs, pr0 * gs);
                let pad = match kind {
                    Kind::Polygon => pad_fz.max(ow) + 2.0,
                    Kind::Line => lw + 2.0,
                    Kind::Point => (pr + ow) * 1.4 + 2.0,
                };
                let all: Vec<Vec<[f32; 2]>> = members.iter().flat_map(|&i| px[i].iter().cloned()).collect();
                let Some((x0, y0, x1, y1)) = bbox_px(&all, pad, iw, ih) else { continue };
                match kind {
                    Kind::Polygon => {
                        let mut m = Mask::new(x0, y0, x1, y1);
                        for &i in &members {
                            fill_polygon(&mut m, &px[i]);
                        }
                        m.clamp();
                        fuzz_mask(&mut m, fz, st.fuzz_irregular, 7 + li as u32 * 31 + g as u32);
                        composite(img, &m, c, st.fill_opacity, ka);
                        if ow > 0.0 {
                            let mut o = Mask::new(x0, y0, x1, y1);
                            for &i in &members {
                                for ring in &px[i] {
                                    stroke(&mut o, ring, ow, true);
                                }
                            }
                            if fz > 0.0 {
                                blur_mask(&mut o, (fz * 0.35).round() as usize);
                            }
                            composite(img, &o, col(&st.outline_color), st.line_opacity, ka);
                        }
                    }
                    Kind::Line => {
                        let mut m = Mask::new(x0, y0, x1, y1);
                        for &i in &members {
                            for line in &px[i] {
                                stroke(&mut m, line, lw, false);
                            }
                        }
                        composite(img, &m, c, st.line_opacity, ka);
                    }
                    Kind::Point => {
                        if ow > 0.0 {
                            let mut o = Mask::new(x0, y0, x1, y1);
                            for &i in &members {
                                for p in &px[i] {
                                    if let Some(q) = p.first() {
                                        fill_polygon(&mut o, &[shape_points(&st.point_shape, *q, pr + ow)]);
                                    }
                                }
                            }
                            o.clamp();
                            composite(img, &o, col(&st.outline_color), st.line_opacity, ka);
                        }
                        let mut m = Mask::new(x0, y0, x1, y1);
                        for &i in &members {
                            for p in &px[i] {
                                if let Some(q) = p.first() {
                                    fill_polygon(&mut m, &[shape_points(&st.point_shape, *q, pr)]);
                                }
                            }
                        }
                        m.clamp();
                        // points are drawn solid unless their opacity is turned down a lot
                        composite(img, &m, c, point_alpha(st), ka);
                    }
                }
            }
        }
    }
    // labels on top of every layer
    let mut placed_boxes: Vec<[f32; 4]> = Vec::new();
    for layer in layers {
        let st = &layer.style;
        if !st.visible || st.label_mode == "3d" {
            continue;
        }
        let Some(fi) = st.label_field.as_ref().and_then(|f| layer.data.field_index(f)) else { continue };
        let dot = (st.label_size * iw.max(ih) as f32 / 300.0).max(1.0);
        let th = dot * 7.0;
        let tc = col(&st.label_color);
        let hc = col(&st.label_halo_color);
        let pr = (st.point_size * pt * 0.5).max(0.8);
        for f in &layer.placed.features {
            let text = f.attrs.get(fi).cloned().unwrap_or_default();
            if text.trim().is_empty() {
                continue;
            }
            let parts: Vec<Vec<[f32; 2]>> = f.parts.iter().map(|p| p.iter().map(|q| fr.px(*q)).collect()).collect();
            let Some((cx0, cy0)) = label_anchor(f.kind, &parts, pr, th) else { continue };
            let tstyle = crate::text::TextStyle::new(st.label_bold, st.label_italic);
            let wdt = crate::text::label_width_styled(&st.label_font, &text, dot, tstyle);
            let boxed = |cx: f32, cy: f32| [cx - wdt / 2.0 - dot, cy - th / 2.0 - dot, cx + wdt / 2.0 + dot, cy + th / 2.0 + dot];
            let hits = |bx: &[f32; 4]| placed_boxes.iter().any(|b| b[0] < bx[2] && bx[0] < b[2] && b[1] < bx[3] && bx[1] < b[3]);
            // a point's label goes above it; when that spot is taken it tries the right, the
            // left and below before it is left out
            let mut spots = vec![(cx0, cy0)];
            if st.label_avoid_overlap && f.kind == Kind::Point {
                let py = cy0 + pr * 1.4 + th * 0.6 + 2.0;
                let side = wdt / 2.0 + pr * 1.4 + dot * 2.0;
                spots.extend([(cx0 + side, py), (cx0 - side, py), (cx0, py + pr * 1.4 + th * 0.6 + 2.0)]);
            }
            let Some((cx, cy, bx)) = spots.into_iter().map(|(x, y)| (x, y, boxed(x, y))).find(|(_, _, bx)| !st.label_avoid_overlap || !hits(bx)) else { continue };
            if bx[2] < 0.0 || bx[0] > iw as f32 || bx[3] < 0.0 || bx[1] > ih as f32 {
                continue;
            }
            placed_boxes.push(bx);
            crate::text::draw_label_styled(&st.label_font, &text, cx, cy + th / 2.0, dot, st.label_halo, tstyle, &mut |x, y, a, halo| {
                if x < 0 || y < 0 || x >= iw as isize || y >= ih as isize {
                    return;
                }
                let c = if halo { hc } else { tc };
                let p = img.get(x as usize, y as usize);
                img.set(x as usize, y as usize, blend_px(p, c, a, ka));
            });
        }
    }
}

impl Frame {
    /// Cell coordinates (column, row) in the current elevation grid.
    pub fn grid(&self, p: [f64; 2]) -> [f32; 2] {
        let q = self.px(p);
        let d = self.detail.max(1e-6);
        [(q[0] - 0.5) / d, (q[1] - 0.5) / d]
    }
}

/// A map position in some coordinate system → cell coordinates of the current grid.
pub fn world_to_grid(geo: &GeoRef, p: [f64; 2], from: Crs, fr: &Frame) -> [f32; 2] {
    let mut gcrs = geo.crs;
    if gcrs == Crs::Unknown && geo.looks_geographic() {
        gcrs = Crs::Geographic;
    }
    let q = reproject(p, from, gcrs);
    let u = (q[0] - geo.x0) / (geo.dx * geo.w.max(1) as f64);
    let v = (geo.y0 - q[1]) / (geo.dy * geo.h.max(1) as f64);
    fr.grid([u, v])
}

/// The colour a feature gets from its layer's symbology.
pub fn feature_color(st: &VectorStyle, d: &VectorData, f: &Feature) -> String {
    group_color(st, group_of(st, d, f))
}

/// 3D points and floating labels for layers set to show them on the model.
pub fn markers(layers: &[VectorLayer], fr: Frame) -> Vec<crate::render3d::Marker3D> {
    use crate::render3d::{FloatLabel, Marker3D, Point3D};
    let mut out = Vec::new();
    for layer in layers {
        let st = &layer.style;
        if !st.visible {
            continue;
        }
        let pts3d = st.point_mode != "map";
        let fi = if st.label_mode == "3d" { st.label_field.as_ref().and_then(|f| layer.data.field_index(f)) } else { None };
        if !pts3d && fi.is_none() {
            continue;
        }
        for f in &layer.placed.features {
            let label = fi.and_then(|i| f.attrs.get(i)).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).map(|text| FloatLabel {
                text,
                height: st.label_height,
                relative: true,
                line_color: st.label_line_color.clone(),
                line_width: st.label_line_width,
                line_alpha: st.label_line_alpha,
                dashed: st.label_dashed,
                text_color: st.label_color.clone(),
                text_size: st.label_size,
                font: st.label_font.clone(),
                bold: st.label_bold,
                italic: st.label_italic,
                halo: if st.label_halo { Some(st.label_halo_color.clone()) } else { None },
                background: if st.label_box { Some((st.label_box_color.clone(), st.label_box_opacity)) } else { None },
                avoid_overlap: st.label_avoid_overlap,
            });
            if f.kind == Kind::Point && pts3d {
                let g = group_of(st, &layer.data, f);
                let color = group_color(st, g);
                let size = st.point3d_size * group_size(st, g);
                for (k, part) in f.parts.iter().enumerate() {
                    let Some(p) = part.first() else { continue };
                    let g = fr.grid(*p);
                    out.push(Marker3D {
                        x: g[0],
                        y: g[1],
                        point: Some(Point3D { color: color.clone(), size, offset: st.point3d_offset, alpha: point_alpha(st) }),
                        label: if k == 0 { label.clone() } else { None },
                    });
                }
            } else if let Some(l) = label {
                let parts: Vec<Vec<[f32; 2]>> = f.parts.iter().map(|p| p.iter().map(|q| fr.grid(*q)).collect()).collect();
                let anchor = if f.kind == Kind::Point { parts.first().and_then(|p| p.first()).map(|p| (p[0], p[1])) } else { label_anchor(f.kind, &parts, 0.0, 0.0) };
                if let Some((x, y)) = anchor {
                    out.push(Marker3D { x, y, point: None, label: Some(l) });
                }
            }
        }
    }
    out
}

// ------------------------------------------------------------------ legend (ggplot2-style guides)

/// How the legend looks and where it goes (ggplot2 theme elements: legend.position,
/// legend.title, legend.text, legend.key, legend.background, legend.key.size...).
#[derive(Clone, Debug, PartialEq)]
pub struct LegendSettings {
    pub on_3d: bool,
    pub on_map: bool,
    /// right, left, top, bottom, topright, topleft, bottomright, bottomleft
    pub position: String,
    /// an overall heading above every guide (empty = none)
    pub title: String,
    pub font: String,
    pub text_size: f32,
    pub title_size: f32,
    pub text_color: String,
    pub background: String,
    pub background_alpha: f32,
    pub border: bool,
    pub border_color: String,
    /// the square behind each symbol (ggplot2 legend.key, grey95)
    pub key_background: String,
    pub key_size: f32,
    /// vertical, horizontal, or auto (horizontal at the top and bottom, as ggplot2)
    pub direction: String,
    /// distance from the picture's edge, in percent of its shorter side
    pub margin: f32,
    /// nudges right and up, in percent of the picture
    pub offset_x: f32,
    pub offset_y: f32,
    /// laid flat on the ground beside the 3D model
    pub on_ground: bool,
    /// which side of the model: n, s, e, w, ne, nw, se, sw
    pub ground_side: String,
    /// gap from the model, in percent of the model's longer side
    pub ground_distance: f32,
    /// slide along that side, in percent of the model's longer side
    pub ground_slide: f32,
    /// its longer side, in percent of the model's longer side
    pub ground_size: f32,
    /// turn on the ground, in degrees
    pub ground_angle: f32,
    /// a colour bar of the elevations when the surface is coloured by height, with its title and
    /// unit (written after each number)
    pub elevation: bool,
    pub elevation_title: String,
    pub elevation_unit: String,
    /// the height palette the bar shows (the Surface colour one, kept so saved projects show it)
    pub elevation_palette: String,
}

impl Default for LegendSettings {
    fn default() -> Self {
        LegendSettings {
            on_3d: false,
            on_map: false,
            position: "right".into(),
            title: String::new(),
            font: "Arial".into(),
            text_size: 1.0,
            title_size: 1.0,
            text_color: "grey10".into(),
            background: "white".into(),
            background_alpha: 0.9,
            border: false,
            border_color: "grey50".into(),
            key_background: "none".into(),
            key_size: 1.0,
            direction: "auto".into(),
            margin: 3.0,
            offset_x: 0.0,
            offset_y: 0.0,
            on_ground: false,
            ground_side: "s".into(),
            ground_distance: 6.0,
            ground_slide: 0.0,
            ground_size: 45.0,
            ground_angle: 0.0,
            elevation: false,
            elevation_title: "Elevation".into(),
            elevation_unit: "m".into(),
            elevation_palette: "default".into(),
        }
    }
}

pub const LEGEND_POSITIONS: &[(&str, &str)] = &[
    ("right", "Right"),
    ("left", "Left"),
    ("top", "Top"),
    ("bottom", "Bottom"),
    ("topright", "Inside, top right"),
    ("topleft", "Inside, top left"),
    ("bottomright", "Inside, bottom right"),
    ("bottomleft", "Inside, bottom left"),
];

#[derive(Clone, Debug, PartialEq)]
pub struct LegendItem {
    pub kind: Kind,
    pub fill: String,
    pub fill_alpha: f32,
    pub line: String,
    pub line_alpha: f32,
    /// line width or outline width, in map points
    pub line_width: f32,
    pub outline_width: f32,
    pub shape: String,
    /// graduated symbol size multiplier
    pub size: f32,
    pub fuzzy: bool,
    /// the label shown, and the automatic label it replaces
    pub label: String,
    pub auto_label: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LegendGuide {
    pub title: String,
    pub auto_title: String,
    pub items: Vec<LegendItem>,
    /// a continuous colour bar instead of separate entries (ggplot2 guide_colourbar)
    pub bar: Option<ColorBar>,
}

/// A colour bar: its colours from low to high (linear), and round values along it as
/// (place 0..1, label shown, automatic label).
#[derive(Clone, Debug, PartialEq)]
pub struct ColorBar {
    pub colors: Vec<[f32; 3]>,
    pub ticks: Vec<(f32, String, String)>,
}

impl LegendItem {
    /// A plain filled square (a raster value or class).
    pub fn area(fill: String, label: String, auto_label: String) -> LegendItem {
        LegendItem {
            kind: Kind::Polygon,
            fill,
            fill_alpha: 1.0,
            line: "none".into(),
            line_alpha: 0.0,
            line_width: 0.0,
            outline_width: 0.0,
            shape: "circle".into(),
            size: 1.0,
            fuzzy: false,
            label,
            auto_label,
        }
    }
}

/// Round values between lo and hi for a colour bar (about four to six of them).
pub fn nice_ticks(lo: f32, hi: f32) -> Vec<f32> {
    if !(hi > lo) || !lo.is_finite() || !hi.is_finite() {
        return vec![lo];
    }
    let step = crate::text::nice_length((hi - lo) / 4.0).max(1e-9);
    let mut v = (lo / step).ceil() * step;
    let mut out = Vec::new();
    while v <= hi + step * 1e-4 && out.len() < 12 {
        out.push(if v.abs() < step * 1e-6 { 0.0 } else { v });
        v += step;
    }
    out
}

#[derive(Clone, Debug, PartialEq)]
pub struct LegendSpec {
    pub settings: LegendSettings,
    pub guides: Vec<LegendGuide>,
}

/// A layer's guide: its automatic title and entries (before your edits).
pub fn legend_guide(l: &VectorLayer) -> LegendGuide {
    let st = &l.style;
    let d = &l.data;
    let (np, nl, npg) = d.counts();
    let kind = if npg > 0 {
        Kind::Polygon
    } else if nl > 0 {
        Kind::Line
    } else {
        Kind::Point
    };
    let _ = np;
    let base_name = d.name.rsplit_once('.').map(|(a, _)| a.to_string()).unwrap_or_else(|| d.name.clone());
    let item = |fill: String, label: String, size: f32| LegendItem {
        kind,
        fill: fill.clone(),
        fill_alpha: if kind == Kind::Point { point_alpha(st) } else { st.fill_opacity },
        line: if kind == Kind::Line { fill } else { st.outline_color.clone() },
        line_alpha: st.line_opacity,
        line_width: st.line_width,
        outline_width: st.outline_width,
        shape: st.point_shape.clone(),
        size,
        fuzzy: st.fuzz > 0.0,
        label: label.clone(),
        auto_label: label,
    };
    let (auto_title, items): (String, Vec<LegendItem>) = if let Some(c) = &st.classify {
        let labels = c.labels();
        (c.field.clone(), labels.into_iter().enumerate().map(|(k, lab)| item(c.colors.get(k).cloned().unwrap_or_default(), lab, c.size_of(k))).collect())
    } else if let Some(f) = &st.color_by {
        (f.clone(), st.categories.iter().take(60).map(|(k, c)| item(c.clone(), if k.is_empty() { "(empty)".into() } else { k.clone() }, 1.0)).collect())
    } else {
        (String::new(), vec![item(st.color.clone(), base_name, 1.0)])
    };
    let mut items = items;
    for it in items.iter_mut() {
        if let Some((_, lab)) = st.legend_labels.iter().find(|(k, _)| *k == it.auto_label) {
            it.label = lab.clone();
        }
    }
    let title = if st.legend_title.is_empty() { auto_title.clone() } else { st.legend_title.clone() };
    LegendGuide { title, auto_title, items, bar: None }
}

/// The legend for the visible layers that are in it (None when it has nothing to show).
pub fn legend_spec(layers: &[VectorLayer], s: &LegendSettings, first: Vec<LegendGuide>) -> Option<LegendSpec> {
    let mut guides = first;
    guides.extend(layers.iter().filter(|l| l.style.visible && l.style.legend_show).map(legend_guide));
    if guides.is_empty() {
        return None;
    }
    Some(LegendSpec { settings: s.clone(), guides })
}

fn fill_rect(img: &mut Img, x0: f32, y0: f32, x1: f32, y1: f32, c: [f32; 3], a: f32) {
    let (xa, ya) = (x0.floor().max(0.0) as usize, y0.floor().max(0.0) as usize);
    let (xb, yb) = ((x1.ceil().max(0.0) as usize).min(img.w), (y1.ceil().max(0.0) as usize).min(img.h));
    for y in ya..yb {
        for x in xa..xb {
            // partial coverage at the edges
            let cx = ((x as f32 + 1.0).min(x1) - (x as f32).max(x0)).clamp(0.0, 1.0);
            let cy = ((y as f32 + 1.0).min(y1) - (y as f32).max(y0)).clamp(0.0, 1.0);
            let p = img.get(x, y);
            img.set(x, y, blend_px(p, c, a * cx * cy, false));
        }
    }
}

/// Draw the legend onto a finished picture or map at its chosen place. Returns the box it
/// covers (x0, y0, x1, y1).
pub fn draw_legend(img: &mut Img, spec: &LegendSpec) -> Option<[usize; 4]> {
    let m = img.w.min(img.h) as f32;
    let b = draw_legend_at(img, spec, m, None);
    let x0 = b[0].max(0.0) as usize;
    let y0 = b[1].max(0.0) as usize;
    Some([x0.min(img.w), y0.min(img.h), (b[2].ceil().max(0.0) as usize).min(img.w), (b[3].ceil().max(0.0) as usize).min(img.h)])
}

/// The legend as a picture of its own (transparent outside its box), for laying it on the
/// ground beside the model. `m` sets its scale like the shorter side of a picture.
pub fn legend_image(spec: &LegendSpec, m: f32) -> Img {
    let b = draw_legend_at(&mut Img::new(1, 1, [0.0; 4]), spec, m, Some([0.0, 0.0]));
    let (w, h) = ((b[2] - b[0]).ceil().max(1.0) as usize, (b[3] - b[1]).ceil().max(1.0) as usize);
    let mut img = Img::new(w, h, [0.0, 0.0, 0.0, 0.0]);
    draw_legend_at(&mut img, spec, m, Some([0.0, 0.0]));
    img
}

/// Draw the legend scaled for a picture whose shorter side is `m`, at `origin` (top-left) or at
/// its chosen position. Returns its box.
pub fn draw_legend_at(img: &mut Img, spec: &LegendSpec, m: f32, origin: Option<[f32; 2]>) -> [f32; 4] {
    use crate::text::{draw_label, label_width};
    let s = &spec.settings;
    let (w, h) = (img.w as f32, img.h as f32);
    // ggplot2 proportions: labels 0.8 of the title size, keys 1.2 lines tall
    let lab_px = (m / 48.0 * s.text_size).max(7.0);
    let title_px = lab_px * 1.25 * s.title_size;
    let dot_l = lab_px / (7.0 * 1.45);
    let dot_t = title_px / (7.0 * 1.45);
    let key = lab_px * 1.6 * s.key_size;
    let pad = lab_px * 0.6;
    let gap = lab_px * 0.5;
    let row_gap = lab_px * 0.15;
    let guide_gap = lab_px * 0.9;
    // colour bars: five keys long, as ggplot2's guide_colourbar
    let bar_len = key * 5.0;
    let bar_th = key * 0.9;
    // a side-by-side bar is long enough for its labels not to touch
    let hbar = |b: &ColorBar, lw: f32| bar_len.max((b.ticks.len().max(2) - 1) as f32 * (lw + gap * 1.5));
    let horizontal = match s.direction.as_str() {
        "horizontal" => true,
        "vertical" => false,
        _ => s.position == "top" || s.position == "bottom",
    };
    let tw = |t: &str, dot: f32| if t.is_empty() { 0.0 } else { label_width(&s.font, t, dot) };
    // size of each guide
    let mut sizes = Vec::new();
    for g in &spec.guides {
        let title_h = if g.title.is_empty() { 0.0 } else { title_px + gap * 0.8 };
        let (gw, gh) = if let Some(b) = &g.bar {
            let lw = b.ticks.iter().map(|t| tw(&t.1, dot_l)).fold(0.0, f32::max);
            if horizontal {
                ((hbar(b, lw) + lw).max(tw(&g.title, dot_t)), title_h + bar_th + gap * 0.4 + lab_px * 1.1)
            } else {
                ((bar_th + gap + lw).max(tw(&g.title, dot_t)), title_h + bar_len + lab_px * 0.8)
            }
        } else if horizontal {
            let items_w: f32 = g.items.iter().map(|it| key + gap + tw(&it.label, dot_l) + guide_gap * 0.6).sum::<f32>() - guide_gap * 0.6;
            (items_w.max(tw(&g.title, dot_t)), title_h + key)
        } else {
            let lw = g.items.iter().map(|it| tw(&it.label, dot_l)).fold(0.0, f32::max);
            let n = g.items.len() as f32;
            ((key + gap + lw).max(tw(&g.title, dot_t)), title_h + n * key + (n - 1.0).max(0.0) * row_gap)
        };
        sizes.push((gw, gh));
    }
    let head_h = if s.title.is_empty() { 0.0 } else { title_px * 1.1 + gap };
    let head_w = tw(&s.title, dot_t * 1.1);
    let (bw, bh) = if horizontal {
        let ww: f32 = sizes.iter().map(|s| s.0).sum::<f32>() + guide_gap * (sizes.len() as f32 - 1.0);
        (ww.max(head_w) + 2.0 * pad, sizes.iter().map(|s| s.1).fold(0.0, f32::max) + head_h + 2.0 * pad)
    } else {
        let hh: f32 = sizes.iter().map(|s| s.1).sum::<f32>() + guide_gap * (sizes.len() as f32 - 1.0);
        (sizes.iter().map(|s| s.0).fold(0.0, f32::max).max(head_w) + 2.0 * pad, hh + head_h + 2.0 * pad)
    };
    let margin = m * s.margin.max(0.0) / 100.0;
    let (bx, by) = match origin {
        Some(o) => (o[0], o[1]),
        None => {
            let (bx, by) = match s.position.as_str() {
                "left" => (margin, (h - bh) / 2.0),
                "top" => ((w - bw) / 2.0, margin),
                "bottom" => ((w - bw) / 2.0, h - margin - bh),
                "topright" => (w - margin - bw, margin),
                "topleft" => (margin, margin),
                "bottomright" => (w - margin - bw, h - margin - bh),
                "bottomleft" => (margin, h - margin - bh),
                _ => (w - margin - bw, (h - bh) / 2.0),
            };
            // nudges: right and up, in percent of the picture; kept inside it
            let bx = bx + s.offset_x / 100.0 * w;
            let by = by - s.offset_y / 100.0 * h;
            (bx.clamp(0.0, (w - bw).max(0.0)), by.clamp(0.0, (h - bh).max(0.0)))
        }
    };
    let bgc = col(&s.background);
    fill_rect(img, bx, by, bx + bw, by + bh, bgc, s.background_alpha.clamp(0.0, 1.0));
    if s.border {
        let bc = col(&s.border_color);
        let t = (lab_px / 12.0).max(1.0);
        fill_rect(img, bx, by, bx + bw, by + t, bc, 1.0);
        fill_rect(img, bx, by + bh - t, bx + bw, by + bh, bc, 1.0);
        fill_rect(img, bx, by, bx + t, by + bh, bc, 1.0);
        fill_rect(img, bx + bw - t, by, bx + bw, by + bh, bc, 1.0);
    }
    let tc = col(&s.text_color);
    let mut text = |img: &mut Img, t: &str, x: f32, base: f32, dot: f32| {
        // draw_label centres text on x; legends are left-aligned
        let cx = x + label_width(&s.font, t, dot) / 2.0;
        draw_label(&s.font, t, cx, base, dot, false, &mut |px, py, a, _| {
            if px < 0 || py < 0 || px >= img.w as isize || py >= img.h as isize {
                return;
            }
            let p = img.get(px as usize, py as usize);
            img.set(px as usize, py as usize, blend_px(p, tc, a, false));
        });
    };
    let (mut cx, mut cy) = (bx + pad, by + pad);
    if !s.title.is_empty() {
        text(img, &s.title, cx, cy + title_px * 1.1 * 0.8, dot_t * 1.1);
        cy += head_h;
    }
    let pt = m / 420.0;
    let kb = col(&s.key_background);
    for (gi, g) in spec.guides.iter().enumerate() {
        let (gx, gy) = (cx, cy);
        let mut y = gy;
        if !g.title.is_empty() {
            text(img, &g.title, gx, y + title_px * 0.8, dot_t);
            y += title_px + gap * 0.8;
        }
        let mut x = gx;
        if let Some(b) = &g.bar {
            let lw = b.ticks.iter().map(|t| tw(&t.1, dot_l)).fold(0.0, f32::max);
            let n = b.colors.len().max(1);
            let at = |t: f32| b.colors.get(((t.clamp(0.0, 1.0) * (n - 1) as f32).round() as usize).min(n - 1)).copied().unwrap_or([0.5; 3]);
            let tick_w = (lab_px / 14.0).max(1.0);
            let white = [1.0f32, 1.0, 1.0];
            if horizontal {
                let (x0, y0) = (gx + lw / 2.0, y);
                let bar_len = hbar(b, lw);
                let mut px = x0.floor();
                while px < x0 + bar_len {
                    let (a, e) = (px.max(x0), (px + 1.0).min(x0 + bar_len));
                    fill_rect(img, a, y0, e, y0 + bar_th, at(((a + e) / 2.0 - x0) / bar_len), 1.0);
                    px += 1.0;
                }
                for (p, lab, _) in &b.ticks {
                    let tx = x0 + p.clamp(0.0, 1.0) * bar_len;
                    fill_rect(img, tx - tick_w / 2.0, y0, tx + tick_w / 2.0, y0 + bar_th * 0.22, white, 1.0);
                    fill_rect(img, tx - tick_w / 2.0, y0 + bar_th * 0.78, tx + tick_w / 2.0, y0 + bar_th, white, 1.0);
                    text(img, lab, tx - tw(lab, dot_l) / 2.0, y0 + bar_th + gap * 0.4 + lab_px * 0.85, dot_l);
                }
            } else {
                let (x0, y0) = (gx, y + lab_px * 0.4);
                let mut py = y0.floor();
                while py < y0 + bar_len {
                    let (a, e) = (py.max(y0), (py + 1.0).min(y0 + bar_len));
                    // high values at the top
                    fill_rect(img, x0, a, x0 + bar_th, e, at(1.0 - ((a + e) / 2.0 - y0) / bar_len), 1.0);
                    py += 1.0;
                }
                for (p, lab, _) in &b.ticks {
                    let ty = y0 + (1.0 - p.clamp(0.0, 1.0)) * bar_len;
                    fill_rect(img, x0, ty - tick_w / 2.0, x0 + bar_th * 0.22, ty + tick_w / 2.0, white, 1.0);
                    fill_rect(img, x0 + bar_th * 0.78, ty - tick_w / 2.0, x0 + bar_th, ty + tick_w / 2.0, white, 1.0);
                    text(img, lab, x0 + bar_th + gap, ty + lab_px * 0.38, dot_l);
                }
            }
        }
        for it in &g.items {
            // optional key background (behind area symbols only), then the symbol
            if it.kind == Kind::Polygon && !matches!(s.key_background.trim(), "" | "none" | "NA") {
                fill_rect(img, x, y, x + key, y + key, kb, 1.0);
            }
            let mut mk = Mask::new(x.floor().max(0.0) as usize, y.floor().max(0.0) as usize, ((x + key).ceil() as usize).min(img.w), ((y + key).ceil() as usize).min(img.h));
            let (kx, ky) = (x + key / 2.0, y + key / 2.0);
            match it.kind {
                Kind::Polygon => {
                    // the area fills its whole key square, so no lighter rim shows on dark legends
                    let i = if it.outline_width > 0.0 { (it.outline_width * pt).clamp(0.6, key * 0.15) / 2.0 } else { 0.0 };
                    fill_polygon(&mut mk, &[vec![[x + i, y + i], [x + key - i, y + i], [x + key - i, y + key - i], [x + i, y + key - i]]]);
                    mk.clamp();
                    if it.fuzzy {
                        fuzz_mask(&mut mk, key * 0.18, 0.0, 1);
                    }
                    composite(img, &mk, col(&it.fill), it.fill_alpha, false);
                    if it.outline_width > 0.0 {
                        let mut o = Mask::new(mk.x0, mk.y0, mk.x0 + mk.w, mk.y0 + mk.h);
                        let ring = vec![[x + i, y + i], [x + key - i, y + i], [x + key - i, y + key - i], [x + i, y + key - i]];
                        stroke(&mut o, &ring, (it.outline_width * pt).clamp(0.6, key * 0.15), true);
                        composite(img, &o, col(&it.line), it.line_alpha, false);
                    }
                }
                Kind::Line => {
                    let lw = (it.line_width * pt * it.size).clamp(0.8, key * 0.6);
                    stroke(&mut mk, &[[x + key * 0.08, ky], [x + key * 0.92, ky]], lw, false);
                    composite(img, &mk, col(&it.fill), it.line_alpha, false);
                }
                Kind::Point => {
                    let r = (key * 0.22 * it.size).clamp(1.0, key * 0.4);
                    if it.outline_width > 0.0 {
                        let mut o = Mask::new(mk.x0, mk.y0, mk.x0 + mk.w, mk.y0 + mk.h);
                        fill_polygon(&mut o, &[shape_points(&it.shape, [kx, ky], r + (it.outline_width * pt).min(r * 0.4).max(0.6))]);
                        o.clamp();
                        composite(img, &o, col(&it.line), it.line_alpha, false);
                    }
                    fill_polygon(&mut mk, &[shape_points(&it.shape, [kx, ky], r)]);
                    mk.clamp();
                    composite(img, &mk, col(&it.fill), it.fill_alpha, false);
                }
            }
            text(img, &it.label, x + key + gap, y + key / 2.0 + lab_px * 0.38, dot_l);
            if horizontal {
                x += key + gap + tw(&it.label, dot_l) + guide_gap * 0.6;
            } else {
                y += key + row_gap;
            }
        }
        if horizontal {
            cx += sizes[gi].0 + guide_gap;
        } else {
            cy += sizes[gi].1 + guide_gap;
        }
    }
    [bx, by, bx + bw, by + bh]
}

/// The code arguments for classified symbols (the breaks are written out, so the code gives the
/// same classes whatever the method).
fn classify_code(c: &Classify) -> String {
    let f = |x: f64| {
        let s = format!("{:.6}", x);
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    };
    let breaks: Vec<String> = c.breaks.iter().map(|b| f(*b)).collect();
    let cols: Vec<String> = c.colors.iter().map(|k| format!("\"{k}\"")).collect();
    let mut a = format!(
        ",\n    classify_field = \"{}\", method = \"{}\", ramp = \"{}\",\n    breaks = c({}),\n    colors = c({})",
        c.field,
        c.method,
        c.ramp,
        breaks.join(", "),
        cols.join(", ")
    );
    if c.graduated {
        a += &format!(", size_range = c({}, {})", f(c.size_min as f64), f(c.size_max as f64));
    }
    a
}

/// The code line that puts a layer's 3D points and floating labels on the model.
pub fn to_code_3d(l: &VectorLayer, zscale: f32) -> Option<String> {
    let s = &l.style;
    let (np, _, _) = l.data.counts();
    let points = s.point_mode != "map" && np > 0;
    let labels = s.label_mode == "3d" && s.label_field.is_some();
    if !s.visible || (!points && !labels) {
        return None;
    }
    let q = |t: &str| format!("\"{}\"", t.replace('"', "'"));
    let n = |v: f32| {
        let r = (v * 1000.0).round() / 1000.0;
        if r == r.trunc() {
            format!("{}", r as i64)
        } else {
            format!("{r}")
        }
    };
    let mut a = format!("{}, heightmap = hm, zscale = {}", q(&l.data.path), n(zscale));
    if points {
        a += &format!(",\n  points = TRUE, point_size = {}, offset = {}, fill_opacity = {}", n(s.point3d_size), n(s.point3d_offset), n(s.fill_opacity));
        if let Some(c) = &s.classify {
            a += &classify_code(c);
        } else if let Some(f) = &s.color_by {
            let vals: Vec<String> = s.categories.iter().take(40).map(|(k, _)| q(k)).collect();
            let cols: Vec<String> = s.categories.iter().take(40).map(|(_, c)| q(c)).collect();
            a += &format!(", color_field = {}, values = c({}), colors = c({})", q(f), vals.join(", "), cols.join(", "));
        } else {
            a += &format!(", color = {}", q(&s.color));
        }
    } else {
        a += ", points = FALSE";
    }
    if labels {
        a += &format!(
            ",\n  label_field = {}, height = {}, linecolor = {}, linewidth = {}, linealpha = {}, dashed = {},\n  textcolor = {}, textsize = {}, font = {}, halo_color = {}, background = {}, background_alpha = {}",
            q(s.label_field.as_deref().unwrap_or("")),
            n(s.label_height),
            q(&s.label_line_color),
            n(s.label_line_width),
            n(s.label_line_alpha),
            if s.label_dashed { "TRUE" } else { "FALSE" },
            q(&s.label_color),
            n(s.label_size),
            q(&s.label_font),
            if s.label_halo { q(&s.label_halo_color) } else { "NULL".into() },
            if s.label_box { q(&s.label_box_color) } else { "NULL".into() },
            n(s.label_box_opacity)
        );
        if s.label_bold || s.label_italic {
            a += &format!(", fonttype = \"{}\"", crate::text::TextStyle::new(s.label_bold, s.label_italic).fonttype());
        }
    }
    Some(format!("render_vector_3d({a})"))
}

/// Where a label's centre goes: above a point, halfway along a line, at a polygon's centre.
fn label_anchor(kind: Kind, parts: &[Vec<[f32; 2]>], pr: f32, th: f32) -> Option<(f32, f32)> {
    match kind {
        Kind::Point => {
            let p = parts.first()?.first()?;
            Some((p[0], p[1] - pr * 1.4 - th * 0.6 - 2.0))
        }
        Kind::Line => {
            let l = parts.iter().max_by(|a, b| line_len(a).partial_cmp(&line_len(b)).unwrap_or(std::cmp::Ordering::Equal))?;
            let half = line_len(l) / 2.0;
            let mut acc = 0.0;
            for s in l.windows(2) {
                let d = ((s[1][0] - s[0][0]).powi(2) + (s[1][1] - s[0][1]).powi(2)).sqrt();
                if acc + d >= half && d > 0.0 {
                    let t = (half - acc) / d;
                    return Some((s[0][0] + (s[1][0] - s[0][0]) * t, s[0][1] + (s[1][1] - s[0][1]) * t));
                }
                acc += d;
            }
            l.first().map(|p| (p[0], p[1]))
        }
        Kind::Polygon => {
            // area-weighted centre of the largest ring
            let r = parts.iter().max_by(|a, b| ring_area(a).abs().partial_cmp(&ring_area(b).abs()).unwrap_or(std::cmp::Ordering::Equal))?;
            let a = ring_area(r);
            if a.abs() < 1e-6 {
                let n = r.len().max(1) as f32;
                return Some((r.iter().map(|p| p[0]).sum::<f32>() / n, r.iter().map(|p| p[1]).sum::<f32>() / n));
            }
            let (mut cx, mut cy) = (0.0f32, 0.0f32);
            for i in 0..r.len() {
                let p = r[i];
                let q = r[(i + 1) % r.len()];
                let k = p[0] * q[1] - q[0] * p[1];
                cx += (p[0] + q[0]) * k;
                cy += (p[1] + q[1]) * k;
            }
            Some((cx / (6.0 * a), cy / (6.0 * a)))
        }
    }
}

fn line_len(l: &[[f32; 2]]) -> f32 {
    l.windows(2).map(|s| ((s[1][0] - s[0][0]).powi(2) + (s[1][1] - s[0][1]).powi(2)).sqrt()).sum()
}

fn ring_area(r: &[[f32; 2]]) -> f32 {
    let mut a = 0.0;
    for i in 0..r.len() {
        let p = r[i];
        let q = r[(i + 1) % r.len()];
        a += p[0] * q[1] - q[0] * p[1];
    }
    a / 2.0
}

/// Make the map bigger by `detail` pixels per cell so lines and labels stay sharp
/// ((w-1)*detail+1 wide, lined up with the elevation cells).
pub fn upscale(img: &Img, detail: usize) -> Img {
    if detail <= 1 {
        return img.clone();
    }
    img.resized((img.w - 1) * detail + 1, (img.h - 1) * detail + 1)
}

/// The script line that draws a layer with the same look.
pub fn to_code(l: &VectorLayer, detail: usize) -> String {
    format!("add_overlay(generate_vector_overlay({}))", style_args(l, detail))
}

/// The code line that puts a layer, with its whole look, in the panel's Vector layers list (so a
/// saved project brings back its legend, 3D points and floating labels).
pub fn to_code_layer(l: &VectorLayer) -> String {
    let s = &l.style;
    let q = |t: &str| format!("\"{}\"", t.replace('"', "'"));
    let n = |v: f32| {
        let r = (v * 1000.0).round() / 1000.0;
        if r == r.trunc() {
            format!("{}", r as i64)
        } else {
            format!("{r}")
        }
    };
    let b = |v: bool| if v { "TRUE" } else { "FALSE" };
    let mut a = style_args(l, 1);
    if !s.visible {
        a += ", visible = FALSE";
    }
    a += &format!(",\n    point_mode = {}, point3d_size = {}, point3d_offset = {}", q(&s.point_mode), n(s.point3d_size), n(s.point3d_offset));
    if let Some(f) = &s.label_field {
        if s.label_mode == "3d" {
            a += &format!(
                ",\n    label_field = {}, label_mode = \"3d\", label_height = {}, font = {}, text_size = {}, text_color = {}, halo = {}, halo_color = {},\n    label_linecolor = {}, label_linewidth = {}, label_linealpha = {}, label_dashed = {}, label_background = {}, label_background_alpha = {}",
                q(f),
                n(s.label_height),
                q(&s.label_font),
                n(s.label_size),
                q(&s.label_color),
                b(s.label_halo),
                q(&s.label_halo_color),
                q(&s.label_line_color),
                n(s.label_line_width),
                n(s.label_line_alpha),
                b(s.label_dashed),
                if s.label_box { q(&s.label_box_color) } else { "NULL".into() },
                n(s.label_box_opacity)
            );
            if !s.label_avoid_overlap {
                a += ", avoid_overlap = FALSE";
            }
            if s.label_bold || s.label_italic {
                a += &format!(", fonttype = \"{}\"", crate::text::TextStyle::new(s.label_bold, s.label_italic).fonttype());
            }
        }
    }
    if !s.legend_show {
        a += ", legend_show = FALSE";
    }
    if !s.legend_title.is_empty() {
        a += &format!(", legend_title = {}", q(&s.legend_title));
    }
    if !s.legend_labels.is_empty() {
        let keys: Vec<String> = s.legend_labels.iter().map(|(k, _)| q(k)).collect();
        let labs: Vec<String> = s.legend_labels.iter().map(|(_, v)| q(v)).collect();
        a += &format!(",\n    legend_keys = c({}), legend_labels = c({})", keys.join(", "), labs.join(", "));
    }
    format!("add_vector_layer({a})")
}

/// The code line for the panel's legend.
pub fn legend_to_code(s: &LegendSettings) -> String {
    let q = |t: &str| format!("\"{}\"", t.replace('"', "'"));
    let n = |v: f32| {
        let r = (v * 1000.0).round() / 1000.0;
        if r == r.trunc() {
            format!("{}", r as i64)
        } else {
            format!("{r}")
        }
    };
    let b = |v: bool| if v { "TRUE" } else { "FALSE" };
    format!(
        "render_legend(on_3d = {}, on_map = {}, on_ground = {}, position = {}, direction = {}, title = {}, font = {},\n  text_size = {}, title_size = {}, key_size = {}, text_color = {}, background = {}, background_alpha = {}, border = {}, border_color = {},\n  key_background = {}, margin = {}, offset_x = {}, offset_y = {}, ground_side = {}, ground_distance = {}, ground_slide = {}, ground_size = {}, ground_angle = {}{})",
        b(s.on_3d),
        b(s.on_map),
        b(s.on_ground),
        q(&s.position),
        q(&s.direction),
        q(&s.title),
        q(&s.font),
        n(s.text_size),
        n(s.title_size),
        n(s.key_size),
        q(&s.text_color),
        q(&s.background),
        n(s.background_alpha),
        b(s.border),
        q(&s.border_color),
        q(&s.key_background),
        n(s.margin),
        n(s.offset_x),
        n(s.offset_y),
        q(&s.ground_side),
        n(s.ground_distance),
        n(s.ground_slide),
        n(s.ground_size),
        n(s.ground_angle),
        if s.elevation { format!(",\n  elevation = TRUE, elevation_title = {}, elevation_unit = {}, elevation_palette = {}", q(&s.elevation_title), q(&s.elevation_unit), q(&s.elevation_palette)) } else { String::new() }
    )
}

/// The arguments that describe a layer's file and look (shared by the overlay and panel lines).
fn style_args(l: &VectorLayer, detail: usize) -> String {
    let s = &l.style;
    let q = |t: &str| format!("\"{}\"", t.replace('"', "'"));
    let n = |v: f32| {
        let r = (v * 1000.0).round() / 1000.0;
        if r == r.trunc() {
            format!("{}", r as i64)
        } else {
            format!("{r}")
        }
    };
    let mut a = format!("{}, heightmap = hm", q(&l.data.path));
    if let Some(c) = &s.classify {
        a += &classify_code(c);
    } else if let Some(f) = &s.color_by {
        if s.categories.len() <= 40 {
            let vals: Vec<String> = s.categories.iter().map(|(k, _)| q(k)).collect();
            let cols: Vec<String> = s.categories.iter().map(|(_, c)| q(c)).collect();
            a += &format!(",\n    color_field = {}, values = c({}),\n    colors = c({})", q(f), vals.join(", "), cols.join(", "));
        } else {
            a += &format!(",\n    color_field = {}, palette = {}", q(f), q(&s.palette));
        }
    } else {
        a += &format!(", color = {}", q(&s.color));
    }
    a += &format!(
        ",\n    outline_color = {}, fill_opacity = {}, line_opacity = {}, linewidth = {}, outline_width = {}, point_size = {}, point_shape = {}",
        q(&s.outline_color),
        n(s.fill_opacity),
        n(s.line_opacity),
        n(s.line_width),
        n(s.outline_width),
        n(s.point_size),
        q(&s.point_shape)
    );
    if s.fuzz > 0.0 {
        a += &format!(", fuzz = {}, fuzz_irregular = {}", n(s.fuzz), n(s.fuzz_irregular));
    }
    if s.point_mode == "3d" {
        a += ", draw_points = FALSE";
    }
    if let Some(f) = s.label_field.as_ref().filter(|_| s.label_mode != "3d") {
        a += &format!(
            ",\n    label_field = {}, font = {}, text_size = {}, text_color = {}, halo = {}, halo_color = {}, avoid_overlap = {}",
            q(f),
            q(&s.label_font),
            n(s.label_size),
            q(&s.label_color),
            if s.label_halo { "TRUE" } else { "FALSE" },
            q(&s.label_halo_color),
            if s.label_avoid_overlap { "TRUE" } else { "FALSE" }
        );
        if s.label_bold || s.label_italic {
            a += &format!(", fonttype = \"{}\"", crate::text::TextStyle::new(s.label_bold, s.label_italic).fonttype());
        }
    }
    if detail > 1 {
        a += &format!(", resolution_multiply = {detail}");
    }
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_point_layer_loads_empty_and_keys_its_classes() {
        let dir = crate::vfs::temp_dir().join(format!("sod_points_key_{}", std::process::id()));
        let _ = crate::vfs::create_dir_all(&dir);
        let f = dir.join("new.geojson");
        let mut d = VectorData { name: "new".into(), path: String::new(), fields: vec!["name".into(), "class".into()], features: Vec::new(), crs: Crs::Geographic };
        write_points_geojson(&d, &f).unwrap();
        // a new, empty point file opens (it used to be refused as having no features)
        let empty = load(&f).expect("an empty point file opens");
        assert!(empty.features.is_empty());
        for (name, class) in [("A", "well"), ("B", "village"), ("C", "well")] {
            d.features.push(Feature { kind: Kind::Point, parts: vec![vec![[-11.5, 18.4]]], attrs: vec![name.into(), class.into()] });
        }
        write_points_geojson(&d, &f).unwrap();
        let back = load(&f).unwrap();
        let mut style = VectorStyle { color_by: Some("class".into()), ..VectorStyle::default() };
        style.refresh_categories(&back);
        let layer = VectorLayer { placed: Arc::new(place(&back, None, (100, 100), &mut None)), data: Arc::new(back), style };
        let g = legend_guide(&layer);
        let labels: Vec<&str> = g.items.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(labels, vec!["well", "village"]);
        assert!(g.items.iter().all(|i| i.kind == Kind::Point));
    }

    #[test]
    fn made_points_round_trip() {
        let dir = crate::vfs::temp_dir().join(format!("sod_points_{}", std::process::id()));
        let _ = crate::vfs::create_dir_all(&dir);
        // a grid in Web Mercator, and one with no map position
        let geo = GeoRef { x0: -17_000_000.0, y0: 7_900_000.0, dx: 16.6, dy: 16.6, w: 500, h: 500, crs: Crs::WebMercator };
        for (crs, p, g) in [(Crs::WebMercator, [-17_000_000.0 + 16.6 * 125.0, 7_900_000.0 - 16.6 * 250.0], Some(&geo)), (Crs::Cells, [125.0, -250.0], None)] {
            let d = VectorData {
                name: "pts".into(),
                path: String::new(),
                fields: vec!["name".into(), "class".into()],
                features: vec![Feature { kind: Kind::Point, parts: vec![vec![p]], attrs: vec!["Summit \"A\"".into(), "peak".into()] }],
                crs,
            };
            let f = dir.join("pts.geojson");
            write_points_geojson(&d, &f).unwrap();
            let back = load(&f).unwrap();
            assert_eq!(back.crs, crs);
            assert_eq!(back.features.len(), 1);
            assert_eq!(back.features[0].attrs[back.field_index("name").unwrap()], "Summit \"A\"");
            let placed = place(&back, g, (500, 500), &mut None);
            let q = placed.features[0].parts[0][0];
            assert!((q[0] - 0.25).abs() < 1e-6 && (q[1] - 0.5).abs() < 1e-6, "{crs:?} {q:?}");
        }
    }

    #[test]
    fn utm_round_trip() {
        let p = utm_forward(-111.5, 40.25, 12, true);
        assert!((p[0] - 457_430.0).abs() < 100.0, "{p:?}");
        let q = utm_inverse(p[0], p[1], 12, true);
        assert!((q[0] + 111.5).abs() < 1e-6 && (q[1] - 40.25).abs() < 1e-6, "{q:?}");
    }

    #[test]
    fn json_and_wkt() {
        let j = parse_json(r#"{"type":"FeatureCollection","features":[{"type":"Feature","properties":{"n":"Aé","v":2},"geometry":{"type":"Point","coordinates":[1.5,2]}}]}"#).unwrap();
        assert_eq!(j.get("features").unwrap().arr().len(), 1);
        assert_eq!(Crs::from_wkt("PROJCS[\"WGS_1984_UTM_Zone_33N\",GEOGCS[\"GCS_WGS_1984\"]]"), Crs::Utm { zone: 33, north: true });
        assert_eq!(Crs::from_wkt("GEOGCS[\"GCS_WGS_1984\",DATUM[\"D_WGS_1984\"]]"), Crs::Geographic);
    }

    #[test]
    fn distance_transform() {
        let mut t = vec![false; 25];
        t[12] = true;
        let d = distance_to(&t, 5, 5);
        assert!((d[0] - 8f32.sqrt()).abs() < 1e-4, "{}", d[0]);
        assert_eq!(d[12], 0.0);
    }

    #[test]
    fn natural_breaks() {
        let b = jenks(&[1.0, 2.0, 3.0, 10.0, 11.0, 12.0, 20.0, 21.0, 22.0], 3);
        assert_eq!(b, vec![1.0, 3.0, 12.0, 22.0]);
    }

    #[test]
    fn polygon_coverage() {
        let mut m = Mask::new(0, 0, 10, 10);
        fill_polygon(&mut m, &[vec![[2.0, 2.0], [8.0, 2.0], [8.0, 8.0], [2.0, 8.0]]]);
        let sum: f32 = m.a.iter().sum();
        assert!((sum - 36.0).abs() < 0.01, "{sum}");
    }
}
