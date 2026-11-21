//! Minimal geometry in Source/Hammer conventions: Z is up, 1 unit = 1 Hammer
//! unit (HU, ~1.9 cm), angles are `pitch yaw roll` in degrees.

use std::ops::{Add, AddAssign, Mul, Neg, Sub};

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Vec3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl Vec3 {
    pub const ZERO: Vec3 = Vec3 { x: 0.0, y: 0.0, z: 0.0 };
    pub const UP: Vec3 = Vec3 { x: 0.0, y: 0.0, z: 1.0 };

    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Vec3 { x, y, z }
    }
    pub fn splat(v: f64) -> Self {
        Vec3::new(v, v, v)
    }
    pub fn dot(self, o: Vec3) -> f64 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }
    pub fn cross(self, o: Vec3) -> Vec3 {
        Vec3::new(
            self.y * o.z - self.z * o.y,
            self.z * o.x - self.x * o.z,
            self.x * o.y - self.y * o.x,
        )
    }
    pub fn length(self) -> f64 {
        self.dot(self).sqrt()
    }
    pub fn normalized(self) -> Vec3 {
        let l = self.length();
        if l == 0.0 {
            self
        } else {
            self * (1.0 / l)
        }
    }
    pub fn min(self, o: Vec3) -> Vec3 {
        Vec3::new(self.x.min(o.x), self.y.min(o.y), self.z.min(o.z))
    }
    pub fn max(self, o: Vec3) -> Vec3 {
        Vec3::new(self.x.max(o.x), self.y.max(o.y), self.z.max(o.z))
    }
    pub fn mul_elem(self, o: Vec3) -> Vec3 {
        Vec3::new(self.x * o.x, self.y * o.y, self.z * o.z)
    }
    /// Snap every component to a multiple of `grid`.
    pub fn snapped(self, grid: f64) -> Vec3 {
        if grid <= 0.0 {
            return self;
        }
        Vec3::new(
            (self.x / grid).round() * grid,
            (self.y / grid).round() * grid,
            (self.z / grid).round() * grid,
        )
    }
    /// "x y z" as used by VMF `origin` keys.
    pub fn to_vmf(self) -> String {
        format!("{} {} {}", fmt_num(self.x), fmt_num(self.y), fmt_num(self.z))
    }
    /// "(x y z)" as used in VMF plane definitions.
    pub fn to_vmf_paren(self) -> String {
        format!("({})", self.to_vmf())
    }
}

impl Add for Vec3 {
    type Output = Vec3;
    fn add(self, o: Vec3) -> Vec3 {
        Vec3::new(self.x + o.x, self.y + o.y, self.z + o.z)
    }
}
impl AddAssign for Vec3 {
    fn add_assign(&mut self, o: Vec3) {
        *self = *self + o;
    }
}
impl Sub for Vec3 {
    type Output = Vec3;
    fn sub(self, o: Vec3) -> Vec3 {
        Vec3::new(self.x - o.x, self.y - o.y, self.z - o.z)
    }
}
impl Mul<f64> for Vec3 {
    type Output = Vec3;
    fn mul(self, s: f64) -> Vec3 {
        Vec3::new(self.x * s, self.y * s, self.z * s)
    }
}
impl Neg for Vec3 {
    type Output = Vec3;
    fn neg(self) -> Vec3 {
        Vec3::new(-self.x, -self.y, -self.z)
    }
}

/// Format a number compactly for VMF output: up to 3 decimals, no trailing
/// zeros, never "-0".
pub fn fmt_num(v: f64) -> String {
    let r = (v * 1000.0).round() / 1000.0;
    let r = if r == 0.0 { 0.0 } else { r };
    let s = format!("{:.3}", r);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    s.to_string()
}

/// Source QAngle: pitch (about Y), yaw (about Z), roll (about X), degrees.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Angles {
    pub pitch: f64,
    pub yaw: f64,
    pub roll: f64,
}

impl Angles {
    pub const fn new(pitch: f64, yaw: f64, roll: f64) -> Self {
        Angles { pitch, yaw, roll }
    }
    pub const fn yaw(yaw: f64) -> Self {
        Angles {
            pitch: 0.0,
            yaw,
            roll: 0.0,
        }
    }
    /// Angles that look from `from` towards `to` (Source: positive pitch looks down).
    pub fn look_at(from: Vec3, to: Vec3) -> Self {
        let d = to - from;
        let flat = (d.x * d.x + d.y * d.y).sqrt();
        Angles {
            pitch: -d.z.atan2(flat).to_degrees(),
            yaw: d.y.atan2(d.x).to_degrees(),
            roll: 0.0,
        }
    }
    /// Unit vector the angles look along.
    pub fn forward(&self) -> Vec3 {
        let (sy, cy) = self.yaw.to_radians().sin_cos();
        let (sp, cp) = self.pitch.to_radians().sin_cos();
        Vec3::new(cp * cy, cp * sy, -sp)
    }
    pub fn is_identity(&self) -> bool {
        self.pitch == 0.0 && self.yaw == 0.0 && self.roll == 0.0
    }
    /// Same math as Source's `AngleMatrix`: columns are forward, left, up.
    pub fn matrix(&self) -> [[f64; 3]; 3] {
        let (sy, cy) = self.yaw.to_radians().sin_cos();
        let (sp, cp) = self.pitch.to_radians().sin_cos();
        let (sr, cr) = self.roll.to_radians().sin_cos();
        [
            [cp * cy, sr * sp * cy - cr * sy, cr * sp * cy + sr * sy],
            [cp * sy, sr * sp * sy + cr * cy, cr * sp * sy - sr * cy],
            [-sp, sr * cp, cr * cp],
        ]
    }
    pub fn rotate(&self, v: Vec3) -> Vec3 {
        if self.is_identity() {
            return v;
        }
        let m = self.matrix();
        Vec3::new(
            m[0][0] * v.x + m[0][1] * v.y + m[0][2] * v.z,
            m[1][0] * v.x + m[1][1] * v.y + m[1][2] * v.z,
            m[2][0] * v.x + m[2][1] * v.y + m[2][2] * v.z,
        )
    }
    pub fn to_vmf(self) -> String {
        format!("{} {} {}", fmt_num(self.pitch), fmt_num(self.yaw), fmt_num(self.roll))
    }
}

/// Axis-aligned bounding box.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}

impl Aabb {
    pub fn new(a: Vec3, b: Vec3) -> Self {
        Aabb {
            min: a.min(b),
            max: a.max(b),
        }
    }
    pub fn from_points<I: IntoIterator<Item = Vec3>>(pts: I) -> Option<Aabb> {
        let mut it = pts.into_iter();
        let first = it.next()?;
        let mut bb = Aabb { min: first, max: first };
        for p in it {
            bb.min = bb.min.min(p);
            bb.max = bb.max.max(p);
        }
        Some(bb)
    }
    pub fn size(&self) -> Vec3 {
        self.max - self.min
    }
    pub fn center(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }
    pub fn contains(&self, p: Vec3) -> bool {
        p.x >= self.min.x && p.y >= self.min.y && p.z >= self.min.z && p.x <= self.max.x && p.y <= self.max.y && p.z <= self.max.z
    }
    /// Strict containment (point not on the boundary).
    pub fn contains_strict(&self, p: Vec3) -> bool {
        p.x > self.min.x && p.y > self.min.y && p.z > self.min.z && p.x < self.max.x && p.y < self.max.y && p.z < self.max.z
    }
    pub fn intersects(&self, o: &Aabb) -> bool {
        self.min.x < o.max.x
            && self.max.x > o.min.x
            && self.min.y < o.max.y
            && self.max.y > o.min.y
            && self.min.z < o.max.z
            && self.max.z > o.min.z
    }
    pub fn expanded(&self, by: f64) -> Aabb {
        Aabb {
            min: self.min - Vec3::splat(by),
            max: self.max + Vec3::splat(by),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: Vec3, b: Vec3) -> bool {
        (a - b).length() < 1e-9
    }

    #[test]
    fn yaw_90_turns_x_into_y() {
        let r = Angles::yaw(90.0).rotate(Vec3::new(1.0, 0.0, 0.0));
        assert!(approx(r, Vec3::new(0.0, 1.0, 0.0)), "{r:?}");
    }

    #[test]
    fn pitch_positive_points_down() {
        // In Source, positive pitch looks down.
        let r = Angles::new(90.0, 0.0, 0.0).rotate(Vec3::new(1.0, 0.0, 0.0));
        assert!(approx(r, Vec3::new(0.0, 0.0, -1.0)), "{r:?}");
    }

    #[test]
    fn look_at_matches_forward_and_rotation() {
        let from = Vec3::new(100.0, -300.0, 500.0);
        let to = Vec3::new(-50.0, 120.0, 64.0);
        let a = Angles::look_at(from, to);
        let want = (to - from).normalized();
        assert!(approx(a.forward(), want), "{:?}", a.forward());
        assert!(approx(a.rotate(Vec3::new(1.0, 0.0, 0.0)), want));
        assert!(a.pitch > 0.0, "looking down is positive pitch");
    }

    #[test]
    fn number_formatting() {
        assert_eq!(fmt_num(64.0), "64");
        assert_eq!(fmt_num(-0.0001), "0");
        assert_eq!(fmt_num(1.25), "1.25");
        assert_eq!(fmt_num(-1.23456), "-1.235");
    }
}
