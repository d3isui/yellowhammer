//! Materials (`.vmt`) and their textures (`.vtf`).

use crate::fs::{material_path, texture_path, GameFs};
use image::{imageops::FilterType, RgbaImage};

#[derive(Debug, Clone, PartialEq, Default)]
pub struct MaterialInfo {
    /// Name relative to `materials/`, lowercase, no extension.
    pub name: String,
    pub shader: String,
    /// Texture path relative to `materials/`, no extension.
    pub base_texture: Option<String>,
    pub alpha_test: bool,
    pub translucent: bool,
    /// Faces with this material are never drawn in game (`%compilenodraw`, sky, ...).
    pub invisible: bool,
    pub no_cull: bool,
}

fn truthy(v: Option<&str>) -> bool {
    v.map(|v| v.trim() != "0" && !v.trim().is_empty()).unwrap_or(false)
}

/// Shader block of a VMT, with `patch` materials resolved.
fn resolve_vmt(fs: &GameFs, path: &str, depth: u32) -> Option<(String, Vec<(String, String)>)> {
    if depth > 4 {
        return None;
    }
    let bytes = fs.read(path)?;
    let text = String::from_utf8_lossy(&bytes);
    let root = vmf::parse(&text).ok()?;
    let shader = root.children.first()?;
    let mut props: Vec<(String, String)> = shader.props.iter().map(|(k, v)| (k.to_lowercase(), v.clone())).collect();
    let name = shader.name.to_lowercase();
    if name == "patch" {
        let include = shader.get("include")?;
        let (base_shader, mut base) = resolve_vmt(fs, &crate::fs::material_path(include), depth + 1)?;
        for block in ["insert", "replace"] {
            if let Some(b) = shader.first_child(block) {
                for (k, v) in &b.props {
                    let k = k.to_lowercase();
                    base.retain(|(bk, _)| *bk != k);
                    base.push((k, v.clone()));
                }
            }
        }
        props = base;
        return Some((base_shader, props));
    }
    Some((name, props))
}

pub fn load_material(fs: &GameFs, name: &str) -> Option<MaterialInfo> {
    let path = material_path(name);
    let (shader, props) = resolve_vmt(fs, &path, 0)?;
    let get = |k: &str| props.iter().find(|(pk, _)| pk == k).map(|(_, v)| v.as_str());
    let base_texture = get("$basetexture").map(|t| {
        let t = yellowhammer_core::vpk::normalize(t);
        t.strip_suffix(".vtf").unwrap_or(&t).to_string()
    });
    let invisible = truthy(get("%compilenodraw")) || truthy(get("%compilesky")) || truthy(get("%compile2dsky"));
    Some(MaterialInfo {
        name: path.trim_start_matches("materials/").trim_end_matches(".vmt").to_string(),
        shader,
        base_texture,
        alpha_test: truthy(get("$alphatest")),
        translucent: truthy(get("$translucent")) || truthy(get("$alpha")),
        invisible,
        no_cull: truthy(get("$nocull")),
    })
}

/// Decode a texture. Images larger than `max_size` are downscaled.
pub fn load_texture(fs: &GameFs, name: &str, max_size: u32) -> Option<RgbaImage> {
    let bytes = fs.read(&texture_path(name))?;
    let vtf = vtf::from_bytes(&bytes).ok()?;
    let img = vtf.highres_image.decode(0).ok()?.to_rgba8();
    Some(fit(img, max_size))
}

pub fn fit(img: RgbaImage, max_size: u32) -> RgbaImage {
    let (w, h) = img.dimensions();
    if w <= max_size && h <= max_size {
        return img;
    }
    let s = max_size as f32 / w.max(h) as f32;
    let (nw, nh) = (((w as f32 * s).round() as u32).max(1), ((h as f32 * s).round() as u32).max(1));
    image::imageops::resize(&img, nw, nh, FilterType::Triangle)
}

/// A material with its decoded base texture (if any).
#[derive(Debug, Clone)]
pub struct LoadedMaterial {
    pub info: MaterialInfo,
    pub texture: Option<RgbaImage>,
    /// Full-resolution size of the base texture; used for texture coordinates.
    pub texture_size: (u32, u32),
}

pub fn load_material_with_texture(fs: &GameFs, name: &str, max_size: u32) -> Option<LoadedMaterial> {
    let info = load_material(fs, name)?;
    let (texture, texture_size) = match &info.base_texture {
        Some(t) => match fs.read(&texture_path(t)).and_then(|b| {
            let v = vtf::from_bytes(&b).ok()?;
            let size = (v.header.width as u32, v.header.height as u32);
            let img = v.highres_image.decode(0).ok()?.to_rgba8();
            Some((img, size))
        }) {
            Some((img, size)) => (Some(fit(img, max_size)), size),
            None => (None, (128, 128)),
        },
        None => (None, (128, 128)),
    };
    Some(LoadedMaterial {
        info,
        texture,
        texture_size,
    })
}

/// Average colour of an image (for flat previews).
pub fn average_color(img: &RgbaImage) -> [u8; 4] {
    let mut acc = [0u64; 4];
    let n = (img.width() * img.height()).max(1) as u64;
    for p in img.pixels() {
        for (a, v) in acc.iter_mut().zip(p.0) {
            *a += v as u64;
        }
    }
    [(acc[0] / n) as u8, (acc[1] / n) as u8, (acc[2] / n) as u8, (acc[3] / n) as u8]
}
