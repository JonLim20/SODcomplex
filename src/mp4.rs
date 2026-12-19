//! MP4 video without anything else installed: frames are encoded to H.264 by a pure-Rust
//! encoder (rusty_h264) and wrapped in an .mp4 file here. Works the same on the desktop and in
//! the browser (no R, no ffmpeg).

use crate::grid::Img;
use rusty_h264_common::YuvFrame;
use rusty_h264_encoder::{Encoder, EncoderConfig};
use std::io::Write;
use std::path::Path;

/// Quality: H.264 quantiser (lower = better and bigger; 18-23 is "visually lossless" territory).
const QP: u8 = 20;

/// Builds an .mp4 one frame at a time. Frames must all be the same (even) size.
pub struct Mp4Writer {
    enc: Encoder,
    w: usize,
    h: usize,
    fps: f32,
    /// Annex-B bytes from the encoder not yet split into pictures
    stream: Vec<u8>,
}

impl Mp4Writer {
    pub fn new(w: usize, h: usize, fps: f32) -> Result<Self, String> {
        if w < 16 || h < 16 || w % 2 != 0 || h % 2 != 0 {
            return Err(format!("an MP4 needs an even picture size of at least 16 × 16 (got {w} × {h})"));
        }
        let mut cfg = EncoderConfig::new(w, h);
        cfg.qp = QP;
        cfg.bitrate = 0;
        cfg.bframes = 0;
        cfg.framerate = fps.max(1.0);
        // a keyframe every 2 seconds, so players can seek
        cfg.gop_size = ((fps.max(1.0) * 2.0).round() as u32).max(1);
        let enc = Encoder::new(cfg).map_err(|e| format!("the video encoder refused the settings: {e:?}"))?;
        Ok(Self { enc, w, h, fps: fps.max(1.0), stream: Vec::new() })
    }

    /// Add one picture (linear colour, as rendered).
    pub fn push(&mut self, img: &Img) -> Result<(), String> {
        if img.w != self.w || img.h != self.h {
            return Err(format!("frame size {} × {} differs from the video's {} × {}", img.w, img.h, self.w, self.h));
        }
        let rgba = crate::render3d::to_srgb_bytes(img);
        let f = rgba_to_i420(&rgba, self.w, self.h);
        let out = self.enc.try_encode(&f).map_err(|e| format!("video encoding failed: {e:?}"))?;
        self.stream.extend_from_slice(&out);
        Ok(())
    }

    /// Finish the stream and return the whole .mp4 file.
    pub fn finish(mut self) -> Result<Vec<u8>, String> {
        let tail = self.enc.try_flush().map_err(|e| format!("video encoding failed: {e:?}"))?;
        self.stream.extend_from_slice(&tail);
        mux(&self.stream, self.w, self.h, self.fps)
    }

    /// Finish and save to `path`.
    pub fn save(self, path: &Path) -> Result<(), String> {
        let bytes = self.finish()?;
        let mut f = crate::vfs::File::create(path).map_err(|e| e.to_string())?;
        f.write_all(&bytes).map_err(|e| e.to_string())?;
        f.flush().map_err(|e| e.to_string())
    }
}

/// sRGB bytes (RGBA) to 4:2:0 YUV, BT.709 limited range (tagged as such in the file).
fn rgba_to_i420(rgba: &[u8], w: usize, h: usize) -> YuvFrame {
    let (cw, ch) = (w / 2, h / 2);
    let mut y = vec![0u8; w * h];
    let mut u = vec![0u8; cw * ch];
    let mut v = vec![0u8; cw * ch];
    // BT.709 coefficients, scaled for 8-bit limited range
    let luma = |r: f32, g: f32, b: f32| 16.0 + (0.2126 * r + 0.7152 * g + 0.0722 * b) * (219.0 / 255.0);
    for (i, p) in rgba.chunks_exact(4).enumerate() {
        y[i] = luma(p[0] as f32, p[1] as f32, p[2] as f32).round().clamp(0.0, 255.0) as u8;
    }
    for cy in 0..ch {
        for cx in 0..cw {
            let (mut r, mut g, mut b) = (0.0f32, 0.0f32, 0.0f32);
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let o = ((cy * 2 + dy) * w + cx * 2 + dx) * 4;
                r += rgba[o] as f32;
                g += rgba[o + 1] as f32;
                b += rgba[o + 2] as f32;
            }
            let (r, g, b) = (r / 4.0, g / 4.0, b / 4.0);
            let yy = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            let cb = 128.0 + (b - yy) / 1.8556 * (224.0 / 255.0);
            let cr = 128.0 + (r - yy) / 1.5748 * (224.0 / 255.0);
            u[cy * cw + cx] = cb.round().clamp(0.0, 255.0) as u8;
            v[cy * cw + cx] = cr.round().clamp(0.0, 255.0) as u8;
        }
    }
    YuvFrame { width: w, height: h, y, u, v }
}

/// The NAL units of an Annex-B stream (without start codes).
fn nal_units(s: &[u8]) -> Vec<&[u8]> {
    let mut starts = Vec::new(); // (start of start code, start of payload)
    let mut i = 0;
    while i + 3 <= s.len() {
        if s[i] == 0 && s[i + 1] == 0 && s[i + 2] == 1 {
            let sc = if i > 0 && s[i - 1] == 0 { i - 1 } else { i };
            starts.push((sc, i + 3));
            i += 3;
        } else {
            i += 1;
        }
    }
    let mut out = Vec::new();
    for (k, &(_, p)) in starts.iter().enumerate() {
        let end = starts.get(k + 1).map(|&(sc, _)| sc).unwrap_or(s.len());
        if end > p {
            out.push(&s[p..end]);
        }
    }
    out
}

/// One coded picture: its NAL units (length-prefixed, as MP4 stores them) and whether it is a keyframe.
struct Sample {
    data: Vec<u8>,
    key: bool,
}

fn mux(stream: &[u8], w: usize, h: usize, fps: f32) -> Result<Vec<u8>, String> {
    let mut sps: Option<Vec<u8>> = None;
    let mut pps: Option<Vec<u8>> = None;
    let mut samples: Vec<Sample> = Vec::new();
    let mut pending: Vec<u8> = Vec::new(); // SEI etc. waiting for the next picture
    for nal in nal_units(stream) {
        let t = nal[0] & 0x1f;
        match t {
            7 => {
                sps.get_or_insert_with(|| nal.to_vec());
            }
            8 => {
                pps.get_or_insert_with(|| nal.to_vec());
            }
            9 => {} // access unit delimiter: not used in MP4
            1 | 5 => {
                // first_mb_in_slice == 0 (ue(v) "1" bit) starts a new picture
                let new_pic = nal.len() > 1 && nal[1] & 0x80 != 0;
                if new_pic || samples.is_empty() {
                    samples.push(Sample { data: std::mem::take(&mut pending), key: t == 5 });
                } else if !pending.is_empty() {
                    let p = std::mem::take(&mut pending);
                    samples.last_mut().unwrap().data.extend_from_slice(&p);
                }
                let s = samples.last_mut().unwrap();
                s.data.extend_from_slice(&(nal.len() as u32).to_be_bytes());
                s.data.extend_from_slice(nal);
            }
            _ => {
                pending.extend_from_slice(&(nal.len() as u32).to_be_bytes());
                pending.extend_from_slice(nal);
            }
        }
    }
    let (sps, pps) = match (sps, pps) {
        (Some(a), Some(b)) => (a, b),
        _ => return Err("the video encoder gave no stream headers".into()),
    };
    if samples.is_empty() {
        return Err("the video has no frames".into());
    }
    Ok(write_file(&samples, &sps, &pps, w, h, fps))
}

// ---- MP4 boxes ----

fn bx(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(body.len() + 8);
    v.extend_from_slice(&((body.len() + 8) as u32).to_be_bytes());
    v.extend_from_slice(kind);
    v.extend_from_slice(body);
    v
}
fn full(kind: &[u8; 4], version: u8, flags: u32, body: &[u8]) -> Vec<u8> {
    let mut b = Vec::with_capacity(body.len() + 4);
    b.push(version);
    b.extend_from_slice(&flags.to_be_bytes()[1..]);
    b.extend_from_slice(body);
    bx(kind, &b)
}
fn cat(parts: &[&[u8]]) -> Vec<u8> {
    parts.concat()
}
fn u16b(x: u16) -> [u8; 2] {
    x.to_be_bytes()
}
fn u32b(x: u32) -> [u8; 4] {
    x.to_be_bytes()
}
const MATRIX: [u32; 9] = [0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x40000000];

fn write_file(samples: &[Sample], sps: &[u8], pps: &[u8], w: usize, h: usize, fps: f32) -> Vec<u8> {
    // time base: 1/1000 of a frame keeps odd frame rates exact enough
    let (timescale, delta) = {
        let f = (fps * 1000.0).round() as u32;
        (f.max(1), 1000u32)
    };
    let n = samples.len() as u32;
    let duration = n as u64 * delta as u64;

    let ftyp = bx(b"ftyp", &cat(&[b"isom", &u32b(0x200), b"isom", b"iso2", b"avc1", b"mp41"]));
    let mdat_len: usize = samples.iter().map(|s| s.data.len()).sum();
    let big = mdat_len as u64 + 16 > u32::MAX as u64;
    let mdat_header_len = if big { 16 } else { 8 };

    let build_moov = |mdat_start: u64| -> Vec<u8> {
        let mut matrix = Vec::new();
        for m in MATRIX {
            matrix.extend_from_slice(&u32b(m));
        }
        let mvhd = full(
            b"mvhd",
            1,
            0,
            &cat(&[&0u64.to_be_bytes(), &0u64.to_be_bytes(), &u32b(timescale), &duration.to_be_bytes(), &u32b(0x10000), &u16b(0x100), &[0u8; 10], &matrix, &[0u8; 24], &u32b(2)]),
        );
        let tkhd = full(
            b"tkhd",
            1,
            3,
            &cat(&[&0u64.to_be_bytes(), &0u64.to_be_bytes(), &u32b(1), &u32b(0), &duration.to_be_bytes(), &[0u8; 8], &u16b(0), &u16b(0), &u16b(0), &u16b(0), &matrix, &u32b((w as u32) << 16), &u32b((h as u32) << 16)]),
        );
        let mdhd = full(b"mdhd", 1, 0, &cat(&[&0u64.to_be_bytes(), &0u64.to_be_bytes(), &u32b(timescale), &duration.to_be_bytes(), &u16b(0x55c4), &u16b(0)]));
        let hdlr = full(b"hdlr", 0, 0, &cat(&[&u32b(0), b"vide", &[0u8; 12], b"VideoHandler\0"]));
        let vmhd = full(b"vmhd", 0, 1, &[0u8; 8]);
        let dref = full(b"dref", 0, 0, &cat(&[&u32b(1), &full(b"url ", 0, 1, &[])]));
        let dinf = bx(b"dinf", &dref);
        // avcC: profile, compatibility and level come from the SPS
        let avcc = bx(
            b"avcC",
            &cat(&[&[1, sps[1], sps[2], sps[3], 0xff, 0xe1], &u16b(sps.len() as u16), sps, &[1], &u16b(pps.len() as u16), pps]),
        );
        // colour: BT.709, limited range (how the frames were converted)
        let colr = bx(b"colr", &cat(&[b"nclx", &u16b(1), &u16b(1), &u16b(1), &[0u8]]));
        let mut name = [0u8; 32];
        let label = b"SODcomplex H.264";
        name[0] = label.len() as u8;
        name[1..1 + label.len()].copy_from_slice(label);
        let avc1 = bx(
            b"avc1",
            &cat(&[&[0u8; 6], &u16b(1), &[0u8; 16], &u16b(w as u16), &u16b(h as u16), &u32b(0x480000), &u32b(0x480000), &u32b(0), &u16b(1), &name, &u16b(0x18), &u16b(0xffff), &avcc, &colr]),
        );
        let stsd = full(b"stsd", 0, 0, &cat(&[&u32b(1), &avc1]));
        let stts = full(b"stts", 0, 0, &cat(&[&u32b(1), &u32b(n), &u32b(delta)]));
        let keys: Vec<u32> = samples.iter().enumerate().filter(|(_, s)| s.key).map(|(i, _)| i as u32 + 1).collect();
        let mut stss_body = u32b(keys.len() as u32).to_vec();
        for k in &keys {
            stss_body.extend_from_slice(&u32b(*k));
        }
        let stss = full(b"stss", 0, 0, &stss_body);
        // every frame in one chunk
        let stsc = full(b"stsc", 0, 0, &cat(&[&u32b(1), &u32b(1), &u32b(n), &u32b(1)]));
        let mut stsz_body = cat(&[&u32b(0), &u32b(n)]);
        for s in samples {
            stsz_body.extend_from_slice(&u32b(s.data.len() as u32));
        }
        let stsz = full(b"stsz", 0, 0, &stsz_body);
        let stco = if mdat_start > u32::MAX as u64 {
            full(b"co64", 0, 0, &cat(&[&u32b(1), &mdat_start.to_be_bytes()]))
        } else {
            full(b"stco", 0, 0, &cat(&[&u32b(1), &u32b(mdat_start as u32)]))
        };
        let stbl = bx(b"stbl", &cat(&[&stsd, &stts, &stss, &stsc, &stsz, &stco]));
        let minf = bx(b"minf", &cat(&[&vmhd, &dinf, &stbl]));
        let mdia = bx(b"mdia", &cat(&[&mdhd, &hdlr, &minf]));
        let trak = bx(b"trak", &cat(&[&tkhd, &mdia]));
        bx(b"moov", &cat(&[&mvhd, &trak]))
    };
    // moov goes first ("fast start": plays while downloading); its size does not depend on
    // the offset value unless the offset passes 4 GB, so build it twice
    let probe = build_moov(0);
    let mut start = (ftyp.len() + probe.len() + mdat_header_len) as u64;
    let mut moov = build_moov(start);
    if moov.len() != probe.len() {
        start = (ftyp.len() + moov.len() + mdat_header_len) as u64;
        moov = build_moov(start);
    }

    let mut out = Vec::with_capacity(ftyp.len() + moov.len() + mdat_header_len + mdat_len);
    out.extend_from_slice(&ftyp);
    out.extend_from_slice(&moov);
    if big {
        out.extend_from_slice(&u32b(1));
        out.extend_from_slice(b"mdat");
        out.extend_from_slice(&(mdat_len as u64 + 16).to_be_bytes());
    } else {
        out.extend_from_slice(&u32b(mdat_len as u32 + 8));
        out.extend_from_slice(b"mdat");
    }
    for s in samples {
        out.extend_from_slice(&s.data);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A short moving gradient becomes a playable .mp4 (checked with ffprobe when it is installed).
    #[test]
    fn writes_a_playable_mp4() {
        let (w, h) = (200, 118); // not a multiple of 16 on purpose
        let mut m = Mp4Writer::new(w, h, 24.0).unwrap();
        let frames = 30;
        for i in 0..frames {
            let mut img = Img::new(w, h, [0.0, 0.0, 0.0, 1.0]);
            for y in 0..h {
                for x in 0..w {
                    let t = ((x + i * 4) % w) as f32 / w as f32;
                    img.set(x, y, [t, y as f32 / h as f32, 1.0 - t, 1.0]);
                }
            }
            m.push(&img).unwrap();
        }
        let bytes = m.finish().unwrap();
        assert_eq!(&bytes[4..8], b"ftyp");
        assert!(bytes.len() > 1000);
        let dir = std::env::temp_dir().join(format!("sod_mp4_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("t.mp4");
        std::fs::write(&p, &bytes).unwrap();
        if let Ok(o) = std::process::Command::new("ffprobe")
            .args(["-v", "error", "-count_frames", "-select_streams", "v:0", "-show_entries", "stream=codec_name,width,height,nb_read_frames", "-of", "csv=p=0"])
            .arg(&p)
            .output()
        {
            let s = String::from_utf8_lossy(&o.stdout);
            eprintln!("ffprobe: {s} {}", String::from_utf8_lossy(&o.stderr));
            assert!(o.status.success());
            assert_eq!(s.trim(), format!("h264,{w},{h},{frames}"));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod turntable_test {
    use super::*;
    use crate::render3d::{self, Camera, View3D};
    use std::sync::Arc;

    /// A real turntable of a sample terrain (ignored: slower). SOD_MP4_OUT=path keeps the file.
    #[test]
    #[ignore]
    fn renders_a_terrain_turntable() {
        let (g, _) = crate::terrain::sample("kayira", 400, 1);
        let g = Arc::new(g);
        let mut tex = Img::new(g.w, g.h, [0.0; 4]);
        for y in 0..g.h {
            for x in 0..g.w {
                let (u, v) = (x as f32 / g.w as f32, y as f32 / g.h as f32);
                tex.set(x, y, [0.15 + 0.5 * u, 0.35 + 0.2 * v, 0.2 + 0.3 * (1.0 - u), 1.0]);
            }
        }
        let view = View3D { zscale: 15.0, ..View3D::default() };
        let scene = render3d::build_scene(&g, Arc::new(tex), &view, &[], None, None, 700);
        let (w, h, frames) = (1280, 720, 90);
        let mut m = Mp4Writer::new(w, h, 30.0).unwrap();
        let t0 = std::time::Instant::now();
        let mut enc_time = 0.0;
        for i in 0..frames {
            let mut c = Camera::default();
            c.theta += 360.0 * i as f32 / frames as f32;
            let (img, _) = render3d::render_with_depth(&scene, &c, w, h, 1);
            let t = std::time::Instant::now();
            m.push(&img).unwrap();
            enc_time += t.elapsed().as_secs_f64();
        }
        let t = std::time::Instant::now();
        let bytes = m.finish().unwrap();
        enc_time += t.elapsed().as_secs_f64();
        eprintln!("{frames} frames {w}x{h}: {:.1} s total, {:.1} s encoding, {} KB", t0.elapsed().as_secs_f64(), enc_time, bytes.len() / 1024);
        if let Ok(p) = std::env::var("SOD_MP4_OUT") {
            std::fs::write(p, &bytes).unwrap();
        }
    }
}
