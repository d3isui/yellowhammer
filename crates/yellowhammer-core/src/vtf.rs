//! Turning ordinary images into Source textures, so users can bring their own
//! textures without VTFEdit: RGBA pixels -> `.vtf` (v7.2, BGRA8888, full mip
//! chain) plus a matching `.vmt`.
//!
//! Uncompressed textures are bigger than DXT ones but need no extra libraries
//! and look exactly like the source image. DXT compression is a later
//! optimisation.

/// Source needs power-of-two textures. Rounds each side to the nearest power
/// of two (max 4096) and resamples with a box/nearest filter.
pub fn to_power_of_two(w: u32, h: u32, rgba: &[u8]) -> (u32, u32, Vec<u8>) {
    let p2 = |v: u32| {
        let up = v.next_power_of_two().min(4096);
        let down = (up / 2).max(1);
        if v - down < up - v {
            down
        } else {
            up
        }
    };
    let (nw, nh) = (p2(w.max(1)), p2(h.max(1)));
    if (nw, nh) == (w, h) {
        return (w, h, rgba.to_vec());
    }
    let mut out = vec![0u8; (nw * nh * 4) as usize];
    for y in 0..nh {
        for x in 0..nw {
            let sx = ((x as u64 * w as u64) / nw as u64) as u32;
            let sy = ((y as u64 * h as u64) / nh as u64) as u32;
            let si = ((sy * w + sx) * 4) as usize;
            let di = ((y * nw + x) * 4) as usize;
            out[di..di + 4].copy_from_slice(&rgba[si..si + 4]);
        }
    }
    (nw, nh, out)
}

fn downsample(w: u32, h: u32, rgba: &[u8]) -> (u32, u32, Vec<u8>) {
    let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
    let mut out = vec![0u8; (nw * nh * 4) as usize];
    for y in 0..nh {
        for x in 0..nw {
            let mut acc = [0u32; 4];
            let mut n = 0;
            for dy in 0..2 {
                for dx in 0..2 {
                    let (sx, sy) = ((x * 2 + dx).min(w - 1), (y * 2 + dy).min(h - 1));
                    let i = ((sy * w + sx) * 4) as usize;
                    for c in 0..4 {
                        acc[c] += rgba[i + c] as u32;
                    }
                    n += 1;
                }
            }
            let di = ((y * nw + x) * 4) as usize;
            for c in 0..4 {
                out[di + c] = (acc[c] / n) as u8;
            }
        }
    }
    (nw, nh, out)
}

const IMAGE_FORMAT_BGRA8888: u32 = 12;
const TEXTUREFLAGS_EIGHTBITALPHA: u32 = 0x2000;

/// Encode power-of-two RGBA8 pixels as a VTF 7.2 file.
pub fn encode_vtf(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
    assert!(w.is_power_of_two() && h.is_power_of_two(), "VTF sides must be powers of two");
    assert_eq!(rgba.len(), (w * h * 4) as usize);
    let has_alpha = rgba.chunks(4).any(|p| p[3] != 255);

    // mip chain, largest first
    let mut mips = vec![(w, h, rgba.to_vec())];
    while mips.last().map(|m| m.0 > 1 || m.1 > 1).unwrap() {
        let (mw, mh, d) = mips.last().unwrap();
        mips.push(downsample(*mw, *mh, d));
    }

    // average colour -> reflectivity (linear-ish)
    let mut refl = [0f32; 3];
    let small = &mips.last().unwrap().2;
    for c in 0..3 {
        refl[c] = (small[c] as f32 / 255.0).powf(2.2);
    }

    let mut out = Vec::with_capacity(80 + rgba.len() * 2);
    out.extend_from_slice(b"VTF\0");
    out.extend_from_slice(&7u32.to_le_bytes());
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&80u32.to_le_bytes()); // header size
    out.extend_from_slice(&(w as u16).to_le_bytes());
    out.extend_from_slice(&(h as u16).to_le_bytes());
    out.extend_from_slice(&(if has_alpha { TEXTUREFLAGS_EIGHTBITALPHA } else { 0 }).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // frames
    out.extend_from_slice(&0u16.to_le_bytes()); // first frame
    out.extend_from_slice(&[0u8; 4]); // padding0
    for r in refl {
        out.extend_from_slice(&r.to_le_bytes());
    }
    out.extend_from_slice(&[0u8; 4]); // padding1
    out.extend_from_slice(&1f32.to_le_bytes()); // bumpmap scale
    out.extend_from_slice(&IMAGE_FORMAT_BGRA8888.to_le_bytes());
    out.push(mips.len() as u8);
    out.extend_from_slice(&u32::MAX.to_le_bytes()); // low-res format: none
    out.push(0); // low-res width
    out.push(0); // low-res height
    out.extend_from_slice(&1u16.to_le_bytes()); // depth
    out.resize(80, 0);

    // high-res data: smallest mip first
    for (_, _, data) in mips.iter().rev() {
        for p in data.chunks(4) {
            out.extend_from_slice(&[p[2], p[1], p[0], p[3]]);
        }
    }
    out
}

/// A plain world-brush material pointing at `texture` (path under
/// `materials/`, no extension).
pub fn brush_vmt(texture: &str, translucent: bool) -> String {
    let mut s = format!("\"LightmappedGeneric\"\n{{\n\t\"$basetexture\" \"{texture}\"\n\t\"$surfaceprop\" \"concrete\"\n");
    if translucent {
        s.push_str("\t\"$translucent\" \"1\"\n");
    }
    s.push_str("}\n");
    s
}

/// Read back the basics of a VTF header: (width, height, mip count, format).
pub fn read_header(data: &[u8]) -> Option<(u16, u16, u8, u32)> {
    if data.len() < 64 || &data[0..4] != b"VTF\0" {
        return None;
    }
    let w = u16::from_le_bytes([data[16], data[17]]);
    let h = u16::from_le_bytes([data[18], data[19]]);
    let fmt = u32::from_le_bytes([data[52], data[53], data[54], data[55]]);
    Some((w, h, data[56], fmt))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_full_mip_chain() {
        let (w, h) = (8u32, 4u32);
        let px: Vec<u8> = (0..w * h).flat_map(|i| [i as u8, 0, 255, 255]).collect();
        let vtf = encode_vtf(w, h, &px);
        let (rw, rh, mips, fmt) = read_header(&vtf).unwrap();
        assert_eq!((rw, rh, mips, fmt), (8, 4, 4, IMAGE_FORMAT_BGRA8888));
        // 8x4 + 4x2 + 2x1 + 1x1 pixels
        assert_eq!(vtf.len(), 80 + (32 + 8 + 2 + 1) * 4);
        // last (largest) mip's first pixel is BGRA of (0,0,255,255)
        let start = 80 + (8 + 2 + 1) * 4;
        assert_eq!(&vtf[start..start + 4], &[255, 0, 0, 255]);
    }

    #[test]
    fn resizes_to_power_of_two() {
        let px = vec![255u8; 100 * 60 * 4];
        let (w, h, d) = to_power_of_two(100, 60, &px);
        assert_eq!((w, h), (128, 64));
        assert_eq!(d.len(), (128 * 64 * 4) as usize);
    }
}
