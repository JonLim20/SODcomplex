//! A small MP4 (ISO base media file) writer for one H.264 video track: the web app's turntable
//! films, whose frames the browser's own encoder compresses (web.rs). The Windows program makes
//! its MP4s with R's av package and doesn't use this.
//!
//! Layout: ftyp, mdat (every frame in order, as length-prefixed NAL units), moov (the track's
//! description and sample tables: one chunk, constant frame duration, key frames listed).

#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

fn boxed(kind: &[u8; 4], content: &[u8]) -> Vec<u8> {
    let mut b = Vec::with_capacity(content.len() + 8);
    b.extend_from_slice(&((content.len() + 8) as u32).to_be_bytes());
    b.extend_from_slice(kind);
    b.extend_from_slice(content);
    b
}

fn full(kind: &[u8; 4], version: u8, flags: u32, content: &[u8]) -> Vec<u8> {
    let mut c = Vec::with_capacity(content.len() + 4);
    c.push(version);
    c.extend_from_slice(&flags.to_be_bytes()[1..]);
    c.extend_from_slice(content);
    boxed(kind, &c)
}

fn be32(v: &mut Vec<u8>, x: u32) {
    v.extend_from_slice(&x.to_be_bytes());
}

fn be16(v: &mut Vec<u8>, x: u16) {
    v.extend_from_slice(&x.to_be_bytes());
}

const MATRIX: [u32; 9] = [0x0001_0000, 0, 0, 0, 0x0001_0000, 0, 0, 0, 0x4000_0000];

/// An MP4 file of `w` x `h` H.264 video at `fps`. `avcc`: the encoder's stream description
/// (an AVCDecoderConfigurationRecord), `samples`: each frame's bytes (length-prefixed NAL units)
/// and whether it is a key frame.
pub fn mux_avc(w: u32, h: u32, fps: f32, avcc: &[u8], samples: &[(&[u8], bool)]) -> Result<Vec<u8>, String> {
    if samples.is_empty() {
        return Err("no frames to save".into());
    }
    if avcc.len() < 7 || avcc[0] != 1 {
        return Err("the video encoder's stream description isn't H.264".into());
    }
    let n = samples.len() as u32;
    let timescale = 90_000u32;
    let dur = ((timescale as f32 / fps.max(0.1)).round() as u32).max(1);
    let media_dur = dur as u64 * n as u64;
    let movie_dur = (media_dur * 1000 / timescale as u64) as u32;

    let mut ftyp = Vec::new();
    ftyp.extend_from_slice(b"isom");
    be32(&mut ftyp, 512);
    for b in [b"isom", b"iso2", b"avc1", b"mp41"] {
        ftyp.extend_from_slice(b);
    }
    let ftyp = boxed(b"ftyp", &ftyp);
    let data_len: usize = samples.iter().map(|s| s.0.len()).sum();
    let data_start = ftyp.len() as u32 + 8;

    // the track's sample description: avc1 with its avcC
    let mut avc1 = vec![0u8; 6];
    be16(&mut avc1, 1); // data reference index
    avc1.extend_from_slice(&[0u8; 16]);
    be16(&mut avc1, w as u16);
    be16(&mut avc1, h as u16);
    be32(&mut avc1, 0x0048_0000);
    be32(&mut avc1, 0x0048_0000);
    be32(&mut avc1, 0);
    be16(&mut avc1, 1); // frames per sample
    let mut name = [0u8; 32];
    let label = b"SODcomplex";
    name[0] = label.len() as u8;
    name[1..=label.len()].copy_from_slice(label);
    avc1.extend_from_slice(&name);
    be16(&mut avc1, 0x0018);
    be16(&mut avc1, 0xFFFF);
    avc1.extend_from_slice(&boxed(b"avcC", avcc));
    let mut stsd = Vec::new();
    be32(&mut stsd, 1);
    stsd.extend_from_slice(&boxed(b"avc1", &avc1));
    let stsd = full(b"stsd", 0, 0, &stsd);

    let mut stts = Vec::new();
    be32(&mut stts, 1);
    be32(&mut stts, n);
    be32(&mut stts, dur);
    let stts = full(b"stts", 0, 0, &stts);
    let keys: Vec<u32> = samples.iter().enumerate().filter(|(_, s)| s.1).map(|(i, _)| i as u32 + 1).collect();
    let mut stss = Vec::new();
    be32(&mut stss, keys.len() as u32);
    for k in &keys {
        be32(&mut stss, *k);
    }
    let stss = full(b"stss", 0, 0, &stss);
    let mut stsc = Vec::new();
    be32(&mut stsc, 1);
    be32(&mut stsc, 1);
    be32(&mut stsc, n);
    be32(&mut stsc, 1);
    let stsc = full(b"stsc", 0, 0, &stsc);
    let mut stsz = Vec::new();
    be32(&mut stsz, 0);
    be32(&mut stsz, n);
    for s in samples {
        be32(&mut stsz, s.0.len() as u32);
    }
    let stsz = full(b"stsz", 0, 0, &stsz);
    let mut stco = Vec::new();
    be32(&mut stco, 1);
    be32(&mut stco, data_start);
    let stco = full(b"stco", 0, 0, &stco);
    let stbl = boxed(b"stbl", &[stsd, stts, stss, stsc, stsz, stco].concat());

    let vmhd = full(b"vmhd", 0, 1, &[0u8; 8]);
    let mut dref = Vec::new();
    be32(&mut dref, 1);
    dref.extend_from_slice(&full(b"url ", 0, 1, &[]));
    let dinf = boxed(b"dinf", &full(b"dref", 0, 0, &dref));
    let minf = boxed(b"minf", &[vmhd, dinf, stbl].concat());

    let mut mdhd = Vec::new();
    be32(&mut mdhd, 0);
    be32(&mut mdhd, 0);
    be32(&mut mdhd, timescale);
    be32(&mut mdhd, media_dur.min(u32::MAX as u64) as u32);
    be16(&mut mdhd, 0x55C4); // "und"
    be16(&mut mdhd, 0);
    let mdhd = full(b"mdhd", 0, 0, &mdhd);
    let mut hdlr = Vec::new();
    be32(&mut hdlr, 0);
    hdlr.extend_from_slice(b"vide");
    hdlr.extend_from_slice(&[0u8; 12]);
    hdlr.extend_from_slice(b"VideoHandler\0");
    let hdlr = full(b"hdlr", 0, 0, &hdlr);
    let mdia = boxed(b"mdia", &[mdhd, hdlr, minf].concat());

    let mut tkhd = Vec::new();
    be32(&mut tkhd, 0);
    be32(&mut tkhd, 0);
    be32(&mut tkhd, 1); // track id
    be32(&mut tkhd, 0);
    be32(&mut tkhd, movie_dur);
    tkhd.extend_from_slice(&[0u8; 8]);
    be16(&mut tkhd, 0); // layer
    be16(&mut tkhd, 0); // alternate group
    be16(&mut tkhd, 0); // volume
    be16(&mut tkhd, 0);
    for m in MATRIX {
        be32(&mut tkhd, m);
    }
    be32(&mut tkhd, w << 16);
    be32(&mut tkhd, h << 16);
    let tkhd = full(b"tkhd", 0, 3, &tkhd);
    let trak = boxed(b"trak", &[tkhd, mdia].concat());

    let mut mvhd = Vec::new();
    be32(&mut mvhd, 0);
    be32(&mut mvhd, 0);
    be32(&mut mvhd, 1000);
    be32(&mut mvhd, movie_dur);
    be32(&mut mvhd, 0x0001_0000); // rate 1.0
    be16(&mut mvhd, 0x0100); // volume 1.0
    mvhd.extend_from_slice(&[0u8; 10]);
    for m in MATRIX {
        be32(&mut mvhd, m);
    }
    mvhd.extend_from_slice(&[0u8; 24]);
    be32(&mut mvhd, 2); // next track id
    let mvhd = full(b"mvhd", 0, 0, &mvhd);
    let moov = boxed(b"moov", &[mvhd, trak].concat());

    let mut out = Vec::with_capacity(ftyp.len() + 8 + data_len + moov.len());
    out.extend_from_slice(&ftyp);
    out.extend_from_slice(&((data_len + 8) as u32).to_be_bytes());
    out.extend_from_slice(b"mdat");
    for s in samples {
        out.extend_from_slice(s.0);
    }
    out.extend_from_slice(&moov);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The boxes at one level: (kind, start of content, end).
    fn boxes(b: &[u8], from: usize, to: usize) -> Vec<(String, usize, usize)> {
        let mut out = Vec::new();
        let mut i = from;
        while i + 8 <= to {
            let size = u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]) as usize;
            out.push((String::from_utf8_lossy(&b[i + 4..i + 8]).to_string(), i + 8, i + size));
            assert!(size >= 8 && i + size <= to);
            i += size;
        }
        out
    }

    #[test]
    fn writes_a_well_formed_mp4() {
        let avcc = [1u8, 0x64, 0, 0x28, 0xFF, 0xE1, 0, 4, 0x67, 0x64, 0, 0x28, 1, 0, 4, 0x68, 0xEE, 0x3C, 0x80];
        let f1 = [0u8, 0, 0, 3, 0x65, 1, 2];
        let f2 = [0u8, 0, 0, 2, 0x41, 9];
        let mp4 = mux_avc(640, 360, 30.0, &avcc, &[(&f1, true), (&f2, false), (&f2, false)]).unwrap();
        let top = boxes(&mp4, 0, mp4.len());
        let kinds: Vec<&str> = top.iter().map(|b| b.0.as_str()).collect();
        assert_eq!(kinds, ["ftyp", "mdat", "moov"]);
        // the chunk offset points at the first frame in mdat
        let mdat = &top[1];
        assert_eq!(&mp4[mdat.1..mdat.1 + 7], &f1);
        let pos = mp4.windows(4).position(|w| w == b"stco").unwrap();
        let off = u32::from_be_bytes([mp4[pos + 12], mp4[pos + 13], mp4[pos + 14], mp4[pos + 15]]) as usize;
        assert_eq!(off, mdat.1);
        // every box inside moov nests cleanly, and the sizes table lists the three frames
        let moov = &top[2];
        assert!(boxes(&mp4, moov.1, moov.2).iter().map(|b| b.0.clone()).eq(["mvhd", "trak"].iter().map(|s| s.to_string())));
        let p = mp4.windows(4).position(|w| w == b"stsz").unwrap();
        assert_eq!(u32::from_be_bytes([mp4[p + 12], mp4[p + 13], mp4[p + 14], mp4[p + 15]]), 3);
        assert!(mp4.windows(4).any(|w| w == b"avcC"));
    }
}
