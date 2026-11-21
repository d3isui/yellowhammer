//! Finding the player's Steam library and Team Fortress 2 install on Linux
//! (native, Flatpak, Snap) and Windows.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub struct Tf2Install {
    /// `.../steamapps/common/Team Fortress 2`
    pub root: PathBuf,
    /// The Steam install that owns this library (used to launch the game).
    pub steam_root: Option<PathBuf>,
}

impl Tf2Install {
    pub fn from_root(root: impl Into<PathBuf>) -> Option<Tf2Install> {
        let root = root.into();
        if root.join("tf").is_dir() {
            Some(Tf2Install { root, steam_root: None })
        } else {
            None
        }
    }
    /// The `tf` game directory passed to compilers as `-game`.
    pub fn tf_dir(&self) -> PathBuf {
        self.root.join("tf")
    }
    pub fn hl2_dir(&self) -> PathBuf {
        self.root.join("hl2")
    }
    pub fn maps_dir(&self) -> PathBuf {
        self.tf_dir().join("maps")
    }
    /// The `_dir.vpk` packages that hold stock content, most specific first.
    pub fn vpks(&self) -> Vec<PathBuf> {
        [
            self.tf_dir().join("tf2_misc_dir.vpk"),
            self.tf_dir().join("tf2_textures_dir.vpk"),
            self.hl2_dir().join("hl2_misc_dir.vpk"),
            self.hl2_dir().join("hl2_textures_dir.vpk"),
        ]
        .into_iter()
        .filter(|p| p.is_file())
        .collect()
    }
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

/// Candidate Steam install roots for this OS.
pub fn steam_roots() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if cfg!(windows) {
        for var in ["ProgramFiles(x86)", "ProgramFiles"] {
            if let Some(p) = std::env::var_os(var) {
                v.push(PathBuf::from(p).join("Steam"));
            }
        }
        v.push(PathBuf::from(r"C:\Program Files (x86)\Steam"));
    } else if let Some(h) = home() {
        v.push(h.join(".local/share/Steam"));
        v.push(h.join(".steam/steam"));
        v.push(h.join(".steam/root"));
        v.push(h.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"));
        v.push(h.join("snap/steam/common/.local/share/Steam"));
    }
    let mut out: Vec<PathBuf> = Vec::new();
    for p in v {
        if p.join("steamapps").is_dir() {
            let canon = p.canonicalize().unwrap_or(p);
            if !out.contains(&canon) {
                out.push(canon);
            }
        }
    }
    out
}

/// Library folders listed in `steamapps/libraryfolders.vdf`, plus the root.
pub fn library_folders(steam_root: &Path) -> Vec<PathBuf> {
    let mut libs = vec![steam_root.to_path_buf()];
    let vdf = steam_root.join("steamapps").join("libraryfolders.vdf");
    if let Ok(text) = std::fs::read_to_string(&vdf) {
        if let Ok(root) = vmf::parse(&text) {
            if let Some(lf) = root.first_child("libraryfolders") {
                for entry in &lf.children {
                    if let Some(p) = entry.get("path") {
                        let p = PathBuf::from(p.replace("\\\\", "\\"));
                        if !libs.contains(&p) {
                            libs.push(p);
                        }
                    }
                }
                // very old format: "1" "D:\\SteamLibrary"
                for (k, v) in &lf.props {
                    if k.chars().all(|c| c.is_ascii_digit()) {
                        let p = PathBuf::from(v);
                        if !libs.contains(&p) {
                            libs.push(p);
                        }
                    }
                }
            }
        }
    }
    libs
}

/// Locate TF2. `YELLOWHAMMER_TF2_DIR` (the "Team Fortress 2" folder) overrides
/// detection.
pub fn find_tf2() -> Option<Tf2Install> {
    if let Some(dir) = env_var("TF2_DIR") {
        if let Some(i) = Tf2Install::from_root(PathBuf::from(dir)) {
            return Some(i);
        }
    }
    for steam in steam_roots() {
        for lib in library_folders(&steam) {
            let root = lib.join("steamapps").join("common").join("Team Fortress 2");
            if let Some(mut i) = Tf2Install::from_root(&root) {
                i.steam_root = Some(steam.clone());
                return Some(i);
            }
        }
    }
    None
}

/// Where Yellowhammer keeps user data (custom assets, settings, wine prefix).
/// An environment setting: `YELLOWHAMMER_<name>`, or the older `MAPSMITH_<name>`.
pub fn env_var(name: &str) -> Option<std::ffi::OsString> {
    std::env::var_os(format!("YELLOWHAMMER_{name}")).or_else(|| std::env::var_os(format!("MAPSMITH_{name}")))
}

pub fn data_dir() -> PathBuf {
    if cfg!(windows) {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Yellowhammer")
    } else if let Some(x) = std::env::var_os("XDG_DATA_HOME") {
        PathBuf::from(x).join("yellowhammer")
    } else {
        home().unwrap_or_else(|| PathBuf::from(".")).join(".local/share/yellowhammer")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_libraryfolders() {
        let dir = std::env::temp_dir().join(format!("yellowhammer_steam_{}", std::process::id()));
        let sa = dir.join("steamapps");
        std::fs::create_dir_all(&sa).unwrap();
        std::fs::write(
            sa.join("libraryfolders.vdf"),
            r#""libraryfolders"
{
	"0"
	{
		"path"		"/mnt/games/SteamLibrary"
		"apps" { "440" "123456" }
	}
}"#,
        )
        .unwrap();
        let libs = library_folders(&dir);
        assert!(libs.contains(&PathBuf::from("/mnt/games/SteamLibrary")));
        std::fs::remove_dir_all(&dir).ok();
    }
}
