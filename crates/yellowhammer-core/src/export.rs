//! MapDocument -> `.vmf` text that VBSP (and Hammer) can read.

use crate::document::*;
use crate::geom::Vec3;
use crate::shapes::Polyhedron;
use vmf::Node;

struct Ids {
    next: u64,
}

impl Ids {
    fn next(&mut self) -> u64 {
        let v = self.next;
        self.next += 1;
        v
    }
}

/// Texture scale written to every face (Hammer's default).
pub const TEXTURE_SCALE: f64 = 0.25;

/// Texture axes aligned to the world, picked from the face normal's dominant
/// axis (what Hammer calls "world alignment"). The editor uses the same axes
/// to draw textures, so the viewport matches the game.
pub fn face_uv_axes(n: Vec3) -> (Vec3, Vec3) {
    let (ax, ay, az) = (n.x.abs(), n.y.abs(), n.z.abs());
    if az >= ax && az >= ay {
        (Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, -1.0, 0.0))
    } else if ax >= ay {
        (Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 0.0, -1.0))
    } else {
        (Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 0.0, -1.0))
    }
}

/// Texture coordinate (in texture widths/heights) of a world point on a face,
/// exactly as the engine computes it for our exported faces.
pub fn face_uv(world: Vec3, normal: Vec3, tex_w: f64, tex_h: f64) -> (f64, f64) {
    let (u, v) = face_uv_axes(normal);
    (
        world.dot(u) / TEXTURE_SCALE / tex_w.max(1.0),
        world.dot(v) / TEXTURE_SCALE / tex_h.max(1.0),
    )
}

fn uv_axes(n: Vec3) -> (String, String) {
    let (u, v) = face_uv_axes(n);
    let f = |a: Vec3| format!("[{} 0] {}", a.to_vmf(), TEXTURE_SCALE);
    (f(u), f(v))
}

/// Three points of a face's plane in the order VMF expects: clockwise when
/// viewed from outside the solid. Our faces are stored counter-clockwise, so
/// we walk them backwards.
pub fn plane_points(poly: &Polyhedron, face: &crate::shapes::Face) -> [Vec3; 3] {
    let p = poly.face_points(face);
    let n = p.len();
    // of the backwards-consecutive triples, use the least sliver-like one so
    // the plane is accurate even when some corners are nearly straight
    (0..n)
        .map(|i| [p[i], p[(i + n - 1) % n], p[(i + n - 2) % n]])
        .max_by(|a, b| {
            let area = |t: &[Vec3; 3]| (t[1] - t[0]).cross(t[2] - t[0]).length();
            area(a).total_cmp(&area(b))
        })
        .expect("face has points")
}

fn solid_node(ids: &mut Ids, piece: &crate::carve::Piece) -> Node {
    let poly = &piece.poly;
    let mut solid = Node::new("solid").prop("id", ids.next());
    for (face, material) in poly.faces.iter().zip(&piece.mats) {
        let [a, b, c] = plane_points(poly, face);
        let (u, v) = uv_axes(poly.face_normal(face));
        solid.add(
            Node::new("side")
                .prop("id", ids.next())
                .prop("plane", format!("{} {} {}", a.to_vmf_paren(), b.to_vmf_paren(), c.to_vmf_paren()))
                .prop("material", material.to_uppercase())
                .prop("uaxis", u)
                .prop("vaxis", v)
                .prop("rotation", 0)
                .prop("lightmapscale", 16)
                .prop("smoothing_groups", 0),
        );
    }
    solid.add(
        Node::new("editor")
            .prop("color", "0 180 220")
            .prop("visgroupshown", 1)
            .prop("visgroupautoshown", 1),
    );
    solid
}

fn connections(outputs: &[Output]) -> Option<Node> {
    if outputs.is_empty() {
        return None;
    }
    let mut c = Node::new("connections");
    for o in outputs {
        c.push_prop(
            &o.event,
            format!("{},{},{},{},{}", o.target, o.input, o.param, crate::geom::fmt_num(o.delay), o.times),
        );
    }
    Some(c)
}

/// Brush entities whose `origin` is their pivot (kept in step with the object).
fn moves_on_origin(class: &str) -> bool {
    matches!(class, "func_tracktrain" | "func_tanktrain" | "func_rotating" | "func_door_rotating")
}

fn editor_node(color: &str) -> Node {
    Node::new("editor")
        .prop("color", color)
        .prop("visgroupshown", 1)
        .prop("visgroupautoshown", 1)
}

/// Build the VMF as a list of top-level KeyValues blocks.
pub fn to_vmf_nodes(doc: &MapDocument) -> Vec<Node> {
    let mut ids = Ids { next: 2 };
    let s = &doc.settings;
    let mut nodes = Vec::new();

    nodes.push(
        Node::new("versioninfo")
            .prop("editorversion", 400)
            .prop("editorbuild", 8973)
            .prop("mapversion", 1)
            .prop("formatversion", 100)
            .prop("prefab", 0),
    );
    nodes.push(Node::new("visgroups"));
    nodes.push(
        Node::new("viewsettings")
            .prop("bSnapToGrid", 1)
            .prop("bShowGrid", 1)
            .prop("bShowLogicalGrid", 0)
            .prop("nGridSpacing", s.grid as i64)
            .prop("bShow3DGrid", 0),
    );

    let mut world = Node::new("world")
        .prop("id", 1)
        .prop("mapversion", 1)
        .prop("classname", "worldspawn")
        .prop("skyname", &s.skyname)
        .prop("maxpropscreenwidth", -1)
        .prop("detailvbsp", "detail.vbsp")
        .prop("detailmaterial", "detail/detailsprites");
    let mut entities = Vec::new();

    // Holes aren't built: they've already been cut out of the solids they
    // overlap. Rooms and tunnels that light themselves add their lights here.
    let holes = crate::carve::holes(doc);
    let auto_lights = crate::lights::auto_lights(doc);
    for obj in doc.objects.iter().chain(&auto_lights) {
        let t = &obj.transform;
        match &obj.kind {
            ObjectKind::Brush(b) if b.hole => {}
            ObjectKind::Brush(b) => {
                let solids: Vec<Node> = crate::carve::resolved(doc, obj, &holes).iter().map(|p| solid_node(&mut ids, p)).collect();
                if solids.is_empty() {
                    continue; // swallowed whole by a hole
                }
                match &b.class {
                    None => world.children.extend(solids),
                    Some(class) => {
                        let mut e = Node::new("entity").prop("id", ids.next()).prop("classname", class);
                        for (k, v) in &b.keyvalues {
                            if k.starts_with("yh_") {
                                continue; // editor-only settings
                            }
                            if k != "origin" || !moves_on_origin(class) {
                                e.push_prop(k, v);
                            }
                        }
                        // trains turn and ride the track about their origin
                        if moves_on_origin(class) {
                            e.push_prop("origin", t.origin.to_vmf());
                        }
                        if let Some(c) = connections(&b.outputs) {
                            e.add(c);
                        }
                        e.children.extend(solids);
                        e.add(editor_node("220 30 220"));
                        entities.push(e);
                    }
                }
            }
            ObjectKind::Prop(p) => {
                let class = obj.classname();
                let mut e = Node::new("entity").prop("id", ids.next()).prop("classname", &class);
                if let Some(name) = &p.targetname {
                    e.push_prop("targetname", name);
                }
                e.push_prop("model", &p.model);
                e.push_prop("skin", p.skin);
                e.push_prop("solid", if p.solid { 6 } else { 0 });
                if class == "prop_dynamic" {
                    e.push_prop("modelscale", crate::geom::fmt_num(t.scale));
                    e.push_prop("DisableBoneFollowers", 1);
                } else {
                    e.push_prop("disableshadows", 0);
                    e.push_prop("fademindist", -1);
                    e.push_prop("fadescale", 1);
                }
                e.push_prop("angles", t.angles.to_vmf());
                e.push_prop("origin", t.origin.to_vmf());
                e.add(editor_node("255 255 0"));
                entities.push(e);
            }
            ObjectKind::Entity(d) => {
                let mut e = Node::new("entity").prop("id", ids.next()).prop("classname", &d.classname);
                for (k, v) in &d.keyvalues {
                    e.push_prop(k, v);
                }
                e.push_prop("angles", t.angles.to_vmf());
                e.push_prop("origin", t.origin.to_vmf());
                if let Some(c) = connections(&d.outputs) {
                    e.add(c);
                }
                e.add(editor_node("220 30 220"));
                entities.push(e);
            }
        }
    }

    nodes.push(world);
    nodes.extend(entities);
    nodes.push(Node::new("cameras").prop("activecamera", -1));
    nodes.push(
        Node::new("cordon")
            .prop("mins", "(-1024 -1024 -1024)")
            .prop("maxs", "(1024 1024 1024)")
            .prop("active", 0),
    );
    nodes
}

pub fn to_vmf(doc: &MapDocument) -> String {
    vmf::write_document(&to_vmf_nodes(doc))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::Vec3;
    use crate::shapes::Shape;

    fn parse_plane(s: &str) -> [Vec3; 3] {
        let nums: Vec<f64> = s.replace(['(', ')'], " ").split_whitespace().map(|n| n.parse().unwrap()).collect();
        [
            Vec3::new(nums[0], nums[1], nums[2]),
            Vec3::new(nums[3], nums[4], nums[5]),
            Vec3::new(nums[6], nums[7], nums[8]),
        ]
    }

    /// Hammer writes the top of a 128-unit cube centred on the origin as
    /// "(-64 64 64) (64 64 64) (64 -64 64)". For that ordering the outward
    /// normal is (p3 - p1) x (p2 - p1). Check every plane we emit agrees.
    #[test]
    fn plane_winding_matches_hammer() {
        let hammer = parse_plane("(-64 64 64) (64 64 64) (64 -64 64)");
        let n = (hammer[2] - hammer[0]).cross(hammer[1] - hammer[0]);
        assert!(n.z > 0.0, "sanity: Hammer's top face normal should be +Z");

        let shapes = [
            Shape::Block {
                size: Vec3::new(128.0, 128.0, 128.0),
            },
            Shape::Ramp {
                size: Vec3::new(256.0, 128.0, 64.0),
            },
            Shape::Cylinder {
                radius: 64.0,
                height: 64.0,
                sides: 8,
            },
        ];
        for shape in shapes {
            let poly = &shape.solids()[0];
            let centroid = poly.vertices.iter().fold(Vec3::ZERO, |a, &b| a + b) * (1.0 / poly.vertices.len() as f64);
            for f in &poly.faces {
                let [a, b, c] = plane_points(poly, f);
                let n = (c - a).cross(b - a);
                assert!(n.dot(a - centroid) > 0.0, "{:?} {:?} plane faces inward", shape.kind_name(), f.role);
            }
        }
    }

    #[test]
    fn exports_and_reparses() {
        let doc = crate::wizard::generate(&crate::wizard::WizardConfig::default());
        let text = to_vmf(&doc);
        let root = vmf::parse(&text).expect("generated VMF must parse");
        let world = root.first_child("world").unwrap();
        assert_eq!(world.get("skyname"), Some("sky_tf2_04"));
        assert!(world.children_named("solid").count() >= 10);
        let classes: Vec<&str> = root.children_named("entity").filter_map(|e| e.get("classname")).collect();
        for needed in [
            "info_player_teamspawn",
            "func_respawnroom",
            "team_control_point",
            "trigger_capture_area",
            "tf_logic_koth",
            "light_environment",
        ] {
            assert!(classes.contains(&needed), "missing {needed}");
        }
        // every solid has at least 4 sides and unique ids
        let mut seen = std::collections::HashSet::new();
        for solid in world.children_named("solid") {
            assert!(solid.children_named("side").count() >= 4);
            for side in solid.children_named("side") {
                assert!(seen.insert(side.get("id").unwrap().to_string()));
            }
        }
    }

    #[test]
    fn connections_use_comma_format() {
        let doc = crate::wizard::generate(&crate::wizard::WizardConfig::default());
        let text = to_vmf(&doc);
        assert!(text.contains("\"OnCapTeam1\" \"tf_gamerules,SetRedKothClockActive,,0,-1\""));
    }

    #[test]
    fn intro_camera_is_exported_with_its_view() {
        let doc = crate::wizard::generate(&crate::wizard::WizardConfig::default());
        let cam = doc.objects.iter().find(|o| o.is_intro_camera()).unwrap();
        let vmf = to_vmf(&doc);
        let block = vmf
            .split("entity")
            .find(|b| b.contains("\"info_observer_point\""))
            .expect("camera exported");
        assert!(block.contains("\"defaultwelcome\" \"1\""), "{block}");
        assert!(
            block.contains(&format!("\"angles\" \"{}\"", cam.transform.angles.to_vmf())),
            "{block}"
        );
    }

    #[test]
    fn curved_shape_planes_face_outward() {
        let shapes = [
            Shape::Sphere {
                size: Vec3::new(256.0, 256.0, 256.0),
                sides: 16,
                rings: 8,
            },
            Shape::Arch {
                size: Vec3::new(256.0, 32.0, 256.0),
                thickness: 32.0,
                sides: 8,
            },
            Shape::Star {
                size: Vec3::new(256.0, 256.0, 32.0),
                points: 5,
                inner: 0.45,
            },
            Shape::SpiralStairs {
                size: Vec3::new(256.0, 256.0, 256.0),
                steps: 12,
                turn: 360.0,
            },
        ];
        for s in &shapes {
            for poly in s.solids() {
                for f in &poly.faces {
                    let [a, b, c] = plane_points(&poly, f);
                    // VMF planes are clockwise from outside: (b-a)x(c-a) points inward
                    let n = (b - a).cross(c - a).normalized();
                    assert!(n.dot(poly.face_normal(f)) < -0.99, "{s:?}");
                }
            }
        }
    }
    #[test]
    fn a_lit_room_with_a_door_exports_cleanly() {
        use crate::catalog::shape_presets;
        use crate::document::Transform;
        let mut doc = crate::wizard::generate(&crate::wizard::WizardConfig::default());
        doc.objects.retain(|o| o.group != "Layout"); // clear the cover out of the way
        let presets = shape_presets();
        let find = |k: &str| presets.iter().find(|p| p.key == k).unwrap();
        // a room off to one side, with a door through its -Y wall
        let at = Vec3::new(0.0, 600.0, 0.0);
        let room = doc.add(find("room").to_object(Transform::at(at)));
        let door = doc.add(find("door").to_object(Transform::at(Vec3::new(0.0, 600.0 - 192.0 + 8.0, 0.0))));
        assert!(doc.get(door).unwrap().is_hole());
        let before = to_vmf(&{
            let mut d = doc.clone();
            d.remove(door);
            d
        });
        let vmf = to_vmf(&doc);
        let solids = |t: &str| t.lines().filter(|l| l.trim() == "solid").count();
        // the door isn't a solid itself, and the wall it cuts became three pieces
        assert_eq!(solids(&vmf), solids(&before) + 2);
        let holes = crate::carve::holes(&doc);
        assert_eq!(crate::carve::resolved(&doc, doc.get(room).unwrap(), &holes).len(), 4 + 1 + 2);
        // the room lights itself (6 lights for 480 x 352 inside)
        let lights = |t: &str| t.matches("\"classname\" \"light\"").count();
        assert!(lights(&vmf) > lights(&to_vmf(&{
            let mut d = doc.clone();
            d.remove(room);
            d
        })));
        // editor-only keys never reach the VMF
        assert!(!vmf.contains("yh_light"));
        let issues = crate::validate::validate(&doc);
        assert!(issues.iter().all(|i| i.severity != crate::validate::Severity::Error), "{issues:?}");
        assert!(!issues.iter().any(|i| i.message.contains("is a hole")), "{issues:?}");
        // every exported plane is three distinct, non-collinear points
        for line in vmf.lines().filter(|l| l.contains("\"plane\"")) {
            let [a, b, c] = parse_plane(line.split('"').nth(3).unwrap());
            assert!((b - a).cross(c - a).length() > 1e-3, "degenerate plane: {line}");
        }
    }

    #[test]
    fn a_hole_touching_nothing_is_reported() {
        let mut doc = crate::wizard::generate(&crate::wizard::WizardConfig {
            ground_depth: 0.0,
            ..Default::default()
        });
        doc.objects.retain(|o| o.group != "Layout");
        let presets = crate::catalog::shape_presets();
        let pit = presets.iter().find(|p| p.key == "pit").unwrap();
        let id = doc.add(pit.to_object(crate::document::Transform::at(Vec3::new(500.0, 300.0, -128.0))));
        let msgs: Vec<String> = crate::validate::validate(&doc).into_iter().filter(|i| i.object == Some(id)).map(|i| i.message).collect();
        assert!(msgs.iter().any(|m| m.contains("digs below the floor")), "{msgs:?}");
        // with ground to dig in, it's fine
        crate::ground::set_depth(&mut doc, 256.0);
        assert!(crate::validate::validate(&doc).iter().all(|i| i.object != Some(id)));
    }
}
