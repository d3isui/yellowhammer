//! Holes: shapes that cut openings in whatever solid geometry they overlap.
//!
//! A brush marked as a hole is never exported itself. Instead, every solid
//! brush it overlaps is split into the convex pieces that remain around the
//! hole (Source brushes must be convex). That one mechanism gives doors and
//! windows (a box hole in a wall), tunnels (a vault-shaped hole through a hill
//! or the ground) and pits and trenches (holes sunk into the ground).
//!
//! The same resolved pieces are used for export, validation, the viewport and
//! picking, so what you see and click is what the game gets.

use crate::catalog::mat;
use crate::document::{MapDocument, MapObject, ObjectKind};
use crate::geom::{Aabb, Vec3};
use crate::shapes::{Face, FaceRole, Polyhedron};

/// A convex solid with a material on every face.
#[derive(Debug, Clone, PartialEq)]
pub struct Piece {
    pub poly: Polyhedron,
    /// One material per face of `poly`.
    pub mats: Vec<String>,
}

impl Piece {
    pub fn bounds(&self) -> Aabb {
        self.poly.bounds()
    }
}

/// A hole, ready to cut with.
#[derive(Debug, Clone)]
pub struct Hole {
    pub id: u64,
    pub solids: Vec<Polyhedron>,
    pub bounds: Aabb,
    /// Material for the faces the hole exposes. `None`: whatever it cuts.
    pub lining: Option<String>,
}

const EPS: f64 = 1e-5;

fn role_for(n: Vec3) -> FaceRole {
    if n.z > 0.7 {
        FaceRole::Top
    } else if n.z < -0.7 {
        FaceRole::Bottom
    } else {
        FaceRole::Side
    }
}

/// Builds a piece from loose face polygons, merging shared corners.
fn assemble(faces: Vec<(Vec<Vec3>, FaceRole, String)>) -> Option<Piece> {
    let mut vertices: Vec<Vec3> = Vec::new();
    let index = |p: Vec3, vertices: &mut Vec<Vec3>| -> usize {
        match vertices.iter().position(|v| (*v - p).length() < 1e-4) {
            Some(i) => i,
            None => {
                vertices.push(p);
                vertices.len() - 1
            }
        }
    };
    let mut out_faces = Vec::new();
    let mut mats = Vec::new();
    for (pts, role, m) in faces {
        let mut idx: Vec<usize> = Vec::new();
        for p in pts {
            let i = index(p, &mut vertices);
            if idx.last() != Some(&i) {
                idx.push(i);
            }
        }
        if idx.len() > 1 && idx.first() == idx.last() {
            idx.pop();
        }
        if idx.len() < 3 {
            continue;
        }
        let f = Face { indices: idx, role };
        // drop faces squashed to a line
        let probe = Polyhedron {
            vertices: vertices.clone(),
            faces: vec![f.clone()],
        };
        let pts = probe.face_points(&f);
        let area: f64 = (1..pts.len() - 1).map(|k| (pts[k] - pts[0]).cross(pts[k + 1] - pts[0]).length()).sum();
        if area < 1e-3 {
            continue;
        }
        out_faces.push(f);
        mats.push(m);
    }
    (out_faces.len() >= 4).then_some(Piece {
        poly: Polyhedron {
            vertices,
            faces: out_faces,
        },
        mats,
    })
}

/// One side of a split: the part of `piece` where `sign * (n.x - d) >= 0`.
fn keep_side(piece: &Piece, n: Vec3, d: f64, sign: f64, cap: &str) -> Option<Piece> {
    let dist = |p: Vec3| sign * (n.dot(p) - d);
    let mut faces = Vec::new();
    let mut cut: Vec<Vec3> = Vec::new();
    for (f, m) in piece.poly.faces.iter().zip(&piece.mats) {
        let pts = piece.poly.face_points(f);
        let mut out: Vec<Vec3> = Vec::new();
        for i in 0..pts.len() {
            let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
            let (da, db) = (dist(a), dist(b));
            if da >= -EPS {
                out.push(a);
                if da.abs() <= EPS {
                    cut.push(a);
                }
            }
            if (da > EPS && db < -EPS) || (da < -EPS && db > EPS) {
                let p = a + (b - a) * (da / (da - db));
                out.push(p);
                cut.push(p);
            }
        }
        if out.len() >= 3 {
            faces.push((out, f.role, m.clone()));
        }
    }
    // the new face where the plane went through
    let mut ring: Vec<Vec3> = Vec::new();
    for p in cut {
        if !ring.iter().any(|q| (*q - p).length() < 1e-4) {
            ring.push(p);
        }
    }
    if ring.len() >= 3 {
        let out_n = n * -sign; // this part's cap faces the other part
        let c = ring.iter().fold(Vec3::ZERO, |a, &b| a + b) * (1.0 / ring.len() as f64);
        let helper = if out_n.z.abs() < 0.9 { Vec3::UP } else { Vec3::new(1.0, 0.0, 0.0) };
        let u = helper.cross(out_n).normalized();
        let v = out_n.cross(u);
        ring.sort_by(|a, b| {
            let ang = |p: &Vec3| (*p - c).dot(v).atan2((*p - c).dot(u));
            ang(a).total_cmp(&ang(b))
        });
        faces.push((ring, role_for(out_n), cap.to_string()));
    }
    assemble(faces)
}

/// Splits a piece by the plane `n.x = d`. Returns (front, back): the parts on
/// the `n` side and the other side. New faces get `cap_front` / `cap_back`.
pub fn split(piece: &Piece, n: Vec3, d: f64, cap_front: &str, cap_back: &str) -> (Option<Piece>, Option<Piece>) {
    let (mut any_front, mut any_back) = (false, false);
    for v in &piece.poly.vertices {
        let s = n.dot(*v) - d;
        any_front |= s > EPS;
        any_back |= s < -EPS;
    }
    match (any_front, any_back) {
        (true, false) => (Some(piece.clone()), None),
        (false, true) => (None, Some(piece.clone())),
        (false, false) => (None, None),
        (true, true) => (keep_side(piece, n, d, 1.0, cap_front), keep_side(piece, n, d, -1.0, cap_back)),
    }
}

/// Volume of a convex polyhedron.
pub fn volume(p: &Polyhedron) -> f64 {
    let mut v = 0.0;
    for f in &p.faces {
        let pts = p.face_points(f);
        for k in 1..pts.len() - 1 {
            v += pts[0].dot(pts[k].cross(pts[k + 1]));
        }
    }
    (v / 6.0).abs()
}

fn planes(p: &Polyhedron) -> Vec<(Vec3, f64)> {
    p.faces
        .iter()
        .map(|f| {
            let n = p.face_normal(f);
            (n, n.dot(p.vertices[f.indices[0]]))
        })
        .collect()
}

/// Cuts the convex `hole` out of `piece`. `None` if they don't overlap (the
/// piece should be kept as it is); otherwise the pieces that are left.
pub fn carve(piece: &Piece, hole: &Polyhedron, lining: &str) -> Option<Vec<Piece>> {
    let planes = planes(hole);
    // do they share any volume?
    let mut inside = piece.clone();
    for (n, d) in &planes {
        inside = split(&inside, *n, *d, mat::NODRAW, mat::NODRAW).1?;
    }
    if volume(&inside.poly) < 1.0 {
        return None;
    }
    let mut out = Vec::new();
    let mut cur = piece.clone();
    for (n, d) in &planes {
        // the part outside this face of the hole stays; its new face looks
        // into the hole. The part inside carries on to the next face.
        let (front, back) = split(&cur, *n, *d, lining, mat::NODRAW);
        if let Some(f) = front {
            if volume(&f.poly) >= 0.5 {
                out.push(f);
            }
        }
        match back {
            Some(b) => cur = b,
            None => break,
        }
    }
    Some(out)
}

/// Can holes cut this object? Solid world geometry and detail brushes, but
/// not the sealed hull (walls, sky, the seal under the ground), other holes,
/// or trigger/clip volumes.
pub fn can_be_cut(doc: &MapDocument, o: &MapObject) -> bool {
    let ObjectKind::Brush(b) = &o.kind else { return false };
    if b.hole || !(b.class.is_none() || b.class.as_deref() == Some("func_detail")) {
        return false;
    }
    if o.locked {
        return crate::ground::is_ground(doc, o);
    }
    !crate::document::FaceMaterials::is_tool(&b.materials.base) || !b.materials.overrides.is_empty()
}

/// Every hole in the map.
pub fn holes(doc: &MapDocument) -> Vec<Hole> {
    doc.objects
        .iter()
        .filter_map(|o| {
            let ObjectKind::Brush(b) = &o.kind else { return None };
            if !b.hole {
                return None;
            }
            let solids = o.world_solids();
            let bounds = Aabb::from_points(solids.iter().flat_map(|s| s.vertices.iter().copied()))?;
            let lining = (!b.materials.base.is_empty()).then(|| b.materials.base.clone());
            Some(Hole {
                id: o.id,
                solids,
                bounds,
                lining,
            })
        })
        .collect()
}

/// What a hole belongs to: the movable thing it cuts the most out of (a door
/// belongs to its wall, a tunnel to its hill). `None` for a hole that only
/// cuts the ground, or nothing. When that thing moves, the hole should too.
pub fn host(doc: &MapDocument, hole: crate::document::ObjectId) -> Option<crate::document::ObjectId> {
    let all = holes(doc);
    let h = all.iter().find(|h| h.id == hole)?;
    let one = std::slice::from_ref(h);
    let total = |pieces: &[Piece]| pieces.iter().map(|p| volume(&p.poly)).sum::<f64>();
    let mut best: Option<(crate::document::ObjectId, f64)> = None;
    for o in doc.objects.iter().filter(|o| !o.locked && can_be_cut(doc, o)) {
        let plain = plain_pieces(o);
        let Some(bounds) = Aabb::from_points(plain.iter().flat_map(|p| p.poly.vertices.iter().copied())) else { continue };
        if !bounds.intersects(&h.bounds) {
            continue;
        }
        let removed = total(&plain) - total(&resolved(doc, o, one));
        if removed > 1.0 && best.is_none_or(|(_, most)| removed > most) {
            best = Some((o.id, removed));
        }
    }
    best.map(|b| b.0)
}

/// An object's solids before any cutting, with their materials.
pub fn plain_pieces(o: &MapObject) -> Vec<Piece> {
    let ObjectKind::Brush(b) = &o.kind else { return vec![] };
    o.world_solids()
        .into_iter()
        .map(|poly| {
            let mats = poly.faces.iter().map(|f| b.materials.for_role(f.role).to_string()).collect();
            Piece { poly, mats }
        })
        .collect()
}

/// An object's solids as they end up in the game: with every overlapping
/// hole cut out. Holes themselves, props and entities resolve to nothing.
pub fn resolved(doc: &MapDocument, o: &MapObject, holes: &[Hole]) -> Vec<Piece> {
    let ObjectKind::Brush(b) = &o.kind else { return vec![] };
    if b.hole {
        return vec![];
    }
    let mut pieces = plain_pieces(o);
    if holes.is_empty() || !can_be_cut(doc, o) {
        return pieces;
    }
    let Some(bounds) = Aabb::from_points(pieces.iter().flat_map(|p| p.poly.vertices.iter().copied())) else {
        return pieces;
    };
    let roles = b.face_roles();
    let own = b.materials.visible_material(&roles).to_string();
    for h in holes.iter().filter(|h| h.bounds.intersects(&bounds)) {
        let lining = h.lining.as_deref().unwrap_or(&own);
        for hs in &h.solids {
            let hb = hs.bounds();
            let mut next = Vec::with_capacity(pieces.len());
            for p in pieces {
                if !p.bounds().intersects(&hb) {
                    next.push(p);
                    continue;
                }
                match carve(&p, hs, lining) {
                    None => next.push(p),
                    Some(left) => next.extend(left),
                }
            }
            pieces = next;
        }
    }
    pieces
}

/// Which holes overlap this object (for knowing when to redraw it).
pub fn holes_touching<'a>(bounds: &Aabb, holes: &'a [Hole]) -> impl Iterator<Item = &'a Hole> + 'a {
    let b = *bounds;
    holes.iter().filter(move |h| h.bounds.intersects(&b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{FaceMaterials, MapSettings, Transform};
    use crate::shapes::Shape;

    fn piece(min: Vec3, max: Vec3) -> Piece {
        let poly = Polyhedron::aabb(min, max);
        let mats = poly.faces.iter().map(|_| "wall".to_string()).collect();
        Piece { poly, mats }
    }

    fn well_formed(p: &Piece) {
        assert_eq!(p.poly.faces.len(), p.mats.len());
        let c = p.poly.vertices.iter().fold(Vec3::ZERO, |a, &b| a + b) * (1.0 / p.poly.vertices.len() as f64);
        for f in &p.poly.faces {
            assert!(f.indices.len() >= 3);
            let n = p.poly.face_normal(f);
            let fc = p.poly.face_points(f).iter().fold(Vec3::ZERO, |a, &b| a + b) * (1.0 / f.indices.len() as f64);
            assert!(n.dot(fc - c) > 0.0, "face points inward");
            // every vertex of the solid is on or behind every face (convex)
            for v in &p.poly.vertices {
                assert!(n.dot(*v - fc) < 1e-3, "not convex");
            }
        }
    }

    #[test]
    fn split_keeps_the_volume() {
        let p = piece(Vec3::new(0.0, 0.0, 0.0), Vec3::new(64.0, 32.0, 16.0));
        let (f, b) = split(&p, Vec3::new(1.0, 0.0, 0.0), 16.0, "a", "b");
        let (f, b) = (f.unwrap(), b.unwrap());
        well_formed(&f);
        well_formed(&b);
        assert!((volume(&f.poly) - 48.0 * 32.0 * 16.0).abs() < 1e-6);
        assert!((volume(&b.poly) - 16.0 * 32.0 * 16.0).abs() < 1e-6);
        assert_eq!(f.mats.iter().filter(|m| *m == "a").count(), 1);
        // a diagonal cut too
        let n = Vec3::new(1.0, 1.0, 0.0).normalized();
        let (f, b) = split(&p, n, n.dot(Vec3::new(32.0, 16.0, 0.0)), "a", "b");
        let total = volume(&f.unwrap().poly) + volume(&b.unwrap().poly);
        assert!((total - 64.0 * 32.0 * 16.0).abs() < 1e-6);
        // a plane that misses leaves the piece whole on one side
        let (f, b) = split(&p, Vec3::UP, 100.0, "a", "b");
        assert!(f.is_none() && b.unwrap() == p);
    }

    #[test]
    fn a_door_through_a_wall_leaves_three_pieces() {
        // wall 256 long, 16 thick, 192 tall; door 64 wide, 128 tall, in the middle
        let wall = piece(Vec3::new(-128.0, -8.0, 0.0), Vec3::new(128.0, 8.0, 192.0));
        let door = Polyhedron::aabb(Vec3::new(-32.0, -32.0, 0.0), Vec3::new(32.0, 32.0, 128.0));
        let left = carve(&wall, &door, "lining").unwrap();
        assert_eq!(left.len(), 3, "left, right and the bit above the door");
        left.iter().for_each(well_formed);
        let v: f64 = left.iter().map(|p| volume(&p.poly)).sum();
        assert!((v - (256.0 * 16.0 * 192.0 - 64.0 * 16.0 * 128.0)).abs() < 1e-6);
        // the faces looking into the doorway are lined
        assert_eq!(left.iter().flat_map(|p| &p.mats).filter(|m| *m == "lining").count(), 3);
    }

    #[test]
    fn holes_that_only_touch_leave_things_alone() {
        let wall = piece(Vec3::new(0.0, 0.0, 0.0), Vec3::new(64.0, 16.0, 64.0));
        let beside = Polyhedron::aabb(Vec3::new(64.0, 0.0, 0.0), Vec3::new(128.0, 16.0, 64.0));
        assert!(carve(&wall, &beside, "x").is_none());
        let far = Polyhedron::aabb(Vec3::new(500.0, 0.0, 0.0), Vec3::new(600.0, 16.0, 64.0));
        assert!(carve(&wall, &far, "x").is_none());
        // a hole that swallows it leaves nothing
        let all = Polyhedron::aabb(Vec3::splat(-10.0), Vec3::splat(100.0));
        assert_eq!(carve(&wall, &all, "x").unwrap().len(), 0);
    }

    fn doc() -> MapDocument {
        MapDocument::new(MapSettings {
            name: "t".into(),
            mode: crate::document::GameMode::Koth,
            skyname: "sky".into(),
            lighting: "day".into(),
            bounds: Aabb::new(Vec3::new(-1024.0, -1024.0, 0.0), Vec3::new(1024.0, 1024.0, 512.0)),
            grid: 16.0,
            footprint: Default::default(),
            ground_depth: 0.0,
        })
    }

    #[test]
    fn round_tunnel_through_a_hill() {
        let mut d = doc();
        let hill = d.add(MapObject::brush(
            "Hill",
            "Layout",
            Transform::at(Vec3::ZERO),
            Shape::Block {
                size: Vec3::new(512.0, 512.0, 256.0),
            },
            FaceMaterials::all("grass"),
        ));
        let mut bore = MapObject::brush(
            "Tunnel",
            "Layout",
            Transform::at(Vec3::ZERO),
            Shape::Vault {
                size: Vec3::new(128.0, 640.0, 144.0),
                sides: 8,
            },
            FaceMaterials::all("rock"),
        );
        if let ObjectKind::Brush(b) = &mut bore.kind {
            b.hole = true;
        }
        d.add(bore);
        let hs = holes(&d);
        assert_eq!(hs.len(), 1);
        let left = resolved(&d, d.get(hill).unwrap(), &hs);
        assert!(left.len() > 3);
        left.iter().for_each(well_formed);
        let hole_volume = volume(&hs[0].solids[0]) * 512.0 / 640.0;
        let v: f64 = left.iter().map(|p| volume(&p.poly)).sum();
        assert!((v - (512.0 * 512.0 * 256.0 - hole_volume)).abs() < 1.0);
        // the tunnel is lined with the hole's material, the hill stays grass
        assert!(left.iter().flat_map(|p| &p.mats).any(|m| m == "rock"));
        assert!(left.iter().flat_map(|p| &p.mats).any(|m| m == "grass"));
        // the hole itself resolves to nothing
        assert!(resolved(&d, d.objects.last().unwrap(), &hs).is_empty());
    }

    #[test]
    fn triggers_and_sky_are_never_cut() {
        let mut d = doc();
        let zone = d.add(
            MapObject::box_brush("Zone", "Objective", Vec3::splat(0.0), Vec3::splat(64.0), FaceMaterials::all(mat::TRIGGER))
                .as_brush_entity("trigger_capture_area", &[], vec![]),
        );
        let sky = d.add(MapObject::box_brush("Sky", "Hull", Vec3::splat(0.0), Vec3::splat(64.0), FaceMaterials::all(mat::SKYBOX)).locked());
        let mut h = MapObject::box_brush("Hole", "Layout", Vec3::splat(16.0), Vec3::splat(48.0), FaceMaterials::all(""));
        if let ObjectKind::Brush(b) = &mut h.kind {
            b.hole = true;
        }
        d.add(h);
        let hs = holes(&d);
        assert_eq!(resolved(&d, d.get(zone).unwrap(), &hs).len(), 1);
        assert_eq!(resolved(&d, d.get(sky).unwrap(), &hs).len(), 1);
    }

    #[test]
    fn a_hole_belongs_to_what_it_cuts_most() {
        let mut d = doc();
        let bx = |d: &mut MapDocument, name: &str, lo: Vec3, hi: Vec3, hole: bool| {
            let mut o = MapObject::box_brush(name, "Layout", lo, hi, FaceMaterials::all(if hole { "" } else { "brick" }));
            if let ObjectKind::Brush(b) = &mut o.kind {
                b.hole = hole;
            }
            d.add(o)
        };
        let wall = bx(&mut d, "Wall", Vec3::new(0.0, 0.0, 0.0), Vec3::new(256.0, 16.0, 192.0), false);
        let other = bx(&mut d, "Other wall", Vec3::new(0.0, 48.0, 0.0), Vec3::new(256.0, 64.0, 192.0), false);
        // through the first wall, and only nicking the second
        let door = bx(&mut d, "Door", Vec3::new(96.0, -16.0, 0.0), Vec3::new(160.0, 52.0, 128.0), true);
        assert_eq!(host(&d, door), Some(wall));
        // nothing but air
        let lost = bx(&mut d, "Lost", Vec3::new(900.0, 900.0, 0.0), Vec3::new(964.0, 964.0, 64.0), true);
        assert_eq!(host(&d, lost), None);
        // solids aren't holes, so they have no host
        assert_eq!(host(&d, other), None);
    }
}
