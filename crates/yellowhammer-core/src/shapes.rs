//! Brush shape primitives (block, ramp, stairs, cylinder, ...).
//!
//! Every shape is built in *local space* with its origin at the bottom-center:
//! X/Y centred on 0, Z running from 0 to the height. That makes dropping a shape
//! onto the floor trivial: its origin is the point you clicked.
//!
//! A shape turns into one or more convex [`Polyhedron`]s. Each face lists its
//! vertices counter-clockwise when seen from outside (right-hand rule gives the
//! outward normal), and carries a [`FaceRole`] used to pick its material.

use crate::geom::{Aabb, Angles, Vec3};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FaceRole {
    Top,
    Bottom,
    PosX,
    NegX,
    PosY,
    NegY,
    /// Sloped top of a ramp.
    Slope,
    /// Curved side of a cylinder.
    Side,
}

impl FaceRole {
    pub fn is_side(self) -> bool {
        matches!(
            self,
            FaceRole::PosX | FaceRole::NegX | FaceRole::PosY | FaceRole::NegY | FaceRole::Side
        )
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Face {
    pub indices: Vec<usize>,
    pub role: FaceRole,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Polyhedron {
    pub vertices: Vec<Vec3>,
    pub faces: Vec<Face>,
}

impl Polyhedron {
    pub fn face_points(&self, f: &Face) -> Vec<Vec3> {
        f.indices.iter().map(|&i| self.vertices[i]).collect()
    }

    /// Outward normal via Newell's method (robust for any convex polygon).
    pub fn face_normal(&self, f: &Face) -> Vec3 {
        let pts = self.face_points(f);
        let mut n = Vec3::ZERO;
        for i in 0..pts.len() {
            let a = pts[i];
            let b = pts[(i + 1) % pts.len()];
            n.x += (a.y - b.y) * (a.z + b.z);
            n.y += (a.z - b.z) * (a.x + b.x);
            n.z += (a.x - b.x) * (a.y + b.y);
        }
        n.normalized()
    }

    pub fn transformed(&self, origin: Vec3, angles: Angles) -> Polyhedron {
        Polyhedron {
            vertices: self.vertices.iter().map(|&v| angles.rotate(v) + origin).collect(),
            faces: self.faces.clone(),
        }
    }

    pub fn bounds(&self) -> Aabb {
        Aabb::from_points(self.vertices.iter().copied()).expect("polyhedron has vertices")
    }

    /// Box spanning `min..max` (used by generators that think in world AABBs).
    pub fn aabb(min: Vec3, max: Vec3) -> Polyhedron {
        let (a, b) = (min.min(max), min.max(max));
        let v = vec![
            Vec3::new(a.x, a.y, a.z),
            Vec3::new(b.x, a.y, a.z),
            Vec3::new(b.x, b.y, a.z),
            Vec3::new(a.x, b.y, a.z),
            Vec3::new(a.x, a.y, b.z),
            Vec3::new(b.x, a.y, b.z),
            Vec3::new(b.x, b.y, b.z),
            Vec3::new(a.x, b.y, b.z),
        ];
        Polyhedron {
            vertices: v,
            faces: vec![
                Face {
                    indices: vec![4, 5, 6, 7],
                    role: FaceRole::Top,
                },
                Face {
                    indices: vec![0, 3, 2, 1],
                    role: FaceRole::Bottom,
                },
                Face {
                    indices: vec![0, 1, 5, 4],
                    role: FaceRole::NegY,
                },
                Face {
                    indices: vec![1, 2, 6, 5],
                    role: FaceRole::PosX,
                },
                Face {
                    indices: vec![2, 3, 7, 6],
                    role: FaceRole::PosY,
                },
                Face {
                    indices: vec![3, 0, 4, 7],
                    role: FaceRole::NegX,
                },
            ],
        }
    }
}

/// The shapes offered in the asset explorer. Sizes are in Hammer units.
#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    /// Box. `size` = (length X, width Y, height Z).
    Block { size: Vec3 },
    /// Wedge rising from the -X edge (height 0) to the +X edge (full height).
    Ramp { size: Vec3 },
    /// Staircase rising toward +X, built from `steps` blocks.
    Stairs { size: Vec3, steps: u32 },
    /// Upright n-sided prism.
    Cylinder { radius: f64, height: f64, sides: u32 },
    /// Ball (an ellipsoid if the size isn't equal), stacked in `rings` bands.
    Sphere { size: Vec3, sides: u32, rings: u32 },
    /// Top half of a sphere.
    Dome { size: Vec3, sides: u32, rings: u32 },
    /// Cone; with 4 sides it's a pyramid.
    Cone { size: Vec3, sides: u32 },
    /// Smooth mound. `flat` (0..0.8) is how much of the top is level.
    Hill { size: Vec3, sides: u32, rings: u32, flat: f64 },
    /// Gable roof: a triangular prism with its ridge along Y.
    Roof { size: Vec3 },
    /// Wall with a round-topped opening through it (along Y).
    Arch { size: Vec3, thickness: f64, sides: u32 },
    /// Concave curve rising from the floor at -X to a vertical wall at +X.
    QuarterPipe { size: Vec3, sides: u32 },
    /// Quarter-circle wall, curving from the +X side round to the +Y side.
    CurvedWall { size: Vec3, thickness: f64, sides: u32 },
    /// Hollow round tower / ring.
    Tube { size: Vec3, thickness: f64, sides: u32 },
    /// Box with rounded vertical corners (`radius`, `sides` per corner).
    RoundedBlock { size: Vec3, radius: f64, sides: u32 },
    /// Flat star; `inner` is the inner radius as a fraction of the outer.
    Star { size: Vec3, points: u32, inner: f64 },
    /// Steps winding round a centre column, `turn` degrees in total.
    SpiralStairs { size: Vec3, steps: u32, turn: f64 },
    /// Upright prisms from convex outlines (local X/Y, counter-clockwise),
    /// all the same height: one object made of several pieces.
    Prism { pieces: Vec<Vec<(f64, f64)>>, height: f64 },
    /// Hollow box: walls `wall` thick, with an optional floor and ceiling
    /// slab. `open` leaves sides out (see [`Shape::OPEN_NEG_X`] and friends),
    /// which turns a room into a corridor.
    Room {
        size: Vec3,
        wall: f64,
        floor: bool,
        ceiling: bool,
        open: u8,
    },
    /// Solid with a flat bottom and a rounded top, running along Y: a tunnel
    /// bore when used as a hole, a hut or hangar when solid.
    Vault { size: Vec3, sides: u32 },
    /// Upside-down ramp: flat on top, with a sloped underside that is as deep
    /// as the full height at the +X end and nothing at the -X end. As a hole
    /// sunk into the ground it cuts a ramp leading down toward +X.
    Overhang { size: Vec3 },
}

/// An adjustable shape setting, for the inspector.
pub enum ShapeParam<'a> {
    Int {
        label: &'static str,
        value: &'a mut u32,
        min: u32,
        max: u32,
    },
    Float {
        label: &'static str,
        value: &'a mut f64,
        min: f64,
        max: f64,
        speed: f64,
    },
}

impl Shape {
    /// Bits of a room's `open`: which sides have no wall.
    pub const OPEN_NEG_X: u8 = 1;
    pub const OPEN_POS_X: u8 = 2;
    pub const OPEN_NEG_Y: u8 = 4;
    pub const OPEN_POS_Y: u8 = 8;

    pub fn kind_name(&self) -> &'static str {
        match self {
            Shape::Block { .. } => "Block",
            Shape::Ramp { .. } => "Ramp",
            Shape::Stairs { .. } => "Stairs",
            Shape::Cylinder { .. } => "Cylinder",
            Shape::Sphere { .. } => "Sphere",
            Shape::Dome { .. } => "Dome",
            Shape::Cone { .. } => "Cone",
            Shape::Hill { .. } => "Hill",
            Shape::Roof { .. } => "Roof",
            Shape::Arch { .. } => "Arch",
            Shape::QuarterPipe { .. } => "Quarter pipe",
            Shape::CurvedWall { .. } => "Curved wall",
            Shape::Tube { .. } => "Tube",
            Shape::RoundedBlock { .. } => "Rounded block",
            Shape::Star { .. } => "Star",
            Shape::SpiralStairs { .. } => "Spiral stairs",
            Shape::Prism { .. } => "Prism",
            Shape::Room { open, .. } if *open != 0 => "Corridor",
            Shape::Room { .. } => "Room",
            Shape::Vault { .. } => "Vault",
            Shape::Overhang { .. } => "Sloped cut",
        }
    }

    /// Settings besides the size, for the inspector.
    pub fn params_mut(&mut self) -> Vec<ShapeParam<'_>> {
        use ShapeParam::*;
        let sides = |v| Int {
            label: "Sides",
            value: v,
            min: 3,
            max: 64,
        };
        match self {
            Shape::Block { .. } | Shape::Ramp { .. } | Shape::Roof { .. } | Shape::Prism { .. } | Shape::Overhang { .. } => vec![],
            Shape::Room { wall, .. } => vec![Float {
                label: "Wall thickness",
                value: wall,
                min: 8.0,
                max: 64.0,
                speed: 8.0,
            }],
            Shape::Vault { sides: n, .. } => vec![Int {
                label: "Roundness",
                value: n,
                min: 2,
                max: 24,
            }],
            Shape::Stairs { steps, .. } => vec![Int {
                label: "Steps",
                value: steps,
                min: 1,
                max: 64,
            }],
            Shape::Cylinder { sides: n, .. } | Shape::Cone { sides: n, .. } => vec![sides(n)],
            Shape::Sphere { sides: n, rings, .. } | Shape::Dome { sides: n, rings, .. } => vec![
                sides(n),
                Int {
                    label: "Rings",
                    value: rings,
                    min: 2,
                    max: 24,
                },
            ],
            Shape::Hill { sides: n, rings, flat, .. } => vec![
                sides(n),
                Int {
                    label: "Rings",
                    value: rings,
                    min: 2,
                    max: 24,
                },
                Float {
                    label: "Flat top",
                    value: flat,
                    min: 0.0,
                    max: 0.8,
                    speed: 0.01,
                },
            ],
            Shape::Arch { thickness, sides: n, .. }
            | Shape::CurvedWall { thickness, sides: n, .. }
            | Shape::Tube { thickness, sides: n, .. } => vec![
                Float {
                    label: "Thickness",
                    value: thickness,
                    min: 4.0,
                    max: 4096.0,
                    speed: 1.0,
                },
                Int {
                    label: "Segments",
                    value: n,
                    min: 2,
                    max: 64,
                },
            ],
            Shape::QuarterPipe { sides: n, .. } => vec![Int {
                label: "Segments",
                value: n,
                min: 2,
                max: 32,
            }],
            Shape::RoundedBlock { radius, sides: n, .. } => vec![
                Float {
                    label: "Corner radius",
                    value: radius,
                    min: 0.0,
                    max: 4096.0,
                    speed: 1.0,
                },
                Int {
                    label: "Corner steps",
                    value: n,
                    min: 1,
                    max: 16,
                },
            ],
            Shape::Star { points, inner, .. } => vec![
                Int {
                    label: "Points",
                    value: points,
                    min: 3,
                    max: 16,
                },
                Float {
                    label: "Inner size",
                    value: inner,
                    min: 0.15,
                    max: 0.9,
                    speed: 0.01,
                },
            ],
            Shape::SpiralStairs { steps, turn, .. } => vec![
                Int {
                    label: "Steps",
                    value: steps,
                    min: 3,
                    max: 64,
                },
                Float {
                    label: "Turn (degrees)",
                    value: turn,
                    min: 45.0,
                    max: 1080.0,
                    speed: 5.0,
                },
            ],
        }
    }

    /// Bounding size (X, Y, Z) in local space.
    pub fn size(&self) -> Vec3 {
        if let Shape::Prism { pieces, height } = self {
            let all: Vec<(f64, f64)> = pieces.iter().flatten().copied().collect();
            let (lo, hi) = crate::footprint::poly_bounds(&all);
            return Vec3::new(hi.0 - lo.0, hi.1 - lo.1, *height);
        }
        match *self {
            Shape::Prism { .. } => unreachable!(),
            Shape::Cylinder { radius, height, .. } => Vec3::new(radius * 2.0, radius * 2.0, height),
            Shape::Block { size }
            | Shape::Ramp { size }
            | Shape::Stairs { size, .. }
            | Shape::Sphere { size, .. }
            | Shape::Dome { size, .. }
            | Shape::Cone { size, .. }
            | Shape::Hill { size, .. }
            | Shape::Roof { size }
            | Shape::Arch { size, .. }
            | Shape::QuarterPipe { size, .. }
            | Shape::CurvedWall { size, .. }
            | Shape::Tube { size, .. }
            | Shape::RoundedBlock { size, .. }
            | Shape::Star { size, .. }
            | Shape::Room { size, .. }
            | Shape::Vault { size, .. }
            | Shape::Overhang { size }
            | Shape::SpiralStairs { size, .. } => size,
        }
    }

    /// Resize to a new bounding size, keeping the shape kind.
    pub fn set_size(&mut self, s: Vec3) {
        let s = Vec3::new(s.x.max(1.0), s.y.max(1.0), s.z.max(1.0));
        match self {
            Shape::Cylinder { radius, height, .. } => {
                *radius = s.x.min(s.y) / 2.0;
                *height = s.z;
            }
            Shape::Block { size }
            | Shape::Ramp { size }
            | Shape::Stairs { size, .. }
            | Shape::Sphere { size, .. }
            | Shape::Dome { size, .. }
            | Shape::Cone { size, .. }
            | Shape::Hill { size, .. }
            | Shape::Roof { size }
            | Shape::Arch { size, .. }
            | Shape::QuarterPipe { size, .. }
            | Shape::CurvedWall { size, .. }
            | Shape::Tube { size, .. }
            | Shape::RoundedBlock { size, .. }
            | Shape::Star { size, .. }
            | Shape::Room { size, .. }
            | Shape::Vault { size, .. }
            | Shape::Overhang { size }
            | Shape::SpiralStairs { size, .. } => *size = s,
            Shape::Prism { pieces, height } => {
                let all: Vec<(f64, f64)> = pieces.iter().flatten().copied().collect();
                let (lo, hi) = crate::footprint::poly_bounds(&all);
                let (cx, cy) = ((lo.0 + hi.0) / 2.0, (lo.1 + hi.1) / 2.0);
                let (sx, sy) = (s.x / (hi.0 - lo.0).max(1.0), s.y / (hi.1 - lo.1).max(1.0));
                for p in pieces.iter_mut().flatten() {
                    *p = (cx + (p.0 - cx) * sx, cy + (p.1 - cy) * sy);
                }
                *height = s.z;
            }
        }
    }

    /// Convex pieces in local space.
    pub fn solids(&self) -> Vec<Polyhedron> {
        if let Shape::Prism { pieces, height } = self {
            return pieces.iter().filter_map(|p| extrude_xy(p, 0.0, *height)).collect();
        }
        match *self {
            Shape::Prism { .. } => unreachable!(),
            Shape::Block { size } => {
                let h = Vec3::new(size.x / 2.0, size.y / 2.0, 0.0);
                vec![Polyhedron::aabb(-h, h + Vec3::new(0.0, 0.0, size.z))]
            }
            Shape::Ramp { size } => vec![ramp(size)],
            Shape::Stairs { size, steps } => {
                let n = steps.max(1);
                let d = size.x / n as f64;
                (0..n)
                    .map(|i| {
                        let x0 = -size.x / 2.0 + d * i as f64;
                        let h = size.z * (i + 1) as f64 / n as f64;
                        Polyhedron::aabb(Vec3::new(x0, -size.y / 2.0, 0.0), Vec3::new(x0 + d, size.y / 2.0, h))
                    })
                    .collect()
            }
            Shape::Cylinder { radius, height, sides } => vec![cylinder(radius, height, sides.clamp(3, 64))],
            Shape::Sphere { size, sides, rings } => {
                let n = rings.clamp(2, 24) as usize;
                let profile: Vec<(f64, f64)> = (0..=n)
                    .map(|k| {
                        let a = std::f64::consts::PI * k as f64 / n as f64;
                        (a.sin(), (1.0 - a.cos()) / 2.0)
                    })
                    .collect();
                revolve(&profile, size, sides)
            }
            Shape::Dome { size, sides, rings } => {
                let n = rings.clamp(2, 24) as usize;
                let profile: Vec<(f64, f64)> = (0..=n)
                    .map(|k| {
                        let a = std::f64::consts::FRAC_PI_2 * k as f64 / n as f64;
                        (a.cos(), a.sin())
                    })
                    .collect();
                revolve(&profile, size, sides)
            }
            Shape::Cone { size, sides } => revolve(&[(1.0, 0.0), (0.0, 1.0)], size, sides),
            Shape::Hill { size, sides, rings, flat } => {
                let n = rings.clamp(2, 24) as usize;
                let flat = flat.clamp(0.0, 0.8);
                let profile: Vec<(f64, f64)> = (0..=n)
                    .map(|k| {
                        let t = k as f64 / n as f64;
                        // radius shrinks evenly, height follows a smooth S curve
                        (1.0 - (1.0 - flat) * t, (1.0 - (std::f64::consts::PI * t).cos()) / 2.0)
                    })
                    .collect();
                revolve(&profile, size, sides)
            }
            Shape::Roof { size } => {
                let (hx, hy) = (size.x / 2.0, size.y / 2.0);
                let tri = [(-hx, 0.0), (hx, 0.0), (0.0, size.z)];
                vec![extrude_xz(&tri, -hy, hy)].into_iter().flatten().collect()
            }
            Shape::Arch { size, thickness, sides } => arch(size, thickness, sides),
            Shape::Room {
                size,
                wall,
                floor,
                ceiling,
                open,
            } => room(size, wall, floor, ceiling, open),
            Shape::Vault { size, sides } => {
                let (hx, hy) = (size.x / 2.0, size.y / 2.0);
                let rise = hx.min(size.z);
                let spring = size.z - rise;
                let n = sides.clamp(2, 24);
                let mut poly = vec![(-hx, 0.0), (hx, 0.0)];
                for k in 0..=n {
                    let a = std::f64::consts::PI * k as f64 / n as f64;
                    poly.push((hx * a.cos(), spring + rise * a.sin()));
                }
                extrude_xz(&poly, -hy, hy).into_iter().collect()
            }
            Shape::Overhang { size } => {
                let (hx, hy) = (size.x / 2.0, size.y / 2.0);
                let tri = [(-hx, size.z), (hx, 0.0), (hx, size.z)];
                extrude_xz(&tri, -hy, hy).into_iter().collect()
            }
            Shape::QuarterPipe { size, sides } => {
                let (hx, hy) = (size.x / 2.0, size.y / 2.0);
                let rect = [-hx, 0.0, hx, size.z];
                let pieces = rect_minus_ellipse(rect, (-hx, size.z), (size.x, size.z), -90.0, 0.0, sides.clamp(2, 32));
                pieces.iter().filter_map(|p| extrude_xz(p, -hy, hy)).collect()
            }
            Shape::CurvedWall { size, thickness, sides } => {
                let c = (-size.x / 2.0, -size.y / 2.0);
                ring_pieces(c, (size.x, size.y), thickness, 0.0, 90.0, sides.clamp(2, 64))
                    .iter()
                    .filter_map(|p| extrude_xy(p, 0.0, size.z))
                    .collect()
            }
            Shape::Tube { size, thickness, sides } => {
                ring_pieces((0.0, 0.0), (size.x / 2.0, size.y / 2.0), thickness, 0.0, 360.0, sides.clamp(3, 64))
                    .iter()
                    .filter_map(|p| extrude_xy(p, 0.0, size.z))
                    .collect()
            }
            Shape::RoundedBlock { size, radius, sides } => {
                let (hx, hy) = (size.x / 2.0, size.y / 2.0);
                let r = radius.clamp(0.0, hx.min(hy));
                let n = sides.clamp(1, 16);
                let mut poly = Vec::new();
                // corners counter-clockwise, starting at +X+Y
                for (i, (cx, cy)) in [(hx - r, hy - r), (-hx + r, hy - r), (-hx + r, -hy + r), (hx - r, -hy + r)]
                    .into_iter()
                    .enumerate()
                {
                    for k in 0..=n {
                        let a = (90.0 * i as f64 + 90.0 * k as f64 / n as f64).to_radians();
                        poly.push((cx + r * a.cos(), cy + r * a.sin()));
                    }
                }
                extrude_xy(&poly, 0.0, size.z).into_iter().collect()
            }
            Shape::Star { size, points, inner } => star(size, points, inner),
            Shape::SpiralStairs { size, steps, turn } => spiral_stairs(size, steps, turn),
        }
    }
}

// ---------------------------------------------------------------------------
// Building blocks for the curved shapes. Everything ends up as convex pieces
// (Source brushes must be convex), with vertices on a 1/8 unit grid and face
// roles picked from each face's direction.

type P2 = (f64, f64);

fn snap8(v: f64) -> f64 {
    (v * 8.0).round() / 8.0
}

/// Role for a face of a generated shape, from its outward normal.
fn role_for_normal(n: Vec3) -> FaceRole {
    if n.z > 0.85 {
        FaceRole::Top
    } else if n.z < -0.85 {
        FaceRole::Bottom
    } else if n.z > 0.25 {
        FaceRole::Slope
    } else if n.x > 0.97 {
        FaceRole::PosX
    } else if n.x < -0.97 {
        FaceRole::NegX
    } else if n.y > 0.97 {
        FaceRole::PosY
    } else if n.y < -0.97 {
        FaceRole::NegY
    } else {
        FaceRole::Side
    }
}

/// Build a convex solid from vertices and faces in any winding: faces are
/// turned to point outward and given roles from their direction.
fn convex(vertices: Vec<Vec3>, faces: Vec<Vec<usize>>) -> Polyhedron {
    let c = vertices.iter().fold(Vec3::ZERO, |a, &b| a + b) * (1.0 / vertices.len() as f64);
    let mut p = Polyhedron { vertices, faces: vec![] };
    for mut idx in faces {
        let mut f = Face {
            indices: idx.clone(),
            role: FaceRole::Side,
        };
        let n = p.face_normal(&f);
        let fc = idx.iter().fold(Vec3::ZERO, |a, &i| a + p.vertices[i]) * (1.0 / idx.len() as f64);
        if n.dot(fc - c) < 0.0 {
            idx.reverse();
            f.indices = idx;
        }
        f.role = role_for_normal(p.face_normal(&f));
        p.faces.push(f);
    }
    p
}

/// Snap a 2D polygon to the grid and drop repeated or collinear points.
/// Returns None if nothing with area is left.
fn clean(poly: &[P2]) -> Option<Vec<P2>> {
    let mut pts: Vec<P2> = Vec::new();
    for &(x, y) in poly {
        let p = (snap8(x), snap8(y));
        if pts.last() != Some(&p) {
            pts.push(p);
        }
    }
    while pts.len() > 1 && pts.first() == pts.last() {
        pts.pop();
    }
    loop {
        let n = pts.len();
        if n < 3 {
            return None;
        }
        let bad = (0..n).find(|&i| {
            let (a, b, c) = (pts[(i + n - 1) % n], pts[i], pts[(i + 1) % n]);
            ((b.0 - a.0) * (c.1 - b.1) - (b.1 - a.1) * (c.0 - b.0)).abs() < 0.5
        });
        match bad {
            Some(i) => {
                pts.remove(i);
            }
            None => break,
        }
    }
    let area: f64 = (0..pts.len())
        .map(|i| {
            let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
            a.0 * b.1 - b.0 * a.1
        })
        .sum::<f64>()
        / 2.0;
    (area.abs() >= 1.0).then_some(pts)
}

fn prism(base: Vec<Vec3>, top: Vec<Vec3>) -> Polyhedron {
    let n = base.len();
    let mut v = base;
    v.extend(top);
    let mut faces = vec![(0..n).collect::<Vec<_>>(), (n..2 * n).collect()];
    for k in 0..n {
        let k1 = (k + 1) % n;
        faces.push(vec![k, k1, n + k1, n + k]);
    }
    convex(v, faces)
}

/// Upright prism from a polygon in the XY plane.
fn extrude_xy(poly: &[P2], z0: f64, z1: f64) -> Option<Polyhedron> {
    let pts = clean(poly)?;
    let (z0, z1) = (snap8(z0), snap8(z1));
    (z1 - z0 >= 1.0).then(|| {
        prism(
            pts.iter().map(|&(x, y)| Vec3::new(x, y, z0)).collect(),
            pts.iter().map(|&(x, y)| Vec3::new(x, y, z1)).collect(),
        )
    })
}

/// Prism from a polygon in the XZ plane, running along Y.
fn extrude_xz(poly: &[P2], y0: f64, y1: f64) -> Option<Polyhedron> {
    let pts = clean(poly)?;
    let (y0, y1) = (snap8(y0), snap8(y1));
    (y1 - y0 >= 1.0).then(|| {
        prism(
            pts.iter().map(|&(x, z)| Vec3::new(x, y0, z)).collect(),
            pts.iter().map(|&(x, z)| Vec3::new(x, y1, z)).collect(),
        )
    })
}

/// n points round a unit circle, placed so the polygon's flat sides touch
/// the unit square (a 4-sided one is exactly the square).
fn unit_ring(n: usize) -> Vec<P2> {
    let r = 1.0 / (std::f64::consts::PI / n as f64).cos();
    (0..n)
        .map(|k| {
            let a = std::f64::consts::TAU * (k as f64 + 0.5) / n as f64;
            (r * a.cos(), r * a.sin())
        })
        .collect()
}

/// Solid of revolution from a profile of (radius 0..1, height 0..1) pairs
/// going up, as a stack of convex bands (cones where the radius is 0).
fn revolve(profile: &[(f64, f64)], size: Vec3, sides: u32) -> Vec<Polyhedron> {
    let n = sides.clamp(3, 64) as usize;
    let ring = unit_ring(n);
    let (sx, sy) = (size.x / 2.0, size.y / 2.0);
    let at = |r: f64, z: f64| -> Vec<Vec3> {
        let z = snap8(z * size.z);
        ring.iter()
            .map(|&(x, y)| Vec3::new(snap8(x * r * sx), snap8(y * r * sy), z))
            .collect()
    };
    let mut out = Vec::new();
    for w in profile.windows(2) {
        let ((r0, z0), (r1, z1)) = (w[0], w[1]);
        if (z1 - z0) * size.z < 1.0 {
            continue;
        }
        let tiny = |r: f64| r * sx.min(sy) < 2.0;
        match (tiny(r0), tiny(r1)) {
            (true, true) => {}
            (false, true) | (true, false) => {
                // cone: ring plus apex
                let (rr, zr, za) = if tiny(r1) { (r0, z0, z1) } else { (r1, z1, z0) };
                let mut v = at(rr, zr);
                v.push(Vec3::new(0.0, 0.0, snap8(za * size.z)));
                let mut faces = vec![(0..n).collect::<Vec<_>>()];
                for k in 0..n {
                    faces.push(vec![k, (k + 1) % n, n]);
                }
                out.push(convex(v, faces));
            }
            (false, false) => out.push(prism(at(r0, z0), at(r1, z1))),
        }
    }
    out
}

/// Keep the part of `poly` where `a*x + b*y <= c` (Sutherland-Hodgman).
fn clip(poly: &[P2], a: f64, b: f64, c: f64) -> Vec<P2> {
    let inside = |p: P2| a * p.0 + b * p.1 <= c + 1e-9;
    let mut out = Vec::new();
    for i in 0..poly.len() {
        let (p, q) = (poly[i], poly[(i + 1) % poly.len()]);
        let (pi, qi) = (inside(p), inside(q));
        if pi {
            out.push(p);
        }
        if pi != qi {
            let dp = a * p.0 + b * p.1 - c;
            let dq = a * q.0 + b * q.1 - c;
            let t = dp / (dp - dq);
            out.push((p.0 + (q.0 - p.0) * t, p.1 + (q.1 - p.1) * t));
        }
    }
    out
}

/// Convex pieces of the rectangle `[x0, y0, x1, y1]` minus an ellipse at
/// `center` with `radii`, between angles `from..to` degrees (each piece is a
/// wedge of the rectangle beyond one chord of the ellipse).
fn rect_minus_ellipse(rect: [f64; 4], center: P2, radii: P2, from: f64, to: f64, segments: u32) -> Vec<Vec<P2>> {
    // work where the ellipse is a unit circle at the origin
    let to_unit = |(x, y): P2| ((x - center.0) / radii.0, (y - center.1) / radii.1);
    let from_unit = |(x, y): P2| (center.0 + x * radii.0, center.1 + y * radii.1);
    let r: Vec<P2> = [(rect[0], rect[1]), (rect[2], rect[1]), (rect[2], rect[3]), (rect[0], rect[3])]
        .into_iter()
        .map(to_unit)
        .collect();
    let n = segments.max(1);
    (0..n)
        .filter_map(|k| {
            let a0 = (from + (to - from) * k as f64 / n as f64).to_radians();
            let a1 = (from + (to - from) * (k + 1) as f64 / n as f64).to_radians();
            let (d0, d1) = ((a0.cos(), a0.sin()), (a1.cos(), a1.sin()));
            // left of the ray at a0: cross(d0, p) >= 0  ->  d0.y*x - d0.x*y <= 0
            let mut p = clip(&r, d0.1, -d0.0, 0.0);
            // right of the ray at a1: cross(d1, p) <= 0
            p = clip(&p, -d1.1, d1.0, 0.0);
            // beyond the chord
            let mid = ((a0 + a1) / 2.0, ((a1 - a0) / 2.0).cos());
            p = clip(&p, -mid.0.cos(), -mid.0.sin(), -mid.1);
            (p.len() >= 3).then(|| p.into_iter().map(from_unit).collect())
        })
        .collect()
}

/// Quads between an outer ellipse (radii) and one `thickness` smaller, from
/// `from` to `to` degrees round `center`.
fn ring_pieces(center: P2, radii: P2, thickness: f64, from: f64, to: f64, segments: u32) -> Vec<Vec<P2>> {
    let t = thickness.clamp(1.0, radii.0.min(radii.1) - 1.0).max(0.0);
    let inner = (radii.0 - t, radii.1 - t);
    let pt = |r: P2, a: f64| (center.0 + r.0 * a.cos(), center.1 + r.1 * a.sin());
    let n = segments.max(1);
    (0..n)
        .flat_map(|k| {
            let a0 = (from + (to - from) * k as f64 / n as f64).to_radians();
            let a1 = (from + (to - from) * (k + 1) as f64 / n as f64).to_radians();
            let quad = vec![pt(inner, a0), pt(radii, a0), pt(radii, a1), pt(inner, a1)];
            if is_convex(&quad) {
                vec![quad]
            } else {
                vec![vec![quad[0], quad[1], quad[2]], vec![quad[0], quad[2], quad[3]]]
            }
        })
        .collect()
}

fn is_convex(p: &[P2]) -> bool {
    let n = p.len();
    let cross = |i: usize| {
        let (a, b, c) = (p[i], p[(i + 1) % n], p[(i + 2) % n]);
        (b.0 - a.0) * (c.1 - b.1) - (b.1 - a.1) * (c.0 - b.0)
    };
    let s: Vec<f64> = (0..n).map(cross).collect();
    s.iter().all(|&c| c >= -1e-9) || s.iter().all(|&c| c <= 1e-9)
}

/// The inside of a room: (min, max) of the empty space, in local coordinates.
pub fn room_interior(size: Vec3, wall: f64, floor: bool, ceiling: bool, open: u8) -> (Vec3, Vec3) {
    let (hx, hy) = (size.x / 2.0, size.y / 2.0);
    let w = wall.clamp(1.0, (hx.min(hy) - 1.0).max(1.0));
    let t = w.min((size.z / 2.0 - 1.0).max(1.0));
    let side = |bit: u8| if open & bit == 0 { w } else { 0.0 };
    (
        Vec3::new(-hx + side(Shape::OPEN_NEG_X), -hy + side(Shape::OPEN_NEG_Y), if floor { t } else { 0.0 }),
        Vec3::new(hx - side(Shape::OPEN_POS_X), hy - side(Shape::OPEN_POS_Y), size.z - if ceiling { t } else { 0.0 }),
    )
}

/// Hollow box. The Y walls run the full length; the X walls fit between
/// them; the floor and ceiling slabs fill the space inside the walls (and
/// reach the edge on open sides), so no two pieces overlap.
fn room(size: Vec3, wall: f64, floor: bool, ceiling: bool, open: u8) -> Vec<Polyhedron> {
    let (hx, hy) = (size.x / 2.0, size.y / 2.0);
    let (lo, hi) = room_interior(size, wall, floor, ceiling, open);
    let mut out = Vec::new();
    let mut add = |a: Vec3, b: Vec3| {
        if b.x - a.x >= 1.0 && b.y - a.y >= 1.0 && b.z - a.z >= 1.0 {
            out.push(Polyhedron::aabb(a, b));
        }
    };
    if open & Shape::OPEN_NEG_Y == 0 {
        add(Vec3::new(-hx, -hy, 0.0), Vec3::new(hx, lo.y, size.z));
    }
    if open & Shape::OPEN_POS_Y == 0 {
        add(Vec3::new(-hx, hi.y, 0.0), Vec3::new(hx, hy, size.z));
    }
    if open & Shape::OPEN_NEG_X == 0 {
        add(Vec3::new(-hx, lo.y, 0.0), Vec3::new(lo.x, hi.y, size.z));
    }
    if open & Shape::OPEN_POS_X == 0 {
        add(Vec3::new(hi.x, lo.y, 0.0), Vec3::new(hx, hi.y, size.z));
    }
    if floor {
        add(Vec3::new(lo.x, lo.y, 0.0), Vec3::new(hi.x, hi.y, lo.z));
    }
    if ceiling {
        add(Vec3::new(lo.x, lo.y, hi.z), Vec3::new(hi.x, hi.y, size.z));
    }
    out
}

fn arch(size: Vec3, thickness: f64, segments: u32) -> Vec<Polyhedron> {
    let (hx, hy) = (size.x / 2.0, size.y / 2.0);
    let t = thickness.clamp(4.0, hx - 8.0).max(1.0);
    let r = hx - t; // opening radius
    let spring = (size.z - t - r).max(0.0); // where the curve starts
    let mut out: Vec<Polyhedron> = Vec::new();
    if spring >= 1.0 {
        // the two legs
        out.extend(extrude_xz(&[(-hx, 0.0), (-r, 0.0), (-r, spring), (-hx, spring)], -hy, hy));
        out.extend(extrude_xz(&[(r, 0.0), (hx, 0.0), (hx, spring), (r, spring)], -hy, hy));
    }
    let rect = [-hx, spring, hx, size.z];
    for p in rect_minus_ellipse(
        rect,
        (0.0, spring),
        (r, r.min(size.z - spring - 1.0).max(1.0)),
        0.0,
        180.0,
        segments.clamp(2, 64),
    ) {
        out.extend(extrude_xz(&p, -hy, hy));
    }
    out
}

fn star(size: Vec3, points: u32, inner: f64) -> Vec<Polyhedron> {
    let n = points.clamp(3, 16) as usize;
    let inner = inner.clamp(0.15, 0.9);
    let pt = |k: f64, r: f64| {
        let a = std::f64::consts::FRAC_PI_2 + std::f64::consts::TAU * k / n as f64;
        (r * a.cos(), r * a.sin())
    };
    let outer: Vec<P2> = (0..n).map(|k| pt(k as f64, 1.0)).collect();
    let inn: Vec<P2> = (0..n).map(|k| pt(k as f64 + 0.5, inner)).collect();
    // fit the star's actual extent to the size, centred
    let all = outer.iter().chain(&inn);
    let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for &(x, y) in all {
        x0 = x0.min(x);
        y0 = y0.min(y);
        x1 = x1.max(x);
        y1 = y1.max(y);
    }
    let fit = |(x, y): P2| {
        (
            (x - (x0 + x1) / 2.0) / (x1 - x0) * size.x,
            (y - (y0 + y1) / 2.0) / (y1 - y0) * size.y,
        )
    };
    let mut pieces: Vec<Vec<P2>> = vec![inn.iter().map(|&p| fit(p)).collect()];
    for k in 0..n {
        pieces.push(vec![fit(inn[(k + n - 1) % n]), fit(outer[k]), fit(inn[k])]);
    }
    pieces.iter().filter_map(|p| extrude_xy(p, 0.0, size.z)).collect()
}

fn spiral_stairs(size: Vec3, steps: u32, turn: f64) -> Vec<Polyhedron> {
    let n = steps.clamp(3, 64);
    let turn = turn.clamp(45.0, 1080.0);
    let (rx, ry) = (size.x / 2.0, size.y / 2.0);
    let rise = size.z / n as f64;
    let span = turn / n as f64;
    let mut out = Vec::new();
    for k in 0..n {
        let a0 = span * k as f64;
        // a step's wedge, split if it's wide so each piece stays convex
        let parts = (span / 90.0).ceil().max(1.0) as u32;
        let top = rise * (k + 1) as f64;
        let bottom = (top - rise * 2.0).max(0.0);
        for j in 0..parts {
            let b0 = (a0 + span * j as f64 / parts as f64).to_radians();
            let b1 = (a0 + span * (j + 1) as f64 / parts as f64).to_radians();
            let bm = (b0 + b1) / 2.0;
            let wedge = [
                (0.0, 0.0),
                (rx * b0.cos(), ry * b0.sin()),
                (rx * bm.cos(), ry * bm.sin()),
                (rx * b1.cos(), ry * b1.sin()),
            ];
            out.extend(extrude_xy(&wedge, bottom, top));
        }
    }
    // centre column
    let cr = (rx.min(ry) * 0.12).max(8.0);
    let column: Vec<P2> = unit_ring(8).into_iter().map(|(x, y)| (x * cr, y * cr)).collect();
    out.extend(extrude_xy(&column, 0.0, size.z));
    out
}

fn ramp(size: Vec3) -> Polyhedron {
    let (hx, hy, h) = (size.x / 2.0, size.y / 2.0, size.z);
    let v = vec![
        Vec3::new(-hx, -hy, 0.0), // 0
        Vec3::new(hx, -hy, 0.0),  // 1
        Vec3::new(hx, hy, 0.0),   // 2
        Vec3::new(-hx, hy, 0.0),  // 3
        Vec3::new(hx, -hy, h),    // 4
        Vec3::new(hx, hy, h),     // 5
    ];
    Polyhedron {
        vertices: v,
        faces: vec![
            Face {
                indices: vec![0, 3, 2, 1],
                role: FaceRole::Bottom,
            },
            Face {
                indices: vec![1, 2, 5, 4],
                role: FaceRole::PosX,
            },
            Face {
                indices: vec![0, 4, 5, 3],
                role: FaceRole::Slope,
            },
            Face {
                indices: vec![0, 1, 4],
                role: FaceRole::NegY,
            },
            Face {
                indices: vec![2, 3, 5],
                role: FaceRole::PosY,
            },
        ],
    }
}

fn cylinder(r: f64, h: f64, n: u32) -> Polyhedron {
    let n = n as usize;
    let mut v = Vec::with_capacity(n * 2);
    for k in 0..n {
        let a = std::f64::consts::TAU * k as f64 / n as f64;
        // round to 1/8 unit so the VMF stays tidy
        let x = (r * a.cos() * 8.0).round() / 8.0;
        let y = (r * a.sin() * 8.0).round() / 8.0;
        v.push(Vec3::new(x, y, 0.0));
    }
    for k in 0..n {
        let b = v[k];
        v.push(Vec3::new(b.x, b.y, h));
    }
    let mut faces = Vec::with_capacity(n + 2);
    faces.push(Face {
        indices: (n..2 * n).collect(),
        role: FaceRole::Top,
    });
    faces.push(Face {
        indices: (0..n).rev().collect(),
        role: FaceRole::Bottom,
    });
    for k in 0..n {
        let k1 = (k + 1) % n;
        faces.push(Face {
            indices: vec![k, k1, n + k1, n + k],
            role: FaceRole::Side,
        });
    }
    Polyhedron { vertices: v, faces }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every face normal must point away from the solid's centroid.
    fn assert_outward(p: &Polyhedron) {
        let c = p.vertices.iter().fold(Vec3::ZERO, |a, &b| a + b) * (1.0 / p.vertices.len() as f64);
        for f in &p.faces {
            let n = p.face_normal(f);
            let on_face = p.vertices[f.indices[0]];
            assert!(n.dot(on_face - c) > 0.0, "face {:?} points inward", f.role);
        }
    }

    #[test]
    fn all_shapes_have_outward_faces() {
        let shapes = [
            Shape::Block {
                size: Vec3::new(128.0, 64.0, 32.0),
            },
            Shape::Ramp {
                size: Vec3::new(256.0, 128.0, 64.0),
            },
            Shape::Stairs {
                size: Vec3::new(256.0, 128.0, 128.0),
                steps: 8,
            },
            Shape::Cylinder {
                radius: 64.0,
                height: 128.0,
                sides: 12,
            },
        ];
        let shapes: Vec<Shape> = shapes.into_iter().chain(curvy_shapes()).collect();
        for s in &shapes {
            for p in s.solids() {
                assert_outward(&p);
                assert_outward(&p.transformed(Vec3::new(10.0, 20.0, 30.0), Angles::yaw(37.0)));
            }
        }
    }

    fn curvy_shapes() -> Vec<Shape> {
        let v = Vec3::new;
        vec![
            Shape::Sphere {
                size: v(256.0, 256.0, 256.0),
                sides: 16,
                rings: 8,
            },
            Shape::Sphere {
                size: v(300.0, 128.0, 90.0),
                sides: 12,
                rings: 6,
            },
            Shape::Dome {
                size: v(512.0, 512.0, 256.0),
                sides: 16,
                rings: 6,
            },
            Shape::Cone {
                size: v(128.0, 128.0, 256.0),
                sides: 12,
            },
            Shape::Cone {
                size: v(256.0, 256.0, 192.0),
                sides: 4,
            },
            Shape::Hill {
                size: v(1024.0, 768.0, 192.0),
                sides: 16,
                rings: 6,
                flat: 0.0,
            },
            Shape::Hill {
                size: v(1024.0, 1024.0, 256.0),
                sides: 16,
                rings: 5,
                flat: 0.5,
            },
            Shape::Roof {
                size: v(256.0, 512.0, 128.0),
            },
            Shape::Arch {
                size: v(256.0, 32.0, 256.0),
                thickness: 32.0,
                sides: 8,
            },
            Shape::Arch {
                size: v(512.0, 64.0, 200.0),
                thickness: 48.0,
                sides: 10,
            },
            Shape::QuarterPipe {
                size: v(256.0, 256.0, 256.0),
                sides: 8,
            },
            Shape::CurvedWall {
                size: v(512.0, 512.0, 256.0),
                thickness: 32.0,
                sides: 8,
            },
            Shape::CurvedWall {
                size: v(700.0, 300.0, 128.0),
                thickness: 24.0,
                sides: 6,
            },
            Shape::Tube {
                size: v(384.0, 384.0, 512.0),
                thickness: 32.0,
                sides: 16,
            },
            Shape::RoundedBlock {
                size: v(256.0, 256.0, 32.0),
                radius: 64.0,
                sides: 4,
            },
            Shape::Star {
                size: v(256.0, 256.0, 32.0),
                points: 5,
                inner: 0.45,
            },
            Shape::SpiralStairs {
                size: v(256.0, 256.0, 256.0),
                steps: 16,
                turn: 360.0,
            },
        ]
    }

    #[test]
    fn curvy_shapes_fit_their_size_and_make_valid_brushes() {
        for s in curvy_shapes() {
            let solids = s.solids();
            assert!(!solids.is_empty(), "{s:?}");
            let size = s.size();
            let b = Aabb::from_points(solids.iter().flat_map(|p| p.vertices.iter().copied())).unwrap();
            // origin at the bottom centre, fills its box (within rounding)
            assert!(b.min.z.abs() < 0.2, "{s:?} min z {}", b.min.z);
            assert!((b.max.z - size.z).abs() < 0.5, "{s:?} top {} vs {}", b.max.z, size.z);
            assert!((b.max.x - b.min.x - size.x).abs() < 1.0, "{s:?} width {}", b.max.x - b.min.x);
            assert!((b.max.y - b.min.y - size.y).abs() < 1.0, "{s:?} depth {}", b.max.y - b.min.y);
            for p in &solids {
                assert!(p.faces.len() >= 4, "{s:?}");
                for f in &p.faces {
                    assert!(f.indices.len() >= 3);
                    // every vertex lies on or behind every face plane: convex
                    let n = p.face_normal(f);
                    let o = p.vertices[f.indices[0]];
                    for v in &p.vertices {
                        assert!(n.dot(*v - o) < 0.6, "{s:?}: not convex ({})", n.dot(*v - o));
                    }
                }
            }
        }
    }

    #[test]
    fn arch_leaves_an_opening() {
        let s = Shape::Arch {
            size: Vec3::new(256.0, 32.0, 256.0),
            thickness: 32.0,
            sides: 8,
        };
        let solids = s.solids();
        // a point in the middle of the doorway is inside no piece
        let p = Vec3::new(0.0, 0.0, 100.0);
        let inside = |poly: &Polyhedron| {
            poly.faces
                .iter()
                .all(|f| poly.face_normal(f).dot(p - poly.vertices[f.indices[0]]) < 0.0)
        };
        assert!(!solids.iter().any(inside));
        // but the top of the arch is solid
        let top = Vec3::new(5.0, 0.0, 240.0);
        assert!(solids.iter().any(|poly| poly
            .faces
            .iter()
            .all(|f| poly.face_normal(f).dot(top - poly.vertices[f.indices[0]]) < 0.0)));
    }

    #[test]
    fn steep_hills_get_slope_faces_and_a_flat_top() {
        let s = Shape::Hill {
            size: Vec3::new(1024.0, 1024.0, 384.0),
            sides: 16,
            rings: 6,
            flat: 0.3,
        };
        let roles: Vec<FaceRole> = s.solids().iter().flat_map(|p| p.faces.iter().map(|f| f.role)).collect();
        assert!(roles.contains(&FaceRole::Top));
        assert!(roles.contains(&FaceRole::Slope) || roles.contains(&FaceRole::Side));
    }

    #[test]
    fn block_origin_is_bottom_center() {
        let b = Shape::Block {
            size: Vec3::new(128.0, 64.0, 32.0),
        }
        .solids()[0]
            .bounds();
        assert_eq!(b.min, Vec3::new(-64.0, -32.0, 0.0));
        assert_eq!(b.max, Vec3::new(64.0, 32.0, 32.0));
    }

    #[test]
    fn stairs_split_into_steps() {
        let s = Shape::Stairs {
            size: Vec3::new(256.0, 128.0, 128.0),
            steps: 8,
        };
        let solids = s.solids();
        assert_eq!(solids.len(), 8);
        assert_eq!(solids[7].bounds().max.z, 128.0);
        assert_eq!(solids[0].bounds().max.z, 16.0);
    }
}
