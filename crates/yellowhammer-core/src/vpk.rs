//! Minimal reader for Valve `.vpk` packages (versions 1 and 2).
//!
//! Used to list the stock TF2 models, materials and skyboxes so the asset
//! explorer shows what's really in the player's install, and to read small
//! files (e.g. `.vmt`) out of the packages.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

const SIGNATURE: u32 = 0x55AA_1234;
const IN_DIR_ARCHIVE: u16 = 0x7FFF;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VpkEntry {
    pub crc: u32,
    pub preload: Vec<u8>,
    pub archive_index: u16,
    pub offset: u32,
    pub length: u32,
}

#[derive(Debug)]
pub struct Vpk {
    dir_path: PathBuf,
    /// Byte offset in the _dir file where embedded file data starts.
    data_start: u64,
    /// Lowercase path with forward slashes -> entry.
    pub entries: BTreeMap<String, VpkEntry>,
}

fn rd_u32(b: &[u8], p: &mut usize) -> io::Result<u32> {
    let s = b
        .get(*p..*p + 4)
        .ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "vpk truncated"))?;
    *p += 4;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}
fn rd_u16(b: &[u8], p: &mut usize) -> io::Result<u16> {
    let s = b
        .get(*p..*p + 2)
        .ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "vpk truncated"))?;
    *p += 2;
    Ok(u16::from_le_bytes([s[0], s[1]]))
}
fn rd_str(b: &[u8], p: &mut usize) -> io::Result<String> {
    let start = *p;
    while *p < b.len() && b[*p] != 0 {
        *p += 1;
    }
    if *p >= b.len() {
        return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "vpk string truncated"));
    }
    let s = String::from_utf8_lossy(&b[start..*p]).into_owned();
    *p += 1;
    Ok(s)
}

impl Vpk {
    /// Open a `*_dir.vpk` file.
    pub fn open(dir_path: impl AsRef<Path>) -> io::Result<Vpk> {
        let dir_path = dir_path.as_ref().to_path_buf();
        let mut f = File::open(&dir_path)?;
        let mut head = [0u8; 28];
        f.read_exact(&mut head[..12])?;
        let mut p = 0;
        let sig = rd_u32(&head, &mut p)?;
        let version = rd_u32(&head, &mut p)?;
        let tree_size = rd_u32(&head, &mut p)?;
        if sig != SIGNATURE {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "not a VPK file"));
        }
        let header_len: u64 = match version {
            1 => 12,
            2 => {
                f.read_exact(&mut head[12..28])?;
                28
            }
            v => return Err(io::Error::new(io::ErrorKind::InvalidData, format!("unsupported VPK version {v}"))),
        };
        let mut tree = vec![0u8; tree_size as usize];
        f.read_exact(&mut tree)?;
        let entries = parse_tree(&tree)?;
        Ok(Vpk {
            dir_path,
            data_start: header_len + tree_size as u64,
            entries,
        })
    }

    pub fn contains(&self, path: &str) -> bool {
        self.entries.contains_key(&normalize(path))
    }

    /// All paths starting with `prefix` (lowercase, forward slashes).
    pub fn list_prefix<'a>(&'a self, prefix: &str) -> impl Iterator<Item = &'a str> + 'a {
        let prefix = normalize(prefix);
        self.entries
            .range(prefix.clone()..)
            .map(|(k, _)| k.as_str())
            .take_while(move |k| k.starts_with(&prefix))
    }

    /// Read a whole file out of the package.
    pub fn read(&self, path: &str) -> io::Result<Option<Vec<u8>>> {
        let Some(e) = self.entries.get(&normalize(path)) else {
            return Ok(None);
        };
        let mut data = e.preload.clone();
        if e.length > 0 {
            let (file, base) = if e.archive_index == IN_DIR_ARCHIVE {
                (self.dir_path.clone(), self.data_start)
            } else {
                (self.archive_path(e.archive_index), 0)
            };
            let mut f = File::open(file)?;
            f.seek(SeekFrom::Start(base + e.offset as u64))?;
            let mut buf = vec![0u8; e.length as usize];
            f.read_exact(&mut buf)?;
            data.extend_from_slice(&buf);
        }
        Ok(Some(data))
    }

    fn archive_path(&self, index: u16) -> PathBuf {
        let name = self.dir_path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let stem = name.strip_suffix("_dir.vpk").unwrap_or(name);
        self.dir_path.with_file_name(format!("{stem}_{index:03}.vpk"))
    }
}

pub fn normalize(p: &str) -> String {
    p.replace('\\', "/").trim_start_matches('/').to_lowercase()
}

fn parse_tree(b: &[u8]) -> io::Result<BTreeMap<String, VpkEntry>> {
    let mut map = BTreeMap::new();
    let mut p = 0usize;
    loop {
        let ext = rd_str(b, &mut p)?;
        if ext.is_empty() {
            break;
        }
        loop {
            let dir = rd_str(b, &mut p)?;
            if dir.is_empty() {
                break;
            }
            loop {
                let name = rd_str(b, &mut p)?;
                if name.is_empty() {
                    break;
                }
                let crc = rd_u32(b, &mut p)?;
                let preload_len = rd_u16(b, &mut p)? as usize;
                let archive_index = rd_u16(b, &mut p)?;
                let offset = rd_u32(b, &mut p)?;
                let length = rd_u32(b, &mut p)?;
                let _terminator = rd_u16(b, &mut p)?;
                let preload = b
                    .get(p..p + preload_len)
                    .ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "vpk preload truncated"))?
                    .to_vec();
                p += preload_len;
                let full = if dir == " " {
                    format!("{name}.{ext}")
                } else {
                    format!("{dir}/{name}.{ext}")
                };
                map.insert(
                    normalize(&full),
                    VpkEntry {
                        crc,
                        preload,
                        archive_index,
                        offset,
                        length,
                    },
                );
            }
        }
    }
    Ok(map)
}

/// Build a v2 `_dir.vpk` with all data embedded (used by tests, and handy for
/// packing custom content later).
#[allow(clippy::type_complexity)]
pub fn write_dir_vpk(files: &[(&str, &[u8])]) -> Vec<u8> {
    // group: ext -> dir -> [(name, data)]
    let mut groups: BTreeMap<String, BTreeMap<String, Vec<(String, &[u8])>>> = BTreeMap::new();
    for (path, data) in files {
        let path = normalize(path);
        let (dir, file) = match path.rfind('/') {
            Some(i) => (path[..i].to_string(), path[i + 1..].to_string()),
            None => (" ".to_string(), path.clone()),
        };
        let (name, ext) = match file.rfind('.') {
            Some(i) => (file[..i].to_string(), file[i + 1..].to_string()),
            None => (file.clone(), " ".to_string()),
        };
        groups.entry(ext).or_default().entry(dir).or_default().push((name, *data));
    }
    let mut tree = Vec::new();
    let mut blob = Vec::new();
    for (ext, dirs) in &groups {
        tree.extend_from_slice(ext.as_bytes());
        tree.push(0);
        for (dir, names) in dirs {
            tree.extend_from_slice(dir.as_bytes());
            tree.push(0);
            for (name, data) in names {
                tree.extend_from_slice(name.as_bytes());
                tree.push(0);
                tree.extend_from_slice(&0u32.to_le_bytes()); // crc (unchecked)
                tree.extend_from_slice(&0u16.to_le_bytes()); // preload
                tree.extend_from_slice(&IN_DIR_ARCHIVE.to_le_bytes());
                tree.extend_from_slice(&(blob.len() as u32).to_le_bytes());
                tree.extend_from_slice(&(data.len() as u32).to_le_bytes());
                tree.extend_from_slice(&0xFFFFu16.to_le_bytes());
                blob.extend_from_slice(data);
            }
            tree.push(0);
        }
        tree.push(0);
    }
    tree.push(0);
    let mut out = Vec::new();
    out.extend_from_slice(&SIGNATURE.to_le_bytes());
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(tree.len() as u32).to_le_bytes());
    out.extend_from_slice(&(blob.len() as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&tree);
    out.extend_from_slice(&blob);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_v2() {
        let dir = std::env::temp_dir().join(format!("yellowhammer_vpk_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test_dir.vpk");
        let bytes = write_dir_vpk(&[
            ("materials/skybox/sky_tf2_04up.vmt", b"\"Sky\" {}"),
            ("models/props_gameplay/resupply_locker.mdl", b"IDST...."),
            ("readme.txt", b"hello"),
        ]);
        std::fs::write(&path, bytes).unwrap();
        let vpk = Vpk::open(&path).unwrap();
        assert!(vpk.contains("Models\\Props_Gameplay\\resupply_locker.mdl"));
        assert_eq!(vpk.read("readme.txt").unwrap().unwrap(), b"hello");
        assert_eq!(vpk.read("materials/skybox/sky_tf2_04up.vmt").unwrap().unwrap(), b"\"Sky\" {}");
        let models: Vec<_> = vpk.list_prefix("models/").collect();
        assert_eq!(models, vec!["models/props_gameplay/resupply_locker.mdl"]);
        std::fs::remove_dir_all(&dir).ok();
    }
}
