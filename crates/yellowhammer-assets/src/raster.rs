//! Tiny software rasterizer for asset thumbnails. Draws textured triangles
//! with a depth buffer and simple sun + ambient shading, from a fixed
//! three-quarter view, onto a transparent background. Runs on worker threads,
//! needs no GPU, and gives the same picture on every machine.

use image::{Rgba, RgbaImage};

/// A batch of triangles sharing one texture. Coordinates are Source space (Z up).
pub struct Batch<'a> {
    pub positions: &'a [[f32; 3]],
    pub normals: &'a [[f32; 3]],
    pub uvs: &'a [[f32; 2]],
    pub texture: Option<&'a RgbaImage>,
    /// Used when there is no texture, and multiplied with it otherwise.
    pub tint: [u8; 4],
    /// Discard texels with alpha below 50% (foliage, fences, decals).
    pub alpha_cutout: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum View {
    /// From +X/-Y and above, which shows a good face of most props whichever
    /// way the artist exported them; also used for shapes.
    ThreeQuarter,
    /// Straight at the front (+X), slightly from above.
    Front,
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn norm(a: [f32; 3]) -> [f32; 3] {
    let l = dot(a, a).sqrt();
    if l > 0.0 {
        [a[0] / l, a[1] / l, a[2] / l]
    } else {
        a
    }
}

fn sample(tex: &RgbaImage, u: f32, v: f32) -> [f32; 4] {
    let (w, h) = tex.dimensions();
    let x = ((u - u.floor()) * w as f32) as u32 % w;
    let y = ((v - v.floor()) * h as f32) as u32 % h;
    let p = tex.get_pixel(x, y).0;
    [p[0] as f32, p[1] as f32, p[2] as f32, p[3] as f32]
}

/// Render the batches into a `size` x `size` transparent image.
pub fn render(batches: &[Batch], size: u32, view: View) -> RgbaImage {
    const SS: u32 = 2; // supersampling factor
    let n = size * SS;
    let (mut min, mut max) = ([f32::MAX; 3], [f32::MIN; 3]);
    for b in batches {
        for p in b.positions {
            for c in 0..3 {
                min[c] = min[c].min(p[c]);
                max[c] = max[c].max(p[c]);
            }
        }
    }
    if min[0] > max[0] {
        return RgbaImage::new(size, size);
    }
    let center = [(min[0] + max[0]) / 2.0, (min[1] + max[1]) / 2.0, (min[2] + max[2]) / 2.0];
    let to_cam = norm(match view {
        View::ThreeQuarter => [0.7, -0.85, 0.55],
        View::Front => [1.0, 0.0, 0.25],
    });
    let fwd = [-to_cam[0], -to_cam[1], -to_cam[2]];
    let right = norm(cross(fwd, [0.0, 0.0, 1.0]));
    let up = cross(right, fwd);
    let light = norm([0.45, 0.25, 1.0]);

    // fit the bounding box corners on screen
    let (mut sx0, mut sx1, mut sy0, mut sy1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
    for i in 0..8 {
        let c = [
            if i & 1 == 0 { min[0] } else { max[0] },
            if i & 2 == 0 { min[1] } else { max[1] },
            if i & 4 == 0 { min[2] } else { max[2] },
        ];
        let d = sub(c, center);
        let (x, y) = (dot(d, right), dot(d, up));
        sx0 = sx0.min(x);
        sx1 = sx1.max(x);
        sy0 = sy0.min(y);
        sy1 = sy1.max(y);
    }
    let extent = (sx1 - sx0).max(sy1 - sy0).max(1e-3);
    let scale = n as f32 * 0.88 / extent;
    let (mx, my) = ((sx0 + sx1) / 2.0, (sy0 + sy1) / 2.0);
    let project = |p: [f32; 3]| -> [f32; 3] {
        let d = sub(p, center);
        [
            n as f32 / 2.0 + (dot(d, right) - mx) * scale,
            n as f32 / 2.0 - (dot(d, up) - my) * scale,
            dot(d, to_cam),
        ]
    };

    let mut color = vec![[0f32; 4]; (n * n) as usize];
    let mut depth = vec![f32::MIN; (n * n) as usize];

    for b in batches {
        let tris = b.positions.len() / 3;
        for t in 0..tris {
            let i = t * 3;
            let s = [project(b.positions[i]), project(b.positions[i + 1]), project(b.positions[i + 2])];
            let area = (s[1][0] - s[0][0]) * (s[2][1] - s[0][1]) - (s[2][0] - s[0][0]) * (s[1][1] - s[0][1]);
            if area.abs() < 1e-6 {
                continue;
            }
            let x0 = s.iter().map(|p| p[0]).fold(f32::MAX, f32::min).floor().max(0.0) as u32;
            let x1 = s.iter().map(|p| p[0]).fold(f32::MIN, f32::max).ceil().min(n as f32 - 1.0) as i64;
            let y0 = s.iter().map(|p| p[1]).fold(f32::MAX, f32::min).floor().max(0.0) as u32;
            let y1 = s.iter().map(|p| p[1]).fold(f32::MIN, f32::max).ceil().min(n as f32 - 1.0) as i64;
            if x1 < 0 || y1 < 0 {
                continue;
            }
            let fallback_n = norm(cross(
                sub(b.positions[i + 1], b.positions[i]),
                sub(b.positions[i + 2], b.positions[i]),
            ));
            for y in y0..=y1 as u32 {
                for x in x0..=x1 as u32 {
                    let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                    let w0 = ((s[1][0] - px) * (s[2][1] - py) - (s[2][0] - px) * (s[1][1] - py)) / area;
                    let w1 = ((s[2][0] - px) * (s[0][1] - py) - (s[0][0] - px) * (s[2][1] - py)) / area;
                    let w2 = 1.0 - w0 - w1;
                    if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                        continue;
                    }
                    let z = w0 * s[0][2] + w1 * s[1][2] + w2 * s[2][2];
                    let idx = (y * n + x) as usize;
                    if z <= depth[idx] {
                        continue;
                    }
                    let mut c = [b.tint[0] as f32, b.tint[1] as f32, b.tint[2] as f32, b.tint[3] as f32];
                    if let (Some(tex), true) = (b.texture, b.uvs.len() > i + 2) {
                        let u = w0 * b.uvs[i][0] + w1 * b.uvs[i + 1][0] + w2 * b.uvs[i + 2][0];
                        let v = w0 * b.uvs[i][1] + w1 * b.uvs[i + 1][1] + w2 * b.uvs[i + 2][1];
                        let tc = sample(tex, u, v);
                        if b.alpha_cutout && tc[3] < 128.0 {
                            continue;
                        }
                        for k in 0..3 {
                            c[k] = c[k] * tc[k] / 255.0;
                        }
                    }
                    let nrm = if b.normals.len() > i + 2 {
                        norm([
                            w0 * b.normals[i][0] + w1 * b.normals[i + 1][0] + w2 * b.normals[i + 2][0],
                            w0 * b.normals[i][1] + w1 * b.normals[i + 1][1] + w2 * b.normals[i + 2][1],
                            w0 * b.normals[i][2] + w1 * b.normals[i + 1][2] + w2 * b.normals[i + 2][2],
                        ])
                    } else {
                        fallback_n
                    };
                    // double-sided lighting so thin geometry (leaves, signs) isn't black
                    let nrm = if dot(nrm, to_cam) < 0.0 { [-nrm[0], -nrm[1], -nrm[2]] } else { nrm };
                    let shade = 0.5 + 0.6 * dot(nrm, light).max(0.0);
                    depth[idx] = z;
                    color[idx] = [
                        (c[0] * shade).min(255.0),
                        (c[1] * shade).min(255.0),
                        (c[2] * shade).min(255.0),
                        255.0,
                    ];
                }
            }
        }
    }

    // downsample with alpha-weighted averaging
    let mut out = RgbaImage::new(size, size);
    for y in 0..size {
        for x in 0..size {
            let mut acc = [0f32; 4];
            for dy in 0..SS {
                for dx in 0..SS {
                    let c = color[((y * SS + dy) * n + x * SS + dx) as usize];
                    let a = c[3] / 255.0;
                    acc[0] += c[0] * a;
                    acc[1] += c[1] * a;
                    acc[2] += c[2] * a;
                    acc[3] += c[3];
                }
            }
            let cover = acc[3] / 255.0;
            let px = if cover > 0.0 {
                [
                    (acc[0] / cover) as u8,
                    (acc[1] / cover) as u8,
                    (acc[2] / cover) as u8,
                    (acc[3] / (SS * SS) as f32) as u8,
                ]
            } else {
                [0, 0, 0, 0]
            };
            out.put_pixel(x, y, Rgba(px));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_a_triangle_in_the_middle() {
        let pos = [[0.0, -50.0, 0.0], [0.0, 50.0, 0.0], [0.0, 0.0, 80.0]];
        let nrm = [[1.0, 0.0, 0.0]; 3];
        let img = render(
            &[Batch {
                positions: &pos,
                normals: &nrm,
                uvs: &[],
                texture: None,
                tint: [200, 50, 50, 255],
                alpha_cutout: false,
            }],
            64,
            View::Front,
        );
        assert_eq!(img.get_pixel(32, 32).0[3], 255, "centre is covered");
        assert_eq!(img.get_pixel(1, 1).0[3], 0, "corner is transparent");
        assert!(img.get_pixel(32, 32).0[0] > img.get_pixel(32, 32).0[1]);
    }
}
