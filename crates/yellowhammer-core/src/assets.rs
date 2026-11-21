//! The asset library behind the explorer panel: stock TF2 props, materials and
//! skyboxes found in the player's install, plus the user's own assets.
//!
//! "Bring your own" assets live in `<data_dir>/custom/` (or any folder added in
//! settings), laid out like a game folder:
//!
//! ```text
//! custom/
//!   models/my_stuff/thing.mdl   (+ .vvd, .vtx, .phy)
//!   materials/my_stuff/wall.vmt (+ .vtf)
//! ```
//!
//! On compile, files actually used by the map get packed into the BSP so other
//! players see them too (planned; see the roadmap).

use crate::install::Tf2Install;
use crate::vpk::Vpk;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum AssetSource {
    Stock,
    Custom(PathBuf),
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct PropAsset {
    /// e.g. `models/props_farm/wooden_barrel.mdl`
    pub path: String,
    /// e.g. `props_farm`
    pub folder: String,
    /// e.g. `wooden_barrel`
    pub name: String,
    pub source: AssetSource,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct MaterialAsset {
    /// Path relative to `materials/`, no extension, e.g. `concrete/concrete_wall001`.
    pub path: String,
    pub folder: String,
    pub source: AssetSource,
}

#[derive(Debug, Default, Clone)]
pub struct AssetLibrary {
    pub props: Vec<PropAsset>,
    pub materials: Vec<MaterialAsset>,
    pub skies: BTreeSet<String>,
    pub warnings: Vec<String>,
}

/// Material folders that make no sense on world brushes.
const MATERIAL_SKIP: &[&str] = &[
    "models/",
    "skybox/",
    "vgui/",
    "hud/",
    "console/",
    "sprites/",
    "effects/",
    "particle/",
    "particles/",
    "backpack/",
    "editor/",
    "debug/",
    "engine/",
    "voice/",
    "vr/",
    "patterns/",
    "temp/",
    "correction/",
];

fn split_folder(p: &str) -> String {
    let parts: Vec<&str> = p.split('/').collect();
    if parts.len() >= 2 {
        parts[parts.len() - 2].to_string()
    } else {
        String::new()
    }
}

fn add_path(lib: &mut AssetLibrary, path: &str, source: &AssetSource) {
    let path = crate::vpk::normalize(path);
    if let Some(rest) = path.strip_prefix("models/") {
        if path.ends_with(".mdl") && rest.starts_with("props") {
            let name = Path::new(&path).file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string();
            lib.props.push(PropAsset {
                folder: split_folder(&path),
                name,
                path: path.clone(),
                source: source.clone(),
            });
        }
    } else if let Some(rest) = path.strip_prefix("materials/") {
        if let Some(stem) = rest.strip_suffix(".vmt") {
            if let Some(sky) = stem.strip_prefix("skybox/") {
                if let Some(name) = sky.strip_suffix("up") {
                    // ignore HDR variants that share a base name
                    lib.skies.insert(name.trim_end_matches("_hdr").to_string());
                }
            } else if !MATERIAL_SKIP.iter().any(|s| rest.starts_with(s)) {
                lib.materials.push(MaterialAsset {
                    path: stem.to_string(),
                    folder: split_folder(rest),
                    source: source.clone(),
                });
            }
        }
    }
}

fn walk(dir: &Path, base: &Path, out: &mut Vec<String>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, base, out);
        } else if let Ok(rel) = p.strip_prefix(base) {
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}

impl AssetLibrary {
    /// Scan the stock VPKs plus any custom folders (each laid out like a game
    /// folder). Missing pieces become warnings, never errors.
    pub fn scan(install: Option<&Tf2Install>, custom_dirs: &[PathBuf]) -> AssetLibrary {
        let mut lib = AssetLibrary::default();
        match install {
            Some(i) => {
                let vpks = i.vpks();
                if vpks.is_empty() {
                    lib.warnings
                        .push(format!("No TF2 content packages found under {}", i.root.display()));
                }
                for p in vpks {
                    match Vpk::open(&p) {
                        Ok(v) => {
                            for k in v.entries.keys() {
                                add_path(&mut lib, k, &AssetSource::Stock);
                            }
                        }
                        Err(e) => lib.warnings.push(format!("Couldn't read {}: {e}", p.display())),
                    }
                }
                // Loose content in tf/custom/<addon>/ (e.g. a mapping resource pack)
                if let Ok(rd) = std::fs::read_dir(i.tf_dir().join("custom")) {
                    for e in rd.flatten() {
                        if e.path().is_dir() {
                            lib.scan_folder(&e.path());
                        }
                    }
                }
            }
            None => lib
                .warnings
                .push("Team Fortress 2 wasn't found, so only built-in shapes are available.".into()),
        }
        for d in custom_dirs {
            lib.scan_folder(d);
        }
        lib.props.sort();
        lib.props.dedup_by(|a, b| a.path == b.path);
        lib.materials.sort();
        lib.materials.dedup_by(|a, b| a.path == b.path);
        lib
    }

    pub fn scan_folder(&mut self, dir: &Path) {
        let mut files = Vec::new();
        walk(dir, dir, &mut files);
        let src = AssetSource::Custom(dir.to_path_buf());
        for f in files {
            add_path(self, &f, &src);
        }
    }

    pub fn prop_folders(&self) -> Vec<String> {
        let set: BTreeSet<&str> = self.props.iter().map(|p| p.folder.as_str()).collect();
        set.into_iter().map(String::from).collect()
    }

    pub fn material_folders(&self) -> Vec<String> {
        let set: BTreeSet<&str> = self.materials.iter().map(|p| p.folder.as_str()).collect();
        set.into_iter().map(String::from).collect()
    }

    pub fn has_sky(&self, name: &str) -> bool {
        self.skies.contains(name)
    }
}

/// Where user assets go by default. Inside TF2's `tf/custom/` the game and the
/// compilers both find them automatically, so maps using them work locally
/// straight away.
pub fn default_custom_dir(install: Option<&Tf2Install>) -> PathBuf {
    match install {
        Some(i) => i.tf_dir().join("custom").join("yellowhammer_assets"),
        None => crate::install::data_dir().join("custom"),
    }
}

/// Asset folders from before the rename (`tf/custom/mapsmith_assets`), still
/// scanned so existing maps keep their textures.
pub fn legacy_custom_dirs(install: Option<&Tf2Install>) -> Vec<PathBuf> {
    install
        .map(|i| i.tf_dir().join("custom").join("mapsmith_assets"))
        .into_iter()
        .filter(|p| p.is_dir())
        .collect()
}

fn safe_name(s: &str) -> String {
    let s: String = s
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if s.is_empty() {
        "asset".into()
    } else {
        s
    }
}

/// Save decoded image pixels as `materials/yellowhammer/<name>.vtf` + `.vmt` in
/// `custom_root`. Returns the material path to use on brushes.
pub fn import_texture(custom_root: &Path, name: &str, w: u32, h: u32, rgba: &[u8]) -> std::io::Result<String> {
    let name = safe_name(name);
    let dir = custom_root.join("materials").join("yellowhammer");
    std::fs::create_dir_all(&dir)?;
    let (pw, ph, px) = crate::vtf::to_power_of_two(w, h, rgba);
    let translucent = px.chunks(4).any(|p| p[3] < 250);
    std::fs::write(dir.join(format!("{name}.vtf")), crate::vtf::encode_vtf(pw, ph, &px))?;
    let mat = format!("yellowhammer/{name}");
    std::fs::write(dir.join(format!("{name}.vmt")), crate::vtf::brush_vmt(&mat, translucent))?;
    Ok(mat)
}

/// Copy an already-compiled Source asset (`.vmt/.vtf`, `.mdl` + companions)
/// into `custom_root`, keeping companions together. Returns the asset's
/// game path, or an explanation for formats that need converting first.
pub fn import_source_file(custom_root: &Path, file: &Path) -> Result<String, String> {
    let ext = file.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or("asset");
    let (sub, companions): (&str, &[&str]) = match ext.as_str() {
        "vmt" | "vtf" => ("materials/yellowhammer", &["vmt", "vtf"]),
        "mdl" | "vvd" | "vtx" | "phy" => (
            "models/props_yellowhammer",
            &["mdl", "vvd", "phy", "vtx", "dx90.vtx", "dx80.vtx", "sw.vtx"],
        ),
        "obj" | "fbx" | "smd" | "dmx" | "blend" | "gltf" | "glb" => {
            return Err(format!(
                "'{}' is a raw 3D model. It needs compiling to .mdl first (Crowbar/studiomdl); built-in model compiling is on the roadmap.",
                file.display()
            ))
        }
        _ => return Err(format!("'{}' isn't a texture or model Yellowhammer understands.", file.display())),
    };
    let dir = custom_root.join(sub);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let src_dir = file.parent().unwrap_or(Path::new("."));
    for c in companions {
        let p = src_dir.join(format!("{stem}.{c}"));
        if p.is_file() {
            std::fs::copy(&p, dir.join(format!("{stem}.{c}"))).map_err(|e| e.to_string())?;
        }
    }
    Ok(match ext.as_str() {
        "vmt" | "vtf" => format!("yellowhammer/{stem}"),
        _ => format!("{sub}/{stem}.mdl"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_paths() {
        let mut lib = AssetLibrary::default();
        for p in [
            "models/props_farm/wooden_barrel.mdl",
            "models/props_farm/wooden_barrel.vvd",
            "models/player/scout.mdl",
            "materials/skybox/sky_tf2_04up.vmt",
            "materials/skybox/sky_tf2_04_hdrup.vmt",
            "materials/concrete/concrete_wall001.vmt",
            "materials/models/props_farm/barrel.vmt",
        ] {
            add_path(&mut lib, p, &AssetSource::Stock);
        }
        assert_eq!(lib.props.len(), 1);
        assert_eq!(lib.props[0].folder, "props_farm");
        assert!(lib.has_sky("sky_tf2_04"));
        assert_eq!(lib.skies.len(), 1);
        assert_eq!(lib.materials.len(), 1);
        assert_eq!(lib.materials[0].path, "concrete/concrete_wall001");
    }
}
