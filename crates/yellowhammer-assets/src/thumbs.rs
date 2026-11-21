//! Thumbnails for the asset explorer: materials, models and brush shapes.

use crate::material::{fit, load_material_with_texture, LoadedMaterial};
use crate::model::load_model;
use crate::raster::{render, Batch, View};
use crate::GameFs;
use image::{imageops, Rgba, RgbaImage};
use yellowhammer_core::document::FaceMaterials;
use yellowhammer_core::shapes::Polyhedron;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// Game files plus a cache of decoded materials, shared by worker threads.
pub struct Assets {
    pub fs: GameFs,
    materials: Mutex<HashMap<String, Option<Arc<LoadedMaterial>>>>,
}

/// Texture size used for thumbnails (small, fast to decode and sample).
const THUMB_TEX: u32 = 256;

impl Assets {
    pub fn new(fs: GameFs) -> Assets {
        Assets {
            fs,
            materials: Mutex::new(HashMap::new()),
        }
    }

    /// Material with a small texture, cached.
    pub fn material(&self, name: &str) -> Option<Arc<LoadedMaterial>> {
        let key = name.to_lowercase();
        if let Some(m) = self.materials.lock().unwrap().get(&key) {
            return m.clone();
        }
        let m = load_material_with_texture(&self.fs, &key, THUMB_TEX).map(Arc::new);
        self.materials.lock().unwrap().insert(key, m.clone());
        m
    }

    pub fn clear(&self) {
        self.materials.lock().unwrap().clear();
    }
}

/// The material's texture, letterboxed into a square.
pub fn material_thumbnail(a: &Assets, name: &str, size: u32) -> Option<RgbaImage> {
    let m = a.material(name)?;
    let tex = m.texture.as_ref()?;
    let img = fit(tex.clone(), size);
    let img = if img.width() < size && img.height() < size {
        // small textures: scale up crisply
        let s = size as f32 / img.width().max(img.height()) as f32;
        imageops::resize(
            &img,
            (img.width() as f32 * s) as u32,
            (img.height() as f32 * s) as u32,
            imageops::FilterType::Nearest,
        )
    } else {
        img
    };
    let mut out = RgbaImage::from_pixel(size, size, Rgba([0, 0, 0, 0]));
    let (x, y) = ((size - img.width()) / 2, (size - img.height()) / 2);
    imageops::overlay(&mut out, &img, x as i64, y as i64);
    Some(out)
}

pub fn model_thumbnail(a: &Assets, path: &str, size: u32) -> Option<RgbaImage> {
    let model = load_model(&a.fs, path)?;
    let mats: Vec<Option<Arc<LoadedMaterial>>> = model.parts.iter().map(|p| a.material(&p.material)).collect();
    let batches: Vec<Batch> = model
        .parts
        .iter()
        .zip(&mats)
        .filter(|(_, m)| !m.as_ref().map(|m| m.info.invisible).unwrap_or(false))
        .map(|(p, m)| Batch {
            positions: &p.positions,
            normals: &p.normals,
            uvs: &p.uvs,
            texture: m.as_ref().and_then(|m| m.texture.as_ref()),
            tint: if m.as_ref().and_then(|m| m.texture.as_ref()).is_some() {
                [255; 4]
            } else {
                [190, 140, 200, 255]
            },
            alpha_cutout: m.as_ref().map(|m| m.info.alpha_test || m.info.translucent).unwrap_or(false),
        })
        .collect();
    Some(render(&batches, size, View::ThreeQuarter))
}

/// Triangulated faces of brush solids, grouped by material, with world-aligned
/// texture coordinates (the same ones the exported VMF uses).
pub struct ShapeMesh {
    pub material: String,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
}

/// `tex_size` gives each material's full texture size in pixels.
pub fn shape_meshes(solids: &[Polyhedron], mats: &FaceMaterials, mut tex_size: impl FnMut(&str) -> (u32, u32)) -> Vec<ShapeMesh> {
    let mut out: Vec<ShapeMesh> = Vec::new();
    for p in solids {
        for f in &p.faces {
            let m = mats.for_role(f.role).to_lowercase();
            let (tw, th) = tex_size(&m);
            let n = p.face_normal(f);
            let pts = p.face_points(f);
            let i = out.iter().position(|s| s.material == m).unwrap_or_else(|| {
                out.push(ShapeMesh {
                    material: m.clone(),
                    positions: vec![],
                    normals: vec![],
                    uvs: vec![],
                });
                out.len() - 1
            });
            let s = &mut out[i];
            for k in 1..pts.len() - 1 {
                for v in [pts[0], pts[k], pts[k + 1]] {
                    let (u, w) = yellowhammer_core::export::face_uv(v, n, tw as f64, th as f64);
                    s.positions.push([v.x as f32, v.y as f32, v.z as f32]);
                    s.normals.push([n.x as f32, n.y as f32, n.z as f32]);
                    s.uvs.push([u as f32, w as f32]);
                }
            }
        }
    }
    out
}

pub fn shape_thumbnail(a: &Assets, solids: &[Polyhedron], mats: &FaceMaterials, size: u32) -> RgbaImage {
    let meshes = shape_meshes(solids, mats, |m| a.material(m).map(|l| l.texture_size).unwrap_or((128, 128)));
    let loaded: Vec<Option<Arc<LoadedMaterial>>> = meshes.iter().map(|m| a.material(&m.material)).collect();
    let batches: Vec<Batch> = meshes
        .iter()
        .zip(&loaded)
        .map(|(s, m)| Batch {
            positions: &s.positions,
            normals: &s.normals,
            uvs: &s.uvs,
            texture: m.as_ref().and_then(|m| m.texture.as_ref()),
            tint: if m.as_ref().and_then(|m| m.texture.as_ref()).is_some() {
                [255; 4]
            } else {
                [150, 150, 155, 255]
            },
            alpha_cutout: false,
        })
        .collect();
    render(&batches, size, View::ThreeQuarter)
}

/// Untextured, single-colour thumbnail (spawn markers, lights...).
pub fn solid_color_thumbnail(solids: &[Polyhedron], color: [u8; 4], size: u32) -> RgbaImage {
    let meshes = shape_meshes(solids, &FaceMaterials::all("x"), |_| (128, 128));
    let batches: Vec<Batch> = meshes
        .iter()
        .map(|s| Batch {
            positions: &s.positions,
            normals: &s.normals,
            uvs: &s.uvs,
            texture: None,
            tint: color,
            alpha_cutout: false,
        })
        .collect();
    render(&batches, size, View::ThreeQuarter)
}

/// PNG cache of rendered thumbnails so reopening the explorer is instant.
pub struct ThumbDisk {
    dir: PathBuf,
}

impl ThumbDisk {
    pub fn new(dir: PathBuf) -> ThumbDisk {
        let _ = std::fs::create_dir_all(&dir);
        ThumbDisk { dir }
    }
    fn file(&self, key: &str) -> PathBuf {
        let h = key
            .bytes()
            .fold(0xcbf29ce484222325u64, |a, b| (a ^ b as u64).wrapping_mul(0x100000001b3));
        self.dir.join(format!("{h:016x}.png"))
    }
    pub fn get(&self, key: &str) -> Option<RgbaImage> {
        image::open(self.file(key)).ok().map(|i| i.to_rgba8())
    }
    pub fn put(&self, key: &str, img: &RgbaImage) {
        let _ = img.save(self.file(key));
    }
    pub fn clear(&self) {
        if let Ok(rd) = std::fs::read_dir(&self.dir) {
            for e in rd.flatten() {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}
