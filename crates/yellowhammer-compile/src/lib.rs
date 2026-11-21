//! Compile pipeline: VMF -> VBSP -> VVIS -> VRAD -> copy to `tf/maps` -> launch.
//!
//! TF2 only ships Windows builds of the map compilers, so on Linux they run
//! through Wine. Paths are translated to Wine's `Z:` drive, which maps to `/`.
//! On Windows the tools run directly.

use yellowhammer_core::install::Tf2Install;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Vbsp,
    Vvis,
    Vrad,
}

impl Tool {
    pub fn name(self) -> &'static str {
        match self {
            Tool::Vbsp => "vbsp",
            Tool::Vvis => "vvis",
            Tool::Vrad => "vrad",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolSet {
    pub vbsp: PathBuf,
    pub vvis: PathBuf,
    pub vrad: PathBuf,
}

impl ToolSet {
    pub fn get(&self, t: Tool) -> &Path {
        match t {
            Tool::Vbsp => &self.vbsp,
            Tool::Vvis => &self.vvis,
            Tool::Vrad => &self.vrad,
        }
    }
    fn needs_wine(&self) -> bool {
        !cfg!(windows) && self.vbsp.extension().map(|e| e.eq_ignore_ascii_case("exe")).unwrap_or(false)
    }
}

/// Folders (relative to the TF2 root) searched for compilers, in order.
/// `binwin` is a common place Linux users keep a copy of the Windows `bin`.
const TOOL_DIRS: &[&str] = &["bin/x64", "binwin/x64", "bin", "binwin"];

/// Find a complete set of compilers. Prefers Valve's stock tools, then the
/// community "++" builds (VBSP++/VVIS++/VRAD++), and prefers folders that also
/// contain the engine DLLs the tools need (tier0.dll).
pub fn find_tools(install: &Tf2Install) -> Result<ToolSet, String> {
    let mut candidates: Vec<(u32, ToolSet)> = Vec::new();
    for dir in TOOL_DIRS {
        let d = install.root.join(dir);
        if !d.is_dir() {
            continue;
        }
        let has_dlls = d.join("tier0.dll").is_file();
        for (suffix, stock) in [("", true), ("++", false)] {
            let p = |n: &str| d.join(format!("{n}{suffix}.exe"));
            if p("vbsp").is_file() && p("vvis").is_file() && p("vrad").is_file() {
                let score = (has_dlls as u32) * 2 + stock as u32;
                candidates.push((
                    score,
                    ToolSet {
                        vbsp: p("vbsp"),
                        vvis: p("vvis"),
                        vrad: p("vrad"),
                    },
                ));
            }
        }
    }
    candidates.sort_by_key(|c| std::cmp::Reverse(c.0));
    candidates.into_iter().next().map(|(_, t)| t).ok_or_else(|| {
        format!(
            "No map compilers (vbsp/vvis/vrad .exe) found under {}. Looked in: {}. \
             On Linux, TF2 only ships these for Windows: copy the Windows `bin` folder \
             of TF2 into `binwin/`, or set YELLOWHAMMER_TOOLS_DIR.",
            install.root.display(),
            TOOL_DIRS.join(", ")
        )
    })
}

/// Tools from `YELLOWHAMMER_TOOLS_DIR` if set, otherwise auto-detected.
pub fn resolve_tools(install: &Tf2Install) -> Result<ToolSet, String> {
    if let Some(dir) = yellowhammer_core::install::env_var("TOOLS_DIR") {
        let d = PathBuf::from(dir);
        for suffix in ["", "++"] {
            let p = |n: &str| {
                let exe = d.join(format!("{n}{suffix}.exe"));
                if exe.is_file() {
                    exe
                } else {
                    d.join(format!("{n}{suffix}"))
                }
            };
            if p("vbsp").is_file() && p("vvis").is_file() && p("vrad").is_file() {
                return Ok(ToolSet {
                    vbsp: p("vbsp"),
                    vvis: p("vvis"),
                    vrad: p("vrad"),
                });
            }
        }
        return Err(format!("YELLOWHAMMER_TOOLS_DIR={} doesn't contain vbsp/vvis/vrad", d.display()));
    }
    find_tools(install)
}

/// Source tools find the engine's root by assuming they live in `<root>/bin/x64`
/// (64-bit) or `<root>/bin` (32-bit), and load their DLLs and the game's
/// search paths (`hl2/`, `platform/`, `tf/`) relative to that root. When the
/// Windows tools sit anywhere else (e.g. `binwin/x64` next to a Linux TF2),
/// they fail with "Can't load ...\\bin\\x64\\filesystem_steam.dll".
///
/// This builds a small mirror at `shim` made of symlinks:
/// `bin/x64 -> <tools dir>`, `tf/hl2/platform -> <TF2>/...`, and returns
/// the tool paths and `-game` dir to use inside it. If the tools are already
/// in the standard place, nothing is created.
pub fn engine_layout(install: &Tf2Install, tools: &ToolSet, shim: &Path) -> Result<(ToolSet, PathBuf), String> {
    let tool_dir = tools.vbsp.parent().ok_or("compiler path has no folder")?.to_path_buf();
    let is_x64 = tool_dir.file_name().map(|n| n == "x64").unwrap_or(false);
    let standard = if is_x64 {
        install.root.join("bin").join("x64")
    } else {
        install.root.join("bin")
    };
    if tool_dir == standard {
        return Ok((tools.clone(), install.tf_dir()));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let link = |target: &Path, at: &Path| -> Result<(), String> {
            if at.symlink_metadata().is_ok() {
                std::fs::remove_file(at).map_err(|e| format!("couldn't replace {}: {e}", at.display()))?;
            }
            symlink(target, at).map_err(|e| format!("couldn't link {} -> {}: {e}", at.display(), target.display()))
        };
        // The tools folder must be a *real* folder: Wine and the kernel resolve
        // a symlinked folder back to `binwin/x64`, and the tools then derive
        // the wrong root again. So mirror the files with hard links (no extra
        // disk space), falling back to copies across filesystems.
        let bin_dir = if is_x64 { shim.join("bin").join("x64") } else { shim.join("bin") };
        if bin_dir.symlink_metadata().map(|m| m.file_type().is_symlink()).unwrap_or(false) {
            std::fs::remove_file(&bin_dir).map_err(|e| e.to_string())?; // left over from an older Yellowhammer
        }
        std::fs::create_dir_all(&bin_dir).map_err(|e| e.to_string())?;
        mirror_files(&tool_dir, &bin_dir)?;
        for sub in ["tf", "hl2", "platform"] {
            let target = install.root.join(sub);
            if target.exists() {
                link(&target, &shim.join(sub))?;
            }
        }
        let in_shim = |p: &Path| bin_dir.join(p.file_name().unwrap());
        Ok((
            ToolSet {
                vbsp: in_shim(&tools.vbsp),
                vvis: in_shim(&tools.vvis),
                vrad: in_shim(&tools.vrad),
            },
            shim.join("tf"),
        ))
    }
    #[cfg(not(unix))]
    {
        let _ = shim;
        Ok((tools.clone(), install.tf_dir()))
    }
}

/// Make every file in `src` (not subfolders) present in `dst` as a hard link,
/// or a copy if hard links aren't possible. Up-to-date entries are kept.
#[cfg(unix)]
fn mirror_files(src: &Path, dst: &Path) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt;
    let rd = std::fs::read_dir(src).map_err(|e| format!("{}: {e}", src.display()))?;
    for e in rd.flatten() {
        let from = e.path();
        let Ok(meta) = std::fs::metadata(&from) else { continue };
        if !meta.is_file() {
            continue;
        }
        let to = dst.join(e.file_name());
        if let Ok(existing) = std::fs::symlink_metadata(&to) {
            let same_inode = existing.ino() == meta.ino() && existing.dev() == meta.dev();
            let same_copy = existing.is_file() && existing.len() == meta.len() && existing.mtime() >= meta.mtime();
            if same_inode || same_copy {
                continue;
            }
            std::fs::remove_file(&to).map_err(|e| format!("couldn't replace {}: {e}", to.display()))?;
        }
        if std::fs::hard_link(&from, &to).is_err() {
            std::fs::copy(&from, &to).map_err(|e| format!("couldn't copy {} to {}: {e}", from.display(), to.display()))?;
        }
    }
    Ok(())
}

/// The Wine binary to use (`YELLOWHAMMER_WINE`, else `wine` on PATH).
pub fn find_wine() -> Option<PathBuf> {
    if let Some(w) = yellowhammer_core::install::env_var("WINE") {
        return Some(PathBuf::from(w));
    }
    which("wine")
}

pub fn which(bin: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|d| d.join(bin)).find(|p| p.is_file())
}

/// `/home/jb/maps/x.vmf` -> `Z:\home\jb\maps\x.vmf`
pub fn to_wine_path(p: &Path) -> String {
    let s = p.to_string_lossy();
    if s.starts_with('/') {
        format!("Z:{}", s.replace('/', "\\"))
    } else {
        s.into_owned()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quality {
    /// Quick look: fast vis, low-quality LDR lighting.
    Fast,
    /// Normal: full vis, LDR + HDR lighting.
    Normal,
    /// Release: full vis, final-quality LDR + HDR lighting.
    Final,
}

#[derive(Debug, Clone)]
pub struct CompileOptions {
    pub quality: Quality,
    /// Copy the finished BSP into `tf/maps/`.
    pub install: bool,
    /// Launch TF2 on the map afterwards.
    pub launch: bool,
}

impl Default for CompileOptions {
    fn default() -> Self {
        CompileOptions {
            quality: Quality::Normal,
            install: true,
            launch: false,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct CompileReport {
    pub success: bool,
    pub leaked: bool,
    pub bsp: Option<PathBuf>,
    pub installed_to: Option<PathBuf>,
    /// Short human-readable explanation of what went wrong.
    pub problem: Option<String>,
}

/// Message sent to the caller while compiling.
#[derive(Debug, Clone)]
pub enum Progress {
    Step(String),
    Line(String),
}

fn args_for(tool: Tool, quality: Quality) -> Vec<&'static str> {
    match (tool, quality) {
        (Tool::Vbsp, _) => vec![],
        (Tool::Vvis, Quality::Fast) => vec!["-fast"],
        (Tool::Vvis, _) => vec![],
        (Tool::Vrad, Quality::Fast) => vec!["-ldr", "-fast"],
        (Tool::Vrad, Quality::Normal) => vec!["-both"],
        (Tool::Vrad, Quality::Final) => vec!["-both", "-final", "-StaticPropLighting", "-StaticPropPolys"],
    }
}

/// Build the command for one tool. `map` is the VMF path without extension
/// (the tools add `.vmf`/`.bsp` themselves).
pub fn command_for(tools: &ToolSet, tool: Tool, quality: Quality, tf_dir: &Path, map: &Path, wine: Option<&Path>) -> Command {
    let exe = tools.get(tool);
    let conv = |p: &Path| {
        if wine.is_some() {
            to_wine_path(p)
        } else {
            p.to_string_lossy().into_owned()
        }
    };
    let mut cmd = match wine {
        Some(w) => {
            let mut c = Command::new(w);
            c.arg(exe);
            // keep Wine's own debug chatter out of the log
            c.env("WINEDEBUG", "-all");
            c
        }
        None => Command::new(exe),
    };
    cmd.args(args_for(tool, quality));
    cmd.arg("-game").arg(conv(tf_dir));
    cmd.arg(conv(map));
    if let Some(dir) = exe.parent() {
        cmd.current_dir(dir);
    }
    cmd
}

fn run_streaming(mut cmd: Command, on: &mut dyn FnMut(Progress)) -> Result<(bool, Vec<String>), String> {
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| format!("couldn't start {:?}: {e}", cmd.get_program()))?;
    let stderr = child.stderr.take();
    let err_thread = std::thread::spawn(move || {
        let mut lines = Vec::new();
        if let Some(e) = stderr {
            for l in BufReader::new(e).lines().map_while(Result::ok) {
                lines.push(l);
            }
        }
        lines
    });
    let mut lines = Vec::new();
    if let Some(out) = child.stdout.take() {
        for l in BufReader::new(out).split(b'\n').map_while(Result::ok) {
            let l = String::from_utf8_lossy(&l).trim_end_matches('\r').to_string();
            on(Progress::Line(l.clone()));
            lines.push(l);
        }
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    for l in err_thread.join().unwrap_or_default() {
        on(Progress::Line(l.clone()));
        lines.push(l);
    }
    Ok((status.success(), lines))
}

/// Run the full pipeline on `vmf_path`. Blocks; call from a worker thread in
/// a GUI. `on` receives progress and every log line.
pub fn compile(install: &Tf2Install, vmf_path: &Path, opts: &CompileOptions, on: &mut dyn FnMut(Progress)) -> CompileReport {
    let mut report = CompileReport::default();
    let tools = match resolve_tools(install) {
        Ok(t) => t,
        Err(e) => {
            report.problem = Some(e);
            return report;
        }
    };
    let wine = if tools.needs_wine() {
        match find_wine() {
            Some(w) => Some(w),
            None => {
                report.problem = Some(
                    "Wine is needed to run TF2's Windows map compilers. Install it (e.g. `sudo pacman -S wine`) or set YELLOWHAMMER_WINE."
                        .into(),
                );
                return report;
            }
        }
    } else {
        None
    };
    let map = vmf_path.with_extension("");
    let (tools, tf_dir) = if wine.is_some() {
        match engine_layout(install, &tools, &yellowhammer_core::install::data_dir().join("wine-root")) {
            Ok(v) => v,
            Err(e) => {
                report.problem = Some(e);
                return report;
            }
        }
    } else {
        (tools, install.tf_dir())
    };

    on(Progress::Line(format!(
        "Compilers: {}{}",
        tools.vbsp.parent().map(|p| p.display().to_string()).unwrap_or_default(),
        wine.as_ref().map(|w| format!(" (via {})", w.display())).unwrap_or_default()
    )));
    on(Progress::Line(format!("Game folder: {}", tf_dir.display())));
    for tool in [Tool::Vbsp, Tool::Vvis, Tool::Vrad] {
        on(Progress::Step(format!("Running {}", tool.name().to_uppercase())));
        let cmd = command_for(&tools, tool, opts.quality, &tf_dir, &map, wine.as_deref());
        let (ok, lines) = match run_streaming(cmd, on) {
            Ok(r) => r,
            Err(e) => {
                report.problem = Some(e);
                return report;
            }
        };
        if tool == Tool::Vbsp && lines.iter().any(|l| l.to_lowercase().contains("leaked")) {
            report.leaked = true;
            report.problem = Some(
                "The map leaks: something (usually an entity or prop) is outside the sealed area, or the hull has a gap. \
                 Run Validate in the editor to find it."
                    .into(),
            );
            return report;
        }
        if !ok {
            report.problem = Some(format!("{} failed; see the log above.", tool.name().to_uppercase()));
            return report;
        }
    }

    let bsp = map.with_extension("bsp");
    if !bsp.is_file() {
        report.problem = Some(format!("Compilers finished but {} wasn't created.", bsp.display()));
        return report;
    }
    report.bsp = Some(bsp.clone());

    if opts.install {
        let dest = install.maps_dir().join(bsp.file_name().unwrap());
        on(Progress::Step(format!("Copying to {}", dest.display())));
        if let Err(e) = std::fs::copy(&bsp, &dest) {
            report.problem = Some(format!("Couldn't copy the map into TF2: {e}"));
            return report;
        }
        report.installed_to = Some(dest);
    }
    report.success = true;

    if opts.launch {
        let name = bsp.file_stem().unwrap().to_string_lossy().into_owned();
        on(Progress::Step(format!("Launching TF2 on {name}")));
        if let Err(e) = launch_tf2(install, &name) {
            on(Progress::Line(format!("Couldn't launch TF2: {e}")));
        }
    }
    report
}

/// Start TF2 (through Steam) straight into `map`.
pub fn launch_tf2(install: &Tf2Install, map: &str) -> Result<(), String> {
    let args = ["-applaunch", "440", "-novid", "+sv_cheats", "1", "+map", map];
    let steam = if cfg!(windows) {
        install
            .steam_root
            .as_ref()
            .map(|r| r.join("steam.exe"))
            .filter(|p| p.is_file())
            .or_else(|| which("steam.exe"))
    } else {
        which("steam")
    };
    match steam {
        Some(s) => Command::new(s).args(args).spawn().map(|_| ()).map_err(|e| e.to_string()),
        None => {
            let url = format!("steam://run/440//-novid +map {map}");
            let opener = if cfg!(windows) { "explorer" } else { "xdg-open" };
            Command::new(opener).arg(url).spawn().map(|_| ()).map_err(|e| e.to_string())
        }
    }
}

/// One-line status for each piece the pipeline needs (for a "doctor" view).
pub fn diagnose() -> Vec<(String, Result<String, String>)> {
    let mut out = Vec::new();
    let install = yellowhammer_core::install::find_tf2();
    out.push((
        "Team Fortress 2".to_string(),
        install
            .as_ref()
            .map(|i| i.root.display().to_string())
            .ok_or_else(|| "not found (set YELLOWHAMMER_TF2_DIR to the 'Team Fortress 2' folder)".to_string()),
    ));
    if let Some(i) = &install {
        let tools = resolve_tools(i);
        let needs_wine = tools.as_ref().map(|t| t.needs_wine()).unwrap_or(!cfg!(windows));
        out.push((
            "Map compilers".into(),
            tools.map(|t| t.vbsp.parent().unwrap().display().to_string()),
        ));
        if needs_wine {
            out.push((
                "Wine".into(),
                find_wine()
                    .map(|w| w.display().to_string())
                    .ok_or_else(|| "not found (install wine or set YELLOWHAMMER_WINE)".into()),
            ));
        }
        let vpks = i.vpks();
        out.push((
            "Game content".into(),
            if vpks.is_empty() {
                Err("no tf2_*_dir.vpk found".into())
            } else {
                Ok(format!("{} packages", vpks.len()))
            },
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_install(layout: &[&str]) -> (PathBuf, Tf2Install) {
        let root = std::env::temp_dir().join(format!("yellowhammer_tf2_{}_{}", std::process::id(), layout.len()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("tf/maps")).unwrap();
        for f in layout {
            let p = root.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b"").unwrap();
        }
        (root.clone(), Tf2Install::from_root(root).unwrap())
    }

    #[test]
    fn prefers_folder_with_engine_dlls() {
        let (root, inst) = fake_install(&[
            "bin/x64/vbsp++.exe",
            "bin/x64/vvis++.exe",
            "bin/x64/vrad++.exe",
            "binwin/x64/vbsp.exe",
            "binwin/x64/vvis.exe",
            "binwin/x64/vrad.exe",
            "binwin/x64/tier0.dll",
        ]);
        let t = find_tools(&inst).unwrap();
        assert!(t.vbsp.ends_with("binwin/x64/vbsp.exe"), "{:?}", t.vbsp);
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn falls_back_to_plusplus_tools() {
        let (root, inst) = fake_install(&["bin/x64/vbsp++.exe", "bin/x64/vvis++.exe", "bin/x64/vrad++.exe"]);
        let t = find_tools(&inst).unwrap();
        assert!(t.vrad.ends_with("bin/x64/vrad++.exe"));
        std::fs::remove_dir_all(root).ok();
    }

    #[cfg(unix)]
    #[test]
    fn mirrors_nonstandard_tool_folder() {
        let (root, inst) = fake_install(&[
            "binwin/x64/vbsp.exe",
            "binwin/x64/vvis.exe",
            "binwin/x64/vrad.exe",
            "binwin/x64/filesystem_stdio.dll",
            "hl2/x.txt",
            "platform/y.txt",
        ]);
        let tools = find_tools(&inst).unwrap();
        let shim = root.join("shim");
        let (t, game) = engine_layout(&inst, &tools, &shim).unwrap();
        assert_eq!(t.vbsp, shim.join("bin/x64/vbsp.exe"));
        assert_eq!(game, shim.join("tf"));
        // the engine finds its DLLs at <root>/bin/x64 and the game folders at <root>/...
        assert!(shim.join("bin/x64/filesystem_stdio.dll").is_file());
        let meta = std::fs::symlink_metadata(shim.join("bin/x64")).unwrap();
        assert!(meta.is_dir() && !meta.file_type().is_symlink(), "bin/x64 must be a real folder");
        assert!(!std::fs::symlink_metadata(shim.join("bin/x64/vbsp.exe"))
            .unwrap()
            .file_type()
            .is_symlink());
        assert!(shim.join("hl2/x.txt").is_file());
        assert!(shim.join("tf/maps").is_dir());
        // running it twice is fine
        engine_layout(&inst, &tools, &shim).unwrap();
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn standard_layout_needs_no_mirror() {
        let (root, inst) = fake_install(&[
            "bin/x64/vbsp.exe",
            "bin/x64/vvis.exe",
            "bin/x64/vrad.exe",
            "bin/x64/tier0.dll",
            "x/y",
        ]);
        let tools = find_tools(&inst).unwrap();
        let (t, game) = engine_layout(&inst, &tools, &root.join("shim")).unwrap();
        assert_eq!(t, tools);
        assert_eq!(game, inst.tf_dir());
        assert!(!root.join("shim").exists());
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn wine_paths() {
        assert_eq!(to_wine_path(Path::new("/home/jb/maps/koth_x.vmf")), r"Z:\home\jb\maps\koth_x.vmf");
    }

    #[test]
    fn builds_wine_command() {
        let tools = ToolSet {
            vbsp: PathBuf::from("/tf2/bin/x64/vbsp.exe"),
            vvis: PathBuf::from("/tf2/bin/x64/vvis.exe"),
            vrad: PathBuf::from("/tf2/bin/x64/vrad.exe"),
        };
        let cmd = command_for(
            &tools,
            Tool::Vrad,
            Quality::Fast,
            Path::new("/tf2/tf"),
            Path::new("/maps/koth_a"),
            Some(Path::new("/usr/bin/wine")),
        );
        let args: Vec<String> = cmd.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        assert_eq!(cmd.get_program(), "/usr/bin/wine");
        assert_eq!(
            args,
            vec!["/tf2/bin/x64/vrad.exe", "-ldr", "-fast", "-game", r"Z:\tf2\tf", r"Z:\maps\koth_a"]
        );
    }
}
