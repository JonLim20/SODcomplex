//! The code box: a small R-like language with rayshader's function names, so recipes such as
//! `hm |> sphere_shade() |> add_shadow(ray_shade(hm, zscale = 50), 0.5) |> plot_3d(hm, zscale = 50)`
//! run as typed. Scripts run on a worker thread and hand "effects" back to the window.

use crate::clouds::CloudParams;
use crate::grid::{Grid, Img};
use crate::render3d::{Camera, View3D};
use crate::shade;
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Clone)]
pub enum Value {
    Null,
    Num(f64),
    Str(String),
    Bool(bool),
    List(Vec<Value>),
    Matrix(Arc<Grid>),
    Image(Arc<Img>),
}

impl Value {
    fn type_name(&self) -> &'static str {
        match self {
            Value::Null => "NULL",
            Value::Num(_) => "number",
            Value::Str(_) => "text",
            Value::Bool(_) => "TRUE/FALSE",
            Value::List(_) => "vector",
            Value::Matrix(_) => "elevation matrix",
            Value::Image(_) => "image",
        }
    }
    pub fn describe(&self) -> String {
        match self {
            Value::Null => "NULL".into(),
            Value::Num(v) => format!("[1] {}", fmt_num(*v)),
            Value::Str(s) => format!("[1] \"{s}\""),
            Value::Bool(b) => format!("[1] {}", if *b { "TRUE" } else { "FALSE" }),
            Value::List(v) => format!("[1] {}", v.iter().map(|x| x.describe().trim_start_matches("[1] ").to_string()).collect::<Vec<_>>().join(" ")),
            Value::Matrix(g) => {
                let (lo, hi) = g.min_max();
                format!("<matrix {} x {}, values {} .. {}>", g.w, g.h, fmt_num(lo as f64), fmt_num(hi as f64))
            }
            Value::Image(i) => format!("<image {} x {}>", i.w, i.h),
        }
    }
}

fn fmt_num(v: f64) -> String {
    if v == v.trunc() && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        format!("{:.4}", v).trim_end_matches('0').to_string()
    }
}

pub enum Effect {
    ShowMap(Arc<Img>),
    Plot3D { texture: Arc<Img>, hm: Arc<Grid>, view: View3D, cam: Camera },
    Camera(Camera),
    View(View3D),
    /// the title, picture on top and vignette of every picture made from now on
    Extras(crate::hq::SnapshotExtras),
    Clouds(Option<CloudParams>),
    /// A 3D picture: `extras`/`dof` override the panel's snapshot extras and depth of field;
    /// `hq` asks for the high-quality render.
    Snapshot {
        path: Option<String>,
        extras: Option<crate::hq::SnapshotExtras>,
        dof: Option<crate::hq::DofSettings>,
        hq: Option<crate::hq::HqSettings>,
        /// picture size (render_snapshot width/height, or plot_3d's windowsize)
        size: Option<(usize, usize)>,
    },
    SaveObj(String),
    SaveStl(String, f32),
    /// save_html(): the 3D scene as a web page
    SaveHtml(String, crate::export_html::HtmlSettings),
    /// Turntable: a .mp4 or .gif file, or a folder of PNG frames.
    Movie { path: String, frames: usize, fps: f32, oscillate: bool },
    BasePicture(Option<(String, crate::grid::PictureLook)>),
    /// a picture was saved: show it if "Open pictures after saving" is on
    OpenFile(String),
    /// new elevation data for the window, with the metres per cell if known
    SetData(Arc<Grid>, String, Option<f32>, Option<crate::vector::GeoRef>),
    /// add_vector_layer(): a layer in the panel (file, its look)
    AddVectorLayer(String, Box<crate::vector::VectorStyle>),
    /// add_colour_layer() without a map: a layer for the panel's Colour layers list (clear = start
    /// the list afresh)
    ColourLayer(Box<crate::layers::ColourLayer>, bool),
    /// add_object(): a 3D object for the panel's "3D objects" list (clear = start the list afresh)
    AddObject(Box<crate::objects::Object3D>, bool),
    /// scatter_objects(): a forest for the panel's "Forests and scattered objects" (clear = start
    /// the list afresh)
    AddScatter(Box<crate::objects::Scatter>, bool),
    /// render_legend(): the panel's legend settings
    Legend(Box<crate::vector::LegendSettings>),
    /// use_heightmap(): the elevation data this project uses (a file path, or a sample's kind, size
    /// and seed), with the panel's detail, swap, flip and upside-down settings
    UseData { path: Option<String>, sample: Option<(String, usize, u32)>, detail: f32, swap: bool, flip: bool, upside_down: bool, terrain: Box<crate::detail::TerrainDetail> },
    /// add_raster_layer(): the raster that colours the surface in the panel (None = remove it)
    SetRaster(Option<RasterSpec>),
    /// the 2D map's recipe as the code made it (surface colour, sun, shadows, 2D water), so the
    /// panel carries on from the project's look rather than its own defaults
    MapLook(Box<MapLook>),
}

/// The panel's 2D map settings a project's code set, as far as they can be read from it.
#[derive(Clone, Debug, Default)]
pub struct MapLook {
    /// "sphere", "height" or "constant", with the palette (or colour) and colour intensity
    pub surface: Option<(&'static str, String, f32)>,
    /// sun direction and height (from the shadows)
    pub sun: Option<(f32, f32)>,
    /// ray_shade: how dark (add_shadow's max_darken) and lambert
    pub ray: Option<(f32, bool)>,
    pub lamb: Option<f32>,
    /// ambient occlusion: how dark (max_darken) and its strength
    pub ambient: Option<(f32, f32)>,
    /// 2D water: by level (else flat areas), the level, the smallest area, the colour
    pub water: Option<(bool, f32, Option<f32>, String)>,
    /// cloud shadows: how dark, the clouds and the sun height they were cast with
    pub cloud_shadow: Option<(f32, CloudParams, f32)>,
}

/// What a shadow or water matrix was made by, so add_shadow / add_water can tell the panel.
#[derive(Clone)]
enum Made {
    Ray { lambert: bool, alt: f32, angle: f32 },
    Lamb { alt: f32, angle: f32 },
    Ambient { strength: f32 },
    Cloud(CloudParams, f32),
    Water { by_level: bool, level: f32, min_area: Option<f32> },
}

/// What add_raster_layer asks for; settings it doesn't give keep the raster's defaults.
pub struct RasterSpec {
    pub path: String,
    pub palette: Option<String>,
    pub range: Option<(f32, f32)>,
    pub color_stretch: Option<String>,
    pub stretch_percent: Option<(f32, f32)>,
    pub stddev: Option<f32>,
    pub gamma: Option<f32>,
    pub brightness: f32,
    pub contrast: f32,
    pub sharpen: f32,
    pub sharpen_radius: f32,
    pub legend: bool,
    pub legend_type: String,
    pub legend_title: String,
    pub legend_labels: Vec<(String, String)>,
    pub mode: Option<String>,
    pub opacity: f32,
    pub before_shadows: bool,
    pub stretch: bool,
    pub smooth: bool,
    pub show: bool,
}

pub struct Output {
    pub effects: Vec<Effect>,
    pub log: Vec<(String, bool)>,
}

// ------------------------------------------------------------------ lexer

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Str(String),
    Id(String),
    Op(&'static str),
    Nl,
}

fn lex(src: &str) -> Result<Vec<(Tok, usize)>, String> {
    let c: Vec<char> = src.chars().collect();
    let mut i = 0;
    let mut line = 1;
    let mut out: Vec<(Tok, usize)> = Vec::new();
    let mut depth = 0i32;
    while i < c.len() {
        let ch = c[i];
        if ch == '#' {
            while i < c.len() && c[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if ch == '\n' || ch == ';' {
            let cont = matches!(out.last(), Some((Tok::Op(o), _)) if *o != ")");
            if depth == 0 && !cont && !matches!(out.last(), Some((Tok::Nl, _)) | None) {
                out.push((Tok::Nl, line));
            }
            if ch == '\n' {
                line += 1;
            }
            i += 1;
            continue;
        }
        if ch.is_whitespace() || ch == '\u{feff}' || ch == '\u{a0}' {
            i += 1;
            continue;
        }
        if ch.is_ascii_digit() || (ch == '.' && i + 1 < c.len() && c[i + 1].is_ascii_digit()) {
            let s = i;
            while i < c.len() && (c[i].is_ascii_digit() || c[i] == '.') {
                i += 1;
            }
            if i < c.len() && (c[i] == 'e' || c[i] == 'E') {
                let save = i;
                i += 1;
                if i < c.len() && (c[i] == '+' || c[i] == '-') {
                    i += 1;
                }
                if i < c.len() && c[i].is_ascii_digit() {
                    while i < c.len() && c[i].is_ascii_digit() {
                        i += 1;
                    }
                } else {
                    i = save;
                }
            }
            let t: String = c[s..i].iter().collect();
            if i < c.len() && c[i] == 'L' {
                i += 1;
            }
            out.push((Tok::Num(t.parse().map_err(|_| format!("line {line}: bad number '{t}'"))?), line));
            continue;
        }
        if ch == '"' || ch == '\'' {
            let q = ch;
            i += 1;
            let mut s = String::new();
            while i < c.len() && c[i] != q {
                if c[i] == '\\' && i + 1 < c.len() {
                    i += 1;
                    s.push(match c[i] {
                        'n' => '\n',
                        't' => '\t',
                        o => o,
                    });
                } else {
                    if c[i] == '\n' {
                        line += 1;
                    }
                    s.push(c[i]);
                }
                i += 1;
            }
            if i >= c.len() {
                return Err(format!("line {line}: text is missing its closing quote"));
            }
            i += 1;
            out.push((Tok::Str(s), line));
            continue;
        }
        if ch.is_alphabetic() || ch == '_' || ch == '.' {
            let s = i;
            while i < c.len() && (c[i].is_alphanumeric() || c[i] == '_' || c[i] == '.') {
                i += 1;
            }
            out.push((Tok::Id(c[s..i].iter().collect()), line));
            continue;
        }
        let two: String = c[i..(i + 2).min(c.len())].iter().collect();
        let three: String = c[i..(i + 3).min(c.len())].iter().collect();
        let op: &'static str = if three == "%>%" {
            i += 3;
            "|>"
        } else if two == "|>" {
            i += 2;
            "|>"
        } else if two == "<-" {
            i += 2;
            "="
        } else {
            i += 1;
            match ch {
                '=' => "=",
                '(' => {
                    depth += 1;
                    "("
                }
                ')' => {
                    depth -= 1;
                    ")"
                }
                ',' => ",",
                '+' => "+",
                '-' => "-",
                '*' => "*",
                '/' => "/",
                '^' => "^",
                _ => return Err(format!("line {line}: unexpected character '{ch}'")),
            }
        };
        out.push((Tok::Op(op), line));
    }
    out.push((Tok::Nl, line));
    Ok(out)
}

// ------------------------------------------------------------------ parser

#[derive(Clone, Debug)]
enum Expr {
    Lit(LitV),
    Var(String),
    Call(String, Vec<(Option<String>, Expr)>),
    Bin(&'static str, Box<Expr>, Box<Expr>),
    Neg(Box<Expr>),
}

#[derive(Clone, Debug)]
enum LitV {
    Num(f64),
    Str(String),
    Bool(bool),
    Null,
}

enum Stmt {
    Assign(String, Expr, usize),
    Expr(Expr, usize),
}

struct Parser {
    t: Vec<(Tok, usize)>,
    p: usize,
}

impl Parser {
    fn peek(&self) -> &Tok {
        &self.t[self.p.min(self.t.len() - 1)].0
    }
    fn line(&self) -> usize {
        self.t[self.p.min(self.t.len() - 1)].1
    }
    fn next(&mut self) -> Tok {
        let t = self.t[self.p.min(self.t.len() - 1)].0.clone();
        self.p += 1;
        t
    }
    fn is_op(&self, o: &str) -> bool {
        matches!(self.peek(), Tok::Op(x) if *x == o)
    }
    fn expect(&mut self, o: &str) -> Result<(), String> {
        if self.is_op(o) {
            self.p += 1;
            Ok(())
        } else {
            Err(format!("line {}: expected '{o}'", self.line()))
        }
    }
    fn program(&mut self) -> Result<Vec<Stmt>, String> {
        let mut v = Vec::new();
        while self.p < self.t.len() {
            if matches!(self.peek(), Tok::Nl) {
                self.p += 1;
                continue;
            }
            let line = self.line();
            if let (Tok::Id(name), Some((Tok::Op("="), _))) = (self.peek().clone(), self.t.get(self.p + 1)) {
                self.p += 2;
                let e = self.expr()?;
                v.push(Stmt::Assign(name, e, line));
            } else {
                let e = self.expr()?;
                v.push(Stmt::Expr(e, line));
            }
            if !matches!(self.peek(), Tok::Nl) {
                return Err(format!("line {}: unexpected '{}'", self.line(), tok_text(self.peek())));
            }
        }
        Ok(v)
    }
    fn expr(&mut self) -> Result<Expr, String> {
        let mut lhs = self.add()?;
        while self.is_op("|>") {
            self.p += 1;
            let rhs = self.add()?;
            lhs = match rhs {
                Expr::Call(name, mut args) => {
                    args.insert(0, (None, lhs));
                    Expr::Call(name, args)
                }
                Expr::Var(name) => Expr::Call(name, vec![(None, lhs)]),
                _ => return Err(format!("line {}: the right side of |> must be a function call", self.line())),
            };
        }
        Ok(lhs)
    }
    fn add(&mut self) -> Result<Expr, String> {
        let mut l = self.mul()?;
        loop {
            let op = if self.is_op("+") {
                "+"
            } else if self.is_op("-") {
                "-"
            } else {
                break;
            };
            self.p += 1;
            let r = self.mul()?;
            l = Expr::Bin(op, Box::new(l), Box::new(r));
        }
        Ok(l)
    }
    fn mul(&mut self) -> Result<Expr, String> {
        let mut l = self.pow()?;
        loop {
            let op = if self.is_op("*") {
                "*"
            } else if self.is_op("/") {
                "/"
            } else {
                break;
            };
            self.p += 1;
            let r = self.pow()?;
            l = Expr::Bin(op, Box::new(l), Box::new(r));
        }
        Ok(l)
    }
    fn pow(&mut self) -> Result<Expr, String> {
        let base = self.unary()?;
        if self.is_op("^") {
            self.p += 1;
            let e = self.pow()?;
            return Ok(Expr::Bin("^", Box::new(base), Box::new(e)));
        }
        Ok(base)
    }
    fn unary(&mut self) -> Result<Expr, String> {
        if self.is_op("-") {
            self.p += 1;
            return Ok(Expr::Neg(Box::new(self.unary()?)));
        }
        if self.is_op("+") {
            self.p += 1;
        }
        self.primary()
    }
    fn primary(&mut self) -> Result<Expr, String> {
        let line = self.line();
        match self.next() {
            Tok::Num(v) => Ok(Expr::Lit(LitV::Num(v))),
            Tok::Str(s) => Ok(Expr::Lit(LitV::Str(s))),
            Tok::Id(id) => {
                match id.as_str() {
                    "TRUE" | "T" => return Ok(Expr::Lit(LitV::Bool(true))),
                    "FALSE" | "F" => return Ok(Expr::Lit(LitV::Bool(false))),
                    "NULL" | "NA" => return Ok(Expr::Lit(LitV::Null)),
                    _ => {}
                }
                if self.is_op("(") {
                    self.p += 1;
                    let mut args = Vec::new();
                    while !self.is_op(")") {
                        if let (Tok::Id(n), Some((Tok::Op("="), _))) = (self.peek().clone(), self.t.get(self.p + 1)) {
                            self.p += 2;
                            args.push((Some(n), self.expr()?));
                        } else {
                            args.push((None, self.expr()?));
                        }
                        if self.is_op(",") {
                            self.p += 1;
                        } else if !self.is_op(")") {
                            return Err(format!("line {}: expected ',' or ')' in the call to {id}()", self.line()));
                        }
                    }
                    self.p += 1;
                    Ok(Expr::Call(id, args))
                } else {
                    Ok(Expr::Var(id))
                }
            }
            Tok::Op("(") => {
                let e = self.expr()?;
                self.expect(")")?;
                Ok(e)
            }
            t => Err(format!("line {line}: unexpected '{}'", tok_text(&t))),
        }
    }
}

fn tok_text(t: &Tok) -> String {
    match t {
        Tok::Num(v) => fmt_num(*v),
        Tok::Str(s) => format!("\"{s}\""),
        Tok::Id(s) => s.clone(),
        Tok::Op(o) => o.to_string(),
        Tok::Nl => "end of line".into(),
    }
}

// ------------------------------------------------------------------ interpreter

pub struct Interp<'a> {
    vars: HashMap<String, Value>,
    pub view: View3D,
    pub cam: Camera,
    out: Output,
    stage: &'a dyn Fn(&str),
    /// cell size of the last file read by load_heightmap, for set_heightmap
    last_cell: Option<f32>,
    /// where the last file read by load_heightmap sits on the map
    last_geo: Option<crate::vector::GeoRef>,
    /// where the elevation data sits on the map (for vector overlays), the original grid's size,
    /// and whether its rows and columns were swapped or flipped since
    pub geo: Option<crate::vector::GeoRef>,
    pub geo_grid: Option<(usize, usize)>,
    pub grid_swap: bool,
    pub grid_flip: bool,
    fit_frame: Option<crate::vector::FitFrame>,
    /// which data the heightmap is (use_heightmap's key), so running a project again doesn't
    /// reload what is already there
    pub data_key: Option<String>,
    /// plot_3d(windowsize = ...): the size render_snapshot saves at, as rayshader's rgl window
    window: Option<(usize, usize)>,
    /// the area of the last colour layer worked out, for a child layer after it
    prev_layer_mask: Option<Arc<Vec<f32>>>,
    /// the 2D map's recipe so far, and what made each shadow / water matrix (by its address)
    look: MapLook,
    made: HashMap<usize, Made>,
}

/// Argument binding by R rules: exact names, then unique prefixes, then position.
struct Bound {
    fname: String,
    vals: HashMap<&'static str, Value>,
}

impl Bound {
    fn has(&self, k: &str) -> bool {
        matches!(self.vals.get(k), Some(v) if !matches!(v, Value::Null))
    }
    fn raw(&self, k: &str) -> Option<&Value> {
        match self.vals.get(k) {
            Some(Value::Null) | None => None,
            Some(v) => Some(v),
        }
    }
    fn num(&self, k: &str, d: f64) -> Result<f64, String> {
        match self.raw(k) {
            None => Ok(d),
            Some(Value::Num(v)) => Ok(*v),
            Some(Value::Bool(b)) => Ok(if *b { 1.0 } else { 0.0 }),
            Some(Value::Str(s)) if s == "auto" => Ok(d),
            Some(v) => Err(format!("{}(): '{k}' should be a number, not {}", self.fname, v.type_name())),
        }
    }
    fn f(&self, k: &str, d: f32) -> Result<f32, String> {
        self.num(k, d as f64).map(|v| v as f32)
    }
    fn opt_f(&self, k: &str) -> Result<Option<f32>, String> {
        match self.raw(k) {
            None => Ok(None),
            Some(Value::Str(s)) if s == "auto" => Ok(None),
            _ => self.f(k, 0.0).map(Some),
        }
    }
    fn boolean(&self, k: &str, d: bool) -> Result<bool, String> {
        match self.raw(k) {
            None => Ok(d),
            Some(Value::Bool(b)) => Ok(*b),
            Some(Value::Num(v)) => Ok(*v != 0.0),
            Some(v) => Err(format!("{}(): '{k}' should be TRUE or FALSE, not {}", self.fname, v.type_name())),
        }
    }
    fn text(&self, k: &str, d: &str) -> Result<String, String> {
        match self.raw(k) {
            None => Ok(d.to_string()),
            Some(Value::Str(s)) => Ok(s.clone()),
            Some(v) => Err(format!("{}(): '{k}' should be text in quotes, not {}", self.fname, v.type_name())),
        }
    }
    fn opt_text(&self, k: &str) -> Result<Option<String>, String> {
        if self.has(k) {
            self.text(k, "").map(Some)
        } else {
            Ok(None)
        }
    }
    fn matrix(&self, k: &str) -> Result<Arc<Grid>, String> {
        match self.raw(k) {
            Some(Value::Matrix(m)) => Ok(m.clone()),
            None => Err(format!("{}(): '{k}' is missing", self.fname)),
            Some(v) => Err(format!("{}(): '{k}' should be an elevation or shadow matrix, not {}", self.fname, v.type_name())),
        }
    }
    fn image(&self, k: &str) -> Result<Arc<Img>, String> {
        match self.raw(k) {
            Some(Value::Image(m)) => Ok(m.clone()),
            Some(Value::Matrix(m)) => Ok(Arc::new(gray_image(m))),
            None => Err(format!("{}(): '{k}' is missing", self.fname)),
            Some(v) => Err(format!("{}(): '{k}' should be an image (from sphere_shade, height_shade...), not {}", self.fname, v.type_name())),
        }
    }
    fn nums(&self, k: &str) -> Result<Option<Vec<f32>>, String> {
        match self.raw(k) {
            None => Ok(None),
            Some(Value::Num(v)) => Ok(Some(vec![*v as f32])),
            Some(Value::List(l)) => Ok(Some(
                l.iter()
                    .map(|x| match x {
                        Value::Num(v) => Ok(*v as f32),
                        _ => Err(format!("{}(): '{k}' should hold numbers", self.fname)),
                    })
                    .collect::<Result<Vec<_>, _>>()?,
            )),
            Some(v) => Err(format!("{}(): '{k}' should be numbers, not {}", self.fname, v.type_name())),
        }
    }
}

/// Terrain details from use_heightmap / add_terrain_detail: the clean-up, the filter stack (one
/// text) and the finer grid. Also says whether the older terrain detail was asked for (its
/// settings are still accepted from older projects, but no longer do anything).
fn terrain_args(a: &Bound) -> Result<(crate::detail::TerrainDetail, bool), String> {
    let mut d = crate::detail::TerrainDetail::default();
    d.clean = a.f("clean", 0.0)?.clamp(0.0, 1.0);
    if let Some(s) = a.opt_text("beta")? {
        d.beta = crate::beta::parse_spec(&s)?;
    }
    d.beta_refine = a.num("beta_refine", 1.0)?.round().clamp(1.0, 12.0) as usize;
    let old = match a.raw("terrain") {
        Some(Value::Bool(b)) => *b,
        Some(Value::Num(v)) => *v != 0.0,
        Some(Value::Str(s)) => s != "off",
        _ => false,
    };
    Ok((d, old))
}

/// The note when a project still asks for the older terrain detail.
const OLD_TERRAIN_NOTE: &str =
    "This project asks for the older terrain detail, which SODcomplex no longer has; its settings are ignored. Use the Terrain details section (beta = \"...\" in code) instead.";
/// Biggest working grid side: larger files are reduced to this when loaded (as the panel does).
pub const MAX_WORKING: usize = 1000;

/// The grid the window and use_heightmap() work with: at most MAX_WORKING cells across. A bigger
/// one is made with fewer, larger cells, so the metres per cell grow to match.
pub fn working_grid(g: Grid, cell: Option<f32>) -> (Grid, Option<f32>) {
    let side = g.w.max(g.h);
    if side <= MAX_WORKING {
        return (g, cell);
    }
    let small = g.scale(MAX_WORKING as f32 / side as f32);
    let k = side as f32 / small.w.max(small.h) as f32;
    (small, cell.map(|c| c * k))
}

/// Which elevation data and panel settings a heightmap is, for use_heightmap: the same text means
/// the same grid, so it needn't be loaded again.
pub fn data_key(path: Option<&str>, sample: Option<(&str, usize, u32)>, detail: f32, swap: bool, flip: bool, upside_down: bool, terrain: &crate::detail::TerrainDetail) -> String {
    let src = match (path, sample) {
        (Some(p), _) => format!("file:{p}"),
        (None, Some((k, s, d))) => format!("sample:{k}:{s}:{d}"),
        _ => "code".to_string(),
    };
    let td = if terrain.is_off() { "off".to_string() } else { terrain.code_args() };
    format!("{src}|{:.3}|{swap}|{flip}|{upside_down}|{td}", detail)
}

/// The water shader options of plot_3d and render_water.
/// plot_3d()'s rock layers: strata = TRUE, or the name of a ready-made rock, with any of its
/// settings changed by the other arguments.
fn strata_args(a: &Bound) -> Result<crate::strata::Strata, String> {
    use crate::strata::{Strata, PRESETS};
    let mut s = match a.raw("strata") {
        Some(Value::Str(name)) => {
            let want = name.to_lowercase();
            let i = PRESETS.iter().position(|p| p.0.to_lowercase() == want).ok_or_else(|| {
                format!("plot_3d(): strata \"{name}\" isn't a rock SODcomplex knows. Use TRUE or one of: {}", PRESETS.map(|p| format!("\"{}\"", p.0.to_lowercase())).join(", "))
            })?;
            Strata::preset(i, 1)
        }
        _ => Strata { on: a.boolean("strata", false)?, ..Default::default() },
    };
    let c = text_list(a.raw("strata_colors"));
    if !c.is_empty() {
        if c.len() != 4 {
            return Err("plot_3d(): strata_colors needs four colours: the band under the ground, pale layers, dark layers, deep rock".into());
        }
        for (to, c) in s.colors.iter_mut().zip(c) {
            *to = c;
        }
    }
    s.layers = a.f("strata_layers", s.layers)?.clamp(2.0, 80.0);
    s.follow = a.f("strata_follow", s.follow)?.clamp(0.0, 1.0);
    s.folds = a.f("strata_folds", s.folds)?.clamp(0.0, 1.0);
    s.rough = a.f("strata_rough", s.rough)?.clamp(0.0, 1.0);
    s.tilt = a.f("strata_tilt", s.tilt)?.clamp(0.0, 60.0);
    s.tilt_direction = a.f("strata_tilt_direction", s.tilt_direction)?.rem_euclid(360.0);
    s.top_band = a.f("strata_top", s.top_band)?.clamp(0.0, 0.5);
    s.deep = a.f("strata_deep", s.deep)?.clamp(0.0, 1.0);
    s.contrast = a.f("strata_contrast", s.contrast)?.clamp(0.0, 1.0);
    s.soft = a.f("strata_smooth", s.soft)?.clamp(0.0, 1.0);
    s.grain = a.f("strata_grain", s.grain)?.clamp(0.0, 1.0);
    s.veins = a.f("strata_veins", s.veins)?.clamp(0.0, 1.0);
    s.inclusions = a.f("strata_inclusions", s.inclusions)?.clamp(0.0, 1.0);
    s.spot = a.text("strata_inclusion_color", &s.spot)?;
    s.fade = a.f("strata_transparency", s.fade)?.clamp(0.0, 1.0);
    s.sharpen = a.f("strata_sharpen", s.sharpen)?.clamp(0.0, crate::raster::SHARPEN_MAX);
    s.seed = a.num("strata_seed", s.seed as f64)?.max(0.0) as u32;
    Ok(s)
}

fn water_shader_args(a: &Bound, v: &mut View3D) -> Result<(), String> {
    v.water_shader = a.boolean("water_shader", v.water_shader)?;
    v.water_deep_color = a.text("water_deep_color", &v.water_deep_color)?;
    v.water_depth_scale = a.f("water_depth_scale", v.water_depth_scale)?.max(0.0);
    v.water_foam = a.f("water_foam", v.water_foam)?.clamp(0.0, 1.0);
    v.water_waves = a.f("water_waves", v.water_waves)?.clamp(0.0, 1.0);
    v.water_wave_size = a.f("water_wave_size", v.water_wave_size)?.clamp(0.5, 200.0);
    v.water_glint = a.f("water_glint", v.water_glint)?.clamp(0.0, 1.0);
    v.water_sky = a.f("water_sky", v.water_sky)?.clamp(0.0, 1.0);
    v.water_wind = a.f("water_wind", v.water_wind)?.clamp(0.0, 1.0);
    v.water_caustics = a.f("water_caustics", v.water_caustics)?.clamp(0.0, 1.0);
    v.water_deep_sim = a.boolean("water_deep", v.water_deep_sim)?;
    v.water_cloud_refl = a.boolean("water_cloud_reflections", v.water_cloud_refl)?;
    Ok(())
}

/// Text values of an argument: one text, a number, or c(...) of them.
/// add_colour_layer()'s arguments as a layer (limits are on when given).
fn colour_layer_arg(a: &Bound) -> Result<crate::layers::ColourLayer, String> {
    let d = crate::layers::ColourLayer::default();
    let mut l = crate::layers::ColourLayer {
        name: a.text("name", "Layer")?,
        enabled: a.boolean("enabled", true)?,
        color: a.text("color", &d.color)?,
        opacity: a.f("opacity", d.opacity)?.clamp(0.0, 1.0),
        coverage: a.f("coverage", d.coverage)?.clamp(0.0, 1.0),
        breakup: a.f("breakup", d.breakup)?.clamp(0.0, 1.0),
        feature_scale: a.f("feature_scale", d.feature_scale)?.clamp(1.0, 5000.0),
        roughness: a.f("roughness", d.roughness)?.clamp(0.0, 1.0),
        contrast: a.f("contrast", d.contrast)?.clamp(0.05, 20.0),
        seed: a.num("seed", d.seed as f64)?.max(0.0) as u32,
        variation: a.f("variation", d.variation)?.clamp(0.0, 1.0),
        invert_breakup: a.boolean("invert_breakup", false)?,
        displace: a.f("displacement", 0.0)?,
        displace_roughness: a.f("displacement_roughness", d.displace_roughness)?.clamp(0.0, 1.0),
        displace_size: a.f("displacement_size", d.displace_size)?.clamp(0.5, 500.0),
        edge_shape: a.f("edge_shape", 0.0)?.clamp(0.0, 1.0),
        edge_width: a.f("edge_width", d.edge_width)?.clamp(0.5, 1000.0),
        color2: a.text("color2", "")?,
        color_scale: a.f("color_scale", d.color_scale)?.clamp(1.0, 5000.0),
        color_contrast: a.f("color_contrast", d.color_contrast)?.clamp(0.05, 20.0),
        lean: a.f("lean", 0.0)?.clamp(0.0, 1.0),
        lean_direction: a.f("lean_direction", 0.0)?.rem_euclid(360.0),
        favour: a.f("favour", 0.0)?.clamp(-1.0, 1.0),
        favour_zone: a.f("favour_zone", d.favour_zone)?.clamp(1.0, 500.0),
        inside_below: a.boolean("inside_below", false)?,
        above_raster: a.boolean("above_raster", false)?,
        warp: a.f("warp", 0.0)?.clamp(0.0, 1.0),
        smooth_ground: a.f("smooth_ground", 0.0)?.clamp(0.0, 1.0),
        smooth_size: a.f("smooth_size", d.smooth_size)?.clamp(1.0, 200.0),
        ..d
    };
    if let Some(p) = a.opt_text("paint")? {
        // a painted area, kept as a greyscale PNG (white = painted)
        l.paint = Some(crate::layers::PaintMask::load_png(std::path::Path::new(&p)).map_err(|e| format!("add_colour_layer(): could not read the painting {e}"))?);
    }
    if !l.color2.trim().is_empty() && crate::grid::parse_color(l.color2.trim()).is_none() {
        return Err(format!("add_colour_layer(): '{}' is not a colour", l.color2));
    }
    if crate::grid::parse_color(&l.color).is_none() {
        return Err(format!("add_colour_layer(): '{}' is not a colour", l.color));
    }
    if let Some(v) = a.opt_f("min_altitude")? {
        l.limit_min_alt = true;
        l.min_alt = v;
    }
    l.min_alt_fuzzy = a.f("min_alt_fuzzy", l.min_alt_fuzzy)?.max(0.0);
    if let Some(v) = a.opt_f("max_altitude")? {
        l.limit_max_alt = true;
        l.max_alt = v;
    }
    l.max_alt_fuzzy = a.f("max_alt_fuzzy", l.max_alt_fuzzy)?.max(0.0);
    if let Some(v) = a.opt_f("min_slope")? {
        l.limit_min_slope = true;
        l.min_slope = v.clamp(0.0, 90.0);
    }
    l.min_slope_fuzzy = a.f("min_slope_fuzzy", l.min_slope_fuzzy)?.max(0.0);
    if let Some(v) = a.opt_f("max_slope")? {
        l.limit_max_slope = true;
        l.max_slope = v.clamp(0.0, 90.0);
    }
    l.max_slope_fuzzy = a.f("max_slope_fuzzy", l.max_slope_fuzzy)?.max(0.0);
    Ok(l)
}

/// pan = c(east, south): where the camera looks, in cells from the model's centre.
fn pan_arg(a: &Bound) -> Result<Option<[f32; 2]>, String> {
    Ok(a.nums("pan")?.filter(|p| p.len() >= 2).map(|p| [p[0], p[1]]))
}

fn text_list(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::Str(s)) => vec![s.clone()],
        Some(Value::Num(v)) => vec![fmt_num(*v)],
        Some(Value::List(l)) => l
            .iter()
            .map(|x| match x {
                Value::Str(s) => s.clone(),
                Value::Num(v) => fmt_num(*v),
                other => other.describe(),
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn gray_image(m: &Grid) -> Img {
    let mut img = Img::new(m.w, m.h, [0.0, 0.0, 0.0, 1.0]);
    for (p, v) in img.data.iter_mut().zip(m.data.iter()) {
        let g = if v.is_finite() { v.clamp(0.0, 1.0) } else { 1.0 };
        *p = [g, g, g, 1.0];
    }
    img
}

/// Formal parameter lists, in rayshader's order.
fn formals(name: &str) -> Option<&'static [&'static str]> {
    Some(match name {
        "load_heightmap" | "raster_to_matrix" => &["path"],
        "sample_terrain" => &["kind", "size", "seed"],
        "add_raster_layer" => &["filename", "blend_mode", "alphalayer", "palette", "range", "color_stretch", "stretch", "smooth", "before_shadows", "show", "remove", "stretch_percent", "stddev", "gamma", "brightness", "contrast", "sharpen", "sharpen_radius", "legend", "legend_type", "legend_title", "legend_keys", "legend_labels"],
        "use_heightmap" => &["path", "sample", "size", "seed", "detail", "swap", "flip", "upside_down", "terrain", "refine", "roughness", "roughness_size", "ridged", "gullies", "weathering", "terraces", "terrace_count", "strata_irregular", "detail_seed", "debris", "debris_size", "debris_seed", "clean", "erosion", "fluvial", "softness", "downcutting", "base_level", "sediment", "meander", "river_width", "thermal", "talus", "beta", "beta_refine"],
        "add_terrain_detail" => &["heightmap", "terrain", "refine", "roughness", "roughness_size", "ridged", "gullies", "weathering", "terraces", "terrace_count", "strata_irregular", "detail_seed", "debris", "debris_size", "debris_seed", "clean", "erosion", "fluvial", "softness", "downcutting", "base_level", "sediment", "meander", "river_width", "thermal", "talus", "beta", "beta_refine"],
        "set_heightmap" => &["heightmap", "name"],
        "resize_matrix" => &["heightmap", "scale"],
        "flip_vertical" | "flipud" => &["heightmap"],
        "t" => &["x"],
        "water_below" => &["heightmap", "level", "min_area"],
        "pmax" | "pmin" => &["x", "value"],
        "min" | "max" | "mean" | "dim" | "nrow" | "ncol" | "range" => &["x"],
        "print" => &["x"],
        "help" => &["topic"],
        "add_colour_layer" => &[
            "hillshade", "heightmap", "name", "color", "opacity", "coverage", "min_altitude", "min_alt_fuzzy", "max_altitude", "max_alt_fuzzy",
            "min_slope", "min_slope_fuzzy", "max_slope", "max_slope_fuzzy", "breakup", "feature_scale", "roughness", "contrast", "seed",
            "variation", "invert_breakup", "enabled", "cellsize", "clear", "displacement", "displacement_roughness", "displacement_size",
            "color2", "color_scale", "color_contrast", "lean", "lean_direction", "favour", "favour_zone", "inside_below", "warp", "smooth_ground", "smooth_size", "paint", "edge_shape", "edge_width", "above_raster",
        ],
        "add_layer_displacement" => &[
            "heightmap", "base", "name", "color", "opacity", "coverage", "min_altitude", "min_alt_fuzzy", "max_altitude", "max_alt_fuzzy",
            "min_slope", "min_slope_fuzzy", "max_slope", "max_slope_fuzzy", "breakup", "feature_scale", "roughness", "contrast", "seed",
            "variation", "invert_breakup", "enabled", "cellsize", "displacement", "displacement_roughness", "displacement_size",
            "color2", "color_scale", "color_contrast", "lean", "lean_direction", "favour", "favour_zone", "inside_below", "warp", "smooth_ground", "smooth_size", "paint", "edge_shape", "edge_width", "above_raster",
        ],
        "ls" => &[],
        "create_texture" => &["lightcolor", "shadowcolor", "leftcolor", "rightcolor", "centercolor", "cornercolors"],
        "sphere_shade" => &["heightmap", "sunangle", "texture", "normalvectors", "colorintensity", "zscale", "progbar"],
        "height_shade" => &["heightmap", "texture", "range"],
        "constant_shade" => &["heightmap", "color", "alpha"],
        "ray_shade" => &["heightmap", "sunaltitude", "sunangle", "maxsearch", "lambert", "zscale", "multicore", "cache_mask", "shadow_cache", "progbar", "anglebreaks", "lightwidth"],
        "lamb_shade" => &["heightmap", "sunaltitude", "sunangle", "zscale", "zero_negative"],
        "ambient_shade" => &["heightmap", "anglebreaks", "sunbreaks", "maxsearch", "multicore", "zscale", "cache_mask", "shadow_cache", "progbar", "strength"],
        "detect_water" => &["heightmap", "zscale", "cutoff", "min_area", "max_height", "normalvectors", "keep_groups", "progbar"],
        "add_water" => &["hillshade", "watermap", "color"],
        "add_shadow" => &["hillshade", "shadowmap", "max_darken", "rescale_original"],
        "add_overlay" => &["hillshade", "overlay", "alphalayer", "alphacolor", "alphamethod", "rescale_original", "blend_mode"],
        "generate_raster_overlay" => &["filename", "heightmap", "palette", "range", "stretch", "smooth", "color_stretch", "stretch_percent", "stddev", "gamma", "brightness", "contrast", "sharpen", "sharpen_radius"],
        "render_vector_3d" => &[
            "filename", "heightmap", "zscale", "points", "point_size", "offset", "color", "color_field", "values", "colors", "palette", "label_field",
            "height", "linecolor", "linewidth", "linealpha", "dashed", "textcolor", "textsize", "font", "fonttype", "halo_color", "background", "background_alpha",
            "clear_previous", "fill_opacity", "classify_field", "method", "n_classes", "breaks", "ramp", "size_range",
        ],
        "render_label" => &[
            "heightmap", "text", "lat", "long", "altitude", "extent", "x", "y", "z", "zscale", "relativez", "offset", "clear_previous", "textsize",
            "dashed", "dashlength", "linewidth", "linecolor", "alpha", "textcolor", "textalpha", "freetype", "adjustvec", "family", "fonttype",
            "font", "halo_color", "background", "background_alpha", "avoid_overlap",
        ],
        "render_legend" => &[
            "position", "title", "on_3d", "on_map", "direction", "font", "text_size", "title_size", "key_size", "text_color", "background",
            "background_alpha", "border", "border_color", "key_background", "clear_legend", "margin", "offset_x", "offset_y", "on_ground",
            "ground_side", "ground_distance", "ground_slide", "ground_size", "ground_angle", "elevation", "elevation_title", "elevation_unit", "elevation_palette",
        ],
        "render_points" => &["extent", "lat", "long", "altitude", "zscale", "heightmap", "size", "color", "offset", "clear_previous", "x", "y", "alpha"],
        "generate_vector_overlay" | "add_vector_layer" => &[
            "filename", "heightmap", "color", "color_field", "values", "colors", "palette", "outline_color", "fill_opacity", "line_opacity",
            "linewidth", "outline_width", "point_size", "point_shape", "fuzz", "fuzz_irregular", "label_field", "font", "fonttype", "text_size", "text_color",
            "halo", "halo_color", "avoid_overlap", "resolution_multiply", "draw_points", "classify_field", "method", "n_classes", "breaks", "ramp", "size_range",
            "point_mode", "point3d_size", "point3d_offset", "label_mode", "label_height", "legend_title", "visible", "legend_show",
            "label_linecolor", "label_linewidth", "label_linealpha", "label_dashed", "label_background", "label_background_alpha", "legend_keys",
            "legend_labels",
        ],
        "generate_contour_overlay" => &["heightmap", "levels", "nlevels", "zscale", "width", "height", "resolution_multiply", "color", "linewidth", "interval", "smooth"],
        "cloud_shade" | "render_clouds" => &[
            "heightmap", "start_altitude", "end_altitude", "sun_altitude", "sun_angle", "time", "cloud_cover", "layers", "offset_x", "offset_y", "scale_x",
            "scale_y", "scale_z", "frequency", "fractal_levels", "attenuation_coef", "seed", "zscale", "baseshape", "clear_clouds", "taper", "edge_sharpness", "warp", "wisps", "drift_speed", "drift_heading", "light_propagation", "silver_lining", "sky_light", "sky_tint", "streak", "streak_direction", "density", "fill_between",
        ],
        "render_mist" => &["amount", "depth", "settle", "patchiness", "patch_size", "seed", "color", "clear_mist"],
        "render_haze" => &["amount", "start", "color", "clear_haze"],
        "picture_extras" => &["title_text", "title_color", "title_size", "title_font", "title_just", "title_offset", "title_bar_color", "title_bar_alpha", "image_overlay", "image_overlay_alpha", "vignette", "vignette_color", "vignette_radius"],
        "plot_map" => &["hillshade", "rotate", "asp", "title_text"],
        "plot_3d" => &[
            "hillshade", "heightmap", "zscale", "baseshape", "solid", "soliddepth", "solidcolor", "solidlinecolor", "shadow", "shadowdepth", "shadowcolor",
            "shadow_darkness", "shadowwidth", "water", "waterdepth", "watercolor", "wateralpha", "waterlinecolor", "waterlinealpha", "linewidth",
            "lineantialias", "soil", "soil_freq", "soil_levels", "soil_color_light", "soil_color_dark", "soil_gradient", "soil_gradient_darken", "theta",
            "phi", "fov", "zoom", "background", "windowsize", "precomputed_normals", "triangulate", "max_error", "max_tri", "verbose", "plot_new",
            "close_previous", "clear_previous", "shoreline_cloud_visibility", "edgeline_cloud_visibility", "waterline_width",
            "water_shader", "water_deep_color", "water_depth_scale", "water_foam", "water_waves", "water_wave_size", "water_glint", "water_sky", "water_wind", "water_caustics", "water_deep", "water_cloud_reflections", "pan",
            "strata", "strata_colors", "strata_layers", "strata_follow", "strata_folds", "strata_rough", "strata_tilt", "strata_tilt_direction", "strata_top", "strata_deep", "strata_contrast", "strata_transparency", "strata_seed", "strata_smooth", "strata_grain", "strata_veins", "strata_inclusions", "strata_inclusion_color", "strata_sharpen",
        ],
        "render_camera" => &["theta", "phi", "zoom", "fov", "shift_vertical", "pan"],
        "render_water" => &["heightmap", "waterdepth", "watercolor", "zscale", "wateralpha", "waterlinecolor", "waterlinealpha", "linewidth", "remove_water", "waterline_width",
            "water_shader", "water_deep_color", "water_depth_scale", "water_foam", "water_waves", "water_wave_size", "water_glint", "water_sky", "water_wind", "water_caustics", "water_deep", "water_cloud_reflections"],
        "render_snapshot" => &["filename", "clear", "title_text", "title_offset", "title_color", "title_size", "title_font", "title_bar_color", "title_bar_alpha", "title_just", "image_overlay", "vignette", "vignette_color", "vignette_radius", "instant_capture", "bring_to_front", "webshot", "width", "height", "software_render"],
        "save_png" => &["hillshade", "filename"],
        "save_obj" => &["filename"],
        "add_object" => &["kind", "x", "y", "size", "rotation", "offset", "color", "color2", "file", "name", "clear"],
        "scatter_objects" => &[
            "kind", "density", "size", "size_variance", "clumping", "clumping_fuzzy", "seed", "min_altitude", "min_altitude_fuzzy", "max_altitude", "max_altitude_fuzzy", "min_slope",
            "min_slope_fuzzy", "max_slope", "max_slope_fuzzy", "facing", "facing_spread", "facing_fuzzy", "color", "color2", "file", "name", "on", "clear",
        ],
        "save_html" => &["filename", "title", "detail", "texture_size", "turn", "panel"],
        "render_base_picture" => &["filename", "saturation", "contrast", "brightness", "tint", "tint_strength", "darken", "repeats", "remove", "keep_shape", "size", "fade"],
        "render_scalebar" => &[
            "limits", "position", "y", "segments", "scale_length", "label_unit", "offset", "radius", "color_first", "color_second", "color_text",
            "text_switch_side", "text_x_offset", "text_y_offset", "text_z_offset", "clear_scalebar", "text_size", "shift_y",
        ],
        "generate_scalebar_overlay" => &[
            "extent", "length", "x", "y", "latlong", "thickness", "bearing", "unit", "flip_ticks", "labels", "text_size", "decimals", "text_offset", "adj",
            "heightmap", "width", "height", "resolution_multiply", "color1", "color2", "text_color", "font", "border_color", "tick_color", "border_width",
            "tick_width", "halo_color", "halo_expand", "halo_alpha", "halo_offset", "halo_blur", "halo_edge_softness", "cellsize", "segments",
        ],
        "render_compass" => &[
            "angle", "position", "altitude", "zscale", "x", "y", "z", "compass_radius", "scale_distance", "color_n", "color_arrow", "color_background",
            "color_bevel", "position_circular", "clear_compass", "shift_x",
        ],
        "generate_compass_overlay" => &[
            "x", "y", "size", "text_size", "bearing", "heightmap", "width", "height", "resolution_multiply", "color1", "color2", "text_color",
            "border_color", "border_width", "compass_type", "font", "halo_color", "halo_expand", "halo_alpha", "halo_offset", "halo_blur", "halo_edge_softness",
        ],
        "render_movie" => &["filename", "type", "frames", "fps", "phi", "theta", "zoom", "fov"],
        "render_depth" => &[
            "focus", "focallength", "fstop", "filename", "preview_focus", "bokehshape", "bokehintensity", "bokehlimit", "rotation", "gamma_correction",
            "aberration", "transparent_water", "heightmap", "zscale", "title_text", "title_offset", "title_color", "title_size", "title_font",
            "title_bar_color", "title_bar_alpha", "image_overlay", "vignette", "vignette_color", "vignette_radius", "progbar", "software_render", "width",
            "height", "camera_location", "camera_lookat", "background", "text_angle", "text_size", "print_scene_info", "instant_capture", "clear",
            "bring_to_front", "blur",
        ],
        "render_highquality" => &[
            "filename", "samples", "sample_method", "min_variance", "light", "lightdirection", "lightaltitude", "lightsize", "lightintensity",
            "lightcolor", "obj_material", "cache_filename", "width", "height", "text_angle", "text_size", "text_offset", "line_radius", "point_radius",
            "smooth_line", "use_extruded_paths", "scale_text_angle", "scale_text_size", "scale_text_offset", "title_text", "title_offset", "title_color",
            "title_size", "title_font", "title_bar_color", "title_bar_alpha", "ground_material", "ground_size", "scene_elements", "camera_location",
            "camera_lookat", "camera_interpolate", "clear", "return_scene", "print_scene_info", "clamp_value", "ambient_light", "sky_color",
            "ground", "ground_color", "exposure", "water_absorption", "look", "relight", "vignette", "vignette_color", "vignette_radius", "image_overlay", "dpi",
            "print_width",
        ],
        "save_matrix" => &["heightmap", "filename"],
        "save_3dprint" => &["filename", "maxwidth", "unit"],
        "c" => &[],
        _ => return None,
    })
}

// ------------------------------------------------------------------ checking code before it runs

/// Every command the code box knows (the names `formals` answers for).
pub const COMMANDS: &[&str] = &[
    "load_heightmap", "raster_to_matrix", "sample_terrain", "add_raster_layer", "use_heightmap", "add_terrain_detail", "set_heightmap",
    "resize_matrix", "flip_vertical", "flipud", "t", "water_below", "pmax", "pmin", "min", "max", "mean", "dim", "nrow", "ncol", "range",
    "print", "help", "add_colour_layer", "add_layer_displacement", "ls", "create_texture", "sphere_shade", "height_shade", "constant_shade",
    "ray_shade", "lamb_shade", "ambient_shade", "detect_water", "add_water", "add_shadow", "add_overlay", "generate_raster_overlay",
    "render_vector_3d", "render_label", "render_legend", "render_points", "generate_vector_overlay", "add_vector_layer",
    "generate_contour_overlay", "cloud_shade", "render_clouds", "render_mist", "render_haze", "picture_extras", "plot_map", "plot_3d", "render_camera", "render_water", "render_snapshot",
    "save_png", "save_obj", "add_object", "scatter_objects", "save_html", "render_base_picture", "render_scalebar",
    "generate_scalebar_overlay", "render_compass", "generate_compass_overlay", "render_movie", "render_depth", "render_highquality",
    "save_matrix", "save_3dprint", "c",
];

/// Commands that read a file, and the argument that names it.
const READS_FILE: &[(&str, &str)] = &[
    ("use_heightmap", "path"),
    ("load_heightmap", "path"),
    ("raster_to_matrix", "path"),
    ("add_raster_layer", "filename"),
    ("generate_raster_overlay", "filename"),
    ("generate_vector_overlay", "filename"),
    ("add_vector_layer", "filename"),
    ("render_vector_3d", "filename"),
    ("add_object", "file"),
    ("scatter_objects", "file"),
    ("render_base_picture", "filename"),
];

/// Commands that save a file, and the argument that names it.
const SAVES_FILE: &[(&str, &str)] = &[
    ("render_snapshot", "filename"),
    ("render_highquality", "filename"),
    ("render_movie", "filename"),
    ("render_depth", "filename"),
    ("save_png", "filename"),
    ("save_obj", "filename"),
    ("save_html", "filename"),
    ("save_matrix", "filename"),
    ("save_3dprint", "filename"),
];

/// Something found while checking code before it runs.
#[derive(Clone, Debug, PartialEq)]
pub struct Issue {
    /// the line it is on (0: the code as a whole)
    pub line: usize,
    /// 2 = an error (the code would stop there), 1 = a warning, 0 = a note
    pub level: u8,
    pub msg: String,
}

/// How many single-letter changes turn one word into the other.
fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut cur = vec![i + 1; b.len() + 1];
        for (j, cb) in b.iter().enumerate() {
            cur[j + 1] = (prev[j + 1] + 1).min(cur[j] + 1).min(prev[j] + usize::from(ca != *cb));
        }
        prev = cur;
    }
    prev[b.len()]
}

/// The closest of some names to a mistyped one (if any is close enough to be meant).
fn closest<'n>(word: &str, names: impl Iterator<Item = &'n str>) -> Option<&'n str> {
    let w = word.to_lowercase();
    names
        .map(|n| (edit_distance(&w, n), n))
        .filter(|(d, n)| *d <= (n.len() / 3).max(2) || n.contains(w.as_str()) && w.len() >= 4)
        .min_by_key(|(d, _)| *d)
        .map(|(_, n)| n)
}

/// R commands that are often written out of habit and that SODcomplex doesn't need.
const R_ONLY: &[&str] = &["library", "require", "requireNamespace", "options", "set.seed", "invisible", "suppressWarnings", "suppressMessages", "rgl", "Sys.sleep", "par", "dev.off", "png", "close3d", "rgl.close"];

/// Check code without running it: whether it reads as code, whether every command and argument
/// name exists, whether names are made before they are used, and whether the files it reads are
/// there (`exists`). Returns what was found, errors first within each line.
pub fn check(src: &str, exists: &dyn Fn(&str) -> bool) -> Vec<Issue> {
    let mut out = Vec::new();
    let prog = match lex(src).and_then(|t| Parser { t, p: 0 }.program()) {
        Ok(p) => p,
        Err(e) => {
            let line = e.strip_prefix("line ").and_then(|r| r.split(':').next()).and_then(|n| n.parse().ok()).unwrap_or(0);
            let tip = if src.contains("function(") || src.contains("for (") || src.contains("for(") || src.contains("if (") || src.contains("if(") {
                " (SODcomplex code has no loops, if or function(): write each step out)"
            } else {
                ""
            };
            out.push(Issue { line, level: 2, msg: format!("The code can't be read: {e}{tip}") });
            return out;
        }
    };
    let mut known: std::collections::HashSet<String> = ["heightmap", "elevation", "pi"].iter().map(|s| s.to_string()).collect();
    let mut plots = false;
    for st in &prog {
        let (e, line, assign) = match st {
            Stmt::Assign(n, e, l) => (e, *l, Some(n.clone())),
            Stmt::Expr(e, l) => (e, *l, None),
        };
        check_expr(e, line, &known, exists, &mut out, &mut plots);
        if let Some(n) = assign {
            known.insert(n);
        }
    }
    if !plots && !out.iter().any(|i| i.level == 2) {
        out.push(Issue { line: 0, level: 1, msg: "There is no plot_3d(): the 3D view won't change. Ask the LLM to end with plot_3d(map, hm, ...)".into() });
    }
    out
}

fn check_expr(e: &Expr, line: usize, known: &std::collections::HashSet<String>, exists: &dyn Fn(&str) -> bool, out: &mut Vec<Issue>, plots: &mut bool) {
    match e {
        Expr::Lit(_) => {}
        Expr::Var(n) => {
            if !known.contains(n) {
                let msg = if formals(n).is_some() {
                    format!("'{n}' is a command: call it with brackets, like {n}(...)")
                } else if n == "montereybay" {
                    "montereybay isn't built into SODcomplex: use heightmap (the data that is open) instead".to_string()
                } else {
                    let tip = closest(n, known.iter().map(|s| s.as_str())).map(|c| format!(" (did you mean {c}?)")).unwrap_or_default();
                    format!("'{n}' is used before it is made{tip}")
                };
                out.push(Issue { line, level: 2, msg });
            }
        }
        Expr::Neg(x) => check_expr(x, line, known, exists, out, plots),
        Expr::Bin(_, a, b) => {
            check_expr(a, line, known, exists, out, plots);
            check_expr(b, line, known, exists, out, plots);
        }
        Expr::Call(name, args) => {
            if !R_ONLY.contains(&name.as_str()) {
                for (_, x) in args {
                    check_expr(x, line, known, exists, out, plots);
                }
            }
            if name == "c" {
                return;
            }
            let Some(f) = formals(name) else {
                let msg = if R_ONLY.contains(&name.as_str()) {
                    format!("{name}() is R, not SODcomplex: delete this line (it isn't needed)")
                } else {
                    let tip = closest(name, COMMANDS.iter().copied()).map(|c| format!(" Did you mean {c}()?")).unwrap_or_default();
                    format!("There is no command {name}().{tip} (help() lists them all)")
                };
                out.push(Issue { line, level: 2, msg });
                return;
            };
            if name == "plot_3d" {
                *plots = true;
            }
            // which argument each value goes to, as bind() matches them
            let mut given: Vec<(&'static str, &Expr)> = Vec::new();
            let mut ok = true;
            for (n, x) in args {
                let Some(n) = n else { continue };
                let exact = f.iter().find(|a| **a == n.as_str());
                let pre: Vec<&&str> = f.iter().filter(|a| a.starts_with(n.as_str())).collect();
                match exact.or(if pre.len() == 1 { Some(pre[0]) } else { None }) {
                    Some(a) => given.push((a, x)),
                    None => {
                        ok = false;
                        let tip = closest(n, f.iter().copied()).map(|c| format!(" Did you mean {c} = ?")).unwrap_or_default();
                        out.push(Issue { line, level: 2, msg: format!("{name}() has no setting called '{n}'.{tip}") });
                    }
                }
            }
            let mut pos: Vec<&Expr> = args.iter().filter(|(n, _)| n.is_none()).map(|(_, x)| x).collect();
            // render_depth takes a file name typed first (as the code box does)
            if name == "render_depth" && matches!(pos.first(), Some(Expr::Lit(LitV::Str(_)))) && !given.iter().any(|(a, _)| *a == "filename") {
                given.push(("filename", pos.remove(0)));
            }
            let mut it = pos.into_iter();
            for a in f {
                if given.iter().any(|(g, _)| g == a) {
                    continue;
                }
                match it.next() {
                    Some(x) => given.push((a, x)),
                    None => break,
                }
            }
            if ok && it.next().is_some() {
                out.push(Issue { line, level: 2, msg: format!("{name}() is given more values than it takes: name them, like setting = value") });
            }
            let text_of = |arg: &str| given.iter().find(|(a, _)| *a == arg).and_then(|(_, x)| if let Expr::Lit(LitV::Str(s)) = x { Some(s.clone()) } else { None });
            if let Some((_, arg)) = READS_FILE.iter().find(|(c, _)| *c == name.as_str()) {
                if let Some(p) = text_of(arg) {
                    if !p.is_empty() && !exists(&p) {
                        out.push(Issue { line, level: 2, msg: format!("{name}() reads \"{p}\", which can't be found. Use a file path from the info packet exactly as written") });
                    }
                }
            }
            if let Some((_, arg)) = SAVES_FILE.iter().find(|(c, _)| *c == name.as_str()) {
                let slow = matches!(name.as_str(), "render_highquality" | "render_movie");
                let what = text_of(arg).map(|p| format!(" \"{p}\"")).unwrap_or_default();
                out.push(Issue {
                    line,
                    level: u8::from(slow),
                    msg: if slow { format!("{name}() saves{what}; it can take minutes") } else { format!("{name}() saves{what}") },
                });
            }
        }
    }
}

/// How much taller than real the code makes the land look (vertical exaggeration), for data
/// with `cell` metres per cell: from use_heightmap's beta_refine (the grid gets that many times
/// finer when terrain filters are on) and plot_3d's zscale. Returns (exaggeration, refine,
/// zscale), or None when they aren't written as plain numbers.
pub fn exaggeration(src: &str, cell: f32) -> Option<(f32, usize, f32)> {
    let prog = lex(src).and_then(|t| Parser { t, p: 0 }.program()).ok()?;
    fn find<'e>(e: &'e Expr, name: &str, out: &mut Vec<&'e Vec<(Option<String>, Expr)>>) {
        match e {
            Expr::Call(n, args) => {
                if n == name {
                    out.push(args);
                }
                for (_, x) in args {
                    find(x, name, out);
                }
            }
            Expr::Bin(_, a, b) => {
                find(a, name, out);
                find(b, name, out);
            }
            Expr::Neg(x) => find(x, name, out),
            _ => {}
        }
    }
    let num = |args: &Vec<(Option<String>, Expr)>, name: &str| {
        args.iter().find(|(n, _)| n.as_deref() == Some(name)).and_then(|(_, x)| match x {
            Expr::Lit(LitV::Num(v)) => Some(*v as f32),
            _ => None,
        })
    };
    let mut uses = Vec::new();
    let mut plots = Vec::new();
    for st in &prog {
        let e = match st {
            Stmt::Assign(_, e, _) | Stmt::Expr(e, _) => e,
        };
        find(e, "use_heightmap", &mut uses);
        find(e, "plot_3d", &mut plots);
    }
    let refine = uses
        .last()
        .map(|a| if a.iter().any(|(n, _)| n.as_deref() == Some("beta")) { num(a, "beta_refine").unwrap_or(1.0).round().clamp(1.0, 12.0) as usize } else { 1 })
        .unwrap_or(1);
    let zscale = num(plots.last()?, "zscale")?;
    if zscale <= 0.0 {
        return None;
    }
    Some((cell / refine as f32 / zscale, refine, zscale))
}

/// The code help, in numbered sections (help() prints it all; help("word") the parts that mention
/// a word).
pub const HELP: &str = include_str!("help.txt");

impl<'a> Interp<'a> {
    pub fn new(hm: Arc<Grid>, view: View3D, cam: Camera, stage: &'a dyn Fn(&str)) -> Self {
        let mut vars = HashMap::new();
        vars.insert("heightmap".to_string(), Value::Matrix(hm.clone()));
        vars.insert("elevation".to_string(), Value::Matrix(hm));
        vars.insert("pi".to_string(), Value::Num(std::f64::consts::PI));
        Interp {
            vars,
            view,
            cam,
            out: Output { effects: Vec::new(), log: Vec::new() },
            stage,
            last_cell: None,
            last_geo: None,
            geo: None,
            geo_grid: None,
            grid_swap: false,
            grid_flip: false,
            fit_frame: None,
            data_key: None,
            window: None,
            prev_layer_mask: None,
            look: MapLook::default(),
            made: HashMap::new(),
        }
    }

    /// A matrix result, remembering what made it.
    fn tagged(&mut self, g: Grid, what: Made) -> Result<Value, String> {
        let g = Arc::new(g);
        self.made.insert(Arc::as_ptr(&g) as usize, what);
        Ok(Value::Matrix(g))
    }

    pub fn run(mut self, src: &str) -> Output {
        let prog = match lex(src).and_then(|t| Parser { t, p: 0 }.program()) {
            Ok(p) => p,
            Err(e) => {
                self.out.log.push((format!("Error: {e}"), true));
                return self.out;
            }
        };
        for st in prog {
            let (r, line) = match st {
                Stmt::Assign(name, e, line) => (self.eval(&e).map(|v| {
                    self.vars.insert(name, v);
                    None
                }), line),
                Stmt::Expr(e, line) => (self.eval(&e).map(Some), line),
            };
            match r {
                Ok(Some(v)) => {
                    if !matches!(v, Value::Null) {
                        self.out.log.push((v.describe(), false));
                    }
                }
                Ok(None) => {}
                Err(e) => {
                    self.out.log.push((format!("Error (line {line}): {e}"), true));
                    break;
                }
            }
        }
        if self.look.surface.is_some() {
            self.out.effects.push(Effect::MapLook(Box::new(self.look.clone())));
        }
        self.out
    }

    fn eval(&mut self, e: &Expr) -> Result<Value, String> {
        match e {
            Expr::Lit(l) => Ok(match l {
                LitV::Num(v) => Value::Num(*v),
                LitV::Str(s) => Value::Str(s.clone()),
                LitV::Bool(b) => Value::Bool(*b),
                LitV::Null => Value::Null,
            }),
            // rayshader's built-in dataset isn't carried (kept out for a smaller program)
            Expr::Var(n) if n == "montereybay" && !self.vars.contains_key(n) => {
                Err("montereybay isn't built into SODcomplex: load elevation data with use_heightmap(\"file.tif\") or a sample, use_heightmap(sample = \"kayira\")".into())
            }
            Expr::Var(n) => self.vars.get(n).cloned().ok_or_else(|| {
                if formals(n).is_some() {
                    format!("'{n}' is a command; call it with brackets, like {n}(...)")
                } else {
                    format!("object '{n}' not found")
                }
            }),
            Expr::Neg(x) => {
                let v = self.eval(x)?;
                arith("-", &Value::Num(0.0), &v)
            }
            Expr::Bin(op, a, b) => {
                let a = self.eval(a)?;
                let b = self.eval(b)?;
                arith(op, &a, &b)
            }
            Expr::Call(name, args) => {
                let mut pos = Vec::new();
                let mut named = Vec::new();
                for (n, x) in args {
                    let v = self.eval(x)?;
                    match n {
                        Some(n) => named.push((n.clone(), v)),
                        None => pos.push(v),
                    }
                }
                if name == "c" {
                    let mut out = Vec::new();
                    for v in pos.into_iter().chain(named.into_iter().map(|(_, v)| v)) {
                        match v {
                            Value::List(l) => out.extend(l),
                            o => out.push(o),
                        }
                    }
                    return Ok(Value::List(out));
                }
                // render_depth's first setting is focus in rayshader; a file name typed first is
                // taken as the file name
                if name == "render_depth" && matches!(pos.first(), Some(Value::Str(_))) && !named.iter().any(|(n, _)| n == "filename") {
                    let f = pos.remove(0);
                    named.push(("filename".to_string(), f));
                }
                let f = formals(name).ok_or_else(|| format!("could not find function \"{name}\" (type help() for the list)"))?;
                let bound = bind(name, f, pos, named)?;
                (self.stage)(&format!("Running {name}()"));
                self.call(name, &bound)
            }
        }
    }

    /// The `heightmap` argument, or the window's elevation data.
    fn heightmap_arg(&self, a: &Bound, fname: &str) -> Result<Arc<Grid>, String> {
        match a.raw("heightmap") {
            Some(Value::Matrix(m)) => Ok(m.clone()),
            _ => match self.vars.get("heightmap") {
                Some(Value::Matrix(m)) => Ok(m.clone()),
                _ => Err(format!("{fname}(): no elevation data")),
            },
        }
    }

    /// Where `hm` sits on the map: (map position, original grid size, swapped, flipped). Only
    /// for the window's (or the loaded file's) data, possibly at another detail level.
    fn placement_for(&self, hm: &Grid) -> (Option<crate::vector::GeoRef>, (usize, usize), bool, bool) {
        let matched = match self.geo_grid {
            Some((w, h)) => {
                let (ew, eh) = if self.grid_swap { (h, w) } else { (w, h) };
                (hm.w * eh).abs_diff(hm.h * ew) <= ew + eh
            }
            None => false,
        };
        match (matched, self.geo_grid) {
            (true, Some(g)) => (self.geo.clone(), g, self.grid_swap, self.grid_flip),
            _ => (None, (hm.w, hm.h), false, false),
        }
    }

    /// Read a vector file named by `filename`, line it up with the heightmap and take its colours
    /// (color, or color_field with values/colors/palette).
    #[allow(clippy::type_complexity)]
    fn vector_layer(
        &mut self,
        a: &Bound,
        fname: &str,
    ) -> Result<(crate::vector::VectorData, crate::vector::Placed, crate::vector::VectorStyle, Arc<Grid>, bool, bool), String> {
        let path = a.text("filename", "")?;
        if path.is_empty() {
            return Err(format!("{fname}(): give the vector file's name, e.g. {fname}(\"roads.shp\")"));
        }
        let hm = self.heightmap_arg(a, fname)?;
        let data = crate::vector::load(std::path::Path::new(&path)).map_err(|e| format!("{fname}(): {e}"))?;
        let mut st = crate::vector::VectorStyle::default();
        st.color = a.text("color", &st.color)?;
        if let Some(f) = a.opt_text("color_field")? {
            if data.field_index(&f).is_none() {
                return Err(format!("{fname}(): the file has no field '{f}' (fields: {})", data.fields.join(", ")));
            }
            st.color_by = Some(f);
            st.palette = a.text("palette", "Set2")?;
            st.refresh_categories(&data);
            let vals = text_list(a.raw("values"));
            let cols = text_list(a.raw("colors"));
            for (v, c) in vals.iter().zip(cols.iter()) {
                if let Some(e) = st.categories.iter_mut().find(|(k, _)| k == v) {
                    e.1 = c.clone();
                }
            }
        }
        if let Some(f) = a.opt_text("classify_field")? {
            if !crate::vector::numeric_fields(&data).contains(&f) {
                return Err(format!("{fname}(): '{f}' is not a field of numbers (number fields: {})", crate::vector::numeric_fields(&data).join(", ")));
            }
            let mut c = crate::vector::Classify::new(&f, &data);
            c.method = a.text("method", "jenks")?;
            if !crate::vector::CLASS_METHODS.iter().any(|(k, _)| *k == c.method) {
                return Err(format!("{fname}(): method should be one of jenks, quantile, equal, pretty, stddev, manual"));
            }
            c.n = a.f("n_classes", 5.0)?.round().clamp(1.0, 12.0) as usize;
            c.ramp = a.text("ramp", "YlOrRd")?;
            match a.nums("breaks")?.filter(|b| b.len() >= 2) {
                // edges given (a saved project): use them as they are, keeping the method's name
                Some(b) => {
                    if !a.has("method") {
                        c.method = "manual".into();
                    }
                    c.n = b.len() - 1;
                    c.breaks = b.iter().map(|x| *x as f64).collect();
                    c.recolor();
                }
                None => c.rebreak(&data),
            }
            let cols = text_list(a.raw("colors"));
            for (k, col) in cols.into_iter().enumerate() {
                if k < c.colors.len() {
                    c.colors[k] = col;
                }
            }
            if let Some(r) = a.nums("size_range")? {
                if r.len() >= 2 {
                    c.graduated = true;
                    c.size_min = r[0];
                    c.size_max = r[1];
                }
            }
            st.color_by = None;
            st.classify = Some(c);
        }
        let (geo, grid, swap, flip) = self.placement_for(&hm);
        let mut frame = self.fit_frame.take();
        let placed = crate::vector::place(&data, geo.as_ref(), grid, &mut frame);
        self.fit_frame = frame;
        Ok((data, placed, st, hm, swap, flip))
    }

    fn call(&mut self, name: &str, a: &Bound) -> Result<Value, String> {
        let m = |g: Grid| Ok(Value::Matrix(Arc::new(g)));
        let im = |g: Img| Ok(Value::Image(Arc::new(g)));
        match name {
            "add_layer_displacement" => {
                // hm = add_layer_displacement(hm, hm_base, displacement = 12, ...): raise the ground
                // where the layer lies (decided on the base ground)
                let l = colour_layer_arg(a)?;
                let hm = self.heightmap_arg(a, "add_layer_displacement")?;
                let base = if a.has("base") { a.matrix("base")? } else { hm.clone() };
                if base.w != hm.w || base.h != hm.h {
                    return Err("add_layer_displacement(): heightmap and base must be the same size".into());
                }
                let cell = a.f("cellsize", self.last_cell.unwrap_or(self.view.zscale))?;
                let mut g = (*hm).clone();
                // a child layer is limited to the layer before it (in this code's order)
                let ground = crate::layers::Ground::of(&base, cell);
                let prev = self.prev_layer_mask.take().filter(|p| p.len() == base.w * base.h);
                let mask = crate::layers::mask(&l, &base, &ground, prev.as_deref().map(|p| &p[..]));
                crate::layers::shape_one(&mut g, &l, &mask);
                self.prev_layer_mask = Some(mask);
                m(g)
            }
            "add_colour_layer" => {
                let l = colour_layer_arg(a)?;
                if a.has("hillshade") {
                    // in a map recipe: map |> add_colour_layer(hm, ...)
                    let mut img = (*a.image("hillshade")?).clone();
                    let hm = self.heightmap_arg(a, "add_colour_layer")?;
                    let cell = a.f("cellsize", self.last_cell.unwrap_or(self.view.zscale))?;
                    if img.w != hm.w || img.h != hm.h {
                        return Err(format!("add_colour_layer(): the map is {} x {} but the elevation matrix is {} x {}", img.w, img.h, hm.w, hm.h));
                    }
                    let ground = crate::layers::Ground::of(&hm, cell);
                    let prev = self.prev_layer_mask.take().filter(|p| p.len() == hm.w * hm.h);
                    let mask = crate::layers::mask(&l, &hm, &ground, prev.as_deref().map(|p| &p[..]));
                    crate::layers::colour_one(&mut img, &l, &mask);
                    self.prev_layer_mask = Some(mask);
                    im(img)
                } else {
                    // on its own: a layer in the panel's Colour layers list
                    self.out.effects.push(Effect::ColourLayer(Box::new(l), a.boolean("clear", false)?));
                    Ok(Value::Null)
                }
            }
            "help" => {
                let topic = a.text("topic", "")?.trim().to_lowercase();
                let help = HELP.replace("\r\n", "\n");
                if topic.is_empty() {
                    self.out.log.push((help, false));
                } else {
                    // whole numbered sections whose heading has the word, and the commands (with
                    // their notes) that mention it
                    let mut parts: Vec<String> = Vec::new();
                    for sec in help.split("\n\n\n").skip(1) {
                        let head = sec.lines().next().unwrap_or("");
                        if head.to_lowercase().contains(&topic) {
                            parts.push(sec.to_string());
                            continue;
                        }
                        let mut hits: Vec<String> = Vec::new();
                        let mut entry: Vec<&str> = Vec::new();
                        let mut flush = |entry: &mut Vec<&str>| {
                            if entry.iter().any(|l| l.to_lowercase().contains(&topic)) {
                                hits.push(entry.join("\n"));
                            }
                            entry.clear();
                        };
                        for l in sec.lines().skip(2) {
                            // a command starts two spaces in; its notes are indented further
                            if l.starts_with("  ") && !l.starts_with("   ") {
                                flush(&mut entry);
                            }
                            entry.push(l);
                        }
                        flush(&mut entry);
                        if !hits.is_empty() {
                            parts.push(format!("{head}\n{}", hits.join("\n")));
                        }
                    }
                    if parts.is_empty() {
                        self.out.log.push((format!("Nothing in the help mentions \"{topic}\". Type help() for the whole list."), false));
                    } else {
                        self.out.log.push((parts.join("\n\n"), false));
                    }
                }
                Ok(Value::Null)
            }
            "ls" => {
                let mut k: Vec<&String> = self.vars.keys().collect();
                k.sort();
                Ok(Value::Str(k.into_iter().cloned().collect::<Vec<_>>().join(" ")))
            }
            "print" => {
                let v = a.raw("x").cloned().unwrap_or(Value::Null);
                self.out.log.push((v.describe(), false));
                Ok(Value::Null)
            }
            "load_heightmap" | "raster_to_matrix" => {
                let p = a.text("path", "")?;
                let l = crate::terrain::load(std::path::Path::new(&p))?;
                crate::credits::note_file(std::path::Path::new(&p), crate::credits::Role::Elevation);
                self.last_cell = l.suggested_zscale;
                self.last_geo = l.geo.clone();
                // vector overlays made after this line up with this file
                self.geo = l.geo.clone();
                self.geo_grid = Some((l.grid.w, l.grid.h));
                self.grid_swap = false;
                self.grid_flip = false;
                self.fit_frame = None;
                let pos = l.geo.as_ref().map(|g| format!(" Map position: {}.", g.describe())).unwrap_or_default();
                self.out.log.push((format!("Loaded {} ({} x {}). {}{pos}", l.name, l.grid.w, l.grid.h, l.info), false));
                m(l.grid)
            }
            "add_raster_layer" => {
                if a.boolean("remove", false)? {
                    self.out.effects.push(Effect::SetRaster(None));
                    return Ok(Value::Null);
                }
                let path = a.text("filename", "")?;
                if path.is_empty() {
                    return Err("add_raster_layer(): give the raster's file name".into());
                }
                let range = a.nums("range")?.filter(|r| r.len() >= 2).map(|r| (r[0], r[1]));
                let mode = a.opt_text("blend_mode")?;
                if let Some(m) = &mode {
                    if !crate::raster::BLEND_MODES.iter().any(|(k, _)| k == m) {
                        return Err(format!("add_raster_layer(): unknown blend_mode \"{m}\""));
                    }
                }
                self.out.effects.push(Effect::SetRaster(Some(RasterSpec {
                    path,
                    palette: a.opt_text("palette")?,
                    range,
                    color_stretch: a.opt_text("color_stretch")?,
                    stretch_percent: a.nums("stretch_percent")?.filter(|p| p.len() >= 2).map(|p| (p[0], p[1])),
                    stddev: a.opt_f("stddev")?,
                    gamma: a.opt_f("gamma")?,
                    brightness: a.f("brightness", 0.0)?.clamp(-1.0, 1.0),
                    contrast: a.f("contrast", 1.0)?.clamp(0.0, 3.0),
                    sharpen: a.f("sharpen", 0.0)?.clamp(0.0, crate::raster::SHARPEN_MAX),
                    sharpen_radius: a.f("sharpen_radius", 1.0)?.clamp(0.5, 5.0),
                    legend: a.boolean("legend", false)?,
                    legend_type: a.text("legend_type", "auto")?,
                    legend_title: a.text("legend_title", "")?,
                    legend_labels: text_list(a.raw("legend_keys")).into_iter().zip(text_list(a.raw("legend_labels"))).collect(),
                    mode,
                    opacity: a.f("alphalayer", 1.0)?.clamp(0.0, 1.0),
                    before_shadows: a.boolean("before_shadows", true)?,
                    stretch: a.boolean("stretch", false)?,
                    smooth: a.boolean("smooth", true)?,
                    show: a.boolean("show", true)?,
                })));
                Ok(Value::Null)
            }
            "add_terrain_detail" => {
                let hm = self.heightmap_arg(a, "add_terrain_detail")?;
                let (d, old) = terrain_args(a)?;
                if old {
                    self.out.log.push((OLD_TERRAIN_NOTE.into(), false));
                }
                m(crate::detail::apply(&hm, &d))
            }
            "use_heightmap" => {
                let detail = a.f("detail", 1.0)?.clamp(0.05, 1.0);
                let swap = a.boolean("swap", false)?;
                let flip = a.boolean("flip", false)?;
                let upside_down = a.boolean("upside_down", false)?;
                let path = a.opt_text("path")?;
                let sample = match a.opt_text("sample")? {
                    Some(k) => Some((k, a.num("size", 400.0)?.clamp(16.0, 4000.0) as usize, a.num("seed", 1.0)?.max(0.0) as u32)),
                    None => None,
                };
                if path.is_none() && sample.is_none() {
                    return Err("use_heightmap(): give a file, use_heightmap(\"dem.tif\"), or a sample, use_heightmap(sample = \"bay\", size = 400, seed = 1)".into());
                }
                let (terrain, old) = terrain_args(a)?;
                if old {
                    self.out.log.push((OLD_TERRAIN_NOTE.into(), false));
                }
                let key = data_key(path.as_deref(), sample.as_ref().map(|(k, s, d)| (k.as_str(), *s, *d)), detail, swap, flip, upside_down, &terrain);
                if self.data_key.as_deref() != Some(key.as_str()) {
                    // not what the window shows: load it the way the panel would
                    let (g, geo, cell) = match (&path, &sample) {
                        (Some(p), _) => {
                            let l = crate::terrain::load(std::path::Path::new(p))?;
                            crate::credits::note_file(std::path::Path::new(p), crate::credits::Role::Elevation);
                            self.out.log.push((format!("Loaded {} ({} x {}). {}", l.name, l.grid.w, l.grid.h, l.info), false));
                            (l.grid, l.geo, l.suggested_zscale)
                        }
                        (None, Some((k, s, d))) => {
                            let (g, zs) = crate::terrain::sample(k, *s, *d);
                            (g, crate::terrain::sample_geo(k), Some(zs))
                        }
                        _ => unreachable!(),
                    };
                    let (mut g, cell) = working_grid(g, cell);
                    self.geo_grid = Some(match &geo {
                        Some(r) => (r.w, r.h),
                        None => (g.w, g.h),
                    });
                    if (detail - 1.0).abs() > 1e-3 {
                        g = g.scale(detail);
                    }
                    if !terrain.is_off() {
                        let c = cell.map(|c| c.abs() / detail).unwrap_or(0.0);
                        g = crate::detail::apply_cell(&g, &terrain, c);
                    }
                    if swap {
                        g = g.transposed();
                    }
                    if flip {
                        g = g.flip_vertical();
                    }
                    if upside_down {
                        g = g.map(|v| -v);
                    }
                    let g = Arc::new(g);
                    self.vars.insert("heightmap".into(), Value::Matrix(g.clone()));
                    self.vars.insert("elevation".into(), Value::Matrix(g));
                    self.geo = geo.clone();
                    self.last_geo = geo;
                    self.last_cell = cell;
                    self.grid_swap = swap;
                    self.grid_flip = flip;
                    self.fit_frame = None;
                    self.data_key = Some(key);
                }
                self.out.effects.push(Effect::UseData { path, sample, detail, swap, flip, upside_down, terrain: Box::new(terrain) });
                Ok(Value::Null)
            }
            "sample_terrain" => {
                let (g, _) = crate::terrain::sample(&a.text("kind", "kayira")?, a.num("size", 400.0)? as usize, a.num("seed", 1.0)? as u32);
                m(g)
            }
            "set_heightmap" => {
                let g = a.matrix("heightmap")?;
                let n = a.text("name", "from code")?;
                self.vars.insert("heightmap".into(), Value::Matrix(g.clone()));
                let geo = self.last_geo.clone().filter(|r| r.w == g.w && r.h == g.h);
                self.out.effects.push(crate::script::Effect::SetData(g, n, self.last_cell, geo));
                Ok(Value::Null)
            }
            "resize_matrix" => m(a.matrix("heightmap")?.scale(a.f("scale", 1.0)?.clamp(0.01, 20.0))),
            "t" => m(a.matrix("x")?.transposed()),
            "water_below" => {
                let (level, min_area) = (a.f("level", 0.0)?, a.opt_f("min_area")?);
                let g = shade::water_below(&*a.matrix("heightmap")?, level, min_area);
                self.tagged(g, Made::Water { by_level: true, level, min_area })
            }
            "flip_vertical" | "flipud" => m(a.matrix("heightmap")?.flip_vertical()),
            "pmax" | "pmin" => {
                let g = a.matrix("x")?;
                let v = a.f("value", 0.0)?;
                let mx = name == "pmax";
                m(g.map(|x| if !x.is_finite() { x } else if mx { x.max(v) } else { x.min(v) }))
            }
            "min" | "max" | "mean" | "range" | "dim" | "nrow" | "ncol" => {
                let g = match a.raw("x") {
                    Some(Value::Matrix(g)) => g.clone(),
                    Some(Value::Num(v)) => return Ok(Value::Num(*v)),
                    _ => return Err(format!("{name}(): needs a matrix")),
                };
                let (lo, hi) = g.min_max();
                Ok(match name {
                    "min" => Value::Num(lo as f64),
                    "max" => Value::Num(hi as f64),
                    "mean" => Value::Num(g.mean() as f64),
                    "range" => Value::List(vec![Value::Num(lo as f64), Value::Num(hi as f64)]),
                    "nrow" => Value::Num(g.h as f64),
                    "ncol" => Value::Num(g.w as f64),
                    _ => Value::List(vec![Value::Num(g.h as f64), Value::Num(g.w as f64)]),
                })
            }
            "create_texture" => {
                let t = |k: &str| a.text(k, "white");
                let corners = match a.raw("cornercolors") {
                    Some(Value::List(l)) if l.len() == 4 => {
                        let v: Vec<String> = l.iter().map(|x| if let Value::Str(s) = x { s.clone() } else { "white".into() }).collect();
                        Some(v)
                    }
                    _ => None,
                };
                let c = corners.as_ref().map(|v| [v[0].as_str(), v[1].as_str(), v[2].as_str(), v[3].as_str()]);
                im(shade::create_texture(&t("lightcolor")?, &t("shadowcolor")?, &t("leftcolor")?, &t("rightcolor")?, &t("centercolor")?, c))
            }
            "sphere_shade" => {
                let hm = a.matrix("heightmap")?;
                let tex = match a.raw("texture") {
                    None => shade::builtin_texture("imhof1").unwrap(),
                    Some(Value::Str(s)) => shade::builtin_texture(s)
                        .ok_or_else(|| format!("sphere_shade(): texture \"{s}\" not recognised; choose imhof1, imhof2, imhof3, imhof4, desert, bw or unicorn"))?,
                    Some(Value::Image(i)) => (**i).clone(),
                    Some(v) => return Err(format!("sphere_shade(): texture should be a palette name or create_texture(), not {}", v.type_name())),
                };
                let ci = a.f("colorintensity", 1.0)?;
                if ci <= 0.0 {
                    return Err("sphere_shade(): colorintensity must be greater than 0".into());
                }
                let pal = match a.raw("texture") {
                    None => Some("imhof1".to_string()),
                    Some(Value::Str(s)) => Some(s.clone()),
                    _ => None,
                };
                // (a new map starts: its shadows and water are read afresh)
                self.look = MapLook { surface: pal.map(|p| ("sphere", p, ci)), ..MapLook::default() };
                im(shade::sphere_shade(&hm, a.f("sunangle", 315.0)?, &tex, ci, a.opt_f("zscale")?))
            }
            "height_shade" => {
                let hm = a.matrix("heightmap")?;
                let pal = match a.raw("texture") {
                    None => shade::height_palette("default"),
                    Some(Value::Str(s)) => shade::height_palette(s),
                    Some(Value::List(l)) => {
                        let stops: Vec<[f32; 3]> = l.iter().filter_map(|x| if let Value::Str(s) = x { crate::grid::parse_color(s) } else { None }).collect();
                        if stops.len() < 2 {
                            return Err("height_shade(): give at least two colours".into());
                        }
                        shade::ramp(&stops, 256).into_iter().map(crate::grid::lin3).collect()
                    }
                    Some(v) => return Err(format!("height_shade(): texture should be a palette name or colours, not {}", v.type_name())),
                };
                let range = a.nums("range")?.filter(|r| r.len() >= 2).map(|r| (r[0].min(r[1]), r[0].max(r[1])));
                let name = match a.raw("texture") {
                    None => Some("default".to_string()),
                    Some(Value::Str(s)) => Some(s.clone()),
                    _ => None,
                };
                self.look = MapLook { surface: name.map(|p| ("height", p, 1.0)), ..MapLook::default() };
                im(shade::height_shade(&hm, &pal, range))
            }
            "constant_shade" => {
                let c = a.text("color", "white")?;
                self.look = MapLook { surface: Some(("constant", c.clone(), 1.0)), ..MapLook::default() };
                im(shade::constant_shade(&*a.matrix("heightmap")?, &c, a.f("alpha", 1.0)?))
            }
            "ray_shade" => {
                let hm = a.matrix("heightmap")?;
                let alt = a.f("sunaltitude", 45.0)?;
                let ab = match a.nums("anglebreaks")? {
                    Some(v) => Some(v),
                    None => a.opt_f("lightwidth")?.map(|w| shade::sun_anglebreaks(alt, w)),
                };
                let (angle, lambert) = (a.f("sunangle", 315.0)?, a.boolean("lambert", true)?);
                let g = shade::ray_shade(&hm, alt, angle, a.f("zscale", 1.0)?, lambert, ab.as_deref(), a.opt_f("maxsearch")?);
                self.tagged(g, Made::Ray { lambert, alt, angle })
            }
            "lamb_shade" => {
                let (alt, angle) = (a.f("sunaltitude", 45.0)?, a.f("sunangle", 315.0)?);
                let g = shade::lamb_shade(&*a.matrix("heightmap")?, alt, angle, a.f("zscale", 1.0)?);
                self.tagged(g, Made::Lamb { alt, angle })
            }
            "ambient_shade" => {
                // strength: a SODcomplex addition (1 = rayshader's values)
                let strength = a.f("strength", 1.0)?.clamp(0.1, 10.0);
                let g = shade::ao_strength(shade::ambient_shade(&*a.matrix("heightmap")?, a.num("sunbreaks", 24.0)? as usize, a.f("maxsearch", 30.0)?, a.f("zscale", 1.0)?), strength);
                self.tagged(g, Made::Ambient { strength })
            }
            "detect_water" => {
                let min_area = a.opt_f("min_area")?;
                let g = shade::detect_water(&*a.matrix("heightmap")?, a.f("zscale", 1.0)?, a.f("cutoff", 0.999)?, min_area, a.opt_f("max_height")?);
                self.tagged(g, Made::Water { by_level: false, level: 0.0, min_area })
            }
            "add_water" => {
                let wm = a.matrix("watermap")?;
                let color = a.text("color", "imhof1")?;
                if let Some(Made::Water { by_level, level, min_area }) = self.made.get(&(Arc::as_ptr(&wm) as usize)).cloned() {
                    self.look.water = Some((by_level, level, min_area, color.clone()));
                }
                im(shade::add_water(&*a.image("hillshade")?, &*wm, &color))
            }
            "add_shadow" => {
                let (img, sh) = match (a.raw("hillshade"), a.raw("shadowmap")) {
                    (Some(Value::Matrix(x)), Some(Value::Image(i))) => (i.clone(), x.clone()),
                    _ => (a.image("hillshade")?, a.matrix("shadowmap")?),
                };
                let dark = a.f("max_darken", 0.7)?;
                match self.made.get(&(Arc::as_ptr(&sh) as usize)).cloned() {
                    Some(Made::Ray { lambert, alt, angle }) => {
                        self.look.ray = Some((dark, lambert));
                        self.look.sun = Some((angle, alt));
                    }
                    Some(Made::Lamb { alt, angle }) => {
                        self.look.lamb = Some(dark);
                        self.look.sun.get_or_insert((angle, alt));
                    }
                    Some(Made::Ambient { strength }) => self.look.ambient = Some((dark, strength)),
                    Some(Made::Cloud(p, sun)) => self.look.cloud_shadow = Some((dark, p, sun)),
                    _ => {}
                }
                im(shade::add_shadow(&img, &sh, dark))
            }
            "generate_vector_overlay" | "add_vector_layer" => {
                let (data, placed, mut st, hm, swap, flip) = self.vector_layer(a, "generate_vector_overlay")?;
                st.outline_color = a.text("outline_color", &st.outline_color)?;
                st.fill_opacity = a.f("fill_opacity", st.fill_opacity)?.clamp(0.0, 1.0);
                st.line_opacity = a.f("line_opacity", st.line_opacity)?.clamp(0.0, 1.0);
                st.line_width = a.f("linewidth", st.line_width)?.max(0.0);
                st.outline_width = a.f("outline_width", st.outline_width)?.max(0.0);
                st.point_size = a.f("point_size", st.point_size)?.max(0.0);
                st.point_shape = a.text("point_shape", &st.point_shape)?;
                if !a.boolean("draw_points", true)? {
                    st.point_mode = "3d".into();
                }
                st.fuzz = a.f("fuzz", 0.0)?.clamp(0.0, 25.0);
                st.fuzz_irregular = a.f("fuzz_irregular", 0.0)?.clamp(0.0, 1.0);
                if let Some(f) = a.opt_text("label_field")? {
                    if data.field_index(&f).is_none() {
                        return Err(format!("generate_vector_overlay(): the file has no field '{f}' (fields: {})", data.fields.join(", ")));
                    }
                    st.label_field = Some(f);
                }
                st.label_font = a.text("font", &st.label_font)?;
                if let Some(t) = fonttype(a, name)? {
                    (st.label_bold, st.label_italic) = (t.bold, t.italic);
                }
                st.label_size = a.f("text_size", st.label_size)?.max(0.1);
                st.label_color = a.text("text_color", &st.label_color)?;
                st.label_halo = a.boolean("halo", st.label_halo)?;
                st.label_halo_color = a.text("halo_color", &st.label_halo_color)?;
                st.label_avoid_overlap = a.boolean("avoid_overlap", st.label_avoid_overlap)?;
                let detail = a.f("resolution_multiply", 1.0)?.round().clamp(1.0, 4.0) as usize;
                if name == "add_vector_layer" {
                    st.point_mode = a.text("point_mode", if st.point_mode == "3d" { "3d" } else { "map" })?;
                    st.point3d_size = a.f("point3d_size", st.point3d_size)?.max(0.01);
                    st.point3d_offset = a.f("point3d_offset", st.point3d_offset)?;
                    st.label_mode = a.text("label_mode", "map")?;
                    let (lo, hi) = hm.min_max();
                    st.label_height = a.f("label_height", ((hi - lo).abs() * 0.25).round())?;
                    st.legend_title = a.text("legend_title", "")?;
                    st.visible = a.boolean("visible", true)?;
                    st.legend_show = a.boolean("legend_show", true)?;
                    st.label_line_color = a.text("label_linecolor", &st.label_line_color)?;
                    st.label_line_width = a.f("label_linewidth", st.label_line_width)?.max(0.0);
                    st.label_line_alpha = a.f("label_linealpha", st.label_line_alpha)?.clamp(0.0, 1.0);
                    st.label_dashed = a.boolean("label_dashed", false)?;
                    match a.raw("label_background") {
                        Some(Value::Str(c)) => {
                            st.label_box = true;
                            st.label_box_color = c.clone();
                        }
                        Some(_) => st.label_box = false,
                        None => {}
                    }
                    st.label_box_opacity = a.f("label_background_alpha", st.label_box_opacity)?.clamp(0.0, 1.0);
                    let keys = text_list(a.raw("legend_keys"));
                    let labs = text_list(a.raw("legend_labels"));
                    st.legend_labels = keys.into_iter().zip(labs).collect();
                    let _ = (placed, detail, swap, flip);
                    self.out.effects.push(Effect::AddVectorLayer(data.path.clone(), Box::new(st)));
                    return Ok(Value::Null);
                }
                let (np, nl, npg) = data.counts();
                self.out.log.push((format!("{}: {np} points, {nl} lines, {npg} polygons, {}", data.name, placed.note), false));
                let layer = crate::vector::VectorLayer { data: Arc::new(data), placed: Arc::new(placed), style: st };
                let (w, h) = ((hm.w.max(2) - 1) * detail + 1, (hm.h.max(2) - 1) * detail + 1);
                let mut img = Img::new(w, h, [0.0, 0.0, 0.0, 0.0]);
                let fr = crate::vector::Frame { gw: hm.w, gh: hm.h, detail: detail as f32, swap, flip, keep_alpha: false };
                crate::vector::draw_layers(&mut img, &[layer], fr);
                im(img)
            }
            "add_overlay" => {
                let base = a.image("hillshade")?;
                let ov = a.image("overlay")?;
                let alpha = a.f("alphalayer", 1.0)?;
                let mode = a.text("blend_mode", "normal")?;
                if !crate::raster::BLEND_MODES.iter().any(|(k, _)| *k == mode) {
                    let names: Vec<&str> = crate::raster::BLEND_MODES.iter().map(|(k, _)| *k).collect();
                    return Err(format!("add_overlay(): unknown blend_mode \"{mode}\" (one of: {})", names.join(", ")));
                }
                if mode == "normal" {
                    im(shade::add_overlay(&base, &ov, alpha))
                } else {
                    let mut out = if ov.w > base.w && ov.h > base.h { base.resized(ov.w, ov.h) } else { (*base).clone() };
                    crate::raster::blend(&mut out, &ov, &mode, alpha);
                    im(out)
                }
            }
            "generate_raster_overlay" => {
                let path = a.text("filename", "")?;
                if path.is_empty() {
                    return Err("generate_raster_overlay(): give the raster's file name, e.g. generate_raster_overlay(\"landcover.tif\")".into());
                }
                let hm = self.heightmap_arg(a, "generate_raster_overlay")?;
                let r = crate::raster::load(std::path::Path::new(&path)).map_err(|e| format!("generate_raster_overlay(): {e}"))?;
                crate::credits::note_file(std::path::Path::new(&path), crate::credits::Role::Imagery);
                let mut st = crate::raster::RasterStyle::for_raster(&r);
                st.palette = a.text("palette", &st.palette)?;
                if let Some(rg) = a.nums("range")? {
                    if rg.len() >= 2 {
                        st.min = rg[0];
                        st.max = rg[1];
                    }
                }
                st.stretch = a.boolean("stretch", false)?;
                st.smooth = a.boolean("smooth", true)?;
                st.color_stretch = a.text("color_stretch", &st.color_stretch)?;
                if let Some(p) = a.nums("stretch_percent")?.filter(|p| p.len() >= 2) {
                    st.stretch_low = p[0];
                    st.stretch_high = p[1];
                }
                st.stddev_n = a.f("stddev", st.stddev_n)?.max(0.05);
                st.gamma = a.f("gamma", st.gamma)?.clamp(0.05, 10.0);
                st.brightness = a.f("brightness", 0.0)?.clamp(-1.0, 1.0);
                st.contrast = a.f("contrast", 1.0)?.clamp(0.0, 3.0);
                st.sharpen = a.f("sharpen", 0.0)?.clamp(0.0, crate::raster::SHARPEN_MAX);
                st.sharpen_radius = a.f("sharpen_radius", 1.0)?.clamp(0.5, 5.0);
                let (geo, grid, swap, flip) = self.placement_for(&hm);
                let pl = crate::raster::Placement { geo, grid, swap, flip };
                self.out.log.push((format!("{}: {}", r.name, r.info), false));
                im(crate::raster::sharpen(&crate::raster::resample(&r, &st, hm.w, hm.h, &pl), &r, &st, &pl))
            }
            "render_vector_3d" => {
                let (data, placed, mut st, hm, swap, flip) = self.vector_layer(a, "render_vector_3d")?;
                if a.boolean("clear_previous", false)? {
                    self.view.code_markers = Arc::new(Vec::new());
                }
                let (lo, hi) = hm.min_max();
                st.point_mode = if a.boolean("points", true)? { "3d".into() } else { "map".into() };
                st.point3d_size = a.f("point_size", st.point3d_size)?.max(0.01);
                st.point3d_offset = a.f("offset", 0.0)?;
                st.fill_opacity = a.f("fill_opacity", 1.0)?.clamp(0.0, 1.0);
                if let Some(f) = a.opt_text("label_field")? {
                    if data.field_index(&f).is_none() {
                        return Err(format!("render_vector_3d(): the file has no field '{f}' (fields: {})", data.fields.join(", ")));
                    }
                    st.label_field = Some(f);
                    st.label_mode = "3d".into();
                }
                st.label_height = a.f("height", (hi - lo).abs() * 0.25)?;
                st.label_line_color = a.text("linecolor", &st.label_line_color)?;
                st.label_line_width = a.f("linewidth", st.label_line_width)?.max(0.0);
                st.label_line_alpha = a.f("linealpha", 1.0)?.clamp(0.0, 1.0);
                st.label_dashed = a.boolean("dashed", false)?;
                st.label_color = a.text("textcolor", &st.label_color)?;
                st.label_size = a.f("textsize", st.label_size)?.max(0.1);
                st.label_font = a.text("font", &st.label_font)?;
                if let Some(t) = fonttype(a, name)? {
                    (st.label_bold, st.label_italic) = (t.bold, t.italic);
                }
                match a.raw("halo_color") {
                    Some(Value::Str(c)) => {
                        st.label_halo = true;
                        st.label_halo_color = c.clone();
                    }
                    _ => st.label_halo = a.has("halo_color"),
                }
                match a.raw("background") {
                    Some(Value::Str(c)) => {
                        st.label_box = true;
                        st.label_box_color = c.clone();
                    }
                    _ => st.label_box = false,
                }
                st.label_box_opacity = a.f("background_alpha", st.label_box_opacity)?.clamp(0.0, 1.0);
                let layer = crate::vector::VectorLayer { data: Arc::new(data), placed: Arc::new(placed), style: st };
                let fr = crate::vector::Frame { gw: hm.w, gh: hm.h, detail: 1.0, swap, flip, keep_alpha: false };
                let mut ms = (*self.view.code_markers).clone();
                ms.extend(crate::vector::markers(&[layer], fr));
                self.view.code_markers = Arc::new(ms);
                self.out.effects.push(Effect::View(self.view.clone()));
                Ok(Value::Null)
            }
            "render_legend" => {
                let d = crate::vector::LegendSettings::default();
                let mut s = crate::vector::LegendSettings {
                    on_3d: a.boolean("on_3d", true)?,
                    on_map: a.boolean("on_map", false)?,
                    position: a.text("position", &d.position)?,
                    title: a.text("title", "")?,
                    font: a.text("font", &d.font)?,
                    text_size: a.f("text_size", d.text_size)?.clamp(0.2, 5.0),
                    title_size: a.f("title_size", d.title_size)?.clamp(0.2, 5.0),
                    key_size: a.f("key_size", d.key_size)?.clamp(0.2, 5.0),
                    text_color: a.text("text_color", &d.text_color)?,
                    background: a.text("background", &d.background)?,
                    background_alpha: a.f("background_alpha", d.background_alpha)?.clamp(0.0, 1.0),
                    border: a.boolean("border", false)?,
                    border_color: a.text("border_color", &d.border_color)?,
                    key_background: a.text("key_background", &d.key_background)?,
                    direction: a.text("direction", "auto")?,
                    margin: a.f("margin", d.margin)?.clamp(0.0, 40.0),
                    offset_x: a.f("offset_x", 0.0)?,
                    offset_y: a.f("offset_y", 0.0)?,
                    on_ground: a.boolean("on_ground", false)?,
                    ground_side: a.text("ground_side", &d.ground_side)?,
                    ground_distance: a.f("ground_distance", d.ground_distance)?,
                    ground_slide: a.f("ground_slide", d.ground_slide)?,
                    ground_size: a.f("ground_size", d.ground_size)?.clamp(5.0, 300.0),
                    ground_angle: a.f("ground_angle", d.ground_angle)?,
                    elevation: a.boolean("elevation", false)?,
                    elevation_title: a.text("elevation_title", &d.elevation_title)?,
                    elevation_unit: a.text("elevation_unit", &d.elevation_unit)?,
                    elevation_palette: a.text("elevation_palette", &d.elevation_palette)?,
                };
                if !crate::vector::LEGEND_POSITIONS.iter().any(|(k, _)| *k == s.position) {
                    return Err("render_legend(): position should be right, left, top, bottom, topright, topleft, bottomright or bottomleft".into());
                }
                if a.boolean("clear_legend", false)? {
                    s.on_3d = false;
                    s.on_map = false;
                }
                self.out.effects.push(Effect::Legend(Box::new(s)));
                Ok(Value::Null)
            }
            "render_label" | "render_points" => {
                let hm = self.heightmap_arg(a, name)?;
                if a.boolean("clear_previous", false)? {
                    self.view.code_markers = Arc::new(Vec::new());
                }
                if a.boolean("clear_previous", false)? && !a.has("x") && !a.has("lat") && !a.has("long") {
                    self.out.effects.push(Effect::View(self.view.clone()));
                    return Ok(Value::Null);
                }
                // positions: x/y cells of the elevation grid, or lat/long (needs a map position)
                let mut spots: Vec<[f32; 2]> = Vec::new();
                if a.has("lat") || a.has("long") {
                    let (geo, grid, swap, flip) = self.placement_for(&hm);
                    let Some(g) = geo else {
                        return Err(format!("{name}(): lat/long need elevation data with a map position (a GeoTIFF or .asc file); use x and y instead"));
                    };
                    let _ = grid;
                    let lats = a.nums("lat")?.unwrap_or_default();
                    let longs = a.nums("long")?.unwrap_or_default();
                    let fr = crate::vector::Frame { gw: hm.w, gh: hm.h, detail: 1.0, swap, flip, keep_alpha: false };
                    for (la, lo) in lats.iter().zip(longs.iter()) {
                        spots.push(crate::vector::world_to_grid(&g, [*lo as f64, *la as f64], crate::vector::Crs::Geographic, &fr));
                    }
                } else {
                    let xs = a.nums("x")?.ok_or(format!("{name}(): give x and y (cells of the elevation grid) or lat and long"))?;
                    let ys = a.nums("y")?.ok_or(format!("{name}(): give y as well as x"))?;
                    for (x, y) in xs.iter().zip(ys.iter()) {
                        spots.push([*x - 1.0, *y - 1.0]);
                    }
                }
                let (lo, hi) = hm.min_max();
                let mut ms = (*self.view.code_markers).clone();
                if name == "render_points" {
                    let p = crate::render3d::Point3D {
                        color: a.text("color", "red")?,
                        size: a.f("size", 0.6)?.max(0.01),
                        offset: a.f("offset", 0.0)?,
                        alpha: a.f("alpha", 1.0)?.clamp(0.0, 1.0),
                    };
                    for s in spots {
                        ms.push(crate::render3d::Marker3D { x: s[0], y: s[1], point: Some(p.clone()), label: None });
                    }
                } else {
                    let texts = text_list(a.raw("text"));
                    if texts.is_empty() {
                        return Err("render_label(): give the label's text".into());
                    }
                    let relative = a.boolean("relativez", true)?;
                    let z = a.f("z", if relative { (hi - lo).abs() * 0.25 } else { hi + (hi - lo).abs() * 0.25 })?;
                    let tstyle = fonttype(a, name)?.unwrap_or_default();
                    for (i, s) in spots.into_iter().enumerate() {
                        let l = crate::render3d::FloatLabel {
                            text: texts[i.min(texts.len() - 1)].clone(),
                            height: z,
                            relative,
                            line_color: a.text("linecolor", "black")?,
                            line_width: a.f("linewidth", 1.5)?.max(0.0),
                            line_alpha: a.f("alpha", 1.0)?.clamp(0.0, 1.0),
                            dashed: a.boolean("dashed", false)?,
                            text_color: a.text("textcolor", "black")?,
                            text_size: a.f("textsize", 1.0)?.max(0.1),
                            font: a.text("font", "Arial")?,
                            bold: tstyle.bold,
                            italic: tstyle.italic,
                            halo: a.opt_text("halo_color")?,
                            background: a.opt_text("background")?.map(|c| (c, 0.85)),
                            avoid_overlap: a.boolean("avoid_overlap", true)?,
                        };
                        let l = match (&l.background, a.has("background_alpha")) {
                            (Some((c, _)), true) => crate::render3d::FloatLabel { background: Some((c.clone(), a.f("background_alpha", 0.85).unwrap_or(0.85))), ..l },
                            _ => l,
                        };
                        ms.push(crate::render3d::Marker3D { x: s[0], y: s[1], point: None, label: Some(l) });
                    }
                }
                self.view.code_markers = Arc::new(ms);
                self.out.effects.push(Effect::View(self.view.clone()));
                Ok(Value::Null)
            }
            "generate_contour_overlay" => {
                let hm = a.matrix("heightmap")?;
                // smooth = cells to soften the heights over first, for smooth curved lines
                let hm = match a.opt_f("smooth")?.filter(|s| *s > 0.0) {
                    Some(s) => std::sync::Arc::new(shade::smooth_heights(&hm, s)),
                    None => hm,
                };
                let n = match a.nums("levels")? {
                    Some(l) if l.len() > 1 => l.len(),
                    _ => a.num("nlevels", 10.0)? as usize,
                };
                let color = a.text("color", "black")?;
                let lw = a.num("linewidth", 1.0)? as usize;
                match a.opt_f("interval")?.filter(|i| *i > 0.0) {
                    Some(iv) => im(shade::contour_overlay_interval(&hm, iv, &color, lw)),
                    None => im(shade::contour_overlay(&hm, n, &color, lw)),
                }
            }
            "cloud_shade" | "render_clouds" => {
                let d = CloudParams::default();
                let mut p = CloudParams {
                    start_altitude: a.f("start_altitude", d.start_altitude)?,
                    end_altitude: a.f("end_altitude", d.end_altitude)?,
                    sun_altitude: a.f("sun_altitude", if name == "cloud_shade" { 90.0 } else { 10.0 })?,
                    sun_angle: a.f("sun_angle", d.sun_angle)?,
                    time: a.f("time", 0.0)?,
                    cloud_cover: a.f("cloud_cover", d.cloud_cover)?,
                    layers: a.num("layers", d.layers as f64)?.max(1.0) as usize,
                    offset_x: a.f("offset_x", 0.0)?,
                    offset_y: a.f("offset_y", 0.0)?,
                    scale_x: a.f("scale_x", 1.0)?,
                    scale_y: a.f("scale_y", 1.0)?,
                    scale_z: a.f("scale_z", 1.0)?,
                    frequency: a.f("frequency", d.frequency)?,
                    fractal_levels: a.num("fractal_levels", d.fractal_levels as f64)?.max(0.0) as usize,
                    attenuation_coef: a.f("attenuation_coef", d.attenuation_coef)?,
                    seed: a.num("seed", 1.0)? as u32,
                    taper: a.f("taper", 0.0)?.clamp(0.0, 1.0),
                    edge_sharpness: a.f("edge_sharpness", 0.0)?.clamp(0.0, 1.0),
                    warp: a.f("warp", 0.0)?.clamp(0.0, 1.0),
                    wisps: a.f("wisps", 0.0)?.clamp(0.0, 1.0),
                    drift_speed: a.f("drift_speed", 0.0)?,
                    drift_heading: a.f("drift_heading", d.drift_heading)?,
                    light_propagation: a.f("light_propagation", 0.0)?.clamp(0.0, 1.0),
                    silver_lining: a.f("silver_lining", 0.0)?.clamp(0.0, 1.0),
                    sky_light: a.f("sky_light", 0.0)?.clamp(0.0, 1.0),
                    sky_tint: a.text("sky_tint", &d.sky_tint)?,
                    streak: a.f("streak", 0.0)?.clamp(0.0, 1.0),
                    streak_direction: a.f("streak_direction", d.streak_direction)?,
                    density: a.f("density", 1.0)?.clamp(0.0, 2.0),
                    fill_between: a.boolean("fill_between", true)?,
                };
                if !(0.0..=1.0).contains(&p.cloud_cover) {
                    return Err("`cloud_cover` must be between zero and one.".into());
                }
                if p.start_altitude > p.end_altitude {
                    std::mem::swap(&mut p.start_altitude, &mut p.end_altitude);
                }
                let zs = a.f("zscale", 1.0)?;
                if name == "cloud_shade" {
                    let hm = a.matrix("heightmap")?;
                    let g = crate::clouds::cloud_shade(&hm, &p, p.sun_altitude, zs);
                    let sun = p.sun_altitude;
                    return self.tagged(g, Made::Cloud(p, sun));
                }
                if a.boolean("clear_clouds", false)? && !a.has("heightmap") {
                    self.out.effects.push(Effect::Clouds(None));
                    return Ok(Value::Null);
                }
                self.view.zscale = zs;
                if let Some(bs) = a.opt_text("baseshape")? {
                    self.view.baseshape = bs;
                }
                self.out.effects.push(Effect::View(self.view.clone()));
                self.out.effects.push(Effect::Clouds(Some(p)));
                Ok(Value::Null)
            }
            "plot_map" => {
                self.out.effects.push(Effect::ShowMap(a.image("hillshade")?));
                Ok(Value::Null)
            }
            "plot_3d" => {
                if let Some(ws) = a.nums("windowsize")? {
                    let (w, h) = (ws.first().copied().unwrap_or(800.0), ws.get(1).or(ws.first()).copied().unwrap_or(800.0));
                    if w >= 16.0 && h >= 16.0 {
                        self.window = Some((w as usize, h as usize));
                    }
                }
                let tex = a.image("hillshade")?;
                let hm = a.matrix("heightmap").map_err(|_| "plot_3d(): heightmap argument missing--need to input both hillshade and original elevation matrix".to_string())?;
                let d = View3D::default();
                let lc = |k: &str, dflt: Option<String>| -> Result<Option<String>, String> {
                    match a.vals.get(k) {
                        Some(Value::Null) => Ok(None),
                        Some(Value::Str(s)) => Ok(Some(s.clone())),
                        None => Ok(dflt),
                        Some(v) => Err(format!("plot_3d(): '{k}' should be a colour, not {}", v.type_name())),
                    }
                };
                let mut v = View3D {
                    zscale: a.f("zscale", 1.0)?,
                    solid: a.boolean("solid", true)?,
                    soliddepth: a.opt_f("soliddepth")?,
                    solidcolor: a.text("solidcolor", &d.solidcolor)?,
                    strata: strata_args(a)?,
                    solidlinecolor: lc("solidlinecolor", d.solidlinecolor.clone())?,
                    shadow: a.boolean("shadow", true)?,
                    shadowdepth: a.opt_f("shadowdepth")?,
                    shadowcolor: a.opt_text("shadowcolor")?.filter(|s| s != "auto"),
                    shadow_darkness: a.f("shadow_darkness", 0.5)?,
                    shadowwidth: a.opt_f("shadowwidth")?,
                    water: a.boolean("water", false)?,
                    waterdepth: a.f("waterdepth", 0.0)?,
                    watercolor: a.text("watercolor", "dodgerblue")?,
                    wateralpha: a.f("wateralpha", 0.5)?,
                    waterlinecolor: lc("waterlinecolor", None)?,
                    waterlinealpha: a.f("waterlinealpha", 1.0)?,
                    linewidth: a.f("linewidth", 2.0)?,
                    waterline_width: a.f("waterline_width", a.f("linewidth", 2.0)?)?,
                    background: a.text("background", &d.background)?,
                    baseshape: a.text("baseshape", "rectangle")?,
                    shore_through_clouds: a.f("shoreline_cloud_visibility", 0.0)?.clamp(0.0, 1.0),
                    edge_through_clouds: a.f("edgeline_cloud_visibility", 0.0)?.clamp(0.0, 1.0),
                    // plot_3d starts a fresh scene: no scale bar until render_scalebar()
                    ..View3D::default()
                };
                water_shader_args(a, &mut v)?;
                if !["rectangle", "circle", "hex"].contains(&v.baseshape.as_str()) {
                    return Err("plot_3d(): baseshape must be \"rectangle\", \"circle\" or \"hex\"".into());
                }
                let cam = Camera { theta: a.f("theta", 45.0)?, phi: a.f("phi", 45.0)?, zoom: a.f("zoom", 1.0)?, fov: a.f("fov", 0.0)?, pan: pan_arg(a)?.unwrap_or([0.0, 0.0]) };
                self.view = v.clone();
                self.cam = cam;
                self.out.effects.push(Effect::Plot3D { texture: tex, hm, view: v, cam });
                Ok(Value::Null)
            }
            "render_camera" => {
                if a.has("theta") {
                    self.cam.theta = a.f("theta", 45.0)?;
                }
                if a.has("phi") {
                    self.cam.phi = a.f("phi", 45.0)?;
                }
                if a.has("zoom") {
                    self.cam.zoom = a.f("zoom", 1.0)?;
                }
                if a.has("fov") {
                    self.cam.fov = a.f("fov", 0.0)?;
                }
                if let Some(p) = pan_arg(a)? {
                    self.cam.pan = p;
                }
                let c = self.cam;
                self.out.effects.push(Effect::Camera(c));
                if !(a.has("theta") || a.has("phi") || a.has("zoom") || a.has("fov")) {
                    return Ok(Value::List(vec![Value::Num(c.theta as f64), Value::Num(c.phi as f64), Value::Num(c.fov as f64), Value::Num(c.zoom as f64)]));
                }
                Ok(Value::Null)
            }
            "render_water" => {
                self.view.water = true;
                self.view.waterdepth = a.f("waterdepth", 0.0)?;
                self.view.watercolor = a.text("watercolor", "lightblue")?;
                self.view.wateralpha = a.f("wateralpha", 0.5)?;
                self.view.zscale = a.f("zscale", self.view.zscale)?;
                self.view.waterlinecolor = a.opt_text("waterlinecolor")?;
                self.view.waterlinealpha = a.f("waterlinealpha", 1.0)?;
                self.view.waterline_width = a.f("waterline_width", a.f("linewidth", self.view.waterline_width)?)?;
                let mut v = self.view.clone();
                water_shader_args(a, &mut v)?;
                self.view = v;
                self.out.effects.push(Effect::View(self.view.clone()));
                Ok(Value::Null)
            }
            "render_mist" => {
                let d = crate::mist::Mist::default();
                self.view.mist = crate::mist::Mist {
                    on: !a.boolean("clear_mist", false)?,
                    amount: a.f("amount", d.amount)?.clamp(0.0, 1.0),
                    depth: a.f("depth", d.depth)?.clamp(0.01, 2.0),
                    settle: a.f("settle", d.settle)?.clamp(0.0, 1.0),
                    patchiness: a.f("patchiness", d.patchiness)?.clamp(0.0, 1.0),
                    patch_size: a.f("patch_size", d.patch_size)?.clamp(0.01, 2.0),
                    seed: a.num("seed", d.seed as f64)?.max(0.0) as u32,
                    color: a.text("color", &d.color)?,
                };
                self.out.effects.push(Effect::View(self.view.clone()));
                Ok(Value::Null)
            }
            "picture_extras" => {
                let mut x = snapshot_extras(a)?.unwrap_or_default();
                x.overlay_alpha = a.f("image_overlay_alpha", x.overlay_alpha)?.clamp(0.0, 1.0);
                self.out.effects.push(Effect::Extras(x));
                Ok(Value::Null)
            }
            "render_haze" => {
                let d = crate::mist::Haze::default();
                self.view.haze = crate::mist::Haze {
                    on: !a.boolean("clear_haze", false)?,
                    amount: a.f("amount", d.amount)?.clamp(0.0, 1.0),
                    start: a.f("start", d.start)?.clamp(0.0, 0.95),
                    color: a.text("color", &d.color)?,
                };
                self.out.effects.push(Effect::View(self.view.clone()));
                Ok(Value::Null)
            }
            "render_snapshot" => {
                let extras = snapshot_extras(a)?;
                let size = match (a.opt_f("width")?, a.opt_f("height")?) {
                    (Some(w), Some(h)) => Some((w, h)),
                    (Some(w), None) => Some((w, self.window.map(|(ww, wh)| w * wh as f32 / ww.max(1) as f32).unwrap_or(w * 0.75))),
                    (None, Some(h)) => Some((self.window.map(|(ww, wh)| h * ww as f32 / wh.max(1) as f32).unwrap_or(h / 0.75), h)),
                    (None, None) => self.window.map(|(w, h)| (w as f32, h as f32)),
                }
                .map(|(w, h)| ((w.round() as usize).clamp(64, 8000), (h.round() as usize).clamp(64, 8000)));
                self.out.effects.push(Effect::Snapshot { path: a.opt_text("filename")?, extras, dof: None, hq: None, size });
                Ok(Value::Null)
            }
            "save_png" => {
                let img = a.image("hillshade")?;
                let f = a.text("filename", "map.png")?;
                crate::export::save_png(&img, std::path::Path::new(&f))?;
                self.out.log.push((format!("Saved {f}"), false));
                if let Some(c) = crate::credits::after_export(std::path::Path::new(&f), false) {
                    self.out.log.push((c, false));
                }
                self.out.effects.push(Effect::OpenFile(f));
                Ok(Value::Null)
            }
            "render_base_picture" => {
                if a.boolean("remove", false)? || !a.has("filename") {
                    self.out.effects.push(Effect::BasePicture(None));
                    return Ok(Value::Null);
                }
                let d = crate::grid::PictureLook::default();
                let f = a.text("filename", "")?;
                // through vfs, so the browser finds pictures kept in its storage (std's exists()
                // is always false there); a missing picture only warns, so the rest of a project
                // still opens
                if crate::vfs::metadata(&f).is_err() {
                    self.out.log.push((
                        format!("render_base_picture(): cannot find the picture \"{f}\" (moved, renamed, or not kept in this browser). The base keeps its plain colour: choose the picture again with Picture on the sides…"),
                        true,
                    ));
                    return Ok(Value::Null);
                }
                let look = crate::grid::PictureLook {
                    saturation: a.f("saturation", d.saturation)?.clamp(0.0, 4.0),
                    contrast: a.f("contrast", d.contrast)?.clamp(0.0, 4.0),
                    brightness: a.f("brightness", d.brightness)?.clamp(-1.0, 1.0),
                    tint: a.text("tint", &d.tint)?,
                    tint_strength: a.f("tint_strength", d.tint_strength)?.clamp(0.0, 1.0),
                    darken_bottom: a.f("darken", d.darken_bottom)?.clamp(0.0, 1.0),
                    repeats: a.f("repeats", d.repeats)?.clamp(0.05, 100.0),
                    keep_shape: a.boolean("keep_shape", !a.has("repeats"))?,
                    size: a.f("size", d.size)?.clamp(0.02, 10.0),
                    fade: a.f("fade", 0.0)?.clamp(0.0, 1.0),
                    fade_color: d.fade_color.clone(),
                };
                self.out.effects.push(Effect::BasePicture(Some((f, look))));
                Ok(Value::Null)
            }
            "render_scalebar" => {
                if a.boolean("clear_scalebar", false)? {
                    self.view.scalebar = false;
                    self.out.effects.push(Effect::View(self.view.clone()));
                    return Ok(Value::Null);
                }
                let d = View3D::default();
                self.view.scalebar = true;
                self.view.sb_limits = a.nums("limits")?.filter(|l| l.len() >= 2).map(|l| [l[0], l[1]]);
                let pos = a.text("position", "W")?.to_uppercase();
                if !["N", "S", "E", "W"].contains(&pos.as_str()) {
                    return Err("render_scalebar(): position must be \"N\", \"S\", \"E\" or \"W\"".into());
                }
                self.view.sb_position = pos;
                self.view.sb_segments = a.num("segments", 10.0)?.max(1.0) as usize;
                self.view.sb_scale_length = match a.nums("scale_length")? {
                    Some(v) => *v.last().unwrap_or(&1.0),
                    None => 1.0,
                }
                .clamp(0.01, 1.0);
                let unit = a.text("label_unit", "")?;
                self.view.sb_unit = if unit.is_empty() { "auto".into() } else { unit };
                self.view.sb_color_first = a.text("color_first", &d.sb_color_first)?;
                self.view.sb_color_second = a.text("color_second", &d.sb_color_second)?;
                self.view.sb_color_text = a.text("color_text", &d.sb_color_text)?;
                self.view.sb_text_size = a.f("text_size", 1.0)?.clamp(0.25, 10.0);
                self.view.sb_shift_y = a.f("shift_y", 0.0)?.clamp(-5.0, 5.0);
                self.out.effects.push(Effect::View(self.view.clone()));
                Ok(Value::Null)
            }
            "generate_scalebar_overlay" => {
                let hm = a.matrix("heightmap").map_err(|_| "generate_scalebar_overlay(): give heightmap = hm so the overlay matches the map size".to_string())?;
                let cell = match (a.opt_f("cellsize")?, a.nums("extent")?) {
                    (Some(c), _) => c,
                    (None, Some(e)) if e.len() >= 2 => {
                        let c = (e[1] - e[0]).abs() / hm.w as f32;
                        if a.boolean("latlong", false)? {
                            c * 111_320.0
                        } else {
                            c
                        }
                    }
                    _ => return Err("generate_scalebar_overlay(): give cellsize = (metres per cell) or extent = c(xmin, xmax, ymin, ymax)".into()),
                };
                let d = crate::scalebar::ScaleBar2D::default();
                let len = a.f("length", 0.0)?;
                let sb = crate::scalebar::ScaleBar2D {
                    show: true,
                    length: len,
                    x: a.f("x", d.x)?,
                    y: a.f("y", d.y)?,
                    unit: a.text("unit", "auto")?,
                    thickness: match a.opt_f("thickness")? {
                        Some(t) if len > 0.0 => (t / len).clamp(0.005, 1.0),
                        _ => d.thickness,
                    },
                    color1: a.text("color1", &d.color1)?,
                    color2: a.text("color2", &d.color2)?,
                    text_color: a.text("text_color", &d.text_color)?,
                    border_color: a.text("border_color", &d.border_color)?,
                    text_size: a.f("text_size", 1.0)?,
                    segments: a.num("segments", d.segments as f64)?.max(1.0) as usize,
                    halo: a.has("halo_color") || d.halo,
                    font: label_font(a),
                };
                let mut ov = Img::new(hm.w, hm.h, [0.0, 0.0, 0.0, 0.0]);
                crate::scalebar::draw_2d(&mut ov, cell, &sb);
                im(ov)
            }
            "render_compass" => {
                if a.boolean("clear_compass", false)? {
                    self.view.compass = false;
                    self.out.effects.push(Effect::View(self.view.clone()));
                    return Ok(Value::Null);
                }
                let d = View3D::default();
                let pos = a.text("position", "SE")?.to_uppercase();
                if !["N", "NE", "E", "SE", "S", "SW", "W", "NW"].contains(&pos.as_str()) {
                    return Err("render_compass(): position must be N, NE, E, SE, S, SW, W or NW".into());
                }
                self.view.compass = true;
                self.view.compass_position = pos;
                self.view.compass_angle = a.f("angle", 0.0)?;
                self.view.compass_scale_distance = a.f("scale_distance", 1.0)?.max(0.1);
                self.view.compass_shift_x = a.f("shift_x", 0.0)?.clamp(-5.0, 5.0);
                self.view.compass_radius = a.opt_f("compass_radius")?;
                self.view.compass_color_n = a.text("color_n", &d.compass_color_n)?;
                self.view.compass_color_arrow = a.text("color_arrow", &d.compass_color_arrow)?;
                self.view.compass_color_background = a.text("color_background", &d.compass_color_background)?;
                self.view.compass_color_bevel = a.text("color_bevel", &d.compass_color_bevel)?;
                self.out.effects.push(Effect::View(self.view.clone()));
                Ok(Value::Null)
            }
            "generate_compass_overlay" => {
                let hm = a.matrix("heightmap").map_err(|_| "generate_compass_overlay(): give heightmap = hm so the overlay matches the map size".to_string())?;
                let d = crate::scalebar::Compass2D::default();
                let c = crate::scalebar::Compass2D {
                    show: true,
                    x: a.f("x", d.x)?,
                    y: a.f("y", d.y)?,
                    size: a.f("size", d.size)?.clamp(0.005, 0.5),
                    text_size: a.f("text_size", d.text_size)?,
                    bearing: a.f("bearing", 0.0)?,
                    color1: a.text("color1", &d.color1)?,
                    color2: a.text("color2", &d.color2)?,
                    text_color: a.text("text_color", &d.text_color)?,
                    border_color: a.text("border_color", &d.border_color)?,
                    ring: true,
                    font: label_font(a),
                };
                let mut ov = Img::new(hm.w, hm.h, [0.0, 0.0, 0.0, 0.0]);
                crate::scalebar::draw_compass_2d(&mut ov, &c);
                im(ov)
            }
            "render_depth" => {
                // rayshader focus is a distance; here it is 0 (nearest) .. 1 (farthest), or automatic
                let focus = a.opt_f("focus")?.filter(|f| (0.0..=1.0).contains(f));
                let fstop = a.f("fstop", 4.0)?.max(0.5);
                let focal = a.f("focallength", 100.0)?.max(1.0);
                let d = crate::hq::DofSettings::default();
                let blur = match a.opt_f("blur")? {
                    Some(b) => b,
                    None => (2.0 / fstop) * (focal / 100.0),
                };
                let dof = crate::hq::DofSettings {
                    enabled: true,
                    focus,
                    blur: blur.clamp(0.0, 1.0),
                    bokeh_intensity: a.f("bokehintensity", d.bokeh_intensity)?,
                    bokeh_limit: a.f("bokehlimit", d.bokeh_limit)?,
                };
                let extras = snapshot_extras(a)?;
                self.out.effects.push(Effect::Snapshot { path: a.opt_text("filename")?, extras, dof: Some(dof), hq: None, size: None });
                Ok(Value::Null)
            }
            "render_highquality" => {
                let d = crate::hq::HqSettings::default();
                let sky_on = a.boolean("ambient_light", true)?;
                let hq = crate::hq::HqSettings {
                    light_direction: a.nums("lightdirection")?.and_then(|v| v.first().copied()).unwrap_or(d.light_direction),
                    light_altitude: a.nums("lightaltitude")?.and_then(|v| v.first().copied()).unwrap_or(d.light_altitude),
                    light_size: a.f("lightsize", d.light_size)?,
                    sun_strength: match a.opt_f("lightintensity")? {
                        Some(i) => i / 500.0 * d.sun_strength,
                        None => d.sun_strength,
                    },
                    sky_strength: if sky_on { d.sky_strength } else { 0.15 },
                    sun_color: a.text("lightcolor", &d.sun_color)?,
                    sky_color: a.text("sky_color", &d.sky_color)?,
                    ground: a.boolean("ground", true)?,
                    ground_color: a.text("ground_color", &d.ground_color)?,
                    samples: (a.num("samples", 128.0)? / 5.0).clamp(4.0, 96.0) as usize,
                    exposure: a.f("exposure", d.exposure)?,
                    water_absorption: a.f("water_absorption", d.water_absorption)?,
                    dpi: a.f("dpi", d.dpi)?.clamp(10.0, 2400.0),
                    // inches, like rayshader's print sizes
                    print_width_in: a.f("print_width", 0.0)?.max(0.0),
                    width_px: a.num("width", 0.0)?.max(0.0) as usize,
                    // look = "view" (like the 3D view, the default) or "relit" (re-lit from scratch)
                    match_view: match a.text("look", "view")?.to_ascii_lowercase().as_str() {
                        "view" => true,
                        "relit" | "traced" => false,
                        other => return Err(format!("render_highquality(): look = \"{other}\" should be \"view\" or \"relit\"")),
                    },
                    relight: a.opt_f("relight")?.map(|r| r.clamp(0.0, 1.0)).unwrap_or(f32::NAN),
                };
                let extras = snapshot_extras(a)?;
                // its shape: width and height, or plot_3d's window size, as render_snapshot
                let size = match (a.opt_f("width")?, a.opt_f("height")?) {
                    (Some(w), Some(h)) => Some((w, h)),
                    (Some(w), None) => self.window.map(|(ww, wh)| (w, w * wh as f32 / ww.max(1) as f32)),
                    (None, Some(h)) => Some((self.window.map(|(ww, wh)| h * ww as f32 / wh.max(1) as f32).unwrap_or(h / 0.75), h)),
                    (None, None) => self.window.map(|(w, h)| (w as f32, h as f32)),
                }
                .map(|(w, h)| ((w.round() as usize).clamp(16, 12000), (h.round() as usize).clamp(16, 12000)));
                self.out.log.push(("High-quality render started; it takes a little while.".into(), false));
                self.out.effects.push(Effect::Snapshot { path: a.opt_text("filename")?, extras, dof: None, hq: Some(hq), size });
                Ok(Value::Null)
            }
            "render_movie" => {
                if a.has("phi") {
                    self.cam.phi = a.f("phi", 45.0)?;
                }
                if a.has("zoom") {
                    self.cam.zoom = a.f("zoom", 1.0)?;
                }
                if a.has("theta") {
                    self.cam.theta = a.f("theta", 45.0)?;
                }
                self.out.effects.push(Effect::Camera(self.cam));
                if a.has("fov") {
                    self.cam.fov = a.f("fov", 0.0)?;
                }
                let f = a.text("filename", "turntable.mp4")?;
                let kind = a.text("type", "orbit")?;
                if kind != "orbit" && kind != "oscillate" {
                    return Err("render_movie(): type must be \"orbit\" or \"oscillate\"".into());
                }
                self.out.effects.push(Effect::Movie {
                    path: f,
                    frames: a.num("frames", 360.0)?.clamp(4.0, 3600.0) as usize,
                    fps: a.f("fps", 30.0)?.clamp(1.0, 120.0),
                    oscillate: kind == "oscillate",
                });
                Ok(Value::Null)
            }
            "save_matrix" => {
                let f = a.text("filename", "elevation.csv")?;
                crate::export::save_csv(&*a.matrix("heightmap")?, std::path::Path::new(&f))?;
                self.out.log.push((format!("Saved {f}"), false));
                Ok(Value::Null)
            }
            "add_object" => {
                let kind = a.text("kind", "tree")?;
                let file = a.text("file", "")?;
                let kind = if !file.is_empty() { "file".to_string() } else { kind };
                if kind != "file" && !crate::objects::SAMPLES.iter().any(|s| s.0 == kind) {
                    return Err(format!(
                        "add_object(): unknown kind \"{kind}\" (samples: {}; or file = \"model.obj\")",
                        crate::objects::SAMPLES.iter().map(|s| s.0).collect::<Vec<_>>().join(", ")
                    ));
                }
                if kind == "file" {
                    crate::objects::load_obj(&file)?;
                }
                let usual = crate::objects::SAMPLES.iter().find(|s| s.0 == kind).map(|s| s.3).unwrap_or(20.0);
                let mut o = crate::objects::Object3D::new(&kind, a.f("x", 0.5)?.clamp(0.0, 1.0), a.f("y", 0.5)?.clamp(0.0, 1.0), a.f("size", usual)?.max(0.01));
                o.file = file;
                o.rotation = a.f("rotation", 0.0)?.rem_euclid(360.0);
                o.offset = a.f("offset", 0.0)?;
                o.color = a.text("color", "")?;
                o.color2 = a.text("color2", "")?;
                let name = a.text("name", "")?;
                if !name.is_empty() {
                    o.name = name;
                }
                self.out.effects.push(Effect::AddObject(Box::new(o), a.boolean("clear", false)?));
                Ok(Value::Null)
            }
            "scatter_objects" => {
                let kind = a.text("kind", "tree")?;
                let file = a.text("file", "")?;
                let kind = if !file.is_empty() { "file".to_string() } else { kind };
                if kind != "file" && !crate::objects::SAMPLES.iter().any(|s| s.0 == kind) {
                    return Err(format!(
                        "scatter_objects(): unknown kind \"{kind}\" (samples: {}; or file = \"model.obj\")",
                        crate::objects::SAMPLES.iter().map(|s| s.0).collect::<Vec<_>>().join(", ")
                    ));
                }
                if kind == "file" {
                    crate::objects::load_obj(&file)?;
                }
                let usual = crate::objects::SAMPLES.iter().find(|s| s.0 == kind).map(|s| s.3).unwrap_or(20.0);
                let mut s = crate::objects::Scatter::new(&kind, a.f("density", 20.0)?.max(0.0), a.f("size", usual)?.max(0.01));
                s.file = file;
                s.size_var = a.f("size_variance", 0.3)?.clamp(0.0, 0.95);
                s.clumping = a.f("clumping", 0.5)?.clamp(0.0, 1.0);
                s.clump_fuzz = a.f("clumping_fuzzy", 0.0)?.clamp(0.0, 1.0);
                s.seed = a.f("seed", 1.0)?.max(0.0) as u32;
                s.color = a.text("color", "")?;
                s.color2 = a.text("color2", "")?;
                s.on = a.boolean("on", true)?;
                let name = a.text("name", "")?;
                if !name.is_empty() {
                    s.name = name;
                }
                // where they grow: each limit with its fuzzy zone (as terrain filters have)
                let lim = |v: &str, fz: f32| -> Result<Option<[f32; 2]>, String> { Ok(a.opt_f(v)?.map(|x| [x, a.f(&format!("{v}_fuzzy"), fz).unwrap_or(fz).max(0.0)])) };
                s.limits.min_alt = lim("min_altitude", 0.0)?;
                s.limits.max_alt = lim("max_altitude", 0.0)?;
                s.limits.min_slope = lim("min_slope", 5.0)?.map(|[x, f]| [x.clamp(0.0, 90.0), f]);
                s.limits.max_slope = lim("max_slope", 5.0)?.map(|[x, f]| [x.clamp(0.0, 90.0), f]);
                if let Some(d) = a.opt_f("facing")? {
                    s.limits.facing = Some([d.rem_euclid(360.0), a.f("facing_spread", 45.0)?.clamp(0.0, 180.0), a.f("facing_fuzzy", 30.0)?.clamp(0.0, 180.0)]);
                }
                self.out.effects.push(Effect::AddScatter(Box::new(s), a.boolean("clear", false)?));
                Ok(Value::Null)
            }
            "save_obj" => {
                self.out.effects.push(Effect::SaveObj(a.text("filename", "model.obj")?));
                Ok(Value::Null)
            }
            "save_3dprint" => {
                self.out.effects.push(Effect::SaveStl(a.text("filename", "model.stl")?, a.f("maxwidth", 125.0)?));
                Ok(Value::Null)
            }
            "save_html" => {
                // a name ending in .html is one file; anything else is a website folder
                let f = a.text("filename", "scene.html")?;
                let low = f.to_ascii_lowercase();
                let set = crate::export_html::HtmlSettings {
                    mesh: (a.f("detail", 600.0)?.round() as usize).clamp(50, 2000),
                    texture: (a.f("texture_size", 2048.0)?.round() as usize).clamp(256, 8192),
                    title: a.text("title", "")?,
                    auto_turn: a.boolean("turn", false)?,
                    panel: a.boolean("panel", true)?,
                    folder: !(low.ends_with(".html") || low.ends_with(".htm")),
                };
                self.out.effects.push(Effect::SaveHtml(f, set));
                Ok(Value::Null)
            }
            _ => Err(format!("{name}() is not available")),
        }
    }
}

fn bind(fname: &str, formals: &'static [&'static str], pos: Vec<Value>, named: Vec<(String, Value)>) -> Result<Bound, String> {
    let mut vals: HashMap<&'static str, Value> = HashMap::new();
    for (n, v) in named {
        let exact = formals.iter().find(|f| **f == n);
        let f = match exact {
            Some(f) => *f,
            None => {
                let pre: Vec<&&str> = formals.iter().filter(|f| f.starts_with(n.as_str())).collect();
                if pre.len() == 1 {
                    *pre[0]
                } else {
                    return Err(format!("{fname}(): unused argument '{n}'"));
                }
            }
        };
        vals.insert(f, v);
    }
    let mut it = pos.into_iter();
    for f in formals {
        if vals.contains_key(f) {
            continue;
        }
        match it.next() {
            Some(v) => {
                vals.insert(f, v);
            }
            None => break,
        }
    }
    if it.next().is_some() {
        return Err(format!("{fname}(): too many values given"));
    }
    Ok(Bound { fname: fname.to_string(), vals })
}

fn arith(op: &str, a: &Value, b: &Value) -> Result<Value, String> {
    let f = |x: f32, y: f32| -> f32 {
        match op {
            "+" => x + y,
            "-" => x - y,
            "*" => x * y,
            "/" => x / y,
            _ => x.powf(y),
        }
    };
    match (a, b) {
        (Value::Num(x), Value::Num(y)) => Ok(Value::Num(match op {
            "+" => x + y,
            "-" => x - y,
            "*" => x * y,
            "/" => x / y,
            _ => x.powf(*y),
        })),
        (Value::Matrix(g), Value::Num(y)) => Ok(Value::Matrix(Arc::new(g.map(|x| f(x, *y as f32))))),
        (Value::Num(x), Value::Matrix(g)) => Ok(Value::Matrix(Arc::new(g.map(|y| f(*x as f32, y))))),
        (Value::Matrix(g), Value::Matrix(h)) => {
            if g.w != h.w || g.h != h.h {
                return Err("matrices must have the same size".into());
            }
            let data = g.data.iter().zip(h.data.iter()).map(|(x, y)| f(*x, *y)).collect();
            Ok(Value::Matrix(Arc::new(Grid { w: g.w, h: g.h, data })))
        }
        (x, y) => Err(format!("cannot use '{op}' between {} and {}", x.type_name(), y.type_name())),
    }
}

/// fonttype = "standard", "bold", "italic" or "bolditalic" (as in rayshader's render_label).
fn fonttype(a: &Bound, name: &str) -> Result<Option<crate::text::TextStyle>, String> {
    match a.opt_text("fonttype")? {
        None => Ok(None),
        Some(t) => crate::text::TextStyle::from_fonttype(&t)
            .map(Some)
            .ok_or_else(|| format!("{name}(): fonttype must be \"standard\", \"bold\", \"italic\" or \"bolditalic\" (got \"{t}\")")),
    }
}

/// The label font named in a call (rayshader's numeric font codes fall back to Arial).
fn label_font(a: &Bound) -> String {
    match a.raw("font") {
        Some(Value::Str(s)) => s.clone(),
        _ => "Arial".into(),
    }
}

/// render_snapshot / render_depth / render_highquality extras (title, overlay, vignette), or None
/// when the call gives none of them (the panel's settings are used then).
fn snapshot_extras(a: &Bound) -> Result<Option<crate::hq::SnapshotExtras>, String> {
    let keys = ["title_text", "title_color", "title_size", "title_font", "title_bar_color", "title_bar_alpha", "title_just", "title_offset", "image_overlay", "vignette", "vignette_color", "vignette_radius"];
    if !keys.iter().any(|k| a.has(k)) {
        return Ok(None);
    }
    let d = crate::hq::SnapshotExtras::default();
    let font = match a.text("title_font", "sans")?.as_str() {
        "sans" | "Sans" => "Arial".to_string(),
        "serif" | "Serif" => "Times New Roman".to_string(),
        "mono" | "monospace" => "Pixel".to_string(),
        other => other.to_string(),
    };
    let offset = match a.nums("title_offset")? {
        Some(v) if v.len() >= 2 => [v[0], v[1]],
        _ => d.title_offset,
    };
    let vignette = match a.raw("vignette") {
        Some(Value::Bool(true)) => 0.4,
        Some(Value::Num(v)) => *v as f32,
        _ => 0.0,
    };
    Ok(Some(crate::hq::SnapshotExtras {
        title: a.text("title_text", "")?,
        title_color: a.text("title_color", &d.title_color)?,
        title_size: a.f("title_size", d.title_size)?,
        title_font: font,
        title_just: a.text("title_just", &d.title_just)?,
        title_offset: offset,
        title_bar: a.has("title_bar_color"),
        title_bar_color: a.text("title_bar_color", &d.title_bar_color)?,
        title_bar_alpha: a.f("title_bar_alpha", d.title_bar_alpha)?,
        overlay_path: a.opt_text("image_overlay")?,
        overlay_alpha: 1.0,
        vignette,
        vignette_color: a.text("vignette_color", &d.vignette_color)?,
        vignette_radius: a.f("vignette_radius", d.vignette_radius)?,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exaggeration_counts_the_finer_grid() {
        let code = "use_heightmap(\"a.tif\", beta = \"sharpen\", beta_refine = 4)\nhm = heightmap\nmap = hm |> sphere_shade()\nmap |> plot_3d(hm, zscale = 20)\n";
        let (e, k, z) = exaggeration(code, 30.0).unwrap();
        assert_eq!((k, z), (4, 20.0));
        assert!((e - 0.375).abs() < 1e-4);
        let (e, k, _) = exaggeration("use_heightmap(\"a.tif\", beta_refine = 4)\nplot_3d(m, hm, zscale = 15)", 30.0).unwrap();
        assert_eq!(k, 1);
        assert!((e - 2.0).abs() < 1e-4);
    }

    #[test]
    fn the_pictures_title_is_saved_and_read_back() {
        let run = |x: &crate::hq::SnapshotExtras| {
            let code = x.to_code().unwrap();
            let stage = |_: &str| {};
            let g = Arc::new(Grid { w: 2, h: 2, data: vec![0.0; 4] });
            let out = Interp::new(g, View3D::default(), Camera::default(), &stage).run(&code);
            assert!(!out.log.iter().any(|(_, e)| *e), "{code}\n{:?}", out.log);
            out.effects.into_iter().find_map(|e| if let Effect::Extras(x) = e { Some(x) } else { None }).unwrap()
        };
        let d = crate::hq::SnapshotExtras::default();
        assert_eq!(d.to_code(), None);
        let plain = crate::hq::SnapshotExtras { title: "Mont \"Blanc\" \\ Zürich's".into(), ..d.clone() };
        assert_eq!(run(&plain), plain);
        let all = crate::hq::SnapshotExtras {
            title_color: "#102030".into(), title_size: 44.0, title_font: "Georgia".into(), title_just: "right".into(), title_offset: [12.0, 34.0],
            title_bar: true, title_bar_color: "#ffeedd".into(), title_bar_alpha: 0.25, overlay_path: Some("C:/maps/logo.png".into()), overlay_alpha: 0.6,
            vignette: 0.35, vignette_color: "#200000".into(), vignette_radius: 0.9, ..plain
        };
        assert_eq!(run(&all), all);
    }

    #[test]
    fn big_grids_keep_their_ground_size() {
        let big = Grid { w: 2500, h: 1250, data: vec![1.0; 2500 * 1250] };
        let (g, cell) = working_grid(big, Some(30.0));
        assert_eq!((g.w, g.h), (1000, 500));
        assert!((cell.unwrap() * g.w as f32 - 75_000.0).abs() < 1.0);
        let (g, cell) = working_grid(Grid { w: 1000, h: 3, data: vec![1.0; 3000] }, Some(30.0));
        assert_eq!((g.w, g.h, cell), (1000, 3, Some(30.0)));
    }

    #[test]
    fn every_listed_command_is_known() {
        for c in COMMANDS {
            assert!(formals(c).is_some(), "{c}");
        }
    }

    #[test]
    fn check_passes_the_presets() {
        for (k, _, code) in crate::terrain::PRESETS {
            let bad: Vec<Issue> = check(code, &|_| true).into_iter().filter(|i| i.level == 2).collect();
            assert!(bad.is_empty(), "{k}: {bad:?}");
        }
    }

    #[test]
    fn check_finds_the_usual_mistakes() {
        let code = "library(rayshader)\nhm = heightmap\nmap = hm |> sphere_shde(texture = \"desert\")\nmap2 = hm |> height_shade(texure = \"viridis\")\nadd_raster_layer(\"missing.tif\")\nplot_3d(mapp, hm, zscale = 30)\nrender_snapshot(\"a.png\")\n";
        let got = check(code, &|p| p != "missing.tif");
        let has = |line: usize, part: &str| got.iter().any(|i| i.line == line && i.level == 2 && i.msg.contains(part));
        assert!(has(1, "is R, not SODcomplex"), "{got:?}");
        assert!(has(3, "sphere_shade"), "{got:?}");
        assert!(has(4, "texture"), "{got:?}");
        assert!(has(5, "missing.tif"), "{got:?}");
        assert!(has(6, "map"), "{got:?}");
        assert!(got.iter().any(|i| i.line == 7 && i.level == 0), "{got:?}");
        assert_eq!(check("x = (1", &|_| true)[0].level, 2);
        assert!(check("hm = heightmap\nplot_map(hm |> sphere_shade())\n", &|_| true).iter().any(|i| i.line == 0 && i.level == 1));
    }

    #[test]
    fn forests_write_code_that_reads_back() {
        let mut s = crate::objects::Scatter::new("pine", 12.5, 80.0);
        s.limits = crate::beta::Limits { min_alt: Some([500.0, 40.0]), max_slope: Some([30.0, 8.0]), facing: Some([180.0, 45.0, 30.0]), ..Default::default() };
        s.clumping = 0.7;
        s.clump_fuzz = 0.4;
        s.size_var = 0.25;
        s.seed = 9;
        s.name = "Hill pines".into();
        s.color = "#2f5a26".into();
        s.color2 = "#6f8f3a".into();
        let code = s.to_code(true);
        let stage = |_: &str| {};
        let out = Interp::new(Arc::new(crate::grid::Grid::new(4, 4, 0.0)), View3D::default(), Camera::default(), &stage).run(&code);
        assert!(!out.log.iter().any(|(_, e)| *e), "{:?}", out.log);
        let got = out.effects.iter().find_map(|e| if let Effect::AddScatter(x, clear) = e { Some((x.as_ref().clone(), *clear)) } else { None });
        assert_eq!(got, Some((s, true)), "{code}");
    }

    #[test]
    fn base_thickness_and_missing_base_picture_read_back() {
        let stage = |_: &str| {};
        let mut v = View3D::default();
        v.soliddepth = Some(-42.5);
        v.strata = crate::strata::Strata { fade: 0.4, sharpen: 1.5, ..crate::strata::Strata::preset(3, 9) };
        let head = "use_heightmap(sample = \"kayira\")\nhm = heightmap\n";
        let code = crate::pipeline::to_code(&crate::pipeline::MapSettings::default(), &v, &Camera::default(), false, "kayira", head) + "\nrender_base_picture(\"/no/such/picture.png\")\nmap |> plot_3d(hm, zscale = 2, soliddepth = -42.5)\n";
        let out = Interp::new(Arc::new(crate::grid::Grid::new(4, 4, 0.0)), View3D::default(), Camera::default(), &stage).run(&code);
        // the missing picture warns but the code after it still runs
        assert!(out.log.iter().any(|(m, e)| *e && m.contains("cannot find the picture")), "{:?}", out.log);
        let views: Vec<_> = out.effects.iter().filter_map(|e| if let Effect::Plot3D { view, .. } = e { Some(view.clone()) } else { None }).collect();
        assert!(!views.is_empty(), "{:?}", out.log);
        assert!(views.iter().all(|v| v.soliddepth == Some(-42.5)), "{code}");
        assert!(views.iter().any(|w| w.strata == v.strata), "{code}");
        assert_eq!(views.last().unwrap().zscale, 2.0, "the line after the missing picture ran");
        assert!(!out.effects.iter().any(|e| matches!(e, Effect::BasePicture(_))));
    }

    #[test]
    fn every_preset_runs_cleanly() {
        for (key, label, code) in crate::terrain::PRESETS {
            assert!(!label.to_ascii_lowercase().contains("flooded"), "{label}");
            let data = if *key == "kayira_start" { "kayira" } else { *key };
            let (g, _) = crate::terrain::sample(data, 400, 1);
            let stage = |_: &str| {};
            let out = Interp::new(Arc::new(g), View3D::default(), Camera::default(), &stage).run(code);
            assert!(!out.log.iter().any(|(_, e)| *e), "{key}: {:?}", out.log);
        }
    }

    /// The presets use the terrain filters as the person set them up, with no settings of the
    /// older terrain detail left, and their terrain comes out the same every time.
    #[test]
    fn presets_use_the_terrain_filters() {
        for (key, _, code) in crate::terrain::PRESETS {
            for old in ["terrain =", "roughness_size", "gullies", "debris", "ridged"] {
                assert!(!code.contains(old), "{key} still has the older terrain detail's {old}");
            }
            let data = if *key == "kayira_start" { "kayira" } else { *key };
            let (g, cell) = crate::terrain::sample(data, 400, 1);
            let stage = |_: &str| {};
            let out = Interp::new(Arc::new(g.clone()), View3D::default(), Camera::default(), &stage).run(code);
            assert!(!out.log.iter().any(|(m, _)| m.contains("older terrain detail")), "{key}");
            let terrain = out
                .effects
                .iter()
                .find_map(|e| if let Effect::UseData { terrain, .. } = e { Some((**terrain).clone()) } else { None })
                .expect("use_heightmap");
            // the person's updated presets use filters; the starting scene and Suungaaciq have none
            let filtered = !matches!(*key, "kayira_start" | "suungaaciq");
            assert_eq!(terrain.beta_active(), filtered, "{key}");
            if filtered {
                let a = crate::detail::apply_cell(&g, &terrain, cell);
                let b = crate::detail::apply_cell(&g, &terrain, cell);
                assert!(a.data.iter().zip(&b.data).all(|(x, y)| x.to_bits() == y.to_bits()), "{key}");
            }
        }
        // an older project still runs, with a note
        let (g, _) = crate::terrain::sample("kayira", 400, 1);
        let stage = |_: &str| {};
        let out = Interp::new(Arc::new(g), View3D::default(), Camera::default(), &stage)
            .run("use_heightmap(sample = \"kayira\", terrain = TRUE, refine = 2, roughness = 0.5, gullies = 0.5, erosion = 0.2)");
        assert!(!out.log.iter().any(|(_, e)| *e), "{:?}", out.log);
        assert!(out.log.iter().any(|(m, _)| m.contains("older terrain detail")));
        // ambient occlusion at strength 1 (what code gets by default) is rayshader's, unchanged
        let (g, _) = crate::terrain::sample("kayira", 400, 1);
        let ao = shade::ambient_shade(&g, 8, 20.0, 30.0);
        assert_eq!(shade::ao_strength(ao.clone(), 1.0).data, ao.data);
    }
    #[test]
    fn mist_and_haze_are_saved_and_read_back() {
        let (g, _) = crate::terrain::sample("kayira", 400, 1);
        let mut v = View3D::default();
        v.mist = crate::mist::Mist { on: true, amount: 0.45, depth: 0.3, settle: 0.25, patchiness: 0.9, patch_size: 0.35, seed: 12, color: "#ffeedd".into() };
        v.haze = crate::mist::Haze { on: true, amount: 0.8, start: 0.35, color: "#abcdef".into() };
        let map = crate::pipeline::MapSettings::default();
        let run = |v: &View3D| {
            let code = crate::pipeline::to_code(&map, v, &Camera::default(), false, "x", "hm = heightmap\n");
            let stage = |_: &str| {};
            let out = Interp::new(Arc::new(g.clone()), View3D::default(), Camera::default(), &stage).run(&code);
            assert!(!out.log.iter().any(|(_, e)| *e), "{code}\n{:?}", out.log);
            let last = out.effects.iter().rev().find_map(|e| match e {
                Effect::View(v) | Effect::Plot3D { view: v, .. } => Some(v.clone()),
                _ => None,
            });
            (code, last.unwrap())
        };
        let (_, back) = run(&v);
        assert_eq!((back.mist, back.haze), (v.mist, v.haze));
        // nothing is written when they are off
        assert!(!run(&View3D::default()).0.contains("render_mist") && !run(&View3D::default()).0.contains("render_haze"));
    }
    /// A layer above a satellite image covers it, one under it doesn't show, and the project's
    /// code paints the same map and puts the layers back on the same side.
    #[test]
    fn layers_go_above_or_under_the_raster() {
        use crate::layers::ColourLayer;
        let file = std::env::temp_dir().join("sod_layers_above_raster.png");
        image::RgbImage::from_pixel(8, 8, image::Rgb([0, 0, 255])).save(&file).unwrap();
        let data = Arc::new(crate::raster::load(&file).unwrap());
        let (g, cell) = crate::terrain::sample("kayira", 400, 1);
        let g = Arc::new(g);
        let stage = |_: &str| {};
        let plain = |name: &str, color: &str, above_raster: bool| ColourLayer { name: name.into(), color: color.into(), breakup: 0.0, variation: 0.0, above_raster, ..Default::default() };
        let mut map = crate::pipeline::MapSettings { ray: false, water2d: false, cell_size: cell, ..Default::default() };
        let style = crate::raster::RasterStyle::for_raster(&data);
        map.raster = Some(crate::raster::RasterLayer { data, style });
        let paint = |m: &crate::pipeline::MapSettings| crate::pipeline::compute(&g, 1, m, &mut Default::default(), &stage);
        let same = |a: &Img, b: &Img| a.data.iter().zip(&b.data).all(|(a, b)| (0..3).all(|c| (a[c] - b[c]).abs() < 2e-3));
        for before_shadows in [true, false] {
            map.raster.as_mut().unwrap().style.before_shadows = before_shadows;
            map.colour_layers.clear();
            let photo = paint(&map);
            map.colour_layers = vec![plain("under", "#00ff00", false)];
            assert!(same(&paint(&map), &photo), "a layer under the image is hidden by it");
            map.colour_layers.push(plain("over", "#ff0000", true));
            let covered = paint(&map);
            assert!(covered.data.iter().all(|p| p[3] == 0.0 || (p[0] > 0.1 && p[2] < 1e-3)), "a layer above the image covers it");
            // the code: the same map, and the same layers for the panel
            let recipe = crate::pipeline::to_code(&map, &View3D::default(), &Camera::default(), false, "x", "hm = heightmap\n");
            let panel: String = map.colour_layers.iter().map(|l| format!("add_colour_layer({})\n", crate::layers::code_args(l))).collect();
            let code = panel + &recipe;
            let out = Interp::new(g.clone(), View3D::default(), Camera::default(), &stage).run(&code);
            assert!(!out.log.iter().any(|(_, e)| *e), "{code}\n{:?}", out.log);
            let sides: Vec<bool> = out.effects.iter().filter_map(|e| if let Effect::ColourLayer(l, _) = e { Some(l.above_raster) } else { None }).collect();
            assert_eq!(sides, [false, true]);
            let drawn = out.effects.iter().find_map(|e| if let Effect::ShowMap(i) = e { Some(i.clone()) } else { None }).expect("the map");
            assert!(same(&drawn, &covered), "{code}");
            // with the image switched off the layers lie on the surface colour as usual
            map.raster.as_mut().unwrap().style.show = false;
            assert!(paint(&map).data.iter().all(|p| p[3] == 0.0 || (p[0] > 0.1 && p[2] < 1e-3)));
            map.raster.as_mut().unwrap().style.show = true;
        }
    }
    #[test]
    fn preset_hands_its_map_look_to_the_panel() {
        // the default preset, Kayira
        assert_eq!(crate::terrain::PRESETS[0].0, "kayira_start");
        assert_eq!(crate::terrain::PRESETS[1].0, "kayira");
        let (g, _) = crate::terrain::sample("kayira", 400, 1);
        let stage = |_: &str| {};
        let it = Interp::new(Arc::new(g), View3D::default(), Camera::default(), &stage);
        let out = it.run(crate::terrain::PRESETS[1].2);
        assert!(!out.log.iter().any(|(_, e)| *e), "{:?}", out.log);
        let look = out.effects.iter().find_map(|e| if let Effect::MapLook(l) = e { Some(l.clone()) } else { None }).expect("a map look");
        assert_eq!(look.surface.as_ref().map(|s| s.1.as_str()), Some("desert"));
        assert_eq!(look.ray.map(|r| r.0), Some(0.5));
        assert_eq!(look.lamb, Some(0.7));
        assert_eq!(look.sun, Some((300.0, 40.0)));
        let w = look.water.clone().expect("2D water");
        assert!(w.0 && (w.1 - 360.0).abs() < 1e-3, "{w:?}");
        assert_eq!(w.3, "imhof1");
        assert!(look.cloud_shadow.is_none());
    }
}
