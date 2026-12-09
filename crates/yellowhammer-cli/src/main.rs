//! `yellowhammer` command-line tool: everything the editor does, minus the GUI.
//! Handy for scripting and for testing the pipeline before the editor runs.

use yellowhammer_compile::{CompileOptions, Progress, Quality};
use yellowhammer_core::footprint::{MapShape, ShapeSpec};
use yellowhammer_core::validate::Severity;
use yellowhammer_core::wizard::{try_generate, CpStyle, Layout, MapSize, WizardConfig};
use yellowhammer_core::{catalog, export, install, project, validate, GameMode};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const HELP: &str = "\
yellowhammer - guided TF2 map maker

USAGE:
  yellowhammer new <name> [--mode koth|ctf|cp|ad|pl] [--size small|medium|large|long]
                      [--length N --width N --height N]
                      [--shape rect|cross|t|u|h|a|hourglass|octagon|hexagon|z]
                      [--layout open|lanes|hill] [--sky <skyname>]
                      [--lighting day|overcast|sunset|night|snow]
                      [--spawns <n>] [--spawn-light none|dim|normal|bright|very-bright]
                      [--points <n>] [--round-time <s>] [--setup-time <s>] [--time-per-point <s>]
                      [--ground flat|shallow|medium|deep]
                      [--out <dir>]
      --mode cp is symmetric control points (3 or 5), ad is attack/defend (1-5 points),
      pl is payload (--points = checkpoints, 1-5).
      Create <name>.yhmap and <name>.vmf from the guided generator.

  yellowhammer export <project.yhmap>     Write the .vmf next to the project.
  yellowhammer validate <project.yhmap>   List problems in plain language.
  yellowhammer compile <file.vmf|file.yhmap> [--fast|--final] [--run] [--no-install]
      Run VBSP/VVIS/VRAD (via Wine on Linux), copy into tf/maps, optionally launch TF2.
  yellowhammer doctor                        Check TF2, compilers and Wine are found.
  yellowhammer skies                         List known skyboxes and lighting presets.
";

fn arg_value(args: &[String], flag: &str) -> Option<String> {
    args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1).cloned())
}

fn has(args: &[String], flag: &str) -> bool {
    args.iter().any(|a| a == flag)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let res = match args.first().map(String::as_str) {
        Some("new") => cmd_new(&args[1..]),
        Some("export") => cmd_export(&args[1..]),
        Some("validate") => cmd_validate(&args[1..]),
        Some("compile") => cmd_compile(&args[1..]),
        Some("doctor") => cmd_doctor(),
        Some("skies") => cmd_skies(),
        _ => {
            print!("{HELP}");
            Ok(())
        }
    };
    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn cmd_new(args: &[String]) -> Result<(), String> {
    let name = args.first().filter(|a| !a.starts_with("--")).ok_or("missing map name")?;
    let mode = match arg_value(args, "--mode").as_deref().unwrap_or("koth") {
        "koth" => GameMode::Koth,
        "ctf" => GameMode::Ctf,
        "cp" | "ad" => GameMode::Cp,
        "pl" => GameMode::Payload,
        m => return Err(format!("unknown mode '{m}'")),
    };
    let cp_style = if arg_value(args, "--mode").as_deref() == Some("ad") {
        CpStyle::AttackDefend
    } else {
        CpStyle::Symmetric
    };
    let num = |flag: &str, default: u32| -> Result<u32, String> {
        arg_value(args, flag).map(|v| v.parse().map_err(|_| format!("bad {flag}"))).transpose().map(|v| v.unwrap_or(default))
    };
    let points = num("--points", if mode == GameMode::Payload || cp_style == CpStyle::AttackDefend { 3 } else { 5 })?;
    let round_time = num("--round-time", if cp_style == CpStyle::Symmetric && mode == GameMode::Cp { 600 } else { 300 })?;
    let setup_time = num("--setup-time", 60)?;
    let time_per_point = num("--time-per-point", 180)?;
    let mut size = MapSize::from_key(&arg_value(args, "--size").unwrap_or("medium".into())).ok_or("bad --size")?;
    // --length/--width/--height override the size (clamped to TF2's limits)
    let mut custom_size = size.dimensions();
    for (flag, axis) in [("--length", 0), ("--width", 1), ("--height", 2)] {
        if let Some(v) = arg_value(args, flag) {
            let v: f64 = v.parse().map_err(|_| format!("bad {flag}"))?;
            match axis {
                0 => custom_size.x = v,
                1 => custom_size.y = v,
                _ => custom_size.z = v,
            }
            size = MapSize::Custom;
        }
    }
    let shape = MapShape::from_key(&arg_value(args, "--shape").unwrap_or("rect".into()))
        .filter(|s| *s != MapShape::Custom)
        .ok_or("bad --shape")?;
    let layout = Layout::from_key(&arg_value(args, "--layout").unwrap_or("hill".into())).ok_or("bad --layout")?;
    let skyname = arg_value(args, "--sky").unwrap_or("sky_tf2_04".into());
    let lighting = arg_value(args, "--lighting").unwrap_or_else(|| {
        catalog::skyboxes()
            .into_iter()
            .find(|s| s.name == skyname)
            .map(|s| s.lighting.to_string())
            .unwrap_or("day".into())
    });
    let spawns: u32 = arg_value(args, "--spawns")
        .map(|s| s.parse().map_err(|_| "bad --spawns"))
        .transpose()?
        .unwrap_or(16);
    let spawn_light = match arg_value(args, "--spawn-light").as_deref() {
        None => yellowhammer_core::lights::SPAWN_DEFAULT,
        Some("none" | "off") => 0.0,
        Some(v) => yellowhammer_core::lights::LEVELS
            .iter()
            .find(|(l, _)| l.to_lowercase().replace(' ', "-") == v.to_lowercase())
            .map(|l| l.1)
            .ok_or("--spawn-light must be none, dim, normal, bright or very-bright")?,
    };
    let ground_depth = match arg_value(args, "--ground").as_deref() {
        None => yellowhammer_core::ground::DEFAULT_DEPTH,
        Some("flat" | "none" | "0") => 0.0,
        Some("shallow") => 128.0,
        Some("medium") => 256.0,
        Some("deep") => 512.0,
        Some(v) => v.parse::<f64>().ok().filter(|d| (0.0..=yellowhammer_core::ground::MAX_DEPTH).contains(d)).ok_or("--ground must be flat, shallow, medium, deep or a depth in units (up to 1024)")?,
    };
    let cfg = WizardConfig {
        name: name.clone(),
        mode,
        size,
        custom_size,
        shape: ShapeSpec {
            shape,
            ..Default::default()
        },
        layout,
        skyname,
        lighting,
        spawns_per_team: spawns,
        spawn_light,
        ground_depth,
        cp_style,
        cp_points: cp_style.clamp_points(points),
        pl_checkpoints: points.clamp(1, 5),
        round_time,
        setup_time,
        time_per_point,
        ..Default::default()
    };
    let doc = try_generate(&cfg)?;
    let out = PathBuf::from(arg_value(args, "--out").unwrap_or(".".into()));
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let proj = out.join(format!("{}.yhmap", doc.settings.name));
    let vmf = out.join(format!("{}.vmf", doc.settings.name));
    std::fs::write(&proj, project::save(&doc)).map_err(|e| e.to_string())?;
    std::fs::write(&vmf, export::to_vmf(&doc)).map_err(|e| e.to_string())?;
    println!("Created {} ({} objects)", proj.display(), doc.objects.len());
    println!("Exported {}", vmf.display());
    print_issues(&validate::validate(&doc));
    Ok(())
}

fn load(path: &Path) -> Result<yellowhammer_core::MapDocument, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    project::load(&text)
}

fn cmd_export(args: &[String]) -> Result<(), String> {
    let p = PathBuf::from(args.first().ok_or("missing project path")?);
    let doc = load(&p)?;
    let vmf = p.with_extension("vmf");
    std::fs::write(&vmf, export::to_vmf(&doc)).map_err(|e| e.to_string())?;
    println!("Exported {}", vmf.display());
    Ok(())
}

fn print_issues(issues: &[validate::Issue]) {
    if issues.is_empty() {
        println!("Validation: no problems found.");
    }
    for i in issues {
        let tag = match i.severity {
            Severity::Error => "ERROR",
            Severity::Warning => "warn ",
        };
        println!("  [{tag}] {}", i.message);
    }
}

fn cmd_validate(args: &[String]) -> Result<(), String> {
    let doc = load(Path::new(args.first().ok_or("missing project path")?))?;
    let issues = validate::validate(&doc);
    print_issues(&issues);
    if issues.iter().any(|i| i.severity == Severity::Error) {
        Err("map has errors".into())
    } else {
        Ok(())
    }
}

fn cmd_compile(args: &[String]) -> Result<(), String> {
    let input = PathBuf::from(args.first().ok_or("missing .vmf or .yhmap path")?);
    let vmf = if input.extension().is_some_and(yellowhammer_core::project::is_project_ext) {
        let doc = load(&input)?;
        let issues = validate::validate(&doc);
        print_issues(&issues);
        if issues.iter().any(|i| i.severity == Severity::Error) {
            return Err("fix the errors above before compiling".into());
        }
        let vmf = input.with_extension("vmf");
        std::fs::write(&vmf, export::to_vmf(&doc)).map_err(|e| e.to_string())?;
        vmf
    } else {
        input
    };
    let vmf = vmf.canonicalize().map_err(|e| format!("{}: {e}", vmf.display()))?;
    let inst = install::find_tf2().ok_or("Team Fortress 2 not found (set YELLOWHAMMER_TF2_DIR)")?;
    let opts = CompileOptions {
        quality: if has(args, "--fast") {
            Quality::Fast
        } else if has(args, "--final") {
            Quality::Final
        } else {
            Quality::Normal
        },
        install: !has(args, "--no-install"),
        launch: has(args, "--run"),
    };
    let report = yellowhammer_compile::compile(&inst, &vmf, &opts, &mut |p| match p {
        Progress::Step(s) => println!("==> {s}"),
        Progress::Line(l) => println!("    {l}"),
    });
    if report.success {
        if let Some(p) = report.installed_to.or(report.bsp) {
            println!("Done: {}", p.display());
        }
        Ok(())
    } else {
        Err(report.problem.unwrap_or("compile failed".into()))
    }
}

fn cmd_doctor() -> Result<(), String> {
    let mut ok = true;
    for (what, res) in yellowhammer_compile::diagnose() {
        match res {
            Ok(v) => println!("  [ok]   {what}: {v}"),
            Err(e) => {
                ok = false;
                println!("  [miss] {what}: {e}")
            }
        }
    }
    if ok {
        Ok(())
    } else {
        Err("some pieces are missing".into())
    }
}

fn cmd_skies() -> Result<(), String> {
    let lib = install::find_tf2().map(|i| yellowhammer_core::assets::AssetLibrary::scan(Some(&i), &[]));
    println!("Skyboxes:");
    for s in catalog::skyboxes() {
        let mark = match &lib {
            Some(l) if l.has_sky(s.name) => "found",
            Some(_) => "NOT FOUND",
            None => "",
        };
        println!("  {:<24} {:<26} lighting={:<9} {mark}", s.name, s.label, s.lighting);
    }
    println!("Lighting presets:");
    for p in catalog::lighting_presets() {
        println!("  {:<9} {}", p.key, p.label);
    }
    Ok(())
}
