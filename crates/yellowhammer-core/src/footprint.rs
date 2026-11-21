//! The map's floor plan ("footprint"): an outline polygon plus optional solid
//! holes, in Source X/Y units. The wizard turns it into hull walls, and the
//! planner here finds where spawn rooms and the objective fit.
//!
//! Map shapes are defined in a normalized square (-1..1 on both axes, X along
//! the map's length, Y across its width) and scaled to the chosen size, so
//! every shape works at every size. RED's side is -X, BLU's is +X.

use crate::geom::Vec3;

pub type P2 = (f64, f64);

/// Hull wall thickness (also used around spawn rooms).
pub const WALL: f64 = 16.0;
/// Source's world runs from -16384 to 16384 on each axis, and VBSP refuses
/// brushes close to that edge, so Yellowhammer keeps everything 512 units inside it.
pub const WORLD_HALF: f64 = 16384.0 - 512.0;
/// Size limits for the playable area (length X, width Y, height Z), in units.
pub const MIN_SIZE: Vec3 = Vec3::new(2048.0, 768.0, 512.0);
pub const MAX_SIZE: Vec3 = Vec3::new(31680.0, 31680.0, 15808.0);
/// Sizes snap to this.
pub const SIZE_STEP: f64 = 64.0;

/// Clamp a requested size to what TF2 can compile, on the size grid.
pub fn clamp_size(s: Vec3) -> Vec3 {
    let c = |v: f64, lo: f64, hi: f64| ((v / SIZE_STEP).round() * SIZE_STEP).clamp(lo, hi);
    Vec3::new(
        c(s.x, MIN_SIZE.x, MAX_SIZE.x),
        c(s.y, MIN_SIZE.y, MAX_SIZE.y),
        c(s.z, MIN_SIZE.z, MAX_SIZE.z),
    )
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Footprint {
    /// Counter-clockwise outline. Empty means "the whole bounds rectangle".
    pub outline: Vec<P2>,
    /// Convex solid areas inside the outline (counter-clockwise).
    pub holes: Vec<Vec<P2>>,
}

impl Footprint {
    pub fn rect(min: P2, max: P2) -> Self {
        Footprint {
            outline: vec![min, (max.0, min.1), max, (min.0, max.1)],
            holes: vec![],
        }
    }

    pub fn is_empty(&self) -> bool {
        self.outline.len() < 3
    }

    /// Is the point inside the playable area (inside the outline, not in a hole)?
    pub fn contains(&self, p: P2) -> bool {
        point_in_polygon(&self.outline, p) && !self.holes.iter().any(|h| point_in_polygon(h, p))
    }

    /// Is the whole axis-aligned rectangle inside the playable area?
    pub fn contains_rect(&self, min: P2, max: P2) -> bool {
        let r = [min, (max.0, min.1), max, (min.0, max.1)];
        // corners nudged inward, so a rectangle touching the outline counts
        let e = 0.01;
        let nudged = [
            (min.0 + e, min.1 + e),
            (max.0 - e, min.1 + e),
            (max.0 - e, max.1 - e),
            (min.0 + e, max.1 - e),
        ];
        if !nudged.iter().all(|&c| point_in_polygon(&self.outline, c)) {
            return false;
        }
        // nothing of the outline may poke into the rectangle
        let inside = |p: P2| p.0 > min.0 + 1e-6 && p.0 < max.0 - 1e-6 && p.1 > min.1 + 1e-6 && p.1 < max.1 - 1e-6;
        if self.outline.iter().any(|&p| inside(p)) {
            return false;
        }
        for (a, b) in edges(&self.outline) {
            for (c, d) in edges(&r) {
                if segments_cross(a, b, c, d) {
                    return false;
                }
            }
        }
        // and it mustn't touch a hole
        for h in &self.holes {
            let (hmin, hmax) = poly_bounds(h);
            if hmax.0 > min.0 && hmin.0 < max.0 && hmax.1 > min.1 && hmin.1 < max.1 && convex_overlaps_rect(h, min, max) {
                return false;
            }
        }
        true
    }

    pub fn bounds(&self) -> (P2, P2) {
        poly_bounds(&self.outline)
    }

    pub fn area(&self) -> f64 {
        signed_area(&self.outline).abs() - self.holes.iter().map(|h| signed_area(h).abs()).sum::<f64>()
    }

    /// Mirror across X = 0.
    pub fn mirrored(&self) -> Footprint {
        let m = |p: &Vec<P2>| {
            let mut v: Vec<P2> = p.iter().map(|&(x, y)| (-x, y)).collect();
            v.reverse();
            v
        };
        Footprint {
            outline: m(&self.outline),
            holes: self.holes.iter().map(m).collect(),
        }
    }

    /// Turn by a multiple of 90 degrees counter-clockwise (exact).
    pub fn rotated(&self, quarter_turns: i32) -> Footprint {
        let r = |p: &Vec<P2>| p.iter().map(|&q| rot90(q, quarter_turns)).collect::<Vec<_>>();
        Footprint {
            outline: r(&self.outline),
            holes: self.holes.iter().map(r).collect(),
        }
    }
}

pub fn rot90((x, y): P2, quarter_turns: i32) -> P2 {
    match quarter_turns.rem_euclid(4) {
        0 => (x, y),
        1 => (-y, x),
        2 => (-x, -y),
        _ => (y, -x),
    }
}

fn edges(p: &[P2]) -> impl Iterator<Item = (P2, P2)> + '_ {
    (0..p.len()).map(move |i| (p[i], p[(i + 1) % p.len()]))
}

pub fn signed_area(p: &[P2]) -> f64 {
    edges(p).map(|(a, b)| a.0 * b.1 - b.0 * a.1).sum::<f64>() / 2.0
}

pub fn poly_bounds(p: &[P2]) -> (P2, P2) {
    let mut lo = (f64::MAX, f64::MAX);
    let mut hi = (f64::MIN, f64::MIN);
    for &(x, y) in p {
        lo = (lo.0.min(x), lo.1.min(y));
        hi = (hi.0.max(x), hi.1.max(y));
    }
    (lo, hi)
}

/// Even-odd point test (points exactly on an edge may go either way).
pub fn point_in_polygon(poly: &[P2], p: P2) -> bool {
    let mut inside = false;
    for (a, b) in edges(poly) {
        if (a.1 > p.1) != (b.1 > p.1) {
            let x = a.0 + (p.1 - a.1) / (b.1 - a.1) * (b.0 - a.0);
            if p.0 < x {
                inside = !inside;
            }
        }
    }
    inside
}

fn cross(o: P2, a: P2, b: P2) -> f64 {
    (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
}

/// Do two segments cross at a single interior point of both?
fn segments_cross(a: P2, b: P2, c: P2, d: P2) -> bool {
    let (d1, d2) = (cross(c, d, a), cross(c, d, b));
    let (d3, d4) = (cross(a, b, c), cross(a, b, d));
    let eps = 1e-9;
    ((d1 > eps && d2 < -eps) || (d1 < -eps && d2 > eps)) && ((d3 > eps && d4 < -eps) || (d3 < -eps && d4 > eps))
}

/// Separating-axis test between a convex polygon and a rectangle (touching
/// doesn't count).
fn convex_overlaps_rect(h: &[P2], min: P2, max: P2) -> bool {
    let r = [min, (max.0, min.1), max, (min.0, max.1)];
    let mut axes: Vec<P2> = vec![(1.0, 0.0), (0.0, 1.0)];
    for (a, b) in edges(h) {
        axes.push((-(b.1 - a.1), b.0 - a.0));
    }
    for ax in axes {
        let proj = |pts: &[P2]| {
            let v: Vec<f64> = pts.iter().map(|p| p.0 * ax.0 + p.1 * ax.1).collect();
            (
                v.iter().cloned().fold(f64::MAX, f64::min),
                v.iter().cloned().fold(f64::MIN, f64::max),
            )
        };
        let (a0, a1) = proj(h);
        let (b0, b1) = proj(&r);
        if a1 <= b0 + 1e-6 || b1 <= a0 + 1e-6 {
            return false;
        }
    }
    true
}

/// Does the outline cross itself (or repeat a point)?
pub fn is_simple(p: &[P2]) -> bool {
    let n = p.len();
    if n < 3 {
        return false;
    }
    for i in 0..n {
        for j in i + 1..n {
            if p[i] == p[j] {
                return false;
            }
            let (a, b) = (p[i], p[(i + 1) % n]);
            let (c, d) = (p[j], p[(j + 1) % n]);
            let adjacent = j == i + 1 || (i == 0 && j == n - 1);
            if !adjacent && (segments_cross(a, b, c, d) || on_segment(c, a, b) || on_segment(d, a, b)) {
                return false;
            }
        }
    }
    true
}

fn on_segment(p: P2, a: P2, b: P2) -> bool {
    cross(a, b, p).abs() < 1e-9
        && p.0 >= a.0.min(b.0) - 1e-9
        && p.0 <= a.0.max(b.0) + 1e-9
        && p.1 >= a.1.min(b.1) - 1e-9
        && p.1 <= a.1.max(b.1) + 1e-9
}

/// Remove repeated and collinear points; make it counter-clockwise.
pub fn tidy(poly: &[P2]) -> Vec<P2> {
    let mut v: Vec<P2> = Vec::new();
    for &p in poly {
        if v.last() != Some(&p) {
            v.push(p);
        }
    }
    while v.len() > 1 && v.first() == v.last() {
        v.pop();
    }
    loop {
        let n = v.len();
        if n < 3 {
            break;
        }
        match (0..n).find(|&i| cross(v[(i + n - 1) % n], v[i], v[(i + 1) % n]).abs() < 1e-6) {
            Some(i) => {
                v.remove(i);
            }
            None => break,
        }
    }
    if signed_area(&v) < 0.0 {
        v.reverse();
    }
    v
}

/// Split a simple polygon into convex pieces (vertical strips cut at every
/// corner, each strip's spans being trapezoids). Neighbouring pieces share
/// exactly the same edge coordinates, so they seal against each other.
pub fn convex_pieces(poly: &[P2]) -> Vec<Vec<P2>> {
    let mut xs: Vec<f64> = poly.iter().map(|p| p.0).collect();
    xs.sort_by(|a, b| a.total_cmp(b));
    xs.dedup();
    let mut out = Vec::new();
    for w in xs.windows(2) {
        let (xa, xb) = (w[0], w[1]);
        let xm = (xa + xb) / 2.0;
        // edges crossing this strip, as (y at xa, y at xb)
        let mut spans: Vec<(f64, f64)> = edges(poly)
            .filter(|(a, b)| (a.0 - xm) * (b.0 - xm) < 0.0)
            .map(|(a, b)| {
                let y = |x: f64| a.1 + (b.1 - a.1) * (x - a.0) / (b.0 - a.0);
                (y(xa), y(xb))
            })
            .collect();
        spans.sort_by(|p, q| (p.0 + p.1).total_cmp(&(q.0 + q.1)));
        for pair in spans.chunks(2) {
            if let [lo, hi] = pair {
                let piece = tidy(&[(xa, lo.0), (xb, lo.1), (xb, hi.1), (xa, hi.0)]);
                if piece.len() >= 3 {
                    out.push(piece);
                }
            }
        }
    }
    // merge strips whose shared edge matches and whose union stays convex
    let mut merged = true;
    while merged {
        merged = false;
        'outer: for i in 0..out.len() {
            for j in 0..out.len() {
                if i == j {
                    continue;
                }
                if let Some(u) = merge_convex(&out[i], &out[j]) {
                    out[i] = u;
                    out.remove(j);
                    merged = true;
                    break 'outer;
                }
            }
        }
    }
    out
}

/// If `a` and `b` share a whole edge and their union is convex, the union.
fn merge_convex(a: &[P2], b: &[P2]) -> Option<Vec<P2>> {
    for i in 0..a.len() {
        let (p, q) = (a[i], a[(i + 1) % a.len()]);
        for j in 0..b.len() {
            if b[j] == q && b[(j + 1) % b.len()] == p {
                // a from q round to p, then b from p round to q
                let mut u: Vec<P2> = Vec::new();
                for k in 0..a.len() {
                    u.push(a[(i + 1 + k) % a.len()]);
                }
                for k in 2..b.len() {
                    u.push(b[(j + k) % b.len()]);
                }
                let u = tidy(&u);
                let n = u.len();
                let convex = n >= 3 && (0..n).all(|k| cross(u[k], u[(k + 1) % n], u[(k + 2) % n]) > 1e-9);
                return convex.then_some(u);
            }
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Map shapes

/// How the two halves of a map relate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Symmetry {
    /// BLU's half is RED's mirrored across the middle (most TF2 maps).
    Mirror,
    /// BLU's half is RED's turned half a circle (like 2Fort's bridge sides).
    Rotate,
    /// No symmetry; each team's spawn is found separately.
    Free,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapShape {
    Rectangle,
    Cross,
    T,
    U,
    H,
    A,
    Hourglass,
    Octagon,
    Hexagon,
    Z,
    /// Drawn by the user.
    Custom,
}

impl MapShape {
    pub const PRESETS: [MapShape; 10] = [
        MapShape::Rectangle,
        MapShape::Cross,
        MapShape::T,
        MapShape::U,
        MapShape::H,
        MapShape::A,
        MapShape::Hourglass,
        MapShape::Octagon,
        MapShape::Hexagon,
        MapShape::Z,
    ];

    pub fn label(self) -> &'static str {
        match self {
            MapShape::Rectangle => "Rectangle",
            MapShape::Cross => "Cross",
            MapShape::T => "T",
            MapShape::U => "U",
            MapShape::H => "H",
            MapShape::A => "A",
            MapShape::Hourglass => "Hourglass",
            MapShape::Octagon => "Octagon",
            MapShape::Hexagon => "Hexagon",
            MapShape::Z => "Z (turned)",
            MapShape::Custom => "Draw your own",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            MapShape::Rectangle => "rect",
            MapShape::Cross => "cross",
            MapShape::T => "t",
            MapShape::U => "u",
            MapShape::H => "h",
            MapShape::A => "a",
            MapShape::Hourglass => "hourglass",
            MapShape::Octagon => "octagon",
            MapShape::Hexagon => "hexagon",
            MapShape::Z => "z",
            MapShape::Custom => "custom",
        }
    }

    pub fn from_key(s: &str) -> Option<MapShape> {
        MapShape::PRESETS.into_iter().chain([MapShape::Custom]).find(|m| m.key() == s)
    }

    pub fn description(self) -> &'static str {
        match self {
            MapShape::Rectangle => "One open box. Works for anything.",
            MapShape::Cross => "A long main route crossed by a side route through the middle.",
            MapShape::T => "Bases at the ends of the top bar, with a side area hanging off the middle.",
            MapShape::U => "Bases up the two arms; the fight is along the bottom.",
            MapShape::H => "Two wide base halves joined by a middle corridor.",
            MapShape::A => "Bases at the feet of the A; the crossbar and peak are the middle.",
            MapShape::Hourglass => "Wide ends that pinch into a narrow middle.",
            MapShape::Octagon => "A rectangle with the corners cut off.",
            MapShape::Hexagon => "Flat ends with angled sides meeting top and bottom.",
            MapShape::Z => "Bases at opposite corners joined by a central strip. Turned, not mirrored.",
            MapShape::Custom => "Draw the outline yourself.",
        }
    }

    pub fn symmetry(self) -> Symmetry {
        match self {
            MapShape::Z => Symmetry::Rotate,
            _ => Symmetry::Mirror,
        }
    }

    /// Outline and holes in the normalized square.
    pub fn normalized(self) -> (Vec<P2>, Vec<Vec<P2>>) {
        let v = |pts: &[P2]| pts.to_vec();
        match self {
            MapShape::Rectangle | MapShape::Custom => (v(&[(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]), vec![]),
            MapShape::Cross => {
                let (b, c) = (0.4, 0.25);
                (
                    v(&[
                        (-1.0, -b),
                        (-c, -b),
                        (-c, -1.0),
                        (c, -1.0),
                        (c, -b),
                        (1.0, -b),
                        (1.0, b),
                        (c, b),
                        (c, 1.0),
                        (-c, 1.0),
                        (-c, b),
                        (-1.0, b),
                    ]),
                    vec![],
                )
            }
            MapShape::T => (
                v(&[
                    (-1.0, 0.1),
                    (-0.3, 0.1),
                    (-0.3, -1.0),
                    (0.3, -1.0),
                    (0.3, 0.1),
                    (1.0, 0.1),
                    (1.0, 1.0),
                    (-1.0, 1.0),
                ]),
                vec![],
            ),
            MapShape::U => (
                v(&[
                    (-1.0, -1.0),
                    (1.0, -1.0),
                    (1.0, 1.0),
                    (0.45, 1.0),
                    (0.45, -0.25),
                    (-0.45, -0.25),
                    (-0.45, 1.0),
                    (-1.0, 1.0),
                ]),
                vec![],
            ),
            MapShape::H => (
                v(&[
                    (-1.0, -1.0),
                    (-0.45, -1.0),
                    (-0.45, -0.3),
                    (0.45, -0.3),
                    (0.45, -1.0),
                    (1.0, -1.0),
                    (1.0, 1.0),
                    (0.45, 1.0),
                    (0.45, 0.3),
                    (-0.45, 0.3),
                    (-0.45, 1.0),
                    (-1.0, 1.0),
                ]),
                vec![],
            ),
            MapShape::A => (
                v(&[
                    (-1.0, -1.0),
                    (-0.3, -1.0),
                    (-0.22, -0.45),
                    (0.22, -0.45),
                    (0.3, -1.0),
                    (1.0, -1.0),
                    (0.35, 1.0),
                    (-0.35, 1.0),
                ]),
                // the inside of the A, above the crossbar
                vec![v(&[(-0.18, 0.0), (0.18, 0.0), (0.09, 0.45), (-0.09, 0.45)])],
            ),
            MapShape::Hourglass => (
                v(&[
                    (-1.0, -1.0),
                    (-0.4, -1.0),
                    (0.0, -0.4),
                    (0.4, -1.0),
                    (1.0, -1.0),
                    (1.0, 1.0),
                    (0.4, 1.0),
                    (0.0, 0.4),
                    (-0.4, 1.0),
                    (-1.0, 1.0),
                ]),
                vec![],
            ),
            MapShape::Octagon => (
                v(&[
                    (-1.0, -0.45),
                    (-0.65, -1.0),
                    (0.65, -1.0),
                    (1.0, -0.45),
                    (1.0, 0.45),
                    (0.65, 1.0),
                    (-0.65, 1.0),
                    (-1.0, 0.45),
                ]),
                vec![],
            ),
            MapShape::Hexagon => (
                v(&[(-1.0, -0.45), (0.0, -1.0), (1.0, -0.45), (1.0, 0.45), (0.0, 1.0), (-1.0, 0.45)]),
                vec![],
            ),
            MapShape::Z => (
                v(&[
                    (-1.0, 0.3),
                    (-0.2, 0.3),
                    (-0.2, -1.0),
                    (1.0, -1.0),
                    (1.0, -0.3),
                    (0.2, -0.3),
                    (0.2, 1.0),
                    (-1.0, 1.0),
                ]),
                vec![],
            ),
        }
    }
}

/// The left half of a mirrored outline as an open path from the centre line
/// back to it (what the drawing tool edits in mirror mode).
pub fn left_half_path(outline: &[P2]) -> Vec<P2> {
    let poly = tidy(outline);
    // keep x <= 0
    let mut out: Vec<P2> = Vec::new();
    for (a, b) in edges(&poly) {
        if a.0 <= 1e-9 {
            out.push(a);
        }
        if (a.0 <= 1e-9) != (b.0 <= 1e-9) {
            let t = a.0 / (a.0 - b.0);
            out.push((0.0, a.1 + (b.1 - a.1) * t));
        }
    }
    let mut out: Vec<P2> = out.into_iter().map(|(x, y)| (if x.abs() < 1e-9 { 0.0 } else { x }, y)).collect();
    out.dedup();
    // rotate so the path starts after the centre-line edge and ends before it
    let n = out.len();
    if let Some(i) = (0..n).find(|&i| out[i].0 == 0.0 && out[(i + 1) % n].0 == 0.0) {
        out.rotate_left((i + 1) % n);
    }
    out
}

/// Full outline from a left-half path (start and end are pulled onto the
/// centre line).
pub fn mirror_path(path: &[P2]) -> Vec<P2> {
    if path.len() < 2 {
        return path.to_vec();
    }
    let mut half: Vec<P2> = path.iter().map(|&(x, y)| (x.min(0.0), y)).collect();
    let (first, last) = (half[0], half[half.len() - 1]);
    if first.0 != 0.0 {
        half.insert(0, (0.0, first.1));
    }
    if last.0 != 0.0 {
        half.push((0.0, last.1));
    }
    let mut full = half.clone();
    for &(x, y) in half.iter().rev() {
        if x != 0.0 {
            full.push((-x, y));
        }
    }
    full
}

/// Everything needed to turn a shape choice into a footprint.
#[derive(Debug, Clone, PartialEq)]
pub struct ShapeSpec {
    pub shape: MapShape,
    /// Drawn points (normalized): a left-half path when `symmetry` is
    /// Mirror, otherwise the whole outline.
    pub custom: Vec<P2>,
    pub custom_symmetry: Symmetry,
}

impl Default for ShapeSpec {
    fn default() -> Self {
        ShapeSpec {
            shape: MapShape::Rectangle,
            custom: Vec::new(),
            custom_symmetry: Symmetry::Mirror,
        }
    }
}

impl ShapeSpec {
    pub fn symmetry(&self) -> Symmetry {
        match self.shape {
            MapShape::Custom => self.custom_symmetry,
            s => s.symmetry(),
        }
    }

    /// Normalized outline and holes.
    pub fn normalized(&self) -> (Vec<P2>, Vec<Vec<P2>>) {
        match self.shape {
            MapShape::Custom if self.custom_symmetry == Symmetry::Mirror => (mirror_path(&self.custom), vec![]),
            MapShape::Custom => (self.custom.clone(), vec![]),
            s => s.normalized(),
        }
    }

    /// The footprint in world units for a playable area of `size`.
    pub fn footprint(&self, size: Vec3) -> Result<Footprint, String> {
        let (outline, holes) = self.normalized();
        if outline.len() < 3 {
            return Err("The outline needs at least three corners.".into());
        }
        let (hl, hw) = (size.x / 2.0, size.y / 2.0);
        let world = |p: &[P2]| -> Vec<P2> {
            p.iter()
                .map(|&(x, y)| {
                    (
                        ((x.clamp(-1.0, 1.0) * hl) / 16.0).round() * 16.0,
                        ((y.clamp(-1.0, 1.0) * hw) / 16.0).round() * 16.0,
                    )
                })
                .collect()
        };
        let outline = tidy(&world(&outline));
        if outline.len() < 3 || !is_simple(&outline) {
            return Err("The outline crosses itself. Move the corners so the edges don't overlap.".into());
        }
        let holes: Vec<Vec<P2>> = holes.iter().map(|h| tidy(&world(h))).filter(|h| h.len() >= 3).collect();
        let fp = Footprint { outline, holes };
        if fp.area() < 2_000_000.0 {
            return Err("The playable area is too small.".into());
        }
        Ok(fp)
    }
}

// ---------------------------------------------------------------------------
// Planner: where the spawn rooms and the objective go.

/// A spawn room's place: `origin` is the middle of its back wall's inner
/// face, `yaw` the direction it faces (a multiple of 90), and `width` /
/// `depth` its inside size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpawnSlot {
    pub origin: P2,
    pub yaw: f64,
    pub width: f64,
    pub depth: f64,
}

impl SpawnSlot {
    /// Local (forward, left) to world.
    pub fn to_world(&self, fwd: f64, left: f64) -> P2 {
        let q = (self.yaw / 90.0).round() as i32;
        let (x, y) = rot90((fwd, left), q);
        (self.origin.0 + x, self.origin.1 + y)
    }

    /// World rectangle of the room including its walls and some space in
    /// front of the door.
    pub fn keep_out(&self, door_clearance: f64) -> (P2, P2) {
        let hw = self.width / 2.0 + WALL;
        let a = self.to_world(-WALL, -hw);
        let b = self.to_world(self.depth + WALL + door_clearance, hw);
        ((a.0.min(b.0), a.1.min(b.1)), (a.0.max(b.0), a.1.max(b.1)))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub red: SpawnSlot,
    pub blu: SpawnSlot,
    /// Centre of the objective (KOTH point; CTF: middle of the map).
    pub objective: P2,
    /// Half-size of the open square around the objective.
    pub objective_room: f64,
}

pub const SPAWN_WIDTH: f64 = 1024.0;
pub const SPAWN_DEPTH: f64 = 768.0;
/// Open floor needed in front of a spawn door.
const DOOR_CLEARANCE: f64 = 320.0;

/// Westernmost spot for a `width` x `depth` spawn room facing +X in `fp`.
/// `accept` can veto a slot; `rank` orders the sideways (Y) positions tried.
fn find_west_slot(
    fp: &Footprint,
    width: f64,
    depth: f64,
    accept: &dyn Fn(&SpawnSlot) -> bool,
    rank: &dyn Fn(f64) -> f64,
) -> Option<SpawnSlot> {
    let ((x0, y0), (x1, y1)) = fp.bounds();
    let step = 32.0;
    let n = ((y1 - y0) / step).ceil() as i64;
    let mut ys: Vec<f64> = (0..=n).map(|k| ((y0 + k as f64 * step) / 16.0).round() * 16.0).collect();
    ys.sort_by(|a, b| rank(*a).total_cmp(&rank(*b)));
    let mut x = (x0 / 16.0).floor() * 16.0;
    while x + depth < x1 {
        for &y in &ys {
            let s = SpawnSlot {
                origin: (x, y),
                yaw: 0.0,
                width,
                depth,
            };
            let (lo, hi) = s.keep_out(DOOR_CLEARANCE);
            // the back wall may sit in the hull wall, so test from the inner face
            if fp.contains_rect((lo.0 + WALL, lo.1), hi) && accept(&s) {
                return Some(s);
            }
        }
        x += step;
    }
    None
}

/// RED's spawn: the biggest room that fits, facing east, north or south,
/// as far west as possible, and wholly west of `max_x`.
fn find_red(fp: &Footprint, max_x: f64) -> Option<SpawnSlot> {
    // bases belong at the ends: first look only in the western 30% of the
    // map, then a bit further in
    let ((x0, _), (x1, _)) = fp.bounds();
    for reach in [0.3, 0.45] {
        if let Some(s) = find_red_within(fp, max_x, x0 + (x1 - x0) * reach) {
            return Some(s);
        }
    }
    None
}

fn find_red_within(fp: &Footprint, max_x: f64, max_west: f64) -> Option<SpawnSlot> {
    let ((_, y0), (_, y1)) = fp.bounds();
    let cy = (y0 + y1) / 2.0;
    for (width, depth) in [
        (SPAWN_WIDTH, SPAWN_DEPTH),
        (896.0, SPAWN_DEPTH),
        (768.0, 640.0),
        (640.0, 640.0),
        (512.0, 512.0),
    ] {
        let mut found: Vec<SpawnSlot> = Vec::new();
        for q in [0, 1, 3] {
            // search in a frame turned so the room faces +X there, then turn back
            let turned = fp.rotated(-q);
            let to_world = |s: &SpawnSlot| SpawnSlot {
                origin: rot90(s.origin, q),
                yaw: 90.0 * q as f64,
                ..*s
            };
            let accept = |s: &SpawnSlot| {
                let w = to_world(s);
                w.keep_out(DOOR_CLEARANCE).1 .0 <= max_x && w.keep_out(0.0).0 .0 <= max_west
            };
            // sideways positions: near the middle when facing east, otherwise
            // as far west as possible
            let rank = |ty: f64| match q {
                0 => (ty - cy).abs(),
                1 => -ty, // turned y = -world x
                _ => ty,  // turned y = world x
            };
            if let Some(s) = find_west_slot(&turned, width, depth, &accept, &rank) {
                found.push(to_world(&s));
            }
        }
        // Of the rooms about as far west as the westernmost, take the one
        // whose door looks down the longest open stretch (not at a wall).
        let west = |s: &SpawnSlot| s.keep_out(0.0).0 .0;
        if let Some(w) = found.iter().map(west).reduce(f64::min) {
            return found
                .into_iter()
                .filter(|s| west(s) <= w + 256.0)
                .max_by(|a, b| door_view(fp, a).total_cmp(&door_view(fp, b)));
        }
    }
    None
}

/// How far a spawn room's door looks before hitting the outline (capped).
fn door_view(fp: &Footprint, s: &SpawnSlot) -> f64 {
    let o = s.to_world(s.depth + WALL + 1.0, 0.0);
    let f = s.to_world(s.depth + WALL + 2.0, 0.0);
    let d = (f.0 - o.0, f.1 - o.1);
    let mut best = 4096.0_f64;
    for poly in std::iter::once(&fp.outline).chain(&fp.holes) {
        for (a, b) in edges(poly) {
            // o + t d = a + u (b - a)
            let e = (b.0 - a.0, b.1 - a.1);
            let den = d.0 * e.1 - d.1 * e.0;
            if den.abs() < 1e-12 {
                continue;
            }
            let w = (a.0 - o.0, a.1 - o.1);
            let t = (w.0 * e.1 - w.1 * e.0) / den;
            let u = (w.0 * d.1 - w.1 * d.0) / den;
            if t > 0.0 && (0.0..=1.0).contains(&u) {
                best = best.min(t);
            }
        }
    }
    best
}

/// Largest open square (half-size, up to 768) centred on `p`.
fn clearance(fp: &Footprint, p: P2) -> f64 {
    let mut r = 768.0;
    while r >= 64.0 {
        if fp.contains_rect((p.0 - r, p.1 - r), (p.0 + r, p.1 + r)) {
            return r;
        }
        r -= 32.0;
    }
    0.0
}

fn rects_overlap(a: (P2, P2), b: (P2, P2)) -> bool {
    a.1 .0 > b.0 .0 && b.1 .0 > a.0 .0 && a.1 .1 > b.0 .1 && b.1 .1 > a.0 .1
}

/// Work out spawn rooms and the objective for a footprint.
pub fn plan(fp: &Footprint, symmetry: Symmetry) -> Result<Plan, String> {
    let ((x0, y0), (x1, y1)) = fp.bounds();
    let no_spawn = || {
        "There's no room for a spawn room at the ends. Each base needs a straight-sided area of at least 512 x 640 units; make the ends wider or the map bigger."
            .to_string()
    };
    let (red, blu) = match symmetry {
        Symmetry::Mirror | Symmetry::Rotate => {
            let red = find_red(fp, -64.0).ok_or_else(no_spawn)?;
            let blu = if symmetry == Symmetry::Mirror {
                SpawnSlot {
                    origin: (-red.origin.0, red.origin.1),
                    yaw: (180.0 - red.yaw).rem_euclid(360.0),
                    ..red
                }
            } else {
                SpawnSlot {
                    origin: (-red.origin.0, -red.origin.1),
                    yaw: (red.yaw + 180.0).rem_euclid(360.0),
                    ..red
                }
            };
            (red, blu)
        }
        Symmetry::Free => {
            let mid = (x0 + x1) / 2.0;
            let red = find_red(fp, mid - 64.0).ok_or_else(no_spawn)?;
            // BLU: the same search with the map turned round
            let turned = fp.rotated(2);
            let b = find_red(&turned, -mid - 64.0).ok_or_else(no_spawn)?;
            let blu = SpawnSlot {
                origin: rot90(b.origin, 2),
                yaw: (b.yaw + 180.0).rem_euclid(360.0),
                ..b
            };
            (red, blu)
        }
    };
    if rects_overlap(red.keep_out(DOOR_CLEARANCE), blu.keep_out(DOOR_CLEARANCE)) {
        return Err("The two spawn rooms would overlap. Make the map longer.".into());
    }

    // Objective: on the centre line for mirrored maps, the centre for turned
    // ones, otherwise the most open spot between the spawn doors.
    let red_door = red.to_world(red.depth + WALL, 0.0);
    let blu_door = blu.to_world(blu.depth + WALL, 0.0);
    let between = ((red_door.0 + blu_door.0) / 2.0, (red_door.1 + blu_door.1) / 2.0);
    let keep = [red.keep_out(DOOR_CLEARANCE), blu.keep_out(DOOR_CLEARANCE)];
    let candidates: Vec<P2> = match symmetry {
        Symmetry::Rotate => vec![(0.0, 0.0)],
        Symmetry::Mirror => {
            let n = ((y1 - y0) / 16.0) as i64;
            (0..=n).map(|k| (0.0, y0 + k as f64 * 16.0)).collect()
        }
        Symmetry::Free => {
            let mut v = Vec::new();
            let mut x = (x0 / 64.0).ceil() * 64.0;
            while x <= x1 {
                let mut y = (y0 / 64.0).ceil() * 64.0;
                while y <= y1 {
                    v.push((x, y));
                    y += 64.0;
                }
                x += 64.0;
            }
            v
        }
    };
    let mut best: Option<(f64, f64, P2)> = None; // (clearance, distance, point)
    for p in candidates {
        if !fp.contains(p) {
            continue;
        }
        let c = clearance(fp, p);
        if c < 192.0 {
            continue;
        }
        let zone = ((p.0 - 192.0, p.1 - 192.0), (p.0 + 192.0, p.1 + 192.0));
        if keep.iter().any(|k| rects_overlap(*k, zone)) {
            continue;
        }
        let d = ((p.0 - between.0).powi(2) + (p.1 - between.1).powi(2)).sqrt();
        let better = match best {
            None => true,
            Some((bc, bd, _)) => c > bc + 1.0 || ((c - bc).abs() <= 1.0 && d < bd),
        };
        if better {
            best = Some((c, d, p));
        }
    }
    let (room, _, objective) = best.ok_or_else(|| {
        "There's no open area in the middle for the objective (it needs at least 384 x 384 units). Widen the middle of the map.".to_string()
    })?;
    Ok(Plan {
        red,
        blu,
        objective: ((objective.0 / 16.0).round() * 16.0, (objective.1 / 16.0).round() * 16.0),
        objective_room: room,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZES: [Vec3; 4] = [
        Vec3::new(3072.0, 2048.0, 1024.0),
        Vec3::new(4608.0, 3072.0, 1280.0),
        Vec3::new(6144.0, 4096.0, 1536.0),
        Vec3::new(12288.0, 2048.0, 1024.0),
    ];

    #[test]
    fn size_limits_stay_inside_the_world() {
        let s = clamp_size(Vec3::new(1e9, 1e9, 1e9));
        assert!(s.x / 2.0 + WALL <= WORLD_HALF && s.y / 2.0 + WALL <= WORLD_HALF);
        assert!(s.z + WALL <= WORLD_HALF);
        assert_eq!(clamp_size(Vec3::new(1.0, 1.0, 1.0)), MIN_SIZE);
        assert_eq!(clamp_size(Vec3::new(5000.0, 3000.0, 1000.0)), Vec3::new(4992.0, 3008.0, 1024.0));
    }

    #[test]
    fn every_preset_plans_at_every_size() {
        for shape in MapShape::PRESETS {
            for size in SIZES {
                let spec = ShapeSpec {
                    shape,
                    ..Default::default()
                };
                let fp = spec.footprint(size).unwrap();
                let plan = plan(&fp, shape.symmetry()).unwrap_or_else(|e| panic!("{shape:?} {size:?}: {e}"));
                for s in [plan.red, plan.blu] {
                    let (a, b) = (s.to_world(0.0, -s.width / 2.0), s.to_world(s.depth, s.width / 2.0));
                    let (lo, hi) = ((a.0.min(b.0), a.1.min(b.1)), (a.0.max(b.0), a.1.max(b.1)));
                    assert!(fp.contains_rect(lo, hi), "{shape:?} {size:?} spawn room outside: {s:?}");
                }
                assert!(plan.red.origin.0 < 0.0 && plan.blu.origin.0 > 0.0, "{shape:?}: RED west, BLU east");
                assert!(fp.contains(plan.objective));
            }
        }
    }

    #[test]
    fn rectangle_spawns_are_flush_with_the_ends() {
        let fp = ShapeSpec::default().footprint(SIZES[1]).unwrap();
        let p = plan(&fp, Symmetry::Mirror).unwrap();
        assert_eq!(p.red.origin, (-2304.0, 0.0));
        assert_eq!(p.red.yaw, 0.0);
        assert_eq!(p.blu.origin, (2304.0, 0.0));
        assert_eq!(p.blu.yaw, 180.0);
        assert_eq!(p.objective, (0.0, 0.0));
    }

    #[test]
    fn a_shape_bases_sit_in_the_legs_facing_up() {
        let fp = ShapeSpec {
            shape: MapShape::A,
            ..Default::default()
        }
        .footprint(SIZES[1])
        .unwrap();
        let p = plan(&fp, Symmetry::Mirror).unwrap();
        assert_eq!(p.red.yaw, 90.0, "{p:?}");
        assert!(p.red.origin.1 < -1000.0);
        // not inside the A's hole
        assert!(!point_in_polygon(&fp.holes[0], p.objective));
    }

    #[test]
    fn mirror_drawing_round_trips_presets() {
        for shape in [MapShape::Cross, MapShape::T, MapShape::U, MapShape::H, MapShape::Hexagon] {
            let (outline, _) = shape.normalized();
            let half = left_half_path(&outline);
            let back = tidy(&mirror_path(&half));
            let orig = tidy(&outline);
            assert_eq!(back.len(), orig.len(), "{shape:?}: {back:?}");
            assert!((signed_area(&back) - signed_area(&orig)).abs() < 1e-9, "{shape:?}");
        }
    }

    #[test]
    fn convex_pieces_cover_every_preset_exactly() {
        for shape in MapShape::PRESETS {
            let fp = ShapeSpec {
                shape,
                ..Default::default()
            }
            .footprint(Vec3::new(4608.0, 3072.0, 1280.0))
            .unwrap();
            let pieces = convex_pieces(&fp.outline);
            let total: f64 = pieces.iter().map(|p| signed_area(p)).sum();
            assert!((total - signed_area(&fp.outline)).abs() < 1.0, "{shape:?}: {total}");
            for p in &pieces {
                let n = p.len();
                assert!(
                    (0..n).all(|k| cross(p[k], p[(k + 1) % n], p[(k + 2) % n]) > 0.0),
                    "{shape:?}: not convex {p:?}"
                );
            }
            if shape == MapShape::Rectangle {
                assert_eq!(pieces.len(), 1);
            }
        }
    }

    #[test]
    fn crossed_outlines_are_rejected() {
        let spec = ShapeSpec {
            shape: MapShape::Custom,
            custom: vec![(-1.0, -1.0), (1.0, 1.0), (1.0, -1.0), (-1.0, 1.0)],
            custom_symmetry: Symmetry::Free,
        };
        assert!(spec.footprint(SIZES[1]).is_err());
    }

    #[test]
    fn free_drawn_l_shape_plans() {
        let spec = ShapeSpec {
            shape: MapShape::Custom,
            custom: vec![(-1.0, -1.0), (1.0, -1.0), (1.0, -0.2), (-0.2, -0.2), (-0.2, 1.0), (-1.0, 1.0)],
            custom_symmetry: Symmetry::Free,
        };
        let fp = spec.footprint(SIZES[2]).unwrap();
        let p = plan(&fp, Symmetry::Free).unwrap();
        assert!(fp.contains(p.objective));
        assert!(p.red.origin.0 < p.blu.origin.0);
    }

    #[test]
    fn rect_containment() {
        let fp = ShapeSpec {
            shape: MapShape::Cross,
            ..Default::default()
        }
        .footprint(Vec3::new(4000.0, 4000.0, 1000.0))
        .unwrap();
        assert!(fp.contains_rect((-100.0, -100.0), (100.0, 100.0)));
        // the corner region of a cross is outside
        assert!(!fp.contains_rect((1000.0, 1000.0), (1200.0, 1200.0)));
        // a rect whose corners are all inside but which spans an outside notch
        let u = ShapeSpec {
            shape: MapShape::U,
            ..Default::default()
        }
        .footprint(Vec3::new(4000.0, 4000.0, 1000.0))
        .unwrap();
        assert!(u.contains((-1500.0, 1500.0)) && u.contains((1500.0, 1500.0)));
        assert!(!u.contains_rect((-1500.0, 1400.0), (1500.0, 1600.0)));
    }
}
