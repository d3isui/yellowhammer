//! The ground under the map, and how deep it goes.
//!
//! With a depth of 0 the floor is a thin sealed slab at z = 0, as flat maps
//! have always had. With a depth, the sealed bottom drops down and the space
//! above it is filled with one solid block of ground that holes can cut into:
//! a pit or trench is a hole sunk into the ground, and a hole pushed sideways
//! under the surface is an underground tunnel with the ground as its roof.

use crate::catalog::mat;
use crate::document::*;
use crate::footprint::{self, Footprint, WALL};
use crate::geom::Vec3;
use crate::shapes::{FaceRole, Shape};

pub const HULL_GROUP: &str = "Hull";
pub const FLOOR_NAME: &str = "Floor";
pub const SEAL_NAME: &str = "Floor seal";

/// Named depths offered in the editor.
pub const DEPTHS: [(&str, f64); 4] = [("Flat (can't dig)", 0.0), ("Shallow", 128.0), ("Medium", 256.0), ("Deep", 512.0)];
/// Depth added automatically the first time something digs into a flat map.
pub const DEFAULT_DEPTH: f64 = 256.0;
pub const MAX_DEPTH: f64 = 1024.0;

pub fn depth_label(depth: f64) -> &'static str {
    DEPTHS
        .iter()
        .min_by(|a, b| (a.1 - depth).abs().total_cmp(&(b.1 - depth).abs()))
        .map(|d| d.0)
        .unwrap_or("Flat (can't dig)")
}

/// Is this the block of ground that holes may dig into?
pub fn is_ground(doc: &MapDocument, o: &MapObject) -> bool {
    doc.settings.ground_depth > 0.0 && o.group == HULL_GROUP && o.name == FLOOR_NAME
}

fn is_plain_rect(fp: &Footprint) -> bool {
    let ((x0, y0), (x1, y1)) = fp.bounds();
    fp.outline.len() == 4
        && footprint::convex_pieces(&fp.outline).len() == 1
        && fp.holes.is_empty()
        && fp.outline.iter().all(|p| (p.0 == x0 || p.0 == x1) && (p.1 == y0 || p.1 == y1))
}

/// Adds the floor (and the seal under it) for a map whose ground is `depth` deep.
pub fn build_floor(doc: &mut MapDocument, fp: &Footprint, depth: f64, floor: FaceMaterials) {
    let g = HULL_GROUP;
    let ((x0, y0), (x1, y1)) = fp.bounds();
    let (lo, hi) = (Vec3::new(x0 - WALL, y0 - WALL, 0.0), Vec3::new(x1 + WALL, y1 + WALL, 0.0));
    let surface = floor.for_role(FaceRole::Top).to_string();
    if depth <= 0.0 {
        // The floor follows the outline (one object, so it paints in one go);
        // for anything but a plain rectangle a hidden slab under the whole
        // box seals it from below.
        if is_plain_rect(fp) {
            doc.add(MapObject::box_brush(FLOOR_NAME, g, Vec3::new(lo.x, lo.y, -WALL), Vec3::new(hi.x, hi.y, 0.0), floor).locked());
        } else {
            doc.add(
                MapObject::box_brush(
                    SEAL_NAME,
                    g,
                    Vec3::new(lo.x, lo.y, -2.0 * WALL),
                    Vec3::new(hi.x, hi.y, -WALL),
                    FaceMaterials::all(mat::NODRAW),
                )
                .locked(),
            );
            doc.add(
                MapObject::brush(
                    FLOOR_NAME,
                    g,
                    Transform::at(Vec3::new(0.0, 0.0, -WALL)),
                    Shape::Prism {
                        pieces: footprint::convex_pieces(&fp.outline),
                        height: WALL,
                    },
                    floor,
                )
                .locked(),
            );
        }
        return;
    }
    // The seal's top is what you see at the bottom of a hole dug all the way down.
    doc.add(
        MapObject::box_brush(
            SEAL_NAME,
            g,
            Vec3::new(lo.x, lo.y, -depth - WALL),
            Vec3::new(hi.x, hi.y, -depth),
            FaceMaterials::all(mat::NODRAW).with(FaceRole::Top, surface),
        )
        .locked(),
    );
    doc.add(
        MapObject::brush(
            FLOOR_NAME,
            g,
            Transform::at(Vec3::new(0.0, 0.0, -depth)),
            Shape::Prism {
                pieces: footprint::convex_pieces(&fp.outline),
                height: depth,
            },
            floor,
        )
        .locked(),
    );
}

/// Changes how deep the ground goes: rebuilds the floor and its seal (keeping
/// the floor's look) and stretches the outer walls down to match.
pub fn set_depth(doc: &mut MapDocument, depth: f64) {
    let depth = (depth / 16.0).round().clamp(0.0, MAX_DEPTH / 16.0) * 16.0;
    let old = doc.settings.ground_depth;
    if (depth - old).abs() < 1e-9 {
        return;
    }
    let is_hull = |o: &MapObject| o.group == HULL_GROUP && o.locked;
    let floor = doc
        .objects
        .iter()
        .find(|o| is_hull(o) && o.name == FLOOR_NAME)
        .and_then(|o| match &o.kind {
            ObjectKind::Brush(b) => Some(b.materials.clone()),
            _ => None,
        })
        .unwrap_or_else(|| FaceMaterials::all(mat::NODRAW).with(FaceRole::Top, mat::DEV_ORANGE));
    doc.objects.retain(|o| !(is_hull(o) && (o.name == FLOOR_NAME || o.name == SEAL_NAME)));
    // outer walls start below the surface: move their bottoms
    let (old_bottom, new_bottom) = (-WALL - old, -WALL - depth);
    for o in doc.objects.iter_mut().filter(|o| is_hull(o)) {
        if (o.transform.origin.z - old_bottom).abs() > 1e-6 {
            continue;
        }
        if let ObjectKind::Brush(b) = &mut o.kind {
            let mut size = b.shape.size();
            size.z += old_bottom - new_bottom;
            b.shape.set_size(size);
            o.transform.origin.z = new_bottom;
        }
    }
    doc.settings.ground_depth = depth;
    let fp = doc.settings.plan_outline();
    build_floor(doc, &fp, depth, floor);
}

/// Makes sure there's ground to dig into. Returns true if it had to add some.
pub fn ensure_diggable(doc: &mut MapDocument) -> bool {
    if doc.settings.ground_depth > 0.0 {
        return false;
    }
    set_depth(doc, DEFAULT_DEPTH);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::carve;
    use crate::footprint::{MapShape, ShapeSpec};
    use crate::wizard::{try_generate, WizardConfig};

    fn hull_bottom(doc: &MapDocument) -> f64 {
        doc.objects
            .iter()
            .filter(|o| o.group == HULL_GROUP)
            .flat_map(|o| o.world_solids())
            .flat_map(|s| s.vertices)
            .map(|v| v.z)
            .fold(f64::INFINITY, f64::min)
    }

    #[test]
    fn depth_can_be_changed_back_and_forth() {
        for shape in [MapShape::Rectangle, MapShape::Cross, MapShape::T] {
            let cfg = WizardConfig {
                shape: ShapeSpec {
                    shape,
                    ..Default::default()
                },
                ground_depth: 0.0,
                ..Default::default()
            };
            let Ok(mut doc) = try_generate(&cfg) else { continue };
            let flat = doc.clone();
            set_depth(&mut doc, 256.0);
            assert_eq!(doc.settings.ground_depth, 256.0);
            assert_eq!(hull_bottom(&doc), -256.0 - WALL);
            // every wall still reaches from the seal's bottom up past the ground
            let floor = doc.objects.iter().find(|o| o.name == FLOOR_NAME).unwrap();
            assert!(is_ground(&doc, floor));
            assert_eq!(floor.transform.origin.z, -256.0);
            assert!(crate::validate::validate(&doc).iter().all(|i| i.severity != crate::validate::Severity::Error));
            set_depth(&mut doc, 0.0);
            let solids = |d: &MapDocument| {
                let mut v: Vec<String> = d.objects.iter().filter(|o| o.group == HULL_GROUP).map(|o| format!("{:?}", o.world_solids())).collect();
                v.sort();
                v
            };
            assert_eq!(solids(&doc), solids(&flat), "{shape:?}: going back to flat restores the hull");
        }
    }

    #[test]
    fn a_pit_is_a_hole_in_the_ground() {
        let mut doc = try_generate(&WizardConfig {
            ground_depth: 256.0,
            ..Default::default()
        })
        .unwrap();
        let pit = doc.add(
            MapObject::box_brush("Pit", "Layout", Vec3::new(400.0, -64.0, -128.0), Vec3::new(528.0, 64.0, 32.0), FaceMaterials::all("")).as_hole(),
        );
        let holes = carve::holes(&doc);
        let floor = doc.objects.iter().find(|o| o.name == FLOOR_NAME).unwrap();
        let pieces = carve::resolved(&doc, floor, &holes);
        assert!(pieces.len() >= 5, "ground split around the pit");
        // nothing solid is left where the pit is, and the ground under it remains
        let inside = |p: Vec3| {
            pieces.iter().any(|pc| {
                pc.poly.faces.iter().all(|f| {
                    let n = pc.poly.face_normal(f);
                    n.dot(p - pc.poly.vertices[f.indices[0]]) < -1e-6
                })
            })
        };
        assert!(!inside(Vec3::new(464.0, 0.0, -64.0)));
        assert!(inside(Vec3::new(464.0, 0.0, -200.0)));
        assert!(inside(Vec3::new(700.0, 0.0, -64.0)));
        // the pit's walls show the floor's surface, not nodraw
        let surface = match &floor.kind {
            ObjectKind::Brush(b) => b.materials.for_role(FaceRole::Top).to_string(),
            _ => unreachable!(),
        };
        let lined = pieces.iter().flat_map(|p| p.poly.faces.iter().zip(&p.mats)).filter(|(f, m)| f.role == FaceRole::Side && **m == surface).count();
        assert!(lined >= 4);
        // the seal and the walls are never cut
        for o in doc.objects.iter().filter(|o| o.group == HULL_GROUP && o.name != FLOOR_NAME) {
            assert_eq!(carve::resolved(&doc, o, &holes).len(), o.world_solids().len(), "{}", o.name);
        }
        assert!(doc.get(pit).unwrap().is_hole());
    }

    #[test]
    fn flat_maps_gain_ground_when_asked() {
        let mut doc = try_generate(&WizardConfig {
            ground_depth: 0.0,
            ..Default::default()
        })
        .unwrap();
        assert!(ensure_diggable(&mut doc));
        assert_eq!(doc.settings.ground_depth, DEFAULT_DEPTH);
        assert!(!ensure_diggable(&mut doc));
    }
}
