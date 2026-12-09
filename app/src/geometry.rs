//! The geometry the viewport shows and clicks: every brush with its holes
//! cut out, and with everything above the cutaway height sliced off.
//!
//! The scene builds these pieces when it (re)draws an object and keeps them
//! here, so picking tests rays against exactly what's on screen.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, LazyLock, RwLock};
use yellowhammer_core::carve::{self, Hole, Piece};
use yellowhammer_core::document::{MapDocument, MapObject, ObjectKind};
use yellowhammer_core::geom::{Aabb, Vec3 as SVec3};
use yellowhammer_core::ObjectId;

/// Material name for the faces the cutaway slices open (drawn flat and dark).
pub const SECTION: &str = "yh/section";

#[derive(Default)]
struct Cache {
    pieces: HashMap<ObjectId, Arc<Vec<Piece>>>,
    cut: Option<f64>,
}

static CACHE: LazyLock<RwLock<Cache>> = LazyLock::new(|| RwLock::new(Cache::default()));

/// Height above which everything is hidden (`None`: show the whole map).
pub fn cut() -> Option<f64> {
    CACHE.read().ok().and_then(|c| c.cut)
}

pub fn set_cut(z: Option<f64>) {
    if let Ok(mut c) = CACHE.write() {
        c.cut = z;
    }
}

pub fn clear() {
    if let Ok(mut c) = CACHE.write() {
        c.pieces.clear();
    }
}

pub fn forget(id: ObjectId) {
    if let Ok(mut c) = CACHE.write() {
        c.pieces.remove(&id);
    }
}

pub fn store(id: ObjectId, pieces: Vec<Piece>) -> Arc<Vec<Piece>> {
    let p = Arc::new(pieces);
    if let Ok(mut c) = CACHE.write() {
        c.pieces.insert(id, p.clone());
    }
    p
}

/// Keeps the part of each piece below `z`.
pub fn clip_below(pieces: Vec<Piece>, z: f64) -> Vec<Piece> {
    pieces
        .into_iter()
        .filter_map(|p| carve::split(&p, SVec3::UP, z, SECTION, SECTION).1)
        .collect()
}

/// What's drawn for a brush right now.
pub fn build(doc: &MapDocument, o: &MapObject, holes: &[Hole]) -> Vec<Piece> {
    let mut pieces = if o.is_hole() {
        carve::plain_pieces(o)
    } else {
        carve::resolved(doc, o, holes)
    };
    if o.locked && o.group == yellowhammer_core::ground::HULL_GROUP {
        hide_outer_faces(doc, &mut pieces);
    }
    match cut() {
        Some(z) => clip_below(pieces, z),
        None => pieces,
    }
}

/// The map's outer walls are only drawn (and only clickable) from the
/// inside, like a dolls' house: looking in from outside, the near walls
/// don't get in the way.
fn hide_outer_faces(doc: &MapDocument, pieces: &mut [Piece]) {
    let plan = doc.settings.plan_outline();
    for piece in pieces.iter_mut() {
        for (i, f) in piece.poly.faces.iter().enumerate() {
            let n = piece.poly.face_normal(f);
            if n.z.abs() > 0.5 {
                continue;
            }
            let pts = piece.poly.face_points(f);
            let c = pts.iter().fold(SVec3::ZERO, |a, &b| a + b) * (1.0 / pts.len() as f64);
            let front = c + n * 8.0;
            if !plan.contains((front.x, front.y)) {
                piece.mats[i] = yellowhammer_core::catalog::mat::NODRAW.to_string();
            }
        }
    }
}

/// The pieces last drawn for this object (or its plain shape, if it hasn't
/// been drawn yet, e.g. a preview of something being dragged in).
pub fn pieces(o: &MapObject) -> Arc<Vec<Piece>> {
    if let Some(p) = CACHE.read().ok().and_then(|c| c.pieces.get(&o.id).cloned()) {
        return p;
    }
    Arc::new(carve::plain_pieces(o))
}

/// Props and entities above the cutaway are hidden (and can't be clicked).
pub fn hidden_by_cut(o: &MapObject) -> bool {
    match (&o.kind, cut()) {
        (ObjectKind::Brush(_), _) | (_, None) => false,
        (_, Some(z)) => o.transform.origin.z >= z - 1e-6,
    }
}

fn hash_of(v: impl Hash) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
}

/// A number that changes whenever a hole's cut would change.
pub fn hole_stamp(o: &MapObject) -> u64 {
    match &o.kind {
        ObjectKind::Brush(b) => hash_of(format!("{:?}|{:?}|{}", o.transform, b.shape, b.materials.base)),
        _ => 0,
    }
}

/// A number that changes whenever what's drawn for this brush would change
/// for reasons outside the brush itself: a hole touching it moved, or the
/// cutaway now slices it differently.
pub fn outside_stamp(doc: &MapDocument, o: &MapObject, bounds: &Aabb, holes: &[Hole], stamps: &HashMap<ObjectId, u64>) -> u64 {
    let mut parts: Vec<u64> = Vec::new();
    if let Some(z) = cut() {
        if bounds.max.z > z {
            parts.push(z.to_bits());
        }
    }
    if !o.is_hole() && carve::can_be_cut(doc, o) {
        for h in carve::holes_touching(bounds, holes) {
            parts.push(h.id);
            parts.push(stamps.get(&h.id).copied().unwrap_or(0));
        }
    }
    hash_of(parts)
}
