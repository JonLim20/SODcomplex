//! Export as HTML: the 3D scene as one web page that needs nothing else. Double-click it to
//! open it in a browser, or put it on a web host (GitHub Pages, Google Sites...). The page
//! draws the model with WebGL from the same pieces the 3D view uses, starts from the same
//! camera, and offers only the light, the camera (turn, zoom, move, turn slowly) and points
//! and labels on or off.

use crate::grid::{lin3, linear_to_srgb, parse_color, Grid, Img};
use crate::render3d::{self, BasePicture, Camera, CloudLayer, View3D};
use std::io::Write;
use std::path::Path;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub struct HtmlSettings {
    /// the model's detail: cells along its longer side
    pub mesh: usize,
    /// the map picture's longer side in pixels
    pub texture: usize,
    pub title: String,
    /// start turning slowly by itself
    pub auto_turn: bool,
    /// save as a website folder (index.html and how to put it online) rather than one file
    pub folder: bool,
    /// show the settings panel when the page opens (visitors can show or hide it either way)
    pub panel: bool,
}

impl Default for HtmlSettings {
    fn default() -> Self {
        HtmlSettings { mesh: 600, texture: 2048, title: String::new(), auto_turn: false, folder: true, panel: true }
    }
}

/// What goes beside index.html in a website folder.
pub const HOSTING_NOTE: &str = "\
How to put this 3D scene online
===============================

This folder is a complete website: index.html holds the whole scene (no other files are
needed). Double-click index.html to look at it in your browser.

GitHub Pages
------------
1. Make a new repository on github.com (it must be public on a free account).
2. Upload the files in this folder (index.html and .nojekyll) to the top of the repository:
   Add file > Upload files, then Commit changes.
3. Settings > Pages: under \"Build and deployment\" choose \"Deploy from a branch\", the branch
   main and the folder / (root), then Save.
4. Wait a minute or two (the Actions tab shows when it is published). The page is at
   https://<your user name>.github.io/<repository name>/

A \"404\" page usually means one of these:
- the file isn't called index.html (GitHub Pages opens index.html at the site's address;
  any other name has to be added to the end of the address, exactly as written);
- index.html isn't in the folder chosen in Settings > Pages (the top of the repository, or /docs);
- Pages hasn't finished publishing yet.

Google Sites
------------
Insert > Embed > By URL, and paste the page's address (for example the GitHub Pages address
above). Or Insert > Embed > Embed code and paste the whole of index.html for a small scene.

Other web hosts
---------------
Upload index.html anywhere that serves web pages; it needs nothing else.
";

impl HtmlSettings {
    /// A rough size of the page in MB (the real size depends on the picture).
    pub fn estimate_mb(&self, w: usize, h: usize) -> f32 {
        let step = ((w.max(h) as f32 / self.mesh.max(8) as f32).ceil()).max(1.0);
        let cells = (w as f32 / step) * (h as f32 / step);
        let tex = (self.texture.min(w.max(h).max(256)) as f32).powi(2) * (h.min(w) as f32 / w.max(h).max(1) as f32);
        (cells * 1.6 + tex * 0.33 + 150_000.0) * 1.37 / 1.0e6
    }
}

pub struct HtmlInput<'a> {
    pub hm: &'a Grid,
    pub tex: Arc<Img>,
    pub view: &'a View3D,
    pub clouds: &'a [CloudLayer],
    pub base_pic: Option<&'a BasePicture>,
    pub cam: Camera,
    /// the framing of the scene as shown (with its points and labels)
    pub center: [f32; 3],
    pub radius: f32,
    /// the map's sun: direction and height in degrees
    pub sun: [f32; 2],
}

// ------------------------------------------------------------------ small writers

fn b64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(data.len() / 3 * 4 + 4);
    for c in data.chunks(3) {
        let b = [c[0], *c.get(1).unwrap_or(&0), *c.get(2).unwrap_or(&0)];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        s.push(T[(n >> 18) as usize & 63] as char);
        s.push(T[(n >> 12) as usize & 63] as char);
        s.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        s.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    s
}

/// A JSON string (also safe inside a <script> block).
fn js(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for ch in s.chars() {
        match ch {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => {}
            '\t' => o.push_str("\\t"),
            '<' => o.push_str("\\u003c"),
            '>' => o.push_str("\\u003e"),
            '&' => o.push_str("\\u0026"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn n(v: f32) -> String {
    if !v.is_finite() {
        return "0".into();
    }
    let s = format!("{:.5}", v);
    let s = s.trim_end_matches('0').trim_end_matches('.').to_string();
    if s == "-0" || s.is_empty() {
        "0".into()
    } else {
        s
    }
}

fn arr(v: &[f32]) -> String {
    format!("[{}]", v.iter().map(|x| n(*x)).collect::<Vec<_>>().join(","))
}

/// Linear RGB → sRGB 0..1.
fn enc3(c: [f32; 3]) -> [f32; 3] {
    [linear_to_srgb(c[0]), linear_to_srgb(c[1]), linear_to_srgb(c[2])]
}

fn hex(c: [f32; 3]) -> String {
    let u = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    format!("#{:02x}{:02x}{:02x}", u(c[0]), u(c[1]), u(c[2]))
}

/// A colour name or code as sRGB hex for the page.
fn css(s: &str) -> String {
    hex(parse_color(s).unwrap_or([0.5, 0.5, 0.5]))
}

/// Shrink a picture so its longer side is at most `max_side`, averaging the pixels it covers.
fn shrink(img: &Img, max_side: usize) -> Img {
    let side = img.w.max(img.h);
    if side <= max_side || img.w == 0 || img.h == 0 {
        return img.clone();
    }
    let k = side as f32 / max_side as f32;
    let nw = ((img.w as f32 / k).round() as usize).max(1);
    let nh = ((img.h as f32 / k).round() as usize).max(1);
    let mut o = Img::new(nw, nh, [0.0; 4]);
    for y in 0..nh {
        let y0 = (y as f32 * img.h as f32 / nh as f32) as usize;
        let y1 = (((y + 1) as f32 * img.h as f32 / nh as f32) as usize).clamp(y0 + 1, img.h);
        for x in 0..nw {
            let x0 = (x as f32 * img.w as f32 / nw as f32) as usize;
            let x1 = (((x + 1) as f32 * img.w as f32 / nw as f32) as usize).clamp(x0 + 1, img.w);
            let mut s = [0.0f32; 4];
            for yy in y0..y1 {
                for xx in x0..x1 {
                    let p = img.get(xx, yy);
                    for i in 0..4 {
                        s[i] += p[i];
                    }
                }
            }
            let c = ((y1 - y0) * (x1 - x0)) as f32;
            o.set(x, y, [s[0] / c, s[1] / c, s[2] / c, s[3] / c]);
        }
    }
    o
}

/// A picture as a data: address (JPEG when it has no see-through parts, PNG otherwise).
fn picture_url(img: &Img, max_side: usize) -> Result<String, String> {
    use image::ImageEncoder;
    let img = shrink(img, max_side);
    let rgba = img.to_srgba8();
    let see_through = rgba.chunks(4).any(|p| p[3] < 250);
    let mut buf = Vec::new();
    if see_through {
        image::codecs::png::PngEncoder::new(&mut buf)
            .write_image(&rgba, img.w as u32, img.h as u32, image::ExtendedColorType::Rgba8)
            .map_err(|e| e.to_string())?;
        Ok(format!("data:image/png;base64,{}", b64(&buf)))
    } else {
        let rgb: Vec<u8> = rgba.chunks(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 90)
            .encode(&rgb, img.w as u32, img.h as u32, image::ExtendedColorType::Rgb8)
            .map_err(|e| e.to_string())?;
        Ok(format!("data:image/jpeg;base64,{}", b64(&buf)))
    }
}

/// The binary part of the page: sections of numbers, each starting on a 4-byte boundary.
#[derive(Default)]
struct Blob {
    bytes: Vec<u8>,
}

impl Blob {
    fn align(&mut self) -> usize {
        while self.bytes.len() % 4 != 0 {
            self.bytes.push(0);
        }
        self.bytes.len()
    }
    fn f32s(&mut self, v: impl IntoIterator<Item = f32>) -> usize {
        let at = self.align();
        for x in v {
            self.bytes.extend_from_slice(&x.to_le_bytes());
        }
        at
    }
    fn u32s(&mut self, v: impl IntoIterator<Item = u32>) -> usize {
        let at = self.align();
        for x in v {
            self.bytes.extend_from_slice(&x.to_le_bytes());
        }
        at
    }
    fn u16s(&mut self, v: impl IntoIterator<Item = u16>) -> usize {
        let at = self.align();
        for x in v {
            self.bytes.extend_from_slice(&x.to_le_bytes());
        }
        at
    }
}

// ------------------------------------------------------------------ the page

/// Make the page's text.
pub fn build_html(inp: &HtmlInput, set: &HtmlSettings) -> Result<String, String> {
    let hm = inp.hm;
    if hm.w < 2 || hm.h < 2 {
        return Err("The elevation data is too small for a 3D page".into());
    }
    let v = inp.view;
    let zs = v.zscale.max(1e-9);
    let (w, h) = (hm.w, hm.h);
    let (ox, oy) = ((w - 1) as f32 / 2.0, (h - 1) as f32 / 2.0);

    // the scene without its points and labels (the page draws those, so they can be switched)
    let mut bare = v.clone();
    bare.markers = Arc::new(Vec::new());
    bare.code_markers = Arc::new(Vec::new());
    let scene = render3d::build_scene(hm, inp.tex.clone(), &bare, inp.clouds, inp.base_pic, None, set.mesh.max(8));
    let parts = render3d::web_parts(&scene, true);

    let mut blob = Blob::default();
    let mut meta = String::from("{");

    // --- terrain heights, on the same columns and rows as the scene
    let step = ((w.max(h) as f32 / set.mesh.max(8) as f32).ceil() as usize).max(1);
    let mut xs: Vec<usize> = (0..w).step_by(step).collect();
    if *xs.last().unwrap() != w - 1 {
        xs.push(w - 1);
    }
    let mut ys: Vec<usize> = (0..h).step_by(step).collect();
    if *ys.last().unwrap() != h - 1 {
        ys.push(h - 1);
    }
    let mut ylo = f32::INFINITY;
    let mut yhi = f32::NEG_INFINITY;
    for &y in &ys {
        for &x in &xs {
            let e = hm.get(x, y);
            if e.is_finite() {
                ylo = ylo.min(e / zs);
                yhi = yhi.max(e / zs);
            }
        }
    }
    if !ylo.is_finite() {
        return Err("The elevation data has no values".into());
    }
    let span = (yhi - ylo).max(1e-6);
    let mut q = Vec::with_capacity(xs.len() * ys.len());
    for &y in &ys {
        for &x in &xs {
            let e = hm.get(x, y);
            q.push(if e.is_finite() { (((e / zs - ylo) / span) * 65534.0).round().clamp(0.0, 65534.0) as u16 } else { 65535 });
        }
    }
    let hoff = blob.u16s(q);
    meta += &format!(
        "\"terrain\":{{\"nx\":{},\"ny\":{},\"xs\":[{}],\"ys\":[{}],\"w\":{},\"h\":{},\"ox\":{},\"oy\":{},\"ylo\":{},\"span\":{},\"off\":{}}},",
        xs.len(),
        ys.len(),
        xs.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(","),
        ys.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(","),
        w,
        h,
        n(ox),
        n(oy),
        n(ylo),
        n(span),
        hoff
    );

    // --- pictures and materials
    let mut tex_urls: Vec<String> = Vec::new();
    let mut tex_keys: Vec<(usize, bool)> = Vec::new();
    let mut mats_js = Vec::new();
    for (i, m) in parts.mats.iter().enumerate() {
        let t = match &m.tex {
            Some((img, wrap)) => {
                let key = (Arc::as_ptr(img) as usize, *wrap);
                match tex_keys.iter().position(|k| *k == key) {
                    Some(k) => k as i64,
                    None => {
                        // the map picture gets the chosen size; the others are small anyway
                        let side = if i == 0 || img.w.max(img.h) >= hm.w.max(hm.h) { set.texture.max(256) } else { 1024 };
                        tex_urls.push(format!("{{\"src\":{},\"wrap\":{}}}", js(&picture_url(img, side)?), wrap));
                        tex_keys.push(key);
                        (tex_keys.len() - 1) as i64
                    }
                }
            }
            None => -1,
        };
        let c = enc3(m.color);
        mats_js.push(format!("{{\"t\":{},\"c\":{},\"a\":{},\"lit\":{},\"water\":{},\"cloud\":{},\"haze\":{},\"mist\":{}}}", t, arr(&c), n(m.alpha), m.lit, m.water, m.cloud, m.haze as u8, m.mist));
    }
    // the water's reflections: the page mirrors the land (and clouds) in the water plane and
    // mixes them in as the 3D view does
    if let Some(wt) = &parts.water {
        tex_urls.push(format!("{{\"src\":{},\"wrap\":false}}", js(&picture_url(&wt.rough, 512)?)));
        meta += &format!(
            "\"water\":{{\"y\":{},\"sky\":{},\"waves\":{},\"freq\":{},\"wind\":{},\"grid\":{},\"clouds\":{},\"rough\":{}}},",
            n(wt.y),
            n(wt.sky),
            n(wt.waves),
            n(wt.freq),
            n(wt.wind),
            arr(&wt.grid),
            wt.clouds,
            tex_urls.len() - 1
        );
    }
    // the haze: its colour (as displayed), amount, start and the corners of the land
    if let Some((h, land)) = parts.haze.as_ref().filter(|h| h.0.amount > 0.0) {
        let c = enc3(lin3(parse_color(&h.color).unwrap_or([0.8; 3])));
        let land: Vec<String> = land.iter().map(|p| arr(p)).collect();
        meta += &format!("\"haze\":{{\"c\":{},\"a\":{},\"s\":{},\"bg\":{},\"land\":[{}]}},", arr(&c), n(h.amount.min(1.0)), n(h.start.clamp(0.0, 0.95)), h.color == crate::mist::BACKGROUND, land.join(","));
    }
    meta += &format!("\"tex\":[{}],\"mats\":[{}],", tex_urls.join(","), mats_js.join(","));

    // --- everything else of the scene: base, ground shadow, water, clouds, scale bar, north arrow
    // (flat copies of the terrain's outline, as under a round base, are rebuilt by the page)
    let mut gpos: Vec<[f32; 3]> = Vec::new();
    let mut guv: Vec<[f32; 2]> = Vec::new();
    let mut gidx: Vec<u32> = Vec::new();
    let mut seen: std::collections::HashMap<([u32; 3], [u32; 2]), u32> = std::collections::HashMap::new();
    let mut groups_js = Vec::new();
    let mut planes_js = Vec::new();
    for (m, transparent, tris) in &parts.groups {
        let flat = |t: &[u32; 3]| {
            let y = parts.pos[t[0] as usize][1];
            (parts.pos[t[1] as usize][1] - y).abs() < 1e-5 && (parts.pos[t[2] as usize][1] - y).abs() < 1e-5
        };
        let n_flat = tris.iter().filter(|t| flat(t)).count();
        // (mist has a mesh of its own)
        let as_plane = n_flat > 2000 && !parts.mats[*m].mist;
        if as_plane {
            // one plane per height
            let mut heights: Vec<f32> = Vec::new();
            for t in tris.iter().filter(|t| flat(t)) {
                let y = parts.pos[t[0] as usize][1];
                if !heights.iter().any(|h| (h - y).abs() < 1e-5) {
                    heights.push(y);
                }
            }
            for y in heights {
                planes_js.push(format!("{{\"m\":{},\"tr\":{},\"y\":{}}}", m, transparent, n(y)));
            }
        }
        let start = gidx.len();
        let mut cx = [0.0f64; 3];
        let mut cn = 0usize;
        for t in tris {
            if as_plane && flat(t) {
                continue;
            }
            for &i in t {
                let p = parts.pos[i as usize];
                let uv = parts.uv[i as usize];
                let key = ([p[0].to_bits(), p[1].to_bits(), p[2].to_bits()], [uv[0].to_bits(), uv[1].to_bits()]);
                let k = *seen.entry(key).or_insert_with(|| {
                    gpos.push(p);
                    guv.push(uv);
                    (gpos.len() - 1) as u32
                });
                gidx.push(k);
                for a in 0..3 {
                    cx[a] += p[a] as f64;
                }
                cn += 1;
            }
        }
        let count = gidx.len() - start;
        if count > 0 {
            let c = [cx[0] / cn as f64, cx[1] / cn as f64, cx[2] / cn as f64];
            groups_js.push(format!("{{\"m\":{},\"tr\":{},\"first\":{},\"n\":{},\"c\":{}}}", m, transparent, start, count, arr(&[c[0] as f32, c[1] as f32, c[2] as f32])));
        }
    }
    let poff = blob.f32s(gpos.iter().flat_map(|p| *p));
    let uoff = blob.f32s(guv.iter().flat_map(|p| *p));
    let ioff = blob.u32s(gidx.iter().copied());
    meta += &format!(
        "\"geom\":{{\"nv\":{},\"pos\":{},\"uv\":{},\"idx\":{},\"ni\":{}}},\"groups\":[{}],\"planes\":[{}],",
        gpos.len(),
        poff,
        uoff,
        ioff,
        gidx.len(),
        groups_js.join(","),
        planes_js.join(",")
    );

    // --- lines (the base's edges, the shoreline), by colour
    let mut by_col: Vec<(([u32; 3], u32, bool), Vec<f32>)> = Vec::new();
    for (a, b, c, al, haze) in &parts.lines {
        let key = ([c[0].to_bits(), c[1].to_bits(), c[2].to_bits()], al.to_bits(), *haze);
        let list = match by_col.iter().position(|(k, _)| *k == key) {
            Some(i) => &mut by_col[i].1,
            None => {
                by_col.push((key, Vec::new()));
                &mut by_col.last_mut().unwrap().1
            }
        };
        list.extend_from_slice(a);
        list.extend_from_slice(b);
    }
    let mut lines_js = Vec::new();
    for ((c, a, haze), pts) in &by_col {
        let col = enc3([f32::from_bits(c[0]), f32::from_bits(c[1]), f32::from_bits(c[2])]);
        let off = blob.f32s(pts.iter().copied());
        lines_js.push(format!("{{\"c\":{},\"a\":{},\"off\":{},\"n\":{},\"haze\":{}}}", arr(&col), n(f32::from_bits(*a)), off, pts.len() / 3, haze));
    }
    meta += &format!("\"lines\":[{}],", lines_js.join(","));

    // --- the fixed labels (scale bar ends, the north arrow's N)
    let fixed: Vec<String> = parts
        .labels
        .iter()
        .map(|(p, t, c, s)| format!("{{\"p\":{},\"t\":{},\"c\":{},\"s\":{}}}", arr(p), js(t), js(&hex(enc3(*c))), n(*s)))
        .collect();
    meta += &format!("\"fixed\":[{}],", fixed.join(","));

    // --- the ground shadow: see-through, its colour following the page's background
    if let Some((m, color, dark)) = parts.shadow {
        meta += &format!(
            "\"shadow\":{{\"m\":{},\"c\":{},\"d\":{}}},",
            m,
            color.map(|c| js(&hex(c))).unwrap_or_else(|| "null".into()),
            n(dark)
        );
    }

    // --- points and floating labels (as build_scene places them)
    let maxside = (w.max(h) as f32 - 1.0).max(1.0);
    let mut pts_js = Vec::new();
    let mut labs_js = Vec::new();
    for m in v.markers.iter().chain(v.code_markers.iter()) {
        if !(m.x.is_finite() && m.y.is_finite()) || m.x < -0.5 || m.y < -0.5 || m.x > w as f32 - 0.5 || m.y > h as f32 - 0.5 {
            continue;
        }
        let ground = hm.sample(m.x, m.y);
        if !ground.is_finite() {
            continue;
        }
        let (px, pz) = (m.x - ox, m.y - oy);
        let mut line_start = ground / zs;
        if let Some(p) = &m.point {
            let r = (p.size / 100.0 * maxside).max(0.05);
            let cy = (ground + p.offset) / zs + r;
            let c = parse_color(&p.color).unwrap_or([0.5; 3]);
            pts_js.push(arr(&[px, cy, pz, r, c[0], c[1], c[2], p.alpha.clamp(0.0, 1.0)]));
            line_start = cy + r;
        }
        if let Some(l) = &m.label {
            let top = if l.relative { (ground + l.height) / zs } else { l.height / zs };
            let top = top.max(line_start);
            labs_js.push(format!(
                "{{\"x\":{},\"z\":{},\"y0\":{},\"y1\":{},\"t\":{},\"c\":{},\"s\":{},\"f\":{},\"halo\":{},\"bg\":{},\"bga\":{},\"lw\":{},\"lc\":{},\"la\":{},\"dash\":{},\"avoid\":{},\"b\":{},\"i\":{}}}",
                n(px),
                n(pz),
                n(line_start),
                n(top),
                js(&l.text),
                js(&css(&l.text_color)),
                n(l.text_size),
                js(&l.font),
                l.halo.as_ref().map(|c| js(&css(c))).unwrap_or_else(|| "null".into()),
                l.background.as_ref().map(|(c, _)| js(&css(c))).unwrap_or_else(|| "null".into()),
                n(l.background.as_ref().map(|b| b.1).unwrap_or(0.0)),
                n(l.line_width),
                js(&css(&l.line_color)),
                n(l.line_alpha.clamp(0.0, 1.0)),
                l.dashed,
                l.avoid_overlap,
                l.bold,
                l.italic
            ));
        }
    }
    meta += &format!("\"points\":[{}],\"labels\":[{}],", pts_js.join(","), labs_js.join(","));

    // --- the key, flat on the picture
    if let Some(spec) = v.legend.as_ref().filter(|s| s.settings.on_3d) {
        let img = crate::vector::legend_image(spec, 1000.0);
        meta += &format!(
            "\"legend\":{{\"src\":{},\"w\":{},\"h\":{},\"pos\":{},\"margin\":{}}},",
            js(&picture_url(&img, 4096)?),
            img.w,
            img.h,
            js(&spec.settings.position),
            n(spec.settings.margin)
        );
    }

    // --- the SODcomplex logo, small (the panel's header and the browser tab)
    if let Some(url) = logo_url(64) {
        meta += &format!("\"logo\":{},", js(&url));
    }

    // --- camera, framing, background and light
    let c = inp.cam;
    let bg = parse_color(&v.background).unwrap_or([1.0; 3]);
    let title = if set.title.trim().is_empty() { "3D scene".to_string() } else { set.title.trim().to_string() };
    meta += &format!(
        "\"cam\":{{\"theta\":{},\"phi\":{},\"zoom\":{},\"fov\":{},\"pan\":{}}},\"center\":{},\"radius\":{},\"bg\":{},\"sun\":{},\"auto\":{},\"panel\":{},\"title\":{}}}",
        n(c.theta),
        n(c.phi),
        n(c.zoom),
        n(c.fov),
        arr(&c.pan),
        arr(&inp.center),
        n(inp.radius),
        js(&hex(bg)),
        arr(&inp.sun),
        set.auto_turn,
        set.panel,
        js(&title)
    );

    // squeeze the numbers
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    gz.write_all(&blob.bytes).map_err(|e| e.to_string())?;
    let packed = gz.finish().map_err(|e| e.to_string())?;

    let page = PAGE
        .replace("%%TITLE%%", &html_escape(&title))
        .replace("%%BG%%", &hex(bg))
        .replace("%%META%%", &meta)
        .replace("%%DATA%%", &b64(&packed));
    // the data's credit goes on the page itself, under "Made with SODcomplex"
    let credit = crate::credits::lines();
    let page = if credit.is_empty() {
        page
    } else {
        page.replacen("<div class=\"credit\">Made with SODcomplex</div>", &format!("<div class=\"credit\">Made with SODcomplex<br>Data: {}</div>", html_escape(&credit.join("; "))), 1)
    };
    Ok(page)
}

/// The logo as a small PNG data address.
fn logo_url(side: u32) -> Option<String> {
    use image::ImageEncoder;
    let img = image::load_from_memory(crate::app::LOGO_PNG).ok()?.resize(side, side, image::imageops::FilterType::Lanczos3).to_rgba8();
    let mut buf = Vec::new();
    image::codecs::png::PngEncoder::new(&mut buf).write_image(img.as_raw(), img.width(), img.height(), image::ExtendedColorType::Rgba8).ok()?;
    Some(format!("data:image/png;base64,{}", b64(&buf)))
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Write the page; returns its size in bytes.
pub fn save_html(inp: &HtmlInput, set: &HtmlSettings, path: &Path) -> Result<u64, String> {
    let page = build_html(inp, set)?;
    crate::vfs::write(path, page.as_bytes()).map_err(|e| e.to_string())?;
    Ok(page.len() as u64)
}

/// Write a website folder: `folder`/index.html, an empty .nojekyll (GitHub Pages serves the
/// files as they are) and HOW_TO_PUT_ONLINE.txt. Returns the page's size in bytes.
pub fn save_site(inp: &HtmlInput, set: &HtmlSettings, folder: &Path) -> Result<u64, String> {
    crate::vfs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let bytes = save_html(inp, set, &folder.join("index.html"))?;
    crate::vfs::write(folder.join(".nojekyll"), b"").map_err(|e| e.to_string())?;
    crate::vfs::write(folder.join("HOW_TO_PUT_ONLINE.txt"), HOSTING_NOTE.replace('\n', "\r\n")).map_err(|e| e.to_string())?;
    Ok(bytes)
}

/// A file or folder name from a page title ("Kayira, Zambia" → "kayira_zambia").
pub fn slug(title: &str) -> String {
    let mut name: String = title.chars().map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).collect();
    while name.contains("__") {
        name = name.replace("__", "_");
    }
    let name = name.trim_matches('_').to_string();
    if name.is_empty() {
        "scene".into()
    } else {
        name
    }
}

const PAGE: &str = include_str!("viewer.html");

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render3d::{FloatLabel, Marker3D, Point3D};

    fn hill(w: usize, h: usize) -> Grid {
        let mut g = Grid::new(w, h, 0.0);
        for y in 0..h {
            for x in 0..w {
                let dx = x as f32 - w as f32 / 2.0;
                let dy = y as f32 - h as f32 / 2.0;
                g.set(x, y, 100.0 + 80.0 * (-(dx * dx + dy * dy) / 400.0).exp());
            }
        }
        g
    }

    #[test]
    fn base64_matches_the_standard() {
        assert_eq!(b64(b""), "");
        assert_eq!(b64(b"f"), "Zg==");
        assert_eq!(b64(b"fo"), "Zm8=");
        assert_eq!(b64(b"foo"), "Zm9v");
        assert_eq!(b64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn page_holds_the_scene_camera_and_markers() {
        let hm = hill(80, 60);
        let tex = Arc::new(Img::new(80, 60, [0.2, 0.5, 0.1, 1.0]));
        let mut v = View3D { zscale: 2.0, water: true, waterdepth: 120.0, ..Default::default() };
        v.markers = Arc::new(vec![Marker3D {
            x: 40.0,
            y: 30.0,
            point: Some(Point3D { color: "red".into(), size: 1.0, offset: 0.0, alpha: 1.0 }),
            label: Some(FloatLabel {
                text: "Top <hill> & \"peak\"".into(),
                height: 30.0,
                relative: true,
                line_color: "black".into(),
                line_width: 1.0,
                line_alpha: 1.0,
                dashed: false,
                text_color: "black".into(),
                text_size: 1.0,
                font: "Arial".into(),
                bold: false,
                italic: false,
                halo: Some("white".into()),
                background: None,
                avoid_overlap: true,
            }),
        }]);
        let cam = Camera { theta: 33.0, phi: 27.5, zoom: 0.7, fov: 40.0, pan: [3.0, -2.0] };
        let shown = render3d::build_scene(&hm, tex.clone(), &v, &[], None, None, 700);
        let inp = HtmlInput { hm: &hm, tex, view: &v, clouds: &[], base_pic: None, cam, center: shown.center(), radius: shown.radius(), sun: [315.0, 45.0] };
        let page = build_html(&inp, &HtmlSettings { title: "Test <scene>".into(), ..Default::default() }).unwrap();
        assert!(page.contains("<title>Test &lt;scene&gt;</title>"));
        assert!(page.contains("\"theta\":33,\"phi\":27.5,\"zoom\":0.7,\"fov\":40,\"pan\":[3,-2]"));
        assert!(page.contains(&format!("\"radius\":{}", n(shown.radius()))));
        // the label's text is kept, made safe inside the script
        assert!(page.contains("Top \\u003chill\\u003e \\u0026 \\\"peak\\\""));
        // the point stands at column 40 of 80: half a cell east of the centre
        assert!(page.contains("\"points\":[[0.5,"));
        // no outside files or web addresses are needed
        assert!(!page.contains("src=\"http"));
        assert!(!page.contains("<script src"));
        // the data block is the gzip stream, whole
        let start = page.find("id=\"bin\"").unwrap();
        let body = &page[start..];
        let b = body.find('>').unwrap() + 1;
        let e = body.find("</script>").unwrap();
        assert!(body[b..e].trim().starts_with("H4sI"));
    }

    #[test]
    #[ignore]
    fn write_sample_page() {
        // cargo test write_sample_page -- --ignored: writes target/sample_scene.html to look at
        let hm = hill(300, 220);
        let mut tex = Img::new(300, 220, [0.0; 4]);
        for y in 0..220 {
            for x in 0..300 {
                let e = (hm.get(x, y) - 100.0) / 80.0;
                tex.set(x, y, [0.1 + 0.5 * e, 0.25 + 0.3 * e, 0.08, 1.0]);
            }
        }
        let mut v = View3D { zscale: 1.0, water: true, waterdepth: 110.0, scalebar: true, compass: true, cell_size: 30.0, ..Default::default() };
        v.markers = Arc::new(vec![Marker3D {
            x: 150.0,
            y: 110.0,
            point: Some(Point3D { color: "red".into(), size: 1.0, offset: 0.0, alpha: 1.0 }),
            label: Some(FloatLabel {
                text: "Summit".into(),
                height: 40.0,
                relative: true,
                line_color: "black".into(),
                line_width: 1.0,
                line_alpha: 1.0,
                dashed: false,
                text_color: "black".into(),
                text_size: 1.0,
                font: "Arial".into(),
                bold: false,
                italic: false,
                halo: Some("white".into()),
                background: None,
                avoid_overlap: true,
            }),
        }]);
        let cam = Camera::default();
        let tex = Arc::new(tex);
        let shown = render3d::build_scene(&hm, tex.clone(), &v, &[], None, None, 700);
        let inp = HtmlInput { hm: &hm, tex, view: &v, clouds: &[], base_pic: None, cam, center: shown.center(), radius: shown.radius(), sun: [315.0, 45.0] };
        save_html(&inp, &HtmlSettings { title: "Sample".into(), ..Default::default() }, Path::new("target/sample_scene.html")).unwrap();
        // the app's own picture of the same view, to lay beside a browser screenshot
        let img = render3d::render(&shown, &cam, 1280, 800, 2);
        crate::export::save_png(&img, Path::new("target/sample_scene_app.png")).unwrap();
    }
}
