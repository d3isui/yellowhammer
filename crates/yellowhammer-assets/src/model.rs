//! Studio models (`.mdl` + `.vvd` + `.dx90.vtx`) -> plain triangle lists.

use crate::fs::GameFs;
use vmdl::{Mdl, Vtx, Vvd};

/// One material's worth of triangles, in Source model space (Z up).
#[derive(Debug, Clone, Default)]
pub struct SubMesh {
    /// Material name relative to `materials/`, no extension.
    pub material: String,
    /// Non-indexed triangle list: every 3 vertices are a triangle,
    /// counter-clockwise when seen from the front.
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
}

#[derive(Debug, Clone, Default)]
pub struct ModelData {
    pub path: String,
    pub parts: Vec<SubMesh>,
    pub min: [f32; 3],
    pub max: [f32; 3],
}

impl ModelData {
    pub fn triangle_count(&self) -> usize {
        self.parts.iter().map(|p| p.positions.len() / 3).sum()
    }
}

/// Resolve a model texture name against the model's `$cdmaterials` folders.
fn resolve_material(fs: &GameFs, dirs: &[String], name: &str) -> String {
    let clean = |s: &str| yellowhammer_core::vpk::normalize(s).trim_matches('/').to_string();
    let name = clean(name);
    for d in dirs {
        let d = clean(d);
        let candidate = if d.is_empty() { name.clone() } else { format!("{d}/{name}") };
        if fs.exists(&crate::fs::material_path(&candidate)) {
            return candidate;
        }
    }
    // some models store the full path in the texture name itself
    if fs.exists(&crate::fs::material_path(&name)) {
        return name;
    }
    match dirs.first() {
        Some(d) if !clean(d).is_empty() => format!("{}/{name}", clean(d)),
        _ => name,
    }
}

pub fn load_model(fs: &GameFs, path: &str) -> Option<ModelData> {
    let path = yellowhammer_core::vpk::normalize(path);
    let base = path.strip_suffix(".mdl").unwrap_or(&path).to_string();
    let mdl = Mdl::read(&fs.read(&format!("{base}.mdl"))?).ok()?;
    let vtx = Vtx::read(&fs.read(&format!("{base}.dx90.vtx"))?).ok()?;
    let vvd = Vvd::read(&fs.read(&format!("{base}.vvd"))?).ok()?;

    // Only the default (first) choice of every body group.
    let mut include = Vec::new();
    for part in &mdl.body_parts {
        for (mi, m) in part.models.iter().enumerate() {
            for _ in &m.meshes {
                include.push(mi == 0);
            }
        }
    }
    let dirs = mdl.texture_paths.clone();
    let model = vmdl::Model::from_parts(mdl, vtx, vvd);
    let skin = model.skin_tables().next();

    let mut parts: Vec<SubMesh> = Vec::new();
    let (mut min, mut max) = ([f32::MAX; 3], [f32::MIN; 3]);
    for (i, mesh) in model.meshes().enumerate() {
        if !include.get(i).copied().unwrap_or(true) {
            continue;
        }
        let tex = skin.as_ref().and_then(|s| s.texture(mesh.material_index())).unwrap_or("");
        let material = resolve_material(fs, &dirs, tex);
        let idx = parts.iter().position(|p| p.material == material).unwrap_or_else(|| {
            parts.push(SubMesh {
                material: material.clone(),
                ..Default::default()
            });
            parts.len() - 1
        });
        let sub = &mut parts[idx];
        for strip in mesh.vertex_strip_indices() {
            let verts: Vec<usize> = strip.collect();
            for tri in verts.chunks_exact(3) {
                if tri.iter().any(|&vi| vi >= model.vertices().len()) {
                    continue;
                }
                for &vi in tri {
                    let v = &model.vertices()[vi];
                    let p = [v.position.x, v.position.y, v.position.z];
                    for c in 0..3 {
                        min[c] = min[c].min(p[c]);
                        max[c] = max[c].max(p[c]);
                    }
                    sub.positions.push(p);
                    sub.normals.push([v.normal.x, v.normal.y, v.normal.z]);
                    sub.uvs.push(v.texture_coordinates);
                }
            }
        }
    }
    parts.retain(|p| !p.positions.is_empty() && p.positions.len() % 3 == 0);
    if parts.is_empty() {
        return None;
    }
    Some(ModelData { path, parts, min, max })
}
