//! Exact ray picking against what's actually drawn: convex brush solids and
//! model triangles, instead of bounding boxes.
//!
//! Anything the ray *starts inside* is ignored. That matters because spawn
//! rooms and capture points are filled with invisible trigger volumes; with
//! box picking, a camera inside a room "hit" the room's trigger at the camera
//! position, so drops landed in mid-air.

use crate::scene::{is_translucent_class, object_bounds, object_model};
use yellowhammer_core::catalog::mat;
use yellowhammer_core::document::{MapDocument, MapObject, ObjectKind};
use yellowhammer_core::geom::{Aabb, Angles, Vec3 as SVec3};
use yellowhammer_core::shapes::{FaceRole, Polyhedron};
use yellowhammer_core::ObjectId;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, RwLock};

/// CPU copies of model triangles (model space, every 3 points a triangle).
/// Model path -> triangle soup (3 vertices per triangle, model space).
type TriRegistry = RwLock<HashMap<String, Arc<Vec<[f32; 3]>>>>;
static MODEL_TRIS: LazyLock<TriRegistry> = LazyLock::new(|| RwLock::new(HashMap::new()));

pub fn register_model(path: &str, tris: Vec<[f32; 3]>) {
    MODEL_TRIS.write().unwrap().insert(path.to_string(), Arc::new(tris));
}

pub fn clear_models() {
    MODEL_TRIS.write().unwrap().clear();
}

#[derive(Debug, Clone, Copy)]
pub struct Hit {
    pub id: ObjectId,
    pub t: f64,
    pub point: SVec3,
    /// Surface normal at the hit, facing the ray.
    pub normal: SVec3,
    /// Trigger-like volume (respawn room, capture zone...).
    pub trigger: bool,
    /// Which face of a brush was hit.
    pub role: Option<FaceRole>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    /// Clicking to select: everything you can edit (not the locked hull).
    Select,
    /// Where dropped things land: solid, visible geometry only.
    Surface,
}

const EPS: f64 = 1e-6;

/// Entry point of a ray into a convex solid: (distance, outward normal, face
/// index). `None` if it misses, or if the ray starts inside the solid.
pub fn ray_convex(o: SVec3, d: SVec3, p: &Polyhedron) -> Option<(f64, SVec3, usize)> {
    let (mut t_near, mut t_far) = (f64::MIN, f64::MAX);
    let mut n_near = SVec3::ZERO;
    let mut face = 0;
    for (fi, f) in p.faces.iter().enumerate() {
        let n = p.face_normal(f);
        let p0 = p.vertices[f.indices[0]];
        let dist = n.dot(o - p0); // > 0: origin is outside this face
        let denom = n.dot(d);
        if denom.abs() < EPS {
            if dist > 0.0 {
                return None;
            }
            continue;
        }
        let t = -dist / denom;
        if denom < 0.0 {
            if t > t_near {
                t_near = t;
                n_near = n;
                face = fi;
            }
        } else {
            t_far = t_far.min(t);
        }
        if t_near > t_far {
            return None;
        }
    }
    (t_near >= 0.0 && t_near <= t_far).then_some((t_near, n_near, face))
}

/// Slab test that refuses rays starting inside the box. Returns (t, normal).
pub fn ray_aabb_outside(o: SVec3, d: SVec3, b: &Aabb) -> Option<(f64, SVec3)> {
    if b.contains(o) {
        return None;
    }
    let (mut tmin, mut tmax) = (0.0f64, f64::MAX);
    let mut normal = SVec3::ZERO;
    let axes = [
        (o.x, d.x, b.min.x, b.max.x, 0),
        (o.y, d.y, b.min.y, b.max.y, 1),
        (o.z, d.z, b.min.z, b.max.z, 2),
    ];
    for (oo, dd, lo, hi, axis) in axes {
        if dd.abs() < EPS {
            if oo < lo || oo > hi {
                return None;
            }
            continue;
        }
        let (t1, t2) = ((lo - oo) / dd, (hi - oo) / dd);
        let (tn, tf, sign) = if t1 < t2 { (t1, t2, -1.0) } else { (t2, t1, 1.0) };
        if tn > tmin {
            tmin = tn;
            normal = SVec3::ZERO;
            match axis {
                0 => normal.x = sign,
                1 => normal.y = sign,
                _ => normal.z = sign,
            }
        }
        tmax = tmax.min(tf);
        if tmin > tmax {
            return None;
        }
    }
    Some((tmin, normal))
}

fn inverse_rotate(a: Angles, v: SVec3) -> SVec3 {
    let m = a.matrix();
    SVec3::new(
        m[0][0] * v.x + m[1][0] * v.y + m[2][0] * v.z,
        m[0][1] * v.x + m[1][1] * v.y + m[2][1] * v.z,
        m[0][2] * v.x + m[1][2] * v.y + m[2][2] * v.z,
    )
}

/// Nearest triangle hit (Möller-Trumbore, both sides). Returns (t, normal).
fn ray_triangles(o: SVec3, d: SVec3, tris: &[[f32; 3]]) -> Option<(f64, SVec3)> {
    let mut best: Option<(f64, SVec3)> = None;
    let v = |p: [f32; 3]| SVec3::new(p[0] as f64, p[1] as f64, p[2] as f64);
    for t in tris.chunks_exact(3) {
        let (a, b, c) = (v(t[0]), v(t[1]), v(t[2]));
        let (e1, e2) = (b - a, c - a);
        let p = d.cross(e2);
        let det = e1.dot(p);
        if det.abs() < 1e-9 {
            continue;
        }
        let inv = 1.0 / det;
        let s = o - a;
        let u = s.dot(p) * inv;
        if !(0.0..=1.0).contains(&u) {
            continue;
        }
        let q = s.cross(e1);
        let w = d.dot(q) * inv;
        if w < 0.0 || u + w > 1.0 {
            continue;
        }
        let dist = e2.dot(q) * inv;
        if dist > 1e-4 && best.map(|(bt, _)| dist < bt).unwrap_or(true) {
            let mut n = e1.cross(e2).normalized();
            if n.dot(d) > 0.0 {
                n = -n;
            }
            best = Some((dist, n));
        }
    }
    best
}

/// Faces you can't see in the editor (and that nothing should rest on).
fn invisible_material(m: &str) -> bool {
    [mat::SKYBOX, mat::TRIGGER, mat::CLIP, mat::PLAYER_CLIP, mat::NODRAW, crate::geometry::SECTION].contains(&m.to_lowercase().as_str())
}

fn hit_object(o: &MapObject, ro: SVec3, rd: SVec3, purpose: Purpose) -> Option<(f64, SVec3, Option<FaceRole>)> {
    match &o.kind {
        // what's drawn: holes cut out, and nothing above the cutaway
        ObjectKind::Brush(_) => crate::geometry::pieces(o)
            .iter()
            .filter_map(|piece| {
                let p = &piece.poly;
                let (t, n, fi) = ray_convex(ro, rd, p)?;
                // a ray stops only on faces you can see (e.g. a floor's dev-textured
                // top, not its nodraw underside); clips stay clickable
                let role = p.faces[fi].role;
                (purpose == Purpose::Select || !invisible_material(&piece.mats[fi])).then_some((t, n, Some(role)))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0)),
        _ => {
            // a quick box test first
            let bb = object_bounds(o);
            ray_aabb_outside(ro, rd, &bb.expanded(1.0)).or_else(|| bb.contains(ro).then_some((0.0, SVec3::ZERO)))?;
            let tris = object_model(o).and_then(|m| MODEL_TRIS.read().ok()?.get(&m).cloned());
            match tris {
                Some(tris) => {
                    // ray into model space (t stays the same)
                    let s = if matches!(o.kind, ObjectKind::Prop(_)) {
                        o.transform.scale.max(1e-3)
                    } else {
                        1.0
                    };
                    let lo = inverse_rotate(o.transform.angles, ro - o.transform.origin) * (1.0 / s);
                    let ld = inverse_rotate(o.transform.angles, rd) * (1.0 / s);
                    let (t, n) = ray_triangles(lo, ld, &tris)?;
                    Some((t, o.transform.angles.rotate(n).normalized(), None))
                }
                None => ray_aabb_outside(ro, rd, &bb).map(|(t, n)| (t, n, None)),
            }
        }
    }
}

/// Everything the ray hits, nearest first.
pub fn raycast(doc: &MapDocument, o: SVec3, d: SVec3, purpose: Purpose) -> Vec<Hit> {
    raycast_filtered(doc, o, d, purpose, true)
}

/// `with_triggers: false` ignores trigger volumes entirely (when they're hidden).
pub fn raycast_filtered(doc: &MapDocument, o: SVec3, d: SVec3, purpose: Purpose, with_triggers: bool) -> Vec<Hit> {
    let mut hits = Vec::new();
    for obj in &doc.objects {
        let is_zone = matches!(&obj.kind, ObjectKind::Brush(b) if is_translucent_class(b.class.as_deref()));
        if is_zone && !with_triggers {
            continue;
        }
        if crate::geometry::hidden_by_cut(obj) {
            continue;
        }
        // holes are see-through volumes too: things inside them come first
        let is_hole = obj.is_hole();
        let is_trigger = is_zone || is_hole;
        let sky = matches!(&obj.kind, ObjectKind::Brush(b) if b.materials.base == mat::SKYBOX);
        let ok = match purpose {
            Purpose::Select => !obj.locked && !sky,
            Purpose::Surface => match &obj.kind {
                ObjectKind::Brush(b) => !b.hole && !is_translucent_class(b.class.as_deref()),
                ObjectKind::Prop(_) => true,
                ObjectKind::Entity(_) => false,
            },
        };
        if !ok {
            continue;
        }
        if let Some((t, normal, role)) = hit_object(obj, o, d, purpose) {
            hits.push(Hit {
                id: obj.id,
                t,
                point: o + d * t,
                normal,
                trigger: is_trigger,
                role,
            });
        }
    }
    hits.sort_by(|a, b| a.t.total_cmp(&b.t));
    hits
}

/// Candidates for a click, best first: solid things before trigger volumes,
/// each group nearest first.
pub fn select_candidates(doc: &MapDocument, o: SVec3, d: SVec3, with_triggers: bool) -> Vec<Hit> {
    let mut hits = raycast_filtered(doc, o, d, Purpose::Select, with_triggers);
    hits.sort_by(|a, b| a.trigger.cmp(&b.trigger).then(a.t.total_cmp(&b.t)));
    hits
}

#[derive(Debug, Clone, Copy)]
pub struct SurfaceHit {
    /// `None` when only the ground plane (z = 0) was hit.
    pub id: Option<ObjectId>,
    pub point: SVec3,
    pub normal: SVec3,
    pub role: Option<FaceRole>,
}

/// Where a ray meets something you can put things on (or the ground plane).
pub fn surface(doc: &MapDocument, o: SVec3, d: SVec3) -> Option<SurfaceHit> {
    if let Some(h) = raycast(doc, o, d, Purpose::Surface).first() {
        return Some(SurfaceHit {
            id: Some(h.id),
            point: h.point,
            normal: h.normal,
            role: h.role,
        });
    }
    if d.z.abs() > 1e-9 {
        let t = -o.z / d.z;
        if t > 0.0 {
            return Some(SurfaceHit {
                id: None,
                point: o + d * t,
                normal: SVec3::UP,
                role: None,
            });
        }
    }
    None
}

/// The floor directly below a point, if any.
pub fn floor_below(doc: &MapDocument, p: SVec3) -> Option<f64> {
    raycast(doc, p + SVec3::new(0.0, 0.0, 0.5), SVec3::new(0.0, 0.0, -1.0), Purpose::Surface)
        .into_iter()
        .find(|h| h.normal.z > 0.5)
        .map(|h| h.point.z)
}

#[cfg(test)]
mod tests {
    use super::*;
    use yellowhammer_core::shapes::Shape;

    fn cube() -> Polyhedron {
        Shape::Block {
            size: SVec3::new(100.0, 100.0, 100.0),
        }
        .solids()
        .remove(0)
    }

    #[test]
    fn hits_the_near_face() {
        let (t, n, _) = ray_convex(SVec3::new(-200.0, 0.0, 50.0), SVec3::new(1.0, 0.0, 0.0), &cube()).unwrap();
        assert!((t - 150.0).abs() < 1e-9);
        assert_eq!(n, SVec3::new(-1.0, 0.0, 0.0));
    }

    #[test]
    fn ignores_solids_containing_the_ray_origin() {
        assert!(ray_convex(SVec3::new(0.0, 0.0, 50.0), SVec3::new(1.0, 0.0, 0.0), &cube()).is_none());
        let b = Aabb::new(SVec3::splat(-10.0), SVec3::splat(10.0));
        assert!(ray_aabb_outside(SVec3::ZERO, SVec3::new(0.0, 0.0, -1.0), &b).is_none());
    }

    #[test]
    fn misses_and_behind() {
        assert!(ray_convex(SVec3::new(-200.0, 500.0, 50.0), SVec3::new(1.0, 0.0, 0.0), &cube()).is_none());
        assert!(ray_convex(SVec3::new(200.0, 0.0, 50.0), SVec3::new(1.0, 0.0, 0.0), &cube()).is_none());
    }

    #[test]
    fn ramp_slope_is_hit_exactly() {
        // ramp rising toward +X: at x = 0 the slope is at half height
        let ramp = Shape::Ramp {
            size: SVec3::new(200.0, 100.0, 100.0),
        }
        .solids()
        .remove(0);
        let (t, n, _) = ray_convex(SVec3::new(0.0, 0.0, 500.0), SVec3::new(0.0, 0.0, -1.0), &ramp).unwrap();
        assert!((500.0 - t - 50.0).abs() < 1e-6, "hit at z = {}", 500.0 - t);
        assert!(n.z > 0.5 && n.x < 0.0);
    }

    #[test]
    fn triangle_hit_from_either_side() {
        let tri = [[0.0, -10.0, -10.0], [0.0, 10.0, -10.0], [0.0, 0.0, 10.0]];
        let (t, n) = ray_triangles(SVec3::new(-5.0, 0.0, 0.0), SVec3::new(1.0, 0.0, 0.0), &tri).unwrap();
        assert!((t - 5.0).abs() < 1e-9 && n.x < 0.0);
        let (_, n) = ray_triangles(SVec3::new(5.0, 0.0, 0.0), SVec3::new(-1.0, 0.0, 0.0), &tri).unwrap();
        assert!(n.x > 0.0);
    }
}
