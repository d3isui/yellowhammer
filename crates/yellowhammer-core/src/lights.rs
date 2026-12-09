//! Point lights for indoor spaces: brightness levels, reading/writing a
//! light's settings, filling an area with a grid of lights, and (re)lighting
//! the spawn rooms.
//!
//! Enclosed rooms get no sunlight in Source, only what bounces in through
//! openings, so anything with a roof needs its own `light` entities.

use crate::document::{get_kv, set_kv, EntityData, MapDocument, MapObject, ObjectKind, Transform};
use crate::geom::{Aabb, Vec3};

/// Name given to the lights the wizard puts in spawn rooms.
pub const SPAWN_LIGHT_NAME: &str = "Spawn light";
/// Group for lights added with "Light this area".
pub const LIGHTS_GROUP: &str = "Lights";

/// A warm white, close to TF2's indoor bulbs.
pub const WARM_WHITE: [u8; 3] = [255, 236, 204];

/// Named brightness levels (the `_light` brightness value).
pub const LEVELS: [(&str, f64); 4] = [("Dim", 150.0), ("Normal", 300.0), ("Bright", 500.0), ("Very bright", 800.0)];

/// Spawn rooms default to bright: players spend a moment there and TF2's own
/// spawn rooms are well lit.
pub const SPAWN_DEFAULT: f64 = 500.0;

/// Gap between lights in a filled area, and the default reach of one light.
pub const SPACING: f64 = 256.0;
pub const DEFAULT_REACH: f64 = 640.0;

/// The label of the level closest to `brightness`.
pub fn level_label(brightness: f64) -> &'static str {
    LEVELS
        .iter()
        .min_by(|a, b| (a.1 - brightness).abs().total_cmp(&(b.1 - brightness).abs()))
        .map(|l| l.0)
        .unwrap_or("Normal")
}

/// The editable settings of a `light` / `light_spot`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LightParams {
    pub color: [u8; 3],
    pub brightness: f64,
    /// Distance where the light fades out completely (`_zero_percent_distance`).
    pub reach: f64,
}

impl Default for LightParams {
    fn default() -> Self {
        LightParams {
            color: WARM_WHITE,
            brightness: 300.0,
            reach: DEFAULT_REACH,
        }
    }
}

impl LightParams {
    pub fn read(kvs: &[(String, String)]) -> LightParams {
        let mut p = LightParams::default();
        if let Some(v) = get_kv(kvs, "_light") {
            let n: Vec<f64> = v.split_whitespace().filter_map(|t| t.parse().ok()).collect();
            if n.len() >= 3 {
                p.color = [n[0], n[1], n[2]].map(|c| c.clamp(0.0, 255.0) as u8);
            }
            if let Some(b) = n.get(3) {
                p.brightness = *b;
            }
        }
        if let Some(r) = get_kv(kvs, "_zero_percent_distance").and_then(|v| v.trim().parse::<f64>().ok()) {
            if r > 0.0 {
                p.reach = r;
            }
        }
        p
    }

    /// Writes `_light` and the fade distances. Using the 50%/0% distances
    /// (instead of Source's default quadratic falloff) makes brightness behave
    /// predictably: full near the light, half at 40% of the reach, none at the reach.
    pub fn write(&self, kvs: &mut Vec<(String, String)>) {
        let [r, g, b] = self.color;
        set_kv(kvs, "_light", format!("{r} {g} {b} {}", self.brightness.round()));
        set_kv(kvs, "_fifty_percent_distance", (self.reach * 0.4).round());
        set_kv(kvs, "_zero_percent_distance", self.reach.round());
    }
}

pub fn light(name: &str, group: &str, at: Vec3, p: LightParams) -> MapObject {
    let mut data = EntityData::new("light");
    p.write(&mut data.keyvalues);
    MapObject::entity(name, group, Transform::at(at), data)
}

/// Where to put lights to light up `area`: a grid about [`SPACING`] apart.
/// A tall area is treated as a room (lights just under its top); a flat one
/// as a floor or platform (lights hang 160 units above it).
pub fn fill_positions(area: &Aabb) -> Vec<Vec3> {
    let size = area.max - area.min;
    let z = if size.z >= 96.0 { area.max.z - 32.0 } else { area.max.z + 160.0 };
    let axis = |lo: f64, len: f64| -> Vec<f64> {
        let n = ((len / SPACING).round() as usize).clamp(1, 16);
        let step = len / n as f64;
        (0..n).map(|i| ((lo + step * (i as f64 + 0.5)) / 8.0).round() * 8.0).collect()
    };
    let xs = axis(area.min.x, size.x);
    let ys = axis(area.min.y, size.y);
    xs.iter().flat_map(|&x| ys.iter().map(move |&y| Vec3::new(x, y, z))).collect()
}

pub fn fill(area: &Aabb, name: &str, group: &str, p: LightParams) -> Vec<MapObject> {
    fill_positions(area).into_iter().map(|at| light(name, group, at, p)).collect()
}

/// Brush setting: brightness of the lights added automatically when the map
/// is exported (rooms with a ceiling, and holes that bore enclosed spaces).
pub const AUTO_LIGHT_KEY: &str = "yh_light";

/// Brightness of an object's automatic lights (0: none).
pub fn auto_light(o: &MapObject) -> f64 {
    match &o.kind {
        ObjectKind::Brush(b) => get_kv(&b.keyvalues, AUTO_LIGHT_KEY).and_then(|v| v.parse().ok()).unwrap_or(0.0),
        _ => 0.0,
    }
}

pub fn set_auto_light(o: &mut MapObject, brightness: f64) {
    if let ObjectKind::Brush(b) = &mut o.kind {
        if brightness > 0.0 {
            set_kv(&mut b.keyvalues, AUTO_LIGHT_KEY, brightness.round());
        } else {
            b.keyvalues.retain(|(k, _)| k != AUTO_LIGHT_KEY);
        }
    }
}

/// Does this object have a space its automatic lights could light? A room
/// needs its ceiling (otherwise the sun does the job); any hole qualifies.
pub fn can_auto_light(o: &MapObject) -> bool {
    match &o.kind {
        ObjectKind::Brush(b) => {
            b.hole || matches!(b.shape, crate::shapes::Shape::Room { ceiling: true, .. } | crate::shapes::Shape::Arch { .. })
        }
        _ => false,
    }
}

/// Where an object's automatic lights go (world positions).
pub fn auto_light_positions(doc: &MapDocument, o: &MapObject) -> Vec<Vec3> {
    let ObjectKind::Brush(b) = &o.kind else { return vec![] };
    if auto_light(o) <= 0.0 || !can_auto_light(o) {
        return vec![];
    }
    let size = b.shape.size();
    let local = match b.shape {
        crate::shapes::Shape::Room {
            size,
            wall,
            floor,
            ceiling,
            open,
        } => {
            let (lo, hi) = crate::shapes::room_interior(size, wall, floor, ceiling, open);
            Aabb::new(lo, hi)
        }
        // inside the arch's opening
        crate::shapes::Shape::Arch { size, thickness, .. } if !b.hole => {
            let t = thickness.min(size.x / 2.0 - 8.0).max(1.0);
            Aabb::new(Vec3::new(-size.x / 2.0 + t, -size.y / 2.0, 0.0), Vec3::new(size.x / 2.0 - t, size.y / 2.0, (size.z - t).max(64.0)))
        }
        _ => Aabb::new(Vec3::new(-size.x / 2.0, -size.y / 2.0, 0.0), Vec3::new(size.x / 2.0, size.y / 2.0, size.z)),
    };
    // (fill_positions treats low areas as floors; a low room is still a room)
    let z = (local.max.z - 32.0).max((local.min.z + local.max.z) / 2.0);
    fill_positions(&local)
        .into_iter()
        .map(|p| o.transform.angles.rotate(Vec3::new(p.x, p.y, z)) + o.transform.origin)
        .filter(|p| doc.settings.is_inside(*p))
        .collect()
}

/// The lights that rooms and tunnels add for themselves, as loose objects
/// (id 0). They're generated at export; they never live in the document.
pub fn auto_lights(doc: &MapDocument) -> Vec<MapObject> {
    let mut out = Vec::new();
    for o in &doc.objects {
        let p = LightParams {
            brightness: auto_light(o),
            ..LightParams::default()
        };
        for at in auto_light_positions(doc, o) {
            out.push(light(&format!("{} light", o.name), &o.group, at, p));
        }
    }
    out
}

/// Spawn rooms in the map: (group, inside of the room), found from their
/// `func_respawnroom` triggers.
pub fn spawn_rooms(doc: &MapDocument) -> Vec<(String, Aabb)> {
    doc.objects
        .iter()
        .filter(|o| matches!(&o.kind, ObjectKind::Brush(b) if b.class.as_deref() == Some("func_respawnroom")))
        .filter_map(|o| {
            let s = o.world_solids();
            Aabb::from_points(s.iter().flat_map(|p| p.vertices.iter().copied())).map(|b| (o.group.clone(), b))
        })
        .collect()
}

/// Brightness of the spawn lights, if there are any.
pub fn spawn_brightness(doc: &MapDocument) -> Option<f64> {
    doc.objects.iter().find(|o| o.name == SPAWN_LIGHT_NAME).and_then(|o| match &o.kind {
        ObjectKind::Entity(e) => Some(LightParams::read(&e.keyvalues).brightness),
        _ => None,
    })
}

/// Sets every spawn light to `brightness`. Spawn rooms without lights (maps
/// made before spawn lights existed) get a fresh set. Returns how many lights
/// the spawn rooms now have.
pub fn relight_spawns(doc: &mut MapDocument, brightness: f64) -> usize {
    let mut count = 0;
    for o in doc.objects.iter_mut().filter(|o| o.name == SPAWN_LIGHT_NAME) {
        if let ObjectKind::Entity(e) = &mut o.kind {
            let mut p = LightParams::read(&e.keyvalues);
            p.brightness = brightness;
            p.write(&mut e.keyvalues);
            count += 1;
        }
    }
    for (group, area) in spawn_rooms(doc) {
        let lit = doc.objects.iter().any(|o| o.name == SPAWN_LIGHT_NAME && o.group == group);
        if !lit {
            let p = LightParams {
                brightness,
                ..LightParams::default()
            };
            for l in fill(&area, SPAWN_LIGHT_NAME, &group, p) {
                doc.add(l);
                count += 1;
            }
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn params_round_trip() {
        let mut kvs = vec![];
        let p = LightParams {
            color: [200, 100, 50],
            brightness: 420.0,
            reach: 500.0,
        };
        p.write(&mut kvs);
        assert_eq!(get_kv(&kvs, "_light"), Some("200 100 50 420"));
        assert_eq!(get_kv(&kvs, "_fifty_percent_distance"), Some("200"));
        assert_eq!(LightParams::read(&kvs), p);
        // the catalog's plain point light reads with a default reach
        let plain = vec![("_light".to_string(), "255 240 220 200".to_string())];
        let q = LightParams::read(&plain);
        assert_eq!((q.color, q.brightness, q.reach), ([255, 240, 220], 200.0, DEFAULT_REACH));
    }

    #[test]
    fn rooms_get_a_grid_under_the_ceiling() {
        let room = Aabb::new(Vec3::new(0.0, 0.0, 0.0), Vec3::new(768.0, 512.0, 256.0));
        let pts = fill_positions(&room);
        assert_eq!(pts.len(), 3 * 2);
        assert!(pts.iter().all(|p| p.z == 224.0 && p.x > 0.0 && p.x < 768.0 && p.y > 0.0 && p.y < 512.0));
        // a small room still gets one light; a floor gets lights above it
        assert_eq!(fill_positions(&Aabb::new(Vec3::splat(0.0), Vec3::new(64.0, 64.0, 128.0))).len(), 1);
        let floor = Aabb::new(Vec3::splat(0.0), Vec3::new(512.0, 512.0, 16.0));
        assert!(fill_positions(&floor).iter().all(|p| p.z == 176.0));
    }

    #[test]
    fn wizard_spawns_are_lit_and_relightable() {
        let mut doc = crate::wizard::generate(&crate::wizard::WizardConfig::default());
        let rooms = spawn_rooms(&doc);
        assert_eq!(rooms.len(), 2);
        for (group, area) in &rooms {
            let lights: Vec<&MapObject> = doc
                .objects
                .iter()
                .filter(|o| o.name == SPAWN_LIGHT_NAME && &o.group == group)
                .collect();
            assert!(!lights.is_empty(), "{group} has no lights");
            for l in lights {
                let p = l.transform.origin;
                assert!(p.x > area.min.x && p.x < area.max.x && p.y > area.min.y && p.y < area.max.y, "{group} light outside the room");
                assert!(doc.settings.is_inside(p));
            }
        }
        assert_eq!(spawn_brightness(&doc), Some(SPAWN_DEFAULT));
        let n = relight_spawns(&mut doc, 150.0);
        assert_eq!(spawn_brightness(&doc), Some(150.0));
        // an older map without spawn lights gets them
        doc.objects.retain(|o| o.name != SPAWN_LIGHT_NAME);
        assert_eq!(spawn_brightness(&doc), None);
        assert_eq!(relight_spawns(&mut doc, 300.0), n);
        assert_eq!(spawn_brightness(&doc), Some(300.0));
    }
}
