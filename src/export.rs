//! Saving pictures and 3D models (save_png, render_snapshot, save_obj, save_3dprint).

use crate::grid::{Grid, Img};
use std::io::Write;
use std::path::Path;

pub fn save_png(img: &Img, path: &Path) -> Result<(), String> {
    let bytes = crate::render3d::to_srgb_bytes(img);
    let mut b = bytes;
    // keep alpha from the image (2D maps may be transparent outside the data)
    for (i, p) in img.data.iter().enumerate() {
        b[i * 4 + 3] = crate::grid::to_u8(p[3]);
    }
    let mut out = Vec::new();
    image::ImageEncoder::write_image(image::codecs::png::PngEncoder::new(&mut out), &b, img.w as u32, img.h as u32, image::ExtendedColorType::Rgba8).map_err(|e| e.to_string())?;
    crate::platform::write(path, &out)
}

/// Save a PNG that records its print resolution (dots per inch) in the file, so print and
/// layout programs size it correctly.
pub fn save_png_dpi(img: &Img, path: &Path, dpi: f32) -> Result<(), String> {
    let mut b = crate::render3d::to_srgb_bytes(img);
    for (i, p) in img.data.iter().enumerate() {
        b[i * 4 + 3] = crate::grid::to_u8(p[3]);
    }
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, img.w as u32, img.h as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let ppm = (dpi.max(1.0) / 0.0254).round() as u32;
    enc.set_pixel_dims(Some(png::PixelDimensions { xppu: ppm, yppu: ppm, unit: png::Unit::Meter }));
    let mut w = enc.write_header().map_err(|e| e.to_string())?;
    w.write_image_data(&b).map_err(|e| e.to_string())?;
    w.finish().map_err(|e| e.to_string())?;
    crate::platform::write(path, &out)
}

/// Show a saved picture or video in the computer's default viewer.
/// (In the web app the file was a download, which the browser shows itself.)
pub fn open_in_viewer(path: &Path) {
    if crate::platform::WEB {
        return;
    }
    let p = path.as_os_str().to_owned();
    #[cfg(target_os = "windows")]
    let r = std::process::Command::new("cmd").arg("/C").arg("start").arg("").arg(&p).spawn();
    #[cfg(target_os = "macos")]
    let r = std::process::Command::new("open").arg(&p).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let r = std::process::Command::new("xdg-open").arg(&p).spawn();
    #[cfg(any(target_os = "windows", unix))]
    let _ = r;
    let _ = p;
}

/// The elevation matrix as comma-separated numbers (missing cells written as NA, like R).
pub fn save_csv(hm: &Grid, path: &Path) -> Result<(), String> {
    let mut o = crate::platform::FileWriter::create(path)?;
    for y in 0..hm.h {
        let row: Vec<String> = (0..hm.w)
            .map(|x| {
                let v = hm.get(x, y);
                if v.is_finite() {
                    format!("{v}")
                } else {
                    "NA".to_string()
                }
            })
            .collect();
        writeln!(o, "{}", row.join(",")).map_err(|e| e.to_string())?;
    }
    o.finish()
}

fn step_for(hm: &Grid, max_cells: usize) -> usize {
    ((hm.w.max(hm.h) as f32 / max_cells as f32).ceil() as usize).max(1)
}

fn axis(n: usize, step: usize) -> Vec<usize> {
    let mut v: Vec<usize> = (0..n).step_by(step).collect();
    if *v.last().unwrap() != n - 1 {
        v.push(n - 1);
    }
    v
}

/// Wavefront OBJ of the textured surface plus base, with an MTL file and PNG texture beside it
/// (in the web app the three come as one ZIP download).
pub fn save_obj(hm: &Grid, tex: &Img, zscale: f32, base_depth: f32, path: &Path) -> Result<(), String> {
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or("model".into());
    let dir = path.parent().unwrap_or(Path::new("."));
    crate::platform::bundle(&format!("{stem}.zip"), dir, || save_obj_files(hm, tex, zscale, base_depth, path, &stem, dir))
}

fn save_obj_files(hm: &Grid, tex: &Img, zscale: f32, base_depth: f32, path: &Path, stem: &str, dir: &Path) -> Result<(), String> {
    let png = dir.join(format!("{stem}.png"));
    let mtl = dir.join(format!("{stem}.mtl"));
    save_png(tex, &png)?;
    crate::platform::write(&mtl, format!("newmtl terrain\nKa 1 1 1\nKd 1 1 1\nillum 1\nmap_Kd {stem}.png\n\nnewmtl base\nKd 0.2 0.2 0.2\n"))?;
    let st = step_for(hm, 1024);
    let xs = axis(hm.w, st);
    let ys = axis(hm.h, st);
    let nx = xs.len();
    let ox = (hm.w - 1) as f32 / 2.0;
    let oy = (hm.h - 1) as f32 / 2.0;
    let mut o = crate::platform::FileWriter::create(path)?;
    let e = |r: std::io::Result<()>| r.map_err(|e| e.to_string());
    e(writeln!(o, "# SODcomplex terrain\nmtllib {stem}.mtl\no terrain"))?;
    for &y in &ys {
        for &x in &xs {
            let h = hm.get(x, y);
            let h = if h.is_finite() { h / zscale } else { base_depth };
            e(writeln!(o, "v {} {} {}", x as f32 - ox, h, y as f32 - oy))?;
        }
    }
    for &y in &ys {
        for &x in &xs {
            e(writeln!(o, "vt {} {}", x as f32 / (hm.w - 1) as f32, 1.0 - y as f32 / (hm.h - 1) as f32))?;
        }
    }
    e(writeln!(o, "usemtl terrain"))?;
    for j in 0..ys.len() - 1 {
        for i in 0..nx - 1 {
            let a = j * nx + i + 1;
            let b = a + 1;
            let c = a + nx;
            let d = c + 1;
            let ok = [a, b, c, d].iter().all(|&k| {
                let (ii, jj) = ((k - 1) % nx, (k - 1) / nx);
                hm.get(xs[ii], ys[jj]).is_finite()
            });
            if ok {
                e(writeln!(o, "f {a}/{a} {c}/{c} {b}/{b}\nf {b}/{b} {c}/{c} {d}/{d}"))?;
            }
        }
    }
    o.finish()
}

/// Binary STL of a closed solid (surface + walls + bottom), heights in mm-style units
/// scaled so the model is `width_mm` wide.
pub fn save_stl(hm: &Grid, zscale: f32, base_depth: f32, width_mm: f32, path: &Path) -> Result<(), String> {
    let filled = hm.filled();
    let st = step_for(&filled, 600);
    let xs = axis(filled.w, st);
    let ys = axis(filled.h, st);
    let k = width_mm / (filled.w.max(filled.h) - 1) as f32;
    let p = |x: usize, y: usize| -> [f32; 3] { [x as f32 * k, (filled.h - 1 - y) as f32 * k, filled.get(x, y) / zscale * k] };
    let bz = base_depth * k;
    let mut tris: Vec<[[f32; 3]; 3]> = Vec::new();
    for j in 0..ys.len() - 1 {
        for i in 0..xs.len() - 1 {
            let a = p(xs[i], ys[j]);
            let b = p(xs[i + 1], ys[j]);
            let c = p(xs[i], ys[j + 1]);
            let d = p(xs[i + 1], ys[j + 1]);
            tris.push([a, c, b]);
            tris.push([b, c, d]);
            // bottom
            let fl = |v: [f32; 3]| [v[0], v[1], bz];
            tris.push([fl(a), fl(b), fl(c)]);
            tris.push([fl(b), fl(d), fl(c)]);
        }
    }
    let mut wall = |a: [f32; 3], b: [f32; 3]| {
        let a0 = [a[0], a[1], bz];
        let b0 = [b[0], b[1], bz];
        tris.push([a, b, b0]);
        tris.push([a, b0, a0]);
    };
    let (nx, ny) = (xs.len(), ys.len());
    for i in 0..nx - 1 {
        wall(p(xs[i + 1], ys[0]), p(xs[i], ys[0]));
        wall(p(xs[i], ys[ny - 1]), p(xs[i + 1], ys[ny - 1]));
    }
    for j in 0..ny - 1 {
        wall(p(xs[0], ys[j]), p(xs[0], ys[j + 1]));
        wall(p(xs[nx - 1], ys[j + 1]), p(xs[nx - 1], ys[j]));
    }
    let mut o = crate::platform::FileWriter::create(path)?;
    let mut header = [0u8; 80];
    let name = b"SODcomplex model STL";
    header[..name.len()].copy_from_slice(name);
    let e = |r: std::io::Result<()>| r.map_err(|e| e.to_string());
    e(o.write_all(&header))?;
    e(o.write_all(&(tris.len() as u32).to_le_bytes()))?;
    for t in &tris {
        let u = [t[1][0] - t[0][0], t[1][1] - t[0][1], t[1][2] - t[0][2]];
        let v = [t[2][0] - t[0][0], t[2][1] - t[0][1], t[2][2] - t[0][2]];
        let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-12);
        for c in [n[0] / l, n[1] / l, n[2] / l] {
            e(o.write_all(&c.to_le_bytes()))?;
        }
        for vtx in t {
            for c in vtx {
                e(o.write_all(&c.to_le_bytes()))?;
            }
        }
        e(o.write_all(&[0u8, 0u8]))?;
    }
    o.finish()
}
