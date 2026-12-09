//! Saving and loading Yellowhammer projects (`.yhmap`, KeyValues text).
//!
//! The project file keeps editor-level information (groups, locked objects,
//! shape parameters) that would be lost in a VMF. The VMF is always
//! regenerated from it on export.

use crate::document::*;
use crate::geom::{Aabb, Angles, Vec3};
use crate::shapes::{FaceRole, Shape};
use vmf::Node;

pub const FORMAT_VERSION: u32 = 2;

fn v3(s: Option<&str>) -> Result<Vec3, String> {
    let s = s.ok_or("missing vector")?;
    let n: Vec<f64> = s
        .split_whitespace()
        .map(|x| x.parse::<f64>().map_err(|e| e.to_string()))
        .collect::<Result<_, _>>()?;
    if n.len() != 3 {
        return Err(format!("bad vector '{s}'"));
    }
    Ok(Vec3::new(n[0], n[1], n[2]))
}

/// "x y x y ..." -> points.
fn points2(s: Option<&str>) -> Result<Vec<(f64, f64)>, String> {
    let n: Vec<f64> = s
        .unwrap_or("")
        .split_whitespace()
        .map(|x| x.parse::<f64>().map_err(|e| e.to_string()))
        .collect::<Result<_, _>>()?;
    if !n.len().is_multiple_of(2) {
        return Err("odd number of coordinates".into());
    }
    Ok(n.chunks(2).map(|c| (c[0], c[1])).collect())
}

fn points_text(p: &[(f64, f64)]) -> String {
    p.iter()
        .map(|(x, y)| format!("{} {}", crate::geom::fmt_num(*x), crate::geom::fmt_num(*y)))
        .collect::<Vec<_>>()
        .join(" ")
}

fn num<T: std::str::FromStr>(n: &Node, k: &str) -> Result<T, String> {
    n.get(k).ok_or(format!("missing '{k}'"))?.parse().map_err(|_| format!("bad '{k}'"))
}

/// File name and settings of the shapes that are saved as size + fields.
fn shape_fields(s: &Shape) -> (&'static str, Vec<(&'static str, String)>) {
    let f = |v: &dyn std::fmt::Display| v.to_string();
    match s {
        Shape::Sphere { sides, rings, .. } => ("sphere", vec![("sides", f(sides)), ("rings", f(rings))]),
        Shape::Dome { sides, rings, .. } => ("dome", vec![("sides", f(sides)), ("rings", f(rings))]),
        Shape::Cone { sides, .. } => ("cone", vec![("sides", f(sides))]),
        Shape::Hill { sides, rings, flat, .. } => ("hill", vec![("sides", f(sides)), ("rings", f(rings)), ("flat", f(flat))]),
        Shape::Roof { .. } => ("roof", vec![]),
        Shape::Arch { thickness, sides, .. } => ("arch", vec![("thickness", f(thickness)), ("sides", f(sides))]),
        Shape::QuarterPipe { sides, .. } => ("quarter_pipe", vec![("sides", f(sides))]),
        Shape::CurvedWall { thickness, sides, .. } => ("curved_wall", vec![("thickness", f(thickness)), ("sides", f(sides))]),
        Shape::Tube { thickness, sides, .. } => ("tube", vec![("thickness", f(thickness)), ("sides", f(sides))]),
        Shape::RoundedBlock { radius, sides, .. } => ("rounded_block", vec![("radius", f(radius)), ("sides", f(sides))]),
        Shape::Star { points, inner, .. } => ("star", vec![("points", f(points)), ("inner", f(inner))]),
        Shape::SpiralStairs { steps, turn, .. } => ("spiral_stairs", vec![("steps", f(steps)), ("turn", f(turn))]),
        Shape::Prism { pieces, height } => (
            "prism",
            vec![
                ("height", f(height)),
                ("pieces", pieces.iter().map(|p| points_text(p)).collect::<Vec<_>>().join(" ; ")),
            ],
        ),
        Shape::Room {
            wall,
            floor,
            ceiling,
            open,
            ..
        } => (
            "room",
            vec![
                ("wall", f(wall)),
                ("floor", f(&(*floor as u8))),
                ("ceiling", f(&(*ceiling as u8))),
                ("open", f(open)),
            ],
        ),
        Shape::Vault { sides, .. } => ("vault", vec![("sides", f(sides))]),
        Shape::Overhang { .. } => ("overhang", vec![]),
        Shape::Block { .. } | Shape::Ramp { .. } | Shape::Stairs { .. } | Shape::Cylinder { .. } => unreachable!("saved explicitly"),
    }
}

fn shape_from_fields(kind: &str, b: &Node) -> Result<Shape, String> {
    if kind == "prism" {
        return Ok(Shape::Prism {
            pieces: b
                .get("pieces")
                .unwrap_or("")
                .split(';')
                .map(|p| points2(Some(p)))
                .collect::<Result<_, _>>()?,
            height: num(b, "height")?,
        });
    }
    let size = v3(b.get("size"))?;
    Ok(match kind {
        "sphere" => Shape::Sphere {
            size,
            sides: num(b, "sides")?,
            rings: num(b, "rings")?,
        },
        "dome" => Shape::Dome {
            size,
            sides: num(b, "sides")?,
            rings: num(b, "rings")?,
        },
        "cone" => Shape::Cone {
            size,
            sides: num(b, "sides")?,
        },
        "hill" => Shape::Hill {
            size,
            sides: num(b, "sides")?,
            rings: num(b, "rings")?,
            flat: num(b, "flat")?,
        },
        "roof" => Shape::Roof { size },
        "arch" => Shape::Arch {
            size,
            thickness: num(b, "thickness")?,
            sides: num(b, "sides")?,
        },
        "quarter_pipe" => Shape::QuarterPipe {
            size,
            sides: num(b, "sides")?,
        },
        "curved_wall" => Shape::CurvedWall {
            size,
            thickness: num(b, "thickness")?,
            sides: num(b, "sides")?,
        },
        "tube" => Shape::Tube {
            size,
            thickness: num(b, "thickness")?,
            sides: num(b, "sides")?,
        },
        "rounded_block" => Shape::RoundedBlock {
            size,
            radius: num(b, "radius")?,
            sides: num(b, "sides")?,
        },
        "star" => Shape::Star {
            size,
            points: num(b, "points")?,
            inner: num(b, "inner")?,
        },
        "spiral_stairs" => Shape::SpiralStairs {
            size,
            steps: num(b, "steps")?,
            turn: num(b, "turn")?,
        },
        "room" => Shape::Room {
            size,
            wall: num(b, "wall")?,
            floor: b.get("floor") != Some("0"),
            ceiling: b.get("ceiling") != Some("0"),
            open: num(b, "open").unwrap_or(0),
        },
        "overhang" => Shape::Overhang { size },
        "vault" => Shape::Vault {
            size,
            sides: num(b, "sides")?,
        },
        other => return Err(format!("unknown shape '{other}' (this project needs a newer Yellowhammer)")),
    })
}

fn role_key(r: FaceRole) -> &'static str {
    match r {
        FaceRole::Top => "top",
        FaceRole::Bottom => "bottom",
        FaceRole::PosX => "+x",
        FaceRole::NegX => "-x",
        FaceRole::PosY => "+y",
        FaceRole::NegY => "-y",
        FaceRole::Slope => "slope",
        FaceRole::Side => "side",
    }
}

fn role_from(s: &str) -> Option<FaceRole> {
    Some(match s {
        "top" => FaceRole::Top,
        "bottom" => FaceRole::Bottom,
        "+x" => FaceRole::PosX,
        "-x" => FaceRole::NegX,
        "+y" => FaceRole::PosY,
        "-y" => FaceRole::NegY,
        "slope" => FaceRole::Slope,
        "side" => FaceRole::Side,
        _ => return None,
    })
}

fn kvs_node(kvs: &[(String, String)]) -> Node {
    let mut n = Node::new("keyvalues");
    for (k, v) in kvs {
        n.push_prop(k, v);
    }
    n
}

fn outputs_node(outs: &[Output]) -> Node {
    let mut n = Node::new("outputs");
    for o in outs {
        n.add(
            Node::new("output")
                .prop("event", &o.event)
                .prop("target", &o.target)
                .prop("input", &o.input)
                .prop("param", &o.param)
                .prop("delay", o.delay)
                .prop("times", o.times),
        );
    }
    n
}

fn read_kvs(n: Option<&Node>) -> Vec<(String, String)> {
    n.map(|n| n.props.clone()).unwrap_or_default()
}

fn read_outputs(n: Option<&Node>) -> Result<Vec<Output>, String> {
    let Some(n) = n else { return Ok(Vec::new()) };
    n.children_named("output")
        .map(|o| {
            Ok(Output {
                event: o.get("event").unwrap_or_default().into(),
                target: o.get("target").unwrap_or_default().into(),
                input: o.get("input").unwrap_or_default().into(),
                param: o.get("param").unwrap_or_default().into(),
                delay: num(o, "delay").unwrap_or(0.0),
                times: num(o, "times").unwrap_or(-1),
            })
        })
        .collect()
}

/// Project file extension.
pub const EXTENSION: &str = "yhmap";

/// Is this a project file extension (current, or `mapsmith` from before the rename)?
pub fn is_project_ext(e: &std::ffi::OsStr) -> bool {
    e == EXTENSION || e == "mapsmith"
}

pub fn save(doc: &MapDocument) -> String {
    let s = &doc.settings;
    let mut root = Node::new("yellowhammer").prop("version", FORMAT_VERSION);
    root.add(
        Node::new("settings")
            .prop("name", &s.name)
            .prop("mode", s.mode.key())
            .prop("skyname", &s.skyname)
            .prop("lighting", &s.lighting)
            .prop("bounds_min", s.bounds.min.to_vmf())
            .prop("bounds_max", s.bounds.max.to_vmf())
            .prop("grid", s.grid)
            .prop("ground_depth", s.ground_depth),
    );
    if !s.footprint.is_empty() {
        let mut f = Node::new("footprint").prop("outline", points_text(&s.footprint.outline));
        for h in &s.footprint.holes {
            f.push_prop("hole", points_text(h));
        }
        root.children.last_mut().expect("settings node").add(f);
    }
    for o in &doc.objects {
        let t = &o.transform;
        let mut n = Node::new("object")
            .prop("id", o.id)
            .prop("name", &o.name)
            .prop("group", &o.group)
            .prop("locked", o.locked as u8)
            .prop("set", o.set)
            .prop("origin", t.origin.to_vmf())
            .prop("angles", t.angles.to_vmf())
            .prop("scale", t.scale);
        match &o.kind {
            ObjectKind::Brush(b) => {
                let mut bn = Node::new("brush").prop("material", &b.materials.base);
                match &b.shape {
                    Shape::Block { size } => {
                        bn.push_prop("shape", "block");
                        bn.push_prop("size", size.to_vmf());
                    }
                    Shape::Ramp { size } => {
                        bn.push_prop("shape", "ramp");
                        bn.push_prop("size", size.to_vmf());
                    }
                    Shape::Stairs { size, steps } => {
                        bn.push_prop("shape", "stairs");
                        bn.push_prop("size", size.to_vmf());
                        bn.push_prop("steps", steps);
                    }
                    Shape::Cylinder { radius, height, sides } => {
                        bn.push_prop("shape", "cylinder");
                        bn.push_prop("radius", radius);
                        bn.push_prop("height", height);
                        bn.push_prop("sides", sides);
                    }
                    other => {
                        // the newer shapes: size plus named settings
                        let (kind, fields) = shape_fields(other);
                        bn.push_prop("shape", kind);
                        bn.push_prop("size", other.size().to_vmf());
                        for (k, v) in fields {
                            bn.push_prop(k, v);
                        }
                    }
                }
                if let Some(c) = &b.class {
                    bn.push_prop("class", c);
                }
                if b.hole {
                    bn.push_prop("hole", 1);
                }
                let mut ov = Node::new("faces");
                for (r, m) in &b.materials.overrides {
                    ov.push_prop(role_key(*r), m);
                }
                bn.add(ov);
                bn.add(kvs_node(&b.keyvalues));
                bn.add(outputs_node(&b.outputs));
                n.add(bn);
            }
            ObjectKind::Prop(p) => {
                let mut pn = Node::new("prop")
                    .prop("model", &p.model)
                    .prop("skin", p.skin)
                    .prop("solid", p.solid as u8)
                    .prop("dynamic", p.dynamic as u8);
                if let Some(tn) = &p.targetname {
                    pn.push_prop("targetname", tn);
                }
                n.add(pn);
            }
            ObjectKind::Entity(e) => {
                let mut en = Node::new("entity").prop("classname", &e.classname);
                en.add(kvs_node(&e.keyvalues));
                en.add(outputs_node(&e.outputs));
                n.add(en);
            }
        }
        root.add(n);
    }
    root.to_text()
}

pub fn load(text: &str) -> Result<MapDocument, String> {
    let file = vmf::parse(text).map_err(|e| e.to_string())?;
    // (projects saved before the rename used "mapsmith")
    let root = file
        .first_child("yellowhammer")
        .or_else(|| file.first_child("mapsmith"))
        .ok_or("not a Yellowhammer project")?;
    let ver: u32 = num(root, "version")?;
    if ver > FORMAT_VERSION {
        return Err(format!("project was saved by a newer Yellowhammer (format {ver})"));
    }
    let s = root.first_child("settings").ok_or("missing settings")?;
    let settings = MapSettings {
        name: s.get("name").unwrap_or("untitled").into(),
        mode: GameMode::from_key(s.get("mode").unwrap_or("koth")).ok_or("unknown mode")?,
        skyname: s.get("skyname").unwrap_or("sky_tf2_04").into(),
        lighting: s.get("lighting").unwrap_or("day").into(),
        bounds: Aabb::new(v3(s.get("bounds_min"))?, v3(s.get("bounds_max"))?),
        grid: num(s, "grid").unwrap_or(16.0),
        ground_depth: num(s, "ground_depth").unwrap_or(0.0),
        footprint: match s.first_child("footprint") {
            Some(f) => crate::footprint::Footprint {
                outline: points2(f.get("outline"))?,
                holes: f
                    .props
                    .iter()
                    .filter(|(k, _)| k == "hole")
                    .map(|(_, v)| points2(Some(v)))
                    .collect::<Result<_, _>>()?,
            },
            None => crate::footprint::Footprint::default(),
        },
    };
    let mut doc = MapDocument::new(settings);
    for o in root.children_named("object") {
        let a = v3(o.get("angles"))?;
        let transform = Transform {
            origin: v3(o.get("origin"))?,
            angles: Angles::new(a.x, a.y, a.z),
            scale: num(o, "scale").unwrap_or(1.0),
        };
        let kind = if let Some(b) = o.first_child("brush") {
            let shape = match b.get("shape").unwrap_or("block") {
                "block" => Shape::Block { size: v3(b.get("size"))? },
                "ramp" => Shape::Ramp { size: v3(b.get("size"))? },
                "stairs" => Shape::Stairs {
                    size: v3(b.get("size"))?,
                    steps: num(b, "steps")?,
                },
                "cylinder" => Shape::Cylinder {
                    radius: num(b, "radius")?,
                    height: num(b, "height")?,
                    sides: num(b, "sides")?,
                },
                other => shape_from_fields(other, b)?,
            };
            let hole = b.get("hole") == Some("1");
            // (a hole's empty material means "line the cut with whatever it cuts")
            let default_material = if hole { "" } else { crate::catalog::mat::DEV_GREY };
            let mut materials = FaceMaterials::all(b.get("material").unwrap_or(default_material));
            if let Some(f) = b.first_child("faces") {
                for (k, m) in &f.props {
                    if let Some(r) = role_from(k) {
                        materials = materials.with(r, m.clone());
                    }
                }
            }
            ObjectKind::Brush(BrushData {
                shape,
                materials,
                class: b.get("class").map(String::from),
                keyvalues: read_kvs(b.first_child("keyvalues")),
                outputs: read_outputs(b.first_child("outputs"))?,
                hole,
            })
        } else if let Some(p) = o.first_child("prop") {
            ObjectKind::Prop(PropData {
                model: p.get("model").ok_or("prop without model")?.into(),
                skin: num(p, "skin").unwrap_or(0),
                solid: p.get("solid") != Some("0"),
                dynamic: p.get("dynamic") == Some("1"),
                targetname: p.get("targetname").map(String::from),
            })
        } else if let Some(e) = o.first_child("entity") {
            ObjectKind::Entity(EntityData {
                classname: e.get("classname").ok_or("entity without classname")?.into(),
                keyvalues: read_kvs(e.first_child("keyvalues")),
                outputs: read_outputs(e.first_child("outputs"))?,
            })
        } else {
            return Err("object without brush/prop/entity".into());
        };
        doc.insert_with_id(MapObject {
            id: num(o, "id")?,
            name: o.get("name").unwrap_or("").into(),
            transform,
            kind,
            group: o.get("group").unwrap_or("Ungrouped").into(),
            locked: o.get("locked") == Some("1"),
            set: num(o, "set").unwrap_or(0),
        });
    }
    Ok(doc)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wizard::{generate, Layout, WizardConfig};

    #[test]
    fn roundtrip_preserves_document() {
        for layout in Layout::ALL {
            for mode in [GameMode::Koth, GameMode::Ctf] {
                let doc = generate(&WizardConfig {
                    layout,
                    mode,
                    ..Default::default()
                });
                let text = save(&doc);
                let back = load(&text).unwrap();
                assert_eq!(back.settings, doc.settings);
                assert_eq!(back.objects.len(), doc.objects.len());
                for (a, b) in doc.objects.iter().zip(&back.objects) {
                    assert_eq!(a, b, "object {} differs", a.name);
                }
                // and the exported VMF is identical
                assert_eq!(crate::export::to_vmf(&doc), crate::export::to_vmf(&back));
            }
        }
    }

    #[test]
    fn every_shape_preset_saves_and_loads() {
        let mut doc = generate(&WizardConfig::default());
        for (i, p) in crate::catalog::shape_presets().into_iter().enumerate() {
            let at = Transform::at(crate::geom::Vec3::new(i as f64 * 64.0 - 600.0, 0.0, 0.0));
            let mut o = MapObject::brush(p.label, "Placed", at, p.shape, p.materials);
            if let Some(c) = p.class {
                o = o.as_brush_entity(c, &[], vec![]);
            }
            doc.add(o);
        }
        let back = load(&save(&doc)).unwrap();
        for (a, b) in doc.objects.iter().zip(&back.objects) {
            assert_eq!(a, b, "{} differs", a.name);
        }
        assert_eq!(crate::export::to_vmf(&doc), crate::export::to_vmf(&back));
    }
}

#[cfg(test)]
mod legacy_tests {
    use super::*;

    #[test]
    fn projects_saved_as_mapsmith_still_load() {
        let doc = crate::wizard::generate(&crate::wizard::WizardConfig::default());
        let old = save(&doc).replacen("yellowhammer", "mapsmith", 1);
        assert!(old.starts_with("mapsmith"));
        let back = load(&old).unwrap();
        assert_eq!(back.objects.len(), doc.objects.len());
        assert!(is_project_ext(std::ffi::OsStr::new("mapsmith")) && is_project_ext(std::ffi::OsStr::new("yhmap")));
    }
}
