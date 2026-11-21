//! One place to read game files from, in the same order the game does:
//! the user's custom folders, `tf/custom/*`, loose `tf/` files, then the stock
//! VPK packages (TF2 first, then the shared HL2 content).

use yellowhammer_core::install::Tf2Install;
use yellowhammer_core::vpk::{self, Vpk};
use std::path::PathBuf;

pub struct GameFs {
    loose: Vec<PathBuf>,
    vpks: Vec<Vpk>,
}

impl GameFs {
    pub fn new(install: Option<&Tf2Install>, custom: &[PathBuf]) -> GameFs {
        let mut loose: Vec<PathBuf> = custom.to_vec();
        let mut vpk_paths = Vec::new();
        if let Some(i) = install {
            if let Ok(rd) = std::fs::read_dir(i.tf_dir().join("custom")) {
                let mut dirs: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
                dirs.sort();
                for d in dirs {
                    if !loose.contains(&d) {
                        loose.push(d);
                    }
                }
            }
            loose.push(i.tf_dir());
            loose.push(i.hl2_dir());
            vpk_paths = i.vpks();
        }
        GameFs::from_parts(loose, &vpk_paths)
    }

    /// Explicit roots (used by tests and tools).
    pub fn from_parts(loose: Vec<PathBuf>, vpk_paths: &[PathBuf]) -> GameFs {
        let vpks = vpk_paths.iter().filter_map(|p| Vpk::open(p).ok()).collect();
        GameFs { loose, vpks }
    }

    pub fn empty() -> GameFs {
        GameFs {
            loose: Vec::new(),
            vpks: Vec::new(),
        }
    }

    fn loose_path(&self, path: &str) -> Option<PathBuf> {
        let rel = vpk::normalize(path);
        for root in &self.loose {
            let p = root.join(&rel);
            if p.is_file() {
                return Some(p);
            }
            // case-insensitive fallback for the last component (Linux file systems)
            if let (Some(parent), Some(name)) = (p.parent(), p.file_name().and_then(|n| n.to_str())) {
                if let Ok(rd) = std::fs::read_dir(parent) {
                    for e in rd.flatten() {
                        if e.file_name().to_string_lossy().eq_ignore_ascii_case(name) {
                            return Some(e.path());
                        }
                    }
                }
            }
        }
        None
    }

    /// Read a game file such as `materials/dev/dev_measuregeneric01b.vtf`.
    pub fn read(&self, path: &str) -> Option<Vec<u8>> {
        if let Some(p) = self.loose_path(path) {
            return std::fs::read(p).ok();
        }
        self.vpks.iter().find_map(|v| v.read(path).ok().flatten())
    }

    pub fn exists(&self, path: &str) -> bool {
        self.loose_path(path).is_some() || self.vpks.iter().any(|v| v.contains(path))
    }

    pub fn has_content(&self) -> bool {
        !self.vpks.is_empty() || !self.loose.is_empty()
    }
}

/// `materials/` + name + `.vmt`, normalised.
pub fn material_path(name: &str) -> String {
    let n = vpk::normalize(name);
    let n = n.strip_prefix("materials/").unwrap_or(&n);
    let n = n.strip_suffix(".vmt").unwrap_or(n);
    format!("materials/{n}.vmt")
}

pub fn texture_path(name: &str) -> String {
    let n = vpk::normalize(name);
    let n = n.strip_prefix("materials/").unwrap_or(&n);
    let n = n.strip_suffix(".vtf").unwrap_or(n);
    format!("materials/{n}.vtf")
}
