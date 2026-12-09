//! Writes a small map that uses the building tools: a two-room building with
//! a door and a window, a tunnel cut through raised ground, and a pit with a
//! ramp down and an underground passage.
//!
//!     cargo run -p yellowhammer-core --example showcase -- out_dir

use yellowhammer_core::catalog::shape_presets;
use yellowhammer_core::document::Transform;
use yellowhammer_core::wizard::{generate, WizardConfig};
use yellowhammer_core::{export, project, validate, Vec3};

fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| ".".into()));
    let mut doc = generate(&WizardConfig {
        name: "showcase".into(),
        ..Default::default()
    });
    doc.objects.retain(|o| o.group != "Layout");
    let presets = shape_presets();
    let mut put = |key: &str, at: Vec3, yaw: f64| {
        let p = presets.iter().find(|p| p.key == key).unwrap_or_else(|| panic!("no preset {key}"));
        doc.add(p.to_object(Transform::at(at).with_yaw(yaw)))
    };
    // a building: two rooms side by side, a door in, a door between, a window
    put("room", Vec3::new(-256.0, 640.0, 0.0), 0.0);
    put("room", Vec3::new(256.0, 640.0, 0.0), 0.0);
    put("door", Vec3::new(-256.0, 448.0, 0.0), 0.0);
    put("door", Vec3::new(0.0, 640.0, 0.0), 90.0);
    put("window", Vec3::new(256.0, 448.0, 64.0), 0.0);
    // raised ground with a tunnel through it
    put("raised_ground", Vec3::new(0.0, -640.0, 0.0), 0.0);
    put("bore", Vec3::new(0.0, -640.0, 0.0), 0.0);
    // a pit, a ramp down into it and a passage leading off under the ground
    put("pit", Vec3::new(640.0, 0.0, -128.0), 0.0);
    put("ramp_down", Vec3::new(320.0, 0.0, -128.0), 0.0);
    put("underpass", Vec3::new(640.0, -448.0, -176.0), 0.0);

    let issues = validate::validate(&doc);
    for i in &issues {
        println!("{:?}: {}", i.severity, i.message);
    }
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("koth_showcase.yhmap"), project::save(&doc)).unwrap();
    std::fs::write(dir.join("koth_showcase.vmf"), export::to_vmf(&doc)).unwrap();
    println!("wrote {} ({} objects, {} issues)", dir.join("koth_showcase.yhmap").display(), doc.objects.len(), issues.len());
}
