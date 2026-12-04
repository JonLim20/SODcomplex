//! 3D objects placed on the terrain: built-in sample models made of simple polygons (trees,
//! buildings, a wind turbine, a lighthouse, a mast, a boulder) and the person's own OBJ files.
//! Each placed object has a position on the map (as a share of its width and height, so it
//! stays put when the grid is made finer), a size in metres, a turn, a height above the ground
//! and an optional colour. render3d turns them into triangles standing on the ground.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

/// One object on the map.
#[derive(Clone, Debug, PartialEq)]
pub struct Object3D {
    /// a sample's key ("tree", "house"...) or "file" for an OBJ file
    pub kind: String,
    /// the OBJ file, for kind "file"
    pub file: String,
    pub name: String,
    /// where it stands: 0 = west / north edge, 1 = east / south edge
    pub u: f32,
    pub v: f32,
    /// its height in metres (its other sizes follow its shape)
    pub size: f32,
    /// turned clockwise, in degrees
    pub rotation: f32,
    /// raised above (or sunk below) the ground, in metres
    pub offset: f32,
    /// the colour of its main part ("" = the model's own colours)
    pub color: String,
}

impl Object3D {
    pub fn new(kind: &str, u: f32, v: f32, size: f32) -> Object3D {
        let name = SAMPLES.iter().find(|s| s.0 == kind).map(|s| s.1.to_string()).unwrap_or_else(|| "Object".into());
        Object3D { kind: kind.into(), file: String::new(), name, u, v, size, rotation: 0.0, offset: 0.0, color: String::new() }
    }

    /// The object as an add_object() line for projects.
    pub fn to_code(&self, first: bool) -> String {
        let n = |v: f32| {
            let r = (v * 1000.0).round() / 1000.0;
            if r == r.trunc() {
                format!("{}", r as i64)
            } else {
                format!("{r}")
            }
        };
        let q = |s: &str| format!("\"{}\"", s.replace('\\', "/").replace('"', "'"));
        let mut o = format!("add_object(kind = {}, name = {}, x = {}, y = {}, size = {}, rotation = {}", q(&self.kind), q(&self.name), n(self.u), n(self.v), n(self.size), n(self.rotation));
        if self.offset != 0.0 {
            o += &format!(", offset = {}", n(self.offset));
        }
        if !self.color.is_empty() {
            o += &format!(", color = {}", q(&self.color));
        }
        if self.kind == "file" {
            o += &format!(", file = {}", q(&self.file));
        }
        if first {
            o += ", clear = TRUE";
        }
        o + ")"
    }
}

/// The built-in sample models: key, name, what it is, and a usual height in metres.
pub const SAMPLES: [(&str, &str, &str, f32); 8] = [
    ("tree", "Tree", "A broadleaf tree: a trunk and a rounded crown", 18.0),
    ("pine", "Pine", "A conifer: a trunk and three stacked cones", 22.0),
    ("house", "House", "A house with a pitched roof, door and windows", 9.0),
    ("barn", "Barn", "A long red barn with a pitched roof", 11.0),
    ("turbine", "Wind turbine", "A three-bladed wind turbine on a tapered tower", 120.0),
    ("lighthouse", "Lighthouse", "A striped lighthouse with a lantern room", 30.0),
    ("mast", "Radio mast", "A tall lattice mast with a red tip", 90.0),
    ("rock", "Boulder", "An irregular boulder", 6.0),
];

/// A model: vertices (x east, y up, z south; standing on y = 0, centred on x = z = 0, 1 tall),
/// triangles, and each triangle's part (0 = the main part, which an object's colour replaces)
/// with the parts' sRGB colours.
#[derive(Clone, Debug, Default)]
pub struct Mesh {
    pub pos: Vec<[f32; 3]>,
    pub tris: Vec<[u32; 3]>,
    pub part: Vec<u8>,
    pub colors: Vec<[f32; 3]>,
}

impl Mesh {
    fn color(&mut self, c: [f32; 3]) -> u8 {
        self.colors.push(c);
        (self.colors.len() - 1) as u8
    }
    fn tri(&mut self, a: [f32; 3], b: [f32; 3], c: [f32; 3], part: u8) {
        let i = self.pos.len() as u32;
        self.pos.extend_from_slice(&[a, b, c]);
        self.tris.push([i, i + 1, i + 2]);
        self.part.push(part);
    }
    fn quad(&mut self, a: [f32; 3], b: [f32; 3], c: [f32; 3], d: [f32; 3], part: u8) {
        self.tri(a, b, c, part);
        self.tri(a, c, d, part);
    }
    /// A tapered tube from y0 (radius r0) to y1 (radius r1), closed at both ends.
    fn tube(&mut self, cx: f32, cz: f32, y0: f32, y1: f32, r0: f32, r1: f32, segs: usize, part: u8) {
        let at = |r: f32, y: f32, k: usize| {
            let a = std::f32::consts::TAU * k as f32 / segs as f32;
            [cx + r * a.cos(), y, cz + r * a.sin()]
        };
        for k in 0..segs {
            let (a0, a1) = (at(r0, y0, k), at(r0, y0, k + 1));
            let (b0, b1) = (at(r1, y1, k), at(r1, y1, k + 1));
            self.quad(a0, a1, b1, b0, part);
            if r1 > 0.0 {
                self.tri([cx, y1, cz], b1, b0, part);
            }
            self.tri([cx, y0, cz], a0, a1, part);
        }
    }
    /// A box from (x0, y0, z0) to (x1, y1, z1).
    fn cuboid(&mut self, x0: f32, y0: f32, z0: f32, x1: f32, y1: f32, z1: f32, part: u8) {
        let p = |x: f32, y: f32, z: f32| [x, y, z];
        self.quad(p(x0, y0, z0), p(x1, y0, z0), p(x1, y1, z0), p(x0, y1, z0), part);
        self.quad(p(x0, y0, z1), p(x0, y1, z1), p(x1, y1, z1), p(x1, y0, z1), part);
        self.quad(p(x0, y0, z0), p(x0, y1, z0), p(x0, y1, z1), p(x0, y0, z1), part);
        self.quad(p(x1, y0, z0), p(x1, y0, z1), p(x1, y1, z1), p(x1, y1, z0), part);
        self.quad(p(x0, y1, z0), p(x1, y1, z0), p(x1, y1, z1), p(x0, y1, z1), part);
        self.quad(p(x0, y0, z0), p(x0, y0, z1), p(x1, y0, z1), p(x1, y0, z0), part);
    }
    /// A ball (or a lumpy one), of radius r at (cx, cy, cz).
    fn ball(&mut self, cx: f32, cy: f32, cz: f32, r: f32, lumpy: f32, rings: usize, segs: usize, part: u8) {
        let at = |i: usize, j: usize| {
            let th = std::f32::consts::PI * i as f32 / rings as f32;
            let ph = std::f32::consts::TAU * (j % segs) as f32 / segs as f32;
            // a fixed wobble, so lumpy balls look natural and the same every time
            let k = 1.0 + lumpy * ((i as f32 * 2.3 + (j % segs) as f32 * 1.7).sin() * 0.5 + (i as f32 * 5.1 - (j % segs) as f32 * 3.3).cos() * 0.3);
            let k = if i == 0 || i == rings { 1.0 } else { k };
            [cx + r * k * th.sin() * ph.cos(), cy + r * k * th.cos(), cz + r * k * th.sin() * ph.sin()]
        };
        for i in 0..rings {
            for j in 0..segs {
                self.quad(at(i, j), at(i, j + 1), at(i + 1, j + 1), at(i + 1, j), part);
            }
        }
    }
    /// Scale and move the model so it stands on y = 0, centred, exactly 1 tall.
    fn normalise(mut self) -> Mesh {
        if self.pos.is_empty() {
            return self;
        }
        let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        for p in &self.pos {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        let h = (hi[1] - lo[1]).max(1e-6);
        let (cx, cz) = ((lo[0] + hi[0]) / 2.0, (lo[2] + hi[2]) / 2.0);
        for p in self.pos.iter_mut() {
            *p = [(p[0] - cx) / h, (p[1] - lo[1]) / h, (p[2] - cz) / h];
        }
        self
    }
    /// How far the model reaches out from its centre, as a share of its height.
    pub fn reach(&self) -> f32 {
        self.pos.iter().map(|p| (p[0] * p[0] + p[2] * p[2]).sqrt()).fold(0.0, f32::max)
    }
}

const WHITE: [f32; 3] = [0.93, 0.92, 0.88];
const BARK: [f32; 3] = [0.40, 0.28, 0.17];

/// A built-in model by its key.
pub fn sample_mesh(kind: &str) -> Mesh {
    let mut m = Mesh::default();
    match kind {
        "tree" => {
            let leaves = m.color([0.30, 0.50, 0.20]);
            let bark = m.color(BARK);
            m.tube(0.0, 0.0, 0.0, 0.45, 0.06, 0.045, 8, bark);
            m.ball(0.0, 0.66, 0.0, 0.33, 0.12, 7, 10, leaves);
            m.ball(0.12, 0.55, 0.08, 0.2, 0.15, 5, 8, leaves);
        }
        "pine" => {
            let needles = m.color([0.16, 0.36, 0.20]);
            let bark = m.color(BARK);
            m.tube(0.0, 0.0, 0.0, 0.22, 0.045, 0.04, 8, bark);
            for (y0, y1, r) in [(0.15, 0.55, 0.28), (0.38, 0.8, 0.21), (0.6, 1.0, 0.14)] {
                m.tube(0.0, 0.0, y0, y1, r, 0.0, 10, needles);
            }
        }
        "house" | "barn" => {
            let barn = kind == "barn";
            let walls = m.color(if barn { [0.62, 0.16, 0.12] } else { [0.88, 0.84, 0.74] });
            let roof = m.color(if barn { [0.30, 0.30, 0.32] } else { [0.62, 0.24, 0.16] });
            let dark = m.color([0.20, 0.17, 0.15]);
            let (hw, hd, wall_h) = if barn { (0.55, 1.1, 0.55) } else { (0.6, 0.45, 0.55) };
            m.cuboid(-hw, 0.0, -hd, hw, wall_h, hd, walls);
            // a pitched roof along the length, with a little overhang
            let (ox, oz) = (hw + 0.06, hd + 0.06);
            let top = 1.0;
            m.quad([-ox, wall_h, -oz], [0.0, top, -oz], [0.0, top, oz], [-ox, wall_h, oz], roof);
            m.quad([ox, wall_h, -oz], [ox, wall_h, oz], [0.0, top, oz], [0.0, top, -oz], roof);
            // the gable ends
            m.tri([-hw, wall_h, -hd], [hw, wall_h, -hd], [0.0, top, -hd], walls);
            m.tri([-hw, wall_h, hd], [0.0, top, hd], [hw, wall_h, hd], walls);
            // a door and windows on the south side
            let z = hd + 0.004;
            m.quad([-0.08, 0.0, z], [0.08, 0.0, z], [0.08, 0.28, z], [-0.08, 0.28, z], dark);
            if !barn {
                for x in [-0.38, 0.24] {
                    m.quad([x, 0.25, z], [x + 0.14, 0.25, z], [x + 0.14, 0.4, z], [x, 0.4, z], dark);
                }
            } else {
                m.quad([-0.3, 0.0, z], [0.3, 0.0, z], [0.3, 0.42, z], [-0.3, 0.42, z], dark);
            }
        }
        "turbine" => {
            let white = m.color(WHITE);
            m.tube(0.0, 0.0, 0.0, 0.72, 0.035, 0.018, 10, white);
            m.cuboid(-0.03, 0.70, -0.04, 0.03, 0.76, 0.08, white);
            // three blades in the plane facing south
            let hub = [0.0, 0.73, 0.085];
            for k in 0..3 {
                let a = std::f32::consts::TAU * k as f32 / 3.0 + 0.3;
                let (s, c) = a.sin_cos();
                let len = 0.27;
                let tip = [hub[0] + c * len, hub[1] + s * len, hub[2]];
                let w = 0.022;
                let side = [-s * w, c * w];
                let base1 = [hub[0] + side[0], hub[1] + side[1], hub[2]];
                let base2 = [hub[0] - side[0], hub[1] - side[1], hub[2]];
                m.tri(base1, base2, tip, white);
                m.tri(base2, base1, tip, white);
            }
        }
        "lighthouse" => {
            let white = m.color(WHITE);
            let red = m.color([0.72, 0.12, 0.10]);
            let glass = m.color([0.95, 0.85, 0.45]);
            let bands = 6;
            for b in 0..bands {
                let (y0, y1) = (0.72 * b as f32 / bands as f32, 0.72 * (b + 1) as f32 / bands as f32);
                let r = |y: f32| 0.13 - 0.05 * y / 0.72;
                m.tube(0.0, 0.0, y0, y1, r(y0), r(y1), 14, if b % 2 == 0 { red } else { white });
            }
            m.tube(0.0, 0.0, 0.72, 0.74, 0.12, 0.12, 14, white);
            m.tube(0.0, 0.0, 0.74, 0.86, 0.07, 0.07, 14, glass);
            m.tube(0.0, 0.0, 0.86, 1.0, 0.09, 0.0, 14, red);
        }
        "mast" => {
            let steel = m.color([0.55, 0.57, 0.6]);
            let red = m.color([0.8, 0.15, 0.1]);
            // three legs leaning in, braced at intervals
            let leg = |y: f32| 0.07 * (1.0 - y);
            let corner = |k: usize, y: f32| {
                let a = std::f32::consts::TAU * k as f32 / 3.0;
                [leg(y) * a.cos(), y, leg(y) * a.sin()]
            };
            for k in 0..3 {
                for s in 0..10 {
                    let (y0, y1) = (0.9 * s as f32 / 10.0, 0.9 * (s + 1) as f32 / 10.0);
                    let (a0, a1) = (corner(k, y0), corner(k, y1));
                    let (b0, b1) = (corner((k + 1) % 3, y0), corner((k + 1) % 3, y1));
                    // a thin strut along each leg and a diagonal brace across each face
                    m.quad(a0, [a0[0] + 0.008, a0[1], a0[2]], [a1[0] + 0.008, a1[1], a1[2]], a1, steel);
                    m.quad(a0, [a0[0], a0[1] + 0.006, a0[2]], [b1[0], b1[1] + 0.006, b1[2]], b1, steel);
                }
            }
            m.tube(0.0, 0.0, 0.9, 1.0, 0.012, 0.004, 6, red);
        }
        _ => {
            // "rock" (and anything unknown): a lumpy boulder
            let grey = m.color([0.52, 0.50, 0.47]);
            m.ball(0.0, 0.45, 0.0, 0.55, 0.22, 7, 11, grey);
        }
    }
    m.normalise()
}

/// Read a Wavefront OBJ file: its vertices and faces (polygons become fans of triangles), in one
/// colour. Models are usually made with y up; it is scaled to stand 1 tall like the samples.
pub fn load_obj(path: &str) -> Result<Mesh, String> {
    let text = crate::platform::read_to_string(path).map_err(|e| format!("could not read {path}: {e}"))?;
    let mut verts: Vec<[f32; 3]> = Vec::new();
    let mut m = Mesh::default();
    let part = m.color([0.7, 0.68, 0.64]);
    for line in text.lines() {
        let mut it = line.split_whitespace();
        match it.next() {
            Some("v") => {
                let c: Vec<f32> = it.take(3).filter_map(|t| t.parse().ok()).collect();
                if c.len() == 3 {
                    verts.push([c[0], c[1], c[2]]);
                }
            }
            Some("f") => {
                let idx: Vec<usize> = it
                    .filter_map(|t| t.split('/').next().and_then(|s| s.parse::<i64>().ok()))
                    .filter_map(|i| if i > 0 { Some(i as usize - 1) } else if i < 0 { verts.len().checked_sub((-i) as usize) } else { None })
                    .collect();
                for k in 1..idx.len().saturating_sub(1) {
                    if let (Some(a), Some(b), Some(c)) = (verts.get(idx[0]), verts.get(idx[k]), verts.get(idx[k + 1])) {
                        m.tri(*a, *b, *c, part);
                    }
                }
            }
            _ => {}
        }
    }
    if m.tris.is_empty() {
        return Err(format!("{path} has no faces to draw"));
    }
    if m.tris.len() > 200_000 {
        return Err(format!("{path} has {} triangles; please use a model with at most 200 000", m.tris.len()));
    }
    Ok(m.normalise())
}

/// A starting height (metres) that shows on a whole-landscape view of a map this wide: about a
/// sixtieth of its width, in proportion for each kind (turbines and masts taller, boulders
/// smaller), and never smaller than the real thing.
pub fn visible_size(kind: &str, map_width_m: f32) -> f32 {
    let k = match kind {
        "turbine" => 2.2,
        "mast" => 1.8,
        "lighthouse" => 1.1,
        "pine" => 0.8,
        "tree" | "barn" => 0.7,
        "house" => 0.6,
        "rock" => 0.35,
        _ => 1.0,
    };
    let usual = SAMPLES.iter().find(|s| s.0 == kind).map(|s| s.3).unwrap_or(20.0);
    (map_width_m / 60.0 * k).max(usual).round()
}

/// The model of a placed object (OBJ files are read once and kept).
pub fn mesh_for(o: &Object3D) -> Arc<Mesh> {
    static CACHE: OnceLock<Mutex<HashMap<String, Arc<Mesh>>>> = OnceLock::new();
    let key = if o.kind == "file" { format!("file:{}", o.file) } else { o.kind.clone() };
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(m) = cache.lock().unwrap().get(&key) {
        return m.clone();
    }
    let mesh = if o.kind == "file" { load_obj(&o.file).unwrap_or_else(|_| sample_mesh("rock")) } else { sample_mesh(&o.kind) };
    let mesh = Arc::new(mesh);
    cache.lock().unwrap().insert(key, mesh.clone());
    mesh
}

/// A test scene of sample objects for a map: a hamlet of houses and a barn on the gentlest low
/// ground, trees and pines scattered over the middle heights, wind turbines on the highest
/// ground, a lighthouse at the lowest, a mast and a few boulders. `hm` heights by cell, `span_m`
/// the map's width in metres. Sizes are enlarged so they show on a whole-landscape view.
pub fn sample_scene(hm: &crate::grid::Grid, span_m: f32) -> Vec<Object3D> {
    let (w, h) = (hm.w, hm.h);
    if w < 4 || h < 4 {
        return Vec::new();
    }
    let (lo, hi) = hm.min_max();
    let range = (hi - lo).max(1e-3);
    // candidate places on a coarse lattice, away from the edges, with their height and slope
    let step = (w.max(h) / 40).max(1);
    let mut cand: Vec<(f32, f32, f32, f32)> = Vec::new();
    for y in (step * 2..h - step * 2).step_by(step) {
        for x in (step * 2..w - step * 2).step_by(step) {
            let z = hm.get(x, y);
            let (zx, zy) = (hm.get(x + 1, y), hm.get(x, y + 1));
            if !(z.is_finite() && zx.is_finite() && zy.is_finite()) {
                continue;
            }
            let slope = ((zx - z).powi(2) + (zy - z).powi(2)).sqrt();
            cand.push((x as f32 / (w - 1) as f32, y as f32 / (h - 1) as f32, (z - lo) / range, slope));
        }
    }
    if cand.is_empty() {
        return Vec::new();
    }
    let big = span_m / 60.0; // about one sixtieth of the map's width: visible on the whole view
    let mut out = Vec::new();
    let mut taken: Vec<(f32, f32)> = Vec::new();
    let pick = |out: &mut Vec<Object3D>, taken: &mut Vec<(f32, f32)>, score: &dyn Fn(&(f32, f32, f32, f32)) -> f32, kind: &str, n: usize, size: f32, gap: f32| {
        let mut c: Vec<&(f32, f32, f32, f32)> = cand.iter().collect();
        c.sort_by(|a, b| score(a).total_cmp(&score(b)));
        let mut placed = 0;
        for p in c {
            if placed >= n {
                break;
            }
            if taken.iter().any(|t| ((t.0 - p.0).powi(2) + (t.1 - p.1).powi(2)).sqrt() < gap) {
                continue;
            }
            let mut o = Object3D::new(kind, p.0, p.1, size);
            o.rotation = ((p.0 * 997.0 + p.1 * 577.0) * 360.0).rem_euclid(360.0).round();
            out.push(o);
            taken.push((p.0, p.1));
            placed += 1;
        }
    };
    // a hamlet: gentle low ground
    pick(&mut out, &mut taken, &|p| p.3 * 3.0 + (p.2 - 0.2).abs(), "house", 3, big * 0.6, 0.05);
    pick(&mut out, &mut taken, &|p| p.3 * 3.0 + (p.2 - 0.22).abs(), "barn", 1, big * 0.7, 0.05);
    // wind turbines on the highest ground, a mast on a high point
    pick(&mut out, &mut taken, &|p| -p.2, "turbine", 3, big * 2.2, 0.12);
    pick(&mut out, &mut taken, &|p| -p.2 + p.3 * 0.5, "mast", 1, big * 1.8, 0.1);
    // a lighthouse at the lowest ground
    pick(&mut out, &mut taken, &|p| p.2, "lighthouse", 1, big * 1.1, 0.1);
    // trees and pines on the middle heights
    pick(&mut out, &mut taken, &|p| (p.2 - 0.4).abs() + ((p.0 * 31.0).sin() * 0.05), "tree", 6, big * 0.7, 0.04);
    pick(&mut out, &mut taken, &|p| (p.2 - 0.6).abs() + ((p.1 * 29.0).cos() * 0.05), "pine", 6, big * 0.8, 0.04);
    // boulders on steep ground
    pick(&mut out, &mut taken, &|p| -p.3, "rock", 3, big * 0.35, 0.06);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_stand_on_the_ground_one_tall() {
        for (k, ..) in SAMPLES {
            let m = sample_mesh(k);
            assert!(!m.tris.is_empty(), "{k}");
            assert_eq!(m.tris.len(), m.part.len(), "{k}");
            let (lo, hi) = m.pos.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), p| (a.min(p[1]), b.max(p[1])));
            assert!(lo.abs() < 1e-4 && (hi - 1.0).abs() < 1e-4, "{k}: {lo}..{hi}");
            assert!(m.part.iter().all(|p| (*p as usize) < m.colors.len()), "{k}");
        }
    }

    #[test]
    fn obj_files_load_and_code_round_trips() {
        let dir = std::env::temp_dir().join(format!("sod_obj_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("cube.obj");
        std::fs::write(&p, "v 0 0 0\nv 2 0 0\nv 2 0 2\nv 0 0 2\nv 0 4 0\nv 2 4 0\nv 2 4 2\nv 0 4 2\nf 1 2 3 4\nf 5/1 6/1 7/1 8/1\nf 1 2 6 5\n").unwrap();
        let m = load_obj(p.to_str().unwrap()).unwrap();
        assert_eq!(m.tris.len(), 6);
        assert!((m.reach() - 0.3536).abs() < 0.01);
        let o = Object3D { kind: "file".into(), file: p.display().to_string(), color: "#ff0000".into(), offset: 2.0, ..Object3D::new("rock", 0.25, 0.75, 40.0) };
        let code = o.to_code(true);
        assert!(code.contains("x = 0.25") && code.contains("clear = TRUE") && code.contains("color = \"#ff0000\""));
    }

    #[test]
    fn sample_scene_places_every_kind() {
        let (g, _) = crate::terrain::sample("kayira", 400, 1);
        let s = sample_scene(&g, 15000.0);
        for (k, ..) in SAMPLES {
            assert!(s.iter().any(|o| o.kind == k), "no {k}");
        }
        assert!(s.iter().all(|o| (0.0..=1.0).contains(&o.u) && (0.0..=1.0).contains(&o.v)));
    }
}
