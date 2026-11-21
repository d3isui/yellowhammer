//! The guided "new map" flow: turn a handful of choices (mode, size, layout,
//! sky, lighting, spawns) into a complete, sealed, playable starting map.
//!
//! Conventions: RED's base is at -X, BLU's at +X, the map is mirrored across
//! X = 0, the playable floor is at Z = 0.

use crate::catalog::{self, mat, model};
use crate::document::*;
use crate::footprint::{self, clamp_size, Footprint, Plan, ShapeSpec, SpawnSlot, P2, WALL};
use crate::geom::{Aabb, Angles, Vec3};
use crate::shapes::{FaceRole, Shape};
pub use crate::objectives::CpStyle;
use crate::objectives;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapSize {
    Small,
    Medium,
    Large,
    /// Long and narrow.
    Long,
    /// Whatever the user typed in (see [`WizardConfig::custom_size`]).
    Custom,
}

impl MapSize {
    /// The fixed sizes (not Custom).
    pub const ALL: [MapSize; 4] = [MapSize::Small, MapSize::Medium, MapSize::Large, MapSize::Long];
    /// Interior (length X, width Y, height Z) in Hammer units.
    pub fn dimensions(self) -> Vec3 {
        match self {
            MapSize::Small => Vec3::new(3072.0, 2048.0, 1024.0),
            MapSize::Medium | MapSize::Custom => Vec3::new(4608.0, 3072.0, 1280.0),
            MapSize::Large => Vec3::new(6144.0, 4096.0, 1536.0),
            MapSize::Long => Vec3::new(10240.0, 2048.0, 1280.0),
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            MapSize::Small => "Small (6v6 / quick games)",
            MapSize::Medium => "Medium (12v12 public)",
            MapSize::Large => "Large (24v24 / big open spaces)",
            MapSize::Long => "Long and narrow (one long battle line)",
            MapSize::Custom => "Custom size",
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            MapSize::Small => "small",
            MapSize::Medium => "medium",
            MapSize::Large => "large",
            MapSize::Long => "long",
            MapSize::Custom => "custom",
        }
    }
    pub fn from_key(s: &str) -> Option<MapSize> {
        MapSize::ALL.into_iter().chain([MapSize::Custom]).find(|m| m.key() == s)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    /// One big open space with scattered cover.
    OpenArena,
    /// Two long dividing walls make three lanes, with connectors between them.
    ThreeLanes,
    /// A raised central platform with ramps on every side.
    CentralHill,
}

impl Layout {
    pub const ALL: [Layout; 3] = [Layout::OpenArena, Layout::ThreeLanes, Layout::CentralHill];
    pub fn label(self) -> &'static str {
        match self {
            Layout::OpenArena => "Open arena",
            Layout::ThreeLanes => "Three lanes",
            Layout::CentralHill => "Central hill",
        }
    }
    pub fn description(self) -> &'static str {
        match self {
            Layout::OpenArena => "A single open area with mirrored cover. Easy to read, good for first maps.",
            Layout::ThreeLanes => "Two dividing walls split the middle into three routes with connectors.",
            Layout::CentralHill => "A raised platform in the middle with ramps on all four sides.",
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            Layout::OpenArena => "open",
            Layout::ThreeLanes => "lanes",
            Layout::CentralHill => "hill",
        }
    }
    pub fn from_key(s: &str) -> Option<Layout> {
        Layout::ALL.into_iter().find(|m| m.key() == s)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct WizardConfig {
    pub name: String,
    pub mode: GameMode,
    pub size: MapSize,
    /// Used when `size` is Custom; clamped to what TF2 can compile.
    pub custom_size: Vec3,
    /// Floor plan.
    pub shape: ShapeSpec,
    pub layout: Layout,
    pub skyname: String,
    pub lighting: String,
    /// Spawn points per team (16+ recommended for 24-player servers).
    pub spawns_per_team: u32,
    pub resupply: bool,
    /// Brightness of the spawn room lights (see [`crate::lights::LEVELS`]).
    pub spawn_light: f64,
    /// KOTH: seconds a team must hold the point to win.
    pub koth_timer: u32,
    /// KOTH: seconds after round start before the point unlocks.
    pub koth_unlock: u32,
    /// KOTH: `area_time_to_cap` (real capture time is roughly 2x this for one player).
    pub cap_time: u32,
    /// CTF: seconds before a dropped flag returns home.
    pub flag_return: u32,
    /// CP: symmetric or attack/defend.
    pub cp_style: CpStyle,
    /// CP: number of control points.
    pub cp_points: u32,
    /// Payload: number of checkpoints (the last is the end of the track).
    pub pl_checkpoints: u32,
    /// CP/payload: seconds BLU has to attack (or the symmetric round length).
    pub round_time: u32,
    /// Attack/defend and payload: setup time before BLU's gate opens.
    pub setup_time: u32,
    /// Attack/defend and payload: seconds added per point BLU takes.
    pub time_per_point: u32,
}

impl Default for WizardConfig {
    fn default() -> Self {
        WizardConfig {
            name: "koth_untitled".into(),
            mode: GameMode::Koth,
            size: MapSize::Medium,
            custom_size: MapSize::Medium.dimensions(),
            shape: ShapeSpec::default(),
            layout: Layout::CentralHill,
            skyname: "sky_tf2_04".into(),
            lighting: "day".into(),
            spawns_per_team: 16,
            resupply: true,
            spawn_light: crate::lights::SPAWN_DEFAULT,
            koth_timer: 180,
            koth_unlock: 30,
            cap_time: 6,
            flag_return: 60,
            cp_style: CpStyle::Symmetric,
            cp_points: 5,
            pl_checkpoints: 3,
            round_time: 300,
            setup_time: 60,
            time_per_point: 180,
        }
    }
}

impl WizardConfig {
    /// Playable size (length, width, height).
    pub fn dims(&self) -> Vec3 {
        match self.size {
            MapSize::Custom => clamp_size(self.custom_size),
            s => s.dimensions(),
        }
    }

    /// The floor plan and where the bases and objective go, or why the
    /// chosen shape doesn't work at this size.
    pub fn layout_plan(&self) -> Result<(Footprint, Plan), String> {
        let fp = self.shape.footprint(self.dims())?;
        let plan = footprint::plan(&fp, self.shape.symmetry())?;
        Ok((fp, plan))
    }
}

/// Lowercase, safe characters only, and the right mode prefix.
pub fn normalize_map_name(name: &str, mode: GameMode) -> String {
    let mut s: String = name
        .trim()
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' })
        .collect();
    for m in GameMode::ALL {
        if let Some(rest) = s.strip_prefix(m.prefix()) {
            s = rest.to_string();
        }
    }
    if s.is_empty() {
        s = "untitled".into();
    }
    format!("{}{}", mode.prefix(), s)
}

// Fixed design numbers (Hammer units).
const SPAWN_HEIGHT: f64 = 256.0;
const DOOR_WIDTH: f64 = 160.0;
const DOOR_HEIGHT: f64 = 192.0;
const OUTER_WALL_DEV_HEIGHT: f64 = 512.0;
const HILL_HEIGHT: f64 = 48.0;

fn bx(min: Vec3, max: Vec3) -> (Vec3, Vec3) {
    let b = Aabb::new(min, max);
    (b.min, b.max)
}

/// Build the starting map. If the chosen shape doesn't work at this size
/// (the wizard prevents that), a rectangle is used instead.
pub fn generate(cfg: &WizardConfig) -> MapDocument {
    try_generate(cfg).unwrap_or_else(|_| {
        let mut c = cfg.clone();
        c.shape = ShapeSpec::default();
        try_generate(&c).expect("a rectangle always fits")
    })
}

/// Build the starting map, or say why the shape doesn't fit.
pub fn try_generate(cfg: &WizardConfig) -> Result<MapDocument, String> {
    let (fp, plan) = cfg.layout_plan()?;
    let h = cfg.dims().z;
    let ((x0, y0), (x1, y1)) = fp.bounds();
    let mut doc = MapDocument::new(MapSettings {
        name: normalize_map_name(&cfg.name, cfg.mode),
        mode: cfg.mode,
        skyname: cfg.skyname.clone(),
        lighting: cfg.lighting.clone(),
        bounds: Aabb::new(Vec3::new(x0, y0, 0.0), Vec3::new(x1, y1, h)),
        grid: 16.0,
        footprint: fp.clone(),
    });

    build_hull(&mut doc, &fp, h);
    let o = plan.objective;
    build_lighting(&mut doc, cfg, o, h);
    for (team, slot) in [(Team::Red, plan.red), (Team::Blu, plan.blu)] {
        build_spawn_room(&mut doc, cfg, team, &slot);
    }
    let keep_out = [plan.red.keep_out(256.0), plan.blu.keep_out(256.0)];
    // Work out where the points / track go first, so cover isn't put on them.
    let cp_points = match cfg.mode {
        GameMode::Cp => objectives::cp_positions(&fp, &plan, cfg.cp_style, cfg.cp_points),
        _ => vec![],
    };
    let (extra_keep, ramps_too) = match cfg.mode {
        GameMode::Cp => (objectives::zones(&cp_points, 192.0), true),
        GameMode::Payload => (objectives::track_corridor(&fp, &plan), false),
        _ => (vec![], false),
    };
    let objective_z = build_layout(&mut doc, cfg.layout, &fp, &plan, &keep_out, &extra_keep, ramps_too, cfg.dims());
    let timing = objectives::Timing {
        round: cfg.round_time,
        setup: cfg.setup_time,
        per_point: cfg.time_per_point,
        cap_time: cfg.cap_time,
    };
    let door = (DOOR_WIDTH, DOOR_HEIGHT);
    match cfg.mode {
        GameMode::Koth => build_koth(&mut doc, cfg, &plan, objective_z),
        GameMode::Ctf => build_ctf(&mut doc, cfg, &fp, &plan),
        GameMode::Cp => objectives::build_cp(&mut doc, &plan, cfg.cp_style, &cp_points, timing, door),
        GameMode::Payload => objectives::build_payload(&mut doc, &fp, &plan, cfg.pl_checkpoints, timing, door),
    }
    doc.add(MapObject::entity(
        "Cubemap (mid)",
        "Lighting",
        Transform::at(Vec3::new(o.0, o.1, objective_z + 128.0)),
        EntityData::new("env_cubemap"),
    ));
    let target = Vec3::new(o.0, o.1, objective_z);
    doc.add(intro_camera(default_intro_view(&fp, &plan, &keep_out, h, objective_z), target));
    Ok(doc)
}

/// Where the generated intro camera sits: high up, off to one side of the
/// objective, inside the map and clear of the spawn rooms.
fn default_intro_view(fp: &Footprint, plan: &Plan, keep_out: &[(P2, P2)], h: f64, objective_z: f64) -> Vec3 {
    let ((x0, y0), (x1, y1)) = fp.bounds();
    let (hl, hw) = ((x1 - x0) / 2.0, (y1 - y0) / 2.0);
    let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    let o = plan.objective;
    let z = (objective_z + 448.0).min(h - 96.0).max(128.0);
    let mut candidates: Vec<P2> = [
        (0.35, -0.82),
        (-0.35, -0.82),
        (0.35, 0.82),
        (-0.35, 0.82),
        (0.6, 0.0),
        (0.0, -0.6),
        (0.0, 0.6),
    ]
    .iter()
    .map(|&(a, b)| (cx + a * hl, cy + b * hw))
    .collect();
    for r in [900.0, 600.0, 350.0] {
        for (a, b) in [(1.0, -1.0), (-1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            candidates.push((o.0 + a * r, o.1 + b * r));
        }
    }
    let ok = |p: &P2| {
        fp.contains_rect((p.0 - 96.0, p.1 - 96.0), (p.0 + 96.0, p.1 + 96.0))
            && !keep_out
                .iter()
                .any(|(lo, hi)| p.0 > lo.0 - 96.0 && p.0 < hi.0 + 96.0 && p.1 > lo.1 - 96.0 && p.1 < hi.1 + 96.0)
    };
    let p = candidates.into_iter().find(ok).unwrap_or((o.0 + 64.0, o.1 - 64.0));
    Vec3::new(p.0, p.1, z)
}

/// A camera at `from` looking at `target`, shown to players while they pick a team.
pub fn intro_camera(from: Vec3, target: Vec3) -> MapObject {
    let from = Vec3::new(from.x.round(), from.y.round(), from.z.round());
    let mut angles = crate::geom::Angles::look_at(from, target);
    angles.pitch = (angles.pitch * 100.0).round() / 100.0;
    angles.yaw = (angles.yaw * 100.0).round() / 100.0;
    MapObject::entity(
        "Intro camera",
        "Cameras",
        Transform {
            origin: from,
            angles,
            scale: 1.0,
        },
        EntityData::new(crate::catalog::OBSERVER_CLASS)
            .kv("defaultwelcome", 1)
            .kv("TeamNum", 0)
            .kv("fov", 90)
            .kv("StartDisabled", 0),
    )
}

/// The sealed shell: one floor slab and one sky ceiling over the whole
/// bounding box, walls along every edge of the outline, and solid columns
/// for holes. Everything is locked.
fn build_hull(doc: &mut MapDocument, fp: &Footprint, h: f64) {
    let g = "Hull";
    let dev_h = OUTER_WALL_DEV_HEIGHT.min(h);
    let floor = FaceMaterials::all(mat::NODRAW).with(FaceRole::Top, mat::DEV_ORANGE);
    let wall = FaceMaterials::all(mat::DEV_GREY);
    let sky = FaceMaterials::all(mat::SKYBOX);
    let ((x0, y0), (x1, y1)) = fp.bounds();
    let (lo, hi) = (Vec3::new(x0 - WALL, y0 - WALL, 0.0), Vec3::new(x1 + WALL, y1 + WALL, 0.0));

    // The floor follows the outline (one object, so it paints in one go);
    // a hidden slab under the whole box seals it from below.
    if fp.outline.len() == 4
        && footprint::convex_pieces(&fp.outline).len() == 1
        && fp.holes.is_empty()
        && fp.outline.iter().all(|p| (p.0 == x0 || p.0 == x1) && (p.1 == y0 || p.1 == y1))
    {
        doc.add(MapObject::box_brush("Floor", g, Vec3::new(lo.x, lo.y, -WALL), Vec3::new(hi.x, hi.y, 0.0), floor).locked());
    } else {
        doc.add(
            MapObject::box_brush(
                "Floor seal",
                g,
                Vec3::new(lo.x, lo.y, -2.0 * WALL),
                Vec3::new(hi.x, hi.y, -WALL),
                FaceMaterials::all(mat::NODRAW),
            )
            .locked(),
        );
        doc.add(
            MapObject::brush(
                "Floor",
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
    doc.add(
        MapObject::box_brush(
            "Sky ceiling",
            g,
            Vec3::new(lo.x, lo.y, h),
            Vec3::new(hi.x, hi.y, h + WALL),
            sky.clone(),
        )
        .locked(),
    );

    // Walls stand outside each edge. At outward (convex) corners they're
    // lengthened by the wall thickness so neighbours overlap and seal.
    let pts = &fp.outline;
    let n = pts.len();
    let convex = |i: usize| {
        let (a, b, c) = (pts[(i + n - 1) % n], pts[i], pts[(i + 1) % n]);
        (b.0 - a.0) * (c.1 - b.1) - (b.1 - a.1) * (c.0 - b.0) > 1e-9
    };
    for i in 0..n {
        let (a, b) = (pts[i], pts[(i + 1) % n]);
        let len = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
        let d = ((b.0 - a.0) / len, (b.1 - a.1) / len);
        let out = (d.1, -d.0); // right of the edge = outside for a CCW outline
        let ea = if convex(i) { WALL } else { 0.0 };
        let eb = if convex((i + 1) % n) { WALL } else { 0.0 };
        let mid = (
            (a.0 + b.0) / 2.0 + d.0 * (eb - ea) / 2.0 + out.0 * WALL / 2.0,
            (a.1 + b.1) / 2.0 + d.1 * (eb - ea) / 2.0 + out.1 * WALL / 2.0,
        );
        let axis_aligned = d.0.abs() < 1e-9 || d.1.abs() < 1e-9;
        // (walls reach down past the floor so the floor's edges are sealed too)
        for (label, z0, z1, mats) in [("wall", -WALL, dev_h, wall.clone()), ("sky wall", dev_h, h, sky.clone())] {
            if z1 - z0 < 1.0 {
                continue;
            }
            let name = format!("Outer {label} {}", i + 1);
            let o = if axis_aligned {
                let (ha, hb) = (
                    (len + ea + eb) / 2.0 * d.0.abs() + WALL / 2.0 * out.0.abs(),
                    (len + ea + eb) / 2.0 * d.1.abs() + WALL / 2.0 * out.1.abs(),
                );
                MapObject::box_brush(
                    &name,
                    g,
                    Vec3::new(mid.0 - ha, mid.1 - hb, z0),
                    Vec3::new(mid.0 + ha, mid.1 + hb, z1),
                    mats,
                )
            } else {
                MapObject::brush(
                    &name,
                    g,
                    Transform::at(Vec3::new(mid.0, mid.1, z0)).with_yaw(d.1.atan2(d.0).to_degrees()),
                    Shape::Block {
                        size: Vec3::new(len + ea + eb, WALL, z1 - z0),
                    },
                    mats,
                )
            };
            doc.add(o.locked());
        }
    }

    // Holes are solid columns (dev texture low down, sky above).
    for (k, hole) in fp.holes.iter().enumerate() {
        let (hlo, hhi) = footprint::poly_bounds(hole);
        let c = ((hlo.0 + hhi.0) / 2.0, (hlo.1 + hhi.1) / 2.0);
        let local: Vec<P2> = hole.iter().map(|p| (p.0 - c.0, p.1 - c.1)).collect();
        for (label, z0, z1, mats) in [("Inner wall", 0.0, dev_h, wall.clone()), ("Inner sky wall", dev_h, h, sky.clone())] {
            if z1 - z0 < 1.0 {
                continue;
            }
            doc.add(
                MapObject::brush(
                    &format!("{label} {}", k + 1),
                    g,
                    Transform::at(Vec3::new(c.0, c.1, z0)),
                    Shape::Prism {
                        pieces: vec![local.clone()],
                        height: z1 - z0,
                    },
                    mats,
                )
                .locked(),
            );
        }
    }
}

fn build_lighting(doc: &mut MapDocument, cfg: &WizardConfig, o: P2, h: f64) {
    let p = catalog::lighting_preset(&cfg.lighting);
    let at = Transform::at(Vec3::new(o.0, o.1, h - 64.0));
    doc.add(MapObject::entity(
        "Sun",
        "Lighting",
        Transform {
            angles: Angles::new(0.0, p.yaw, 0.0),
            ..at
        },
        EntityData::new("light_environment")
            .kv("pitch", p.pitch)
            .kv("_light", p.light)
            .kv("_ambient", p.ambient)
            .kv("_lightHDR", "-1 -1 -1 1")
            .kv("_ambientHDR", "-1 -1 -1 1")
            .kv("_lightscaleHDR", 1)
            .kv("_AmbientScaleHDR", 1)
            .kv("SunSpreadAngle", 5),
    ));
    doc.add(MapObject::entity(
        "Shadow control",
        "Lighting",
        Transform {
            origin: Vec3::new(o.0 + 64.0, o.1, h - 64.0),
            angles: Angles::new(-p.pitch.abs(), p.yaw, 0.0),
            scale: 1.0,
        },
        EntityData::new("shadow_control").kv("color", p.shadow_color).kv("distance", 75),
    ));
}

/// Builds one team's spawn room in `slot` (local x = forward from the back
/// wall, local y = to the left).
fn build_spawn_room(doc: &mut MapDocument, cfg: &WizardConfig, team: Team, slot: &SpawnSlot) {
    let t = team.lower();
    let group = format!("{} Spawn", team.label());
    let g = group.as_str();
    let depth = slot.depth;
    let (hy, dy, dh) = (slot.width / 2.0, (DOOR_WIDTH / 2.0).min(slot.width / 2.0 - 64.0), DOOR_HEIGHT);
    let wall = FaceMaterials::all(mat::DEV_GREY);
    // local box -> world box
    let lb = |x0: f64, y0: f64, z0: f64, x1: f64, y1: f64, z1: f64| {
        let (a, b) = (slot.to_world(x0, y0), slot.to_world(x1, y1));
        bx(Vec3::new(a.0, a.1, z0), Vec3::new(b.0, b.1, z1))
    };
    let lp = |x: f64, y: f64, z: f64| {
        let p = slot.to_world(x, y);
        Vec3::new(p.0, p.1, z)
    };

    // Back wall (usually inside the hull wall), side walls and ceiling
    let (a, b) = lb(-WALL, -hy - WALL, 0.0, 0.0, hy + WALL, SPAWN_HEIGHT);
    doc.add(MapObject::box_brush("Spawn back wall", g, a, b, wall.clone()));
    for y in [-1.0, 1.0] {
        let (a, b) = lb(0.0, y * hy, 0.0, depth + WALL, y * (hy + WALL), SPAWN_HEIGHT);
        doc.add(MapObject::box_brush("Spawn side wall", g, a, b, wall.clone()));
    }
    let (a, b) = lb(-WALL, -hy - WALL, SPAWN_HEIGHT, depth + WALL, hy + WALL, SPAWN_HEIGHT + WALL);
    doc.add(MapObject::box_brush("Spawn ceiling", g, a, b, wall.clone()));

    // Front wall with a doorway in the middle
    for (y0, y1) in [(-hy - WALL, -dy), (dy, hy + WALL)] {
        let (a, b) = lb(depth, y0, 0.0, depth + WALL, y1, SPAWN_HEIGHT);
        doc.add(MapObject::box_brush("Spawn front wall", g, a, b, wall.clone()));
    }
    let (a, b) = lb(depth, -dy, dh, depth + WALL, dy, SPAWN_HEIGHT);
    doc.add(MapObject::box_brush("Door lintel", g, a, b, wall.clone()));

    // Respawn room trigger (also lets players change class without dying)
    let room_name = format!("respawn_{t}");
    let (a, b) = lb(0.0, -hy, 0.0, depth, hy, SPAWN_HEIGHT);
    doc.add(
        MapObject::box_brush("Respawn room", g, a, b, FaceMaterials::all(mat::TRIGGER)).as_brush_entity(
            "func_respawnroom",
            &[
                ("targetname", &room_name),
                ("TeamNum", &team.team_num().to_string()),
                ("StartDisabled", "0"),
            ],
            vec![],
        ),
    );

    // "No entry" barrier in the doorway that blocks the enemy team
    let (a, b) = lb(depth, -dy, 0.0, depth + WALL, dy, dh);
    let no_entry = FaceMaterials::all(mat::NODRAW)
        .with(FaceRole::PosX, mat::NO_ENTRY)
        .with(FaceRole::NegX, mat::NO_ENTRY)
        .with(FaceRole::PosY, mat::NO_ENTRY)
        .with(FaceRole::NegY, mat::NO_ENTRY);
    doc.add(MapObject::box_brush("Enemy barrier", g, a, b, no_entry).as_brush_entity(
        "func_respawnroomvisualizer",
        &[("respawnroomname", &room_name), ("solid_to_enemies", "1")],
        vec![],
    ));

    // Ceiling lights: a roofed room gets no sun, only what bounces in the door.
    if cfg.spawn_light > 0.0 {
        let (a, b) = lb(0.0, -hy, 0.0, depth, hy, SPAWN_HEIGHT);
        let p = crate::lights::LightParams {
            brightness: cfg.spawn_light,
            ..Default::default()
        };
        for l in crate::lights::fill(&Aabb::new(a, b), crate::lights::SPAWN_LIGHT_NAME, g, p) {
            doc.add(l);
        }
    }

    // Spawn points: a grid toward the back of the room, facing the door.
    let n = cfg.spawns_per_team.max(1);
    let cols = (n as f64).sqrt().ceil() as u32;
    let rows = n.div_ceil(cols);
    let spacing = 64.0;
    let cx = (depth * 0.35 / 16.0).round() * 16.0;
    let shift = if hy >= 320.0 { -96.0 } else { 0.0 };
    for i in 0..n {
        let (r, c) = (i / cols, i % cols);
        let x = cx + (r as f64 - (rows - 1) as f64 / 2.0) * spacing;
        let y = (c as f64 - (cols - 1) as f64 / 2.0) * spacing + shift;
        doc.add(MapObject::entity(
            &format!("{} spawn {:02}", team.label(), i + 1),
            g,
            Transform::at(lp(x, y, 8.0)).with_yaw(slot.yaw),
            EntityData::new("info_player_teamspawn")
                .kv("targetname", format!("spawnpoint_{t}_{:02}", i + 1))
                .kv("TeamNum", team.team_num())
                .kv("StartDisabled", 0),
        ));
    }

    if cfg.resupply {
        let locker_name = format!("locker_{t}");
        let lx = (depth * 0.65 / 16.0).round() * 16.0;
        let mut locker = MapObject::prop(
            "Resupply locker",
            g,
            // The locker model's front faces -Y, so it stands against the
            // room's left wall facing in.
            Transform::at(lp(lx, hy - 20.0, 0.0)).with_yaw(slot.yaw),
            model::RESUPPLY_LOCKER,
        );
        if let ObjectKind::Prop(p) = &mut locker.kind {
            p.dynamic = true;
            p.targetname = Some(locker_name.clone());
        }
        doc.add(locker);
        let (a, b) = lb(lx - 64.0, hy - 112.0, 0.0, lx + 64.0, hy, 128.0);
        doc.add(
            MapObject::box_brush("Resupply trigger", g, a, b, FaceMaterials::all(mat::TRIGGER)).as_brush_entity(
                "func_regenerate",
                &[("TeamNum", &team.team_num().to_string()), ("associatedmodel", &locker_name)],
                vec![],
            ),
        );
    }

    doc.add(MapObject::entity(
        &format!("Cubemap ({})", team.label()),
        g,
        Transform::at(lp(depth / 2.0, 0.0, 96.0)),
        EntityData::new("env_cubemap"),
    ));
}

/// Add `o` if it's wholly inside the floor plan and clear of the spawn rooms.
fn add_if_fits(doc: &mut MapDocument, fp: &Footprint, keep_out: &[(P2, P2)], o: MapObject) -> bool {
    let solids = o.world_solids();
    let Some(b) = Aabb::from_points(solids.iter().flat_map(|p| p.vertices.iter().copied())) else {
        return false;
    };
    let (lo, hi) = ((b.min.x, b.min.y), (b.max.x, b.max.y));
    let clear = keep_out
        .iter()
        .all(|(klo, khi)| hi.0 <= klo.0 || lo.0 >= khi.0 || hi.1 <= klo.1 || lo.1 >= khi.1);
    if clear && fp.contains_rect(lo, hi) {
        doc.add(o);
        true
    } else {
        false
    }
}

/// Adds layout geometry around the objective; returns the floor height there.
#[allow(clippy::too_many_arguments)]
fn build_layout(
    doc: &mut MapDocument,
    layout: Layout,
    fp: &Footprint,
    plan: &Plan,
    keep_out: &[(P2, P2)],
    extra_keep: &[(P2, P2)],
    ramps_too: bool,
    dims: Vec3,
) -> f64 {
    let g = "Layout";
    let detail = |o: MapObject| o.as_brush_entity("func_detail", &[], vec![]);
    let cover = FaceMaterials::all(mat::DEV_GREY).with(FaceRole::Top, mat::DEV_ORANGE);
    let (hl, hw) = (dims.x / 2.0, dims.y / 2.0);
    let o = Vec3::new(plan.objective.0, plan.objective.1, 0.0);
    // keep the capture area itself open
    let mut keep: Vec<(P2, P2)> = keep_out.to_vec();
    keep.push(((o.x - 224.0, o.y - 224.0), (o.x + 224.0, o.y + 224.0)));
    keep.extend_from_slice(extra_keep);
    // spawns plus the points/track (cover never goes on those)
    let mut walls_keep: Vec<(P2, P2)> = keep_out.to_vec();
    walls_keep.extend_from_slice(extra_keep);
    let ramp_keep: Vec<(P2, P2)> = if ramps_too { walls_keep.clone() } else { keep_out.to_vec() };
    match layout {
        Layout::OpenArena => {
            for sx in [-1.0, 1.0] {
                for sy in [-1.0, 1.0] {
                    let at = (o + Vec3::new(sx * hl * 0.45, sy * hw * 0.45, 0.0)).snapped(16.0);
                    add_if_fits(
                        doc,
                        fp,
                        &keep,
                        detail(MapObject::brush(
                            "Cover wall",
                            g,
                            Transform::at(at).with_yaw(90.0),
                            Shape::Block {
                                size: Vec3::new(256.0, 32.0, 96.0),
                            },
                            cover.clone(),
                        )),
                    );
                    let at = (o + Vec3::new(sx * hl * 0.2, sy * hw * 0.2, 0.0)).snapped(16.0);
                    add_if_fits(
                        doc,
                        fp,
                        &keep,
                        detail(MapObject::brush(
                            "Crate",
                            g,
                            Transform::at(at),
                            Shape::Block {
                                size: Vec3::new(96.0, 96.0, 96.0),
                            },
                            cover.clone(),
                        )),
                    );
                }
            }
            0.0
        }
        Layout::ThreeLanes => {
            let ((x0, _), (x1, _)) = fp.bounds();
            let x_span = (x1 - x0) / 2.0;
            let gap = (x_span / 3.0 / 16.0).round() * 16.0;
            for sy in [-1.0, 1.0] {
                let y = ((o.y + sy * hw / 3.0) / 16.0).round() * 16.0;
                let x_end = x_span - footprint::SPAWN_DEPTH - 256.0;
                for (a, b) in [(-x_end, -gap - 128.0), (-gap + 128.0, gap - 128.0), (gap + 128.0, x_end)] {
                    if b - a < 64.0 {
                        continue;
                    }
                    add_if_fits(
                        doc,
                        fp,
                        &walls_keep,
                        MapObject::box_brush(
                            "Lane divider",
                            g,
                            Vec3::new(o.x + a, y - 16.0, 0.0),
                            Vec3::new(o.x + b, y + 16.0, 256.0),
                            FaceMaterials::all(mat::DEV_GREY),
                        ),
                    );
                }
            }
            0.0
        }
        Layout::CentralHill => {
            // Scale the hill to the room around the objective and the map size.
            let half = ((plan.objective_room - 256.0).min((hl - footprint::SPAWN_DEPTH) / 4.0).min(384.0) / 16.0).floor() * 16.0;
            if half < 96.0 {
                return 0.0;
            }
            doc.add(MapObject::brush(
                "Hill platform",
                g,
                Transform::at(o),
                Shape::Block {
                    size: Vec3::new(half * 2.0, half * 2.0, HILL_HEIGHT),
                },
                cover.clone(),
            ));
            // Ramps rise toward +X by default; yaw turns them to face the hill.
            for (pos, yaw) in [
                (Vec3::new(-half - 128.0, 0.0, 0.0), 0.0),
                (Vec3::new(half + 128.0, 0.0, 0.0), 180.0),
                (Vec3::new(0.0, -half - 128.0, 0.0), 90.0),
                (Vec3::new(0.0, half + 128.0, 0.0), 270.0),
            ] {
                let ramp = MapObject::brush(
                    "Hill ramp",
                    g,
                    Transform::at(o + pos).with_yaw(yaw),
                    Shape::Ramp {
                        size: Vec3::new(256.0, (half * 2.0).min(384.0), HILL_HEIGHT),
                    },
                    cover.clone(),
                );
                add_if_fits(doc, fp, &ramp_keep, ramp);
            }
            HILL_HEIGHT
        }
    }
}

fn build_koth(doc: &mut MapDocument, cfg: &WizardConfig, plan: &Plan, z: f64) {
    let g = "Objective";
    let center = Vec3::new(plan.objective.0, plan.objective.1, z);
    let mut base = MapObject::prop("Capture point base", g, Transform::at(center), model::CAP_POINT_BASE);
    if let ObjectKind::Prop(p) = &mut base.kind {
        p.targetname = Some("prop_cap_koth".into());
    }
    doc.add(base);

    doc.add(MapObject::entity(
        "Control point",
        g,
        Transform::at(center),
        EntityData::new("team_control_point")
            .kv("targetname", "cp_koth")
            .kv("point_printname", "the Point")
            .kv("point_group", 0)
            .kv("point_default_owner", 0)
            .kv("point_index", 0)
            .kv("point_start_locked", 0)
            .kv("point_warn_on_cap", 0)
            .kv("team_icon_0", "sprites/obj_icons/icon_obj_neutral")
            .kv("team_icon_2", "sprites/obj_icons/icon_obj_red")
            .kv("team_icon_3", "sprites/obj_icons/icon_obj_blu")
            .kv("team_model_0", "models/effects/cappoint_hologram.mdl")
            .kv("team_model_2", "models/effects/cappoint_hologram.mdl")
            .kv("team_model_3", "models/effects/cappoint_hologram.mdl")
            .kv("team_bodygroup_0", 3)
            .kv("team_bodygroup_2", 1)
            .kv("team_bodygroup_3", 1),
    ));

    doc.add(
        MapObject::brush(
            "Capture zone",
            g,
            Transform::at(center),
            Shape::Block {
                size: Vec3::new(384.0, 384.0, 320.0),
            },
            FaceMaterials::all(mat::TRIGGER),
        )
        .as_brush_entity(
            "trigger_capture_area",
            &[
                ("targetname", "capture_area_koth"),
                ("area_cap_point", "cp_koth"),
                ("area_time_to_cap", &cfg.cap_time.to_string()),
                ("team_cancap_2", "1"),
                ("team_cancap_3", "1"),
                ("team_startcap_2", "1"),
                ("team_startcap_3", "1"),
                ("team_numcap_2", "1"),
                ("team_numcap_3", "1"),
                ("team_spawn_2", "0"),
                ("team_spawn_3", "0"),
            ],
            vec![
                Output::new("OnCapTeam1", "prop_cap_koth", "Skin", "1"),
                Output::new("OnCapTeam2", "prop_cap_koth", "Skin", "2"),
                Output::new("OnCapTeam1", "tf_gamerules", "SetRedKothClockActive", ""),
                Output::new("OnCapTeam2", "tf_gamerules", "SetBlueKothClockActive", ""),
            ],
        ),
    );

    let dy = (plan.objective_room - 48.0).min(256.0);
    let logic_at = |dx: f64| Transform::at(Vec3::new(center.x + dx, center.y + dy, z + 32.0));
    doc.add(MapObject::entity(
        "Control point master",
        g,
        logic_at(-96.0),
        EntityData::new("team_control_point_master")
            .kv("targetname", "cp_master")
            .kv("cpm_restrict_team_cap_win", 1)
            .kv("switch_teams", 0)
            .kv("score_style", 0)
            .kv("play_all_rounds", 0)
            .kv("custom_position_x", -1)
            .kv("custom_position_y", -1)
            .kv("caplayout", "0"),
    ));
    doc.add(MapObject::entity(
        "KOTH logic",
        g,
        logic_at(-32.0),
        EntityData::new("tf_logic_koth")
            .kv("targetname", "koth_logic")
            .kv("timer_length", cfg.koth_timer)
            .kv("unlock_point", cfg.koth_unlock),
    ));
    add_gamerules(doc, g, logic_at(32.0), Some("#koth_setup_goal"));
}

fn build_ctf(doc: &mut MapDocument, cfg: &WizardConfig, fp: &Footprint, plan: &Plan) {
    let g = "Objective";
    let o = plan.objective;
    let keep = [plan.red.keep_out(64.0), plan.blu.keep_out(64.0)];
    for (team, slot) in [(Team::Red, plan.red), (Team::Blu, plan.blu)] {
        let t = team.lower();
        // Most of the way from the middle toward the team's spawn door, as
        // long as the capture zone fits there.
        let door = slot.to_world(slot.depth + WALL, 0.0);
        let fits = |p: P2| {
            let (lo, hi) = ((p.0 - 128.0, p.1 - 128.0), (p.0 + 128.0, p.1 + 128.0));
            fp.contains_rect(lo, hi) && keep.iter().all(|(a, b)| hi.0 <= a.0 || lo.0 >= b.0 || hi.1 <= a.1 || lo.1 >= b.1)
        };
        let pos = [0.6, 0.5, 0.7, 0.4, 0.8, 0.3, 0.2]
            .iter()
            .map(|f| {
                (
                    ((o.0 + (door.0 - o.0) * f) / 16.0).round() * 16.0,
                    ((o.1 + (door.1 - o.1) * f) / 16.0).round() * 16.0,
                )
            })
            .find(|p| fits(*p))
            .unwrap_or_else(|| {
                let p = slot.to_world(slot.depth + WALL + 256.0, 0.0);
                ((p.0 / 16.0).round() * 16.0, (p.1 / 16.0).round() * 16.0)
            });
        let pos = Vec3::new(pos.0, pos.1, 0.0);
        doc.add(MapObject::entity(
            &format!("{} intelligence", team.label()),
            g,
            Transform::at(pos),
            EntityData::new("item_teamflag")
                .kv("targetname", format!("flag_{t}"))
                .kv("TeamNum", team.team_num())
                .kv("GameType", 0)
                .kv("flag_model", model::FLAG_BRIEFCASE)
                .kv("ReturnTime", cfg.flag_return)
                .kv("trail_effect", 1),
        ));
        // A team scores by bringing the enemy flag back to its own capture zone.
        doc.add(
            MapObject::brush(
                &format!("{} capture zone", team.label()),
                g,
                Transform::at(pos),
                Shape::Block {
                    size: Vec3::new(256.0, 256.0, 128.0),
                },
                FaceMaterials::all(mat::TRIGGER),
            )
            .as_brush_entity(
                "func_capturezone",
                &[
                    ("targetname", &format!("capturezone_{t}")),
                    ("TeamNum", &team.team_num().to_string()),
                ],
                vec![],
            ),
        );
    }
    add_gamerules(doc, g, Transform::at(Vec3::new(o.0, o.1 + 64.0, 32.0)), None);
}

fn add_gamerules(doc: &mut MapDocument, g: &str, at: Transform, goal: Option<&str>) {
    doc.add(MapObject::entity(
        "Game rules",
        g,
        at,
        EntityData::new("tf_gamerules").kv("targetname", "tf_gamerules"),
    ));
    let mut auto = EntityData::new("logic_auto").kv("spawnflags", 1);
    if let Some(goal) = goal {
        auto = auto
            .output(Output::new("OnMapSpawn", "tf_gamerules", "SetRedTeamGoalString", goal))
            .output(Output::new("OnMapSpawn", "tf_gamerules", "SetBlueTeamGoalString", goal));
    }
    auto = auto
        .output(Output::new("OnMapSpawn", "tf_gamerules", "SetRedTeamRespawnWaveTime", "6"))
        .output(Output::new("OnMapSpawn", "tf_gamerules", "SetBlueTeamRespawnWaveTime", "6"));
    let mut t = at;
    t.origin.x += 64.0;
    doc.add(MapObject::entity("Map start logic", g, t, auto));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_get_mode_prefix() {
        assert_eq!(normalize_map_name("My Map!", GameMode::Koth), "koth_my_map_");
        assert_eq!(normalize_map_name("ctf_twofort", GameMode::Koth), "koth_twofort");
        assert_eq!(normalize_map_name("", GameMode::Ctf), "ctf_untitled");
    }

    #[test]
    fn every_combination_generates() {
        for mode in GameMode::ALL {
            for size in MapSize::ALL {
                for layout in Layout::ALL {
                    let cfg = WizardConfig {
                        mode,
                        size,
                        layout,
                        ..Default::default()
                    };
                    let doc = generate(&cfg);
                    assert!(doc.objects.len() > 30, "{mode:?} {size:?} {layout:?}");
                    let cams: Vec<_> = doc.objects.iter().filter(|o| o.is_intro_camera()).collect();
                    assert_eq!(cams.len(), 1);
                    let issues = crate::validate::validate(&doc);
                    assert!(
                        !issues.iter().any(|i| i.message.contains("camera")),
                        "{mode:?} {size:?} {layout:?}: {issues:?}"
                    );
                    // inside the playable space and looking down towards the middle
                    let c = cams[0].transform;
                    assert!(doc.settings.bounds.contains_strict(c.origin));
                    let f = c.angles.forward();
                    let to_mid = (Vec3::new(0.0, 0.0, c.origin.z.min(256.0)) - c.origin).normalized();
                    assert!(f.dot(to_mid) > 0.9, "{f:?} vs {to_mid:?}");
                    assert!(c.angles.pitch > 0.0, "looks down");
                }
            }
        }
    }

    #[test]
    fn every_shape_builds_a_clean_map() {
        use crate::footprint::MapShape;
        use crate::validate::Severity;
        for shape in MapShape::PRESETS {
            for size in MapSize::ALL {
                for layout in Layout::ALL {
                    for mode in GameMode::ALL {
                        let cfg = WizardConfig {
                            mode,
                            size,
                            layout,
                            shape: ShapeSpec {
                                shape,
                                ..Default::default()
                            },
                            ..Default::default()
                        };
                        let doc = try_generate(&cfg).unwrap_or_else(|e| panic!("{shape:?} {size:?}: {e}"));
                        let errors: Vec<_> = crate::validate::validate(&doc)
                            .into_iter()
                            .filter(|i| i.severity == Severity::Error)
                            .collect();
                        assert!(errors.is_empty(), "{shape:?} {size:?} {layout:?} {mode:?}: {errors:?}");
                        let warnings: Vec<_> = crate::validate::validate(&doc)
                            .into_iter()
                            .filter(|i| {
                                i.message.contains("stuck")
                                    || i.message.contains("camera")
                                    || i.message.contains("blocked")
                                    || i.message.contains("outside")
                            })
                            .collect();
                        assert!(warnings.is_empty(), "{shape:?} {size:?} {layout:?} {mode:?}: {warnings:?}");
                        // every spawn point is inside its team's respawn room
                        for team in [Team::Red, Team::Blu] {
                            let room = doc
                                .objects
                                .iter()
                                .find(|o| o.classname() == "func_respawnroom" && o.team() == Some(team))
                                .unwrap();
                            let rb = Aabb::from_points(room.world_solids().iter().flat_map(|p| p.vertices.clone())).unwrap();
                            for sp in doc
                                .objects
                                .iter()
                                .filter(|o| o.classname() == "info_player_teamspawn" && o.team() == Some(team))
                            {
                                assert!(rb.contains(sp.transform.origin), "{shape:?} {size:?}: spawn outside room");
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn custom_sizes_are_clamped_to_what_tf2_can_compile() {
        let cfg = WizardConfig {
            size: MapSize::Custom,
            custom_size: Vec3::new(100_000.0, 10.0, 99_999.0),
            ..Default::default()
        };
        let d = cfg.dims();
        assert_eq!(
            d,
            Vec3::new(
                crate::footprint::MAX_SIZE.x,
                crate::footprint::MIN_SIZE.y,
                crate::footprint::MAX_SIZE.z
            )
        );
        // the biggest possible map still validates
        let cfg = WizardConfig {
            size: MapSize::Custom,
            custom_size: Vec3::new(1e9, 1e9, 1e9),
            layout: Layout::OpenArena,
            ..Default::default()
        };
        let doc = try_generate(&cfg).unwrap();
        assert!(crate::validate::validate(&doc)
            .iter()
            .all(|i| i.severity != crate::validate::Severity::Error));
        // and a very long, narrow one
        let cfg = WizardConfig {
            size: MapSize::Custom,
            custom_size: Vec3::new(30000.0, 1024.0, 768.0),
            ..Default::default()
        };
        let doc = try_generate(&cfg).unwrap();
        assert!(crate::validate::validate(&doc)
            .iter()
            .all(|i| i.severity != crate::validate::Severity::Error));
    }

    #[test]
    fn diagonal_walls_seal_the_outline() {
        // every point just outside an edge's middle is covered by a wall
        let cfg = WizardConfig {
            shape: ShapeSpec {
                shape: crate::footprint::MapShape::Hexagon,
                ..Default::default()
            },
            ..Default::default()
        };
        let doc = try_generate(&cfg).unwrap();
        let fp = doc.settings.footprint.clone();
        let walls: Vec<_> = doc
            .objects
            .iter()
            .filter(|o| o.name.starts_with("Outer wall"))
            .flat_map(|o| o.world_solids())
            .collect();
        let n = fp.outline.len();
        for i in 0..n {
            let (a, b) = (fp.outline[i], fp.outline[(i + 1) % n]);
            let len = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
            let d = ((b.0 - a.0) / len, (b.1 - a.1) / len);
            for t in [0.0, 0.5, 1.0] {
                let p = (a.0 + (b.0 - a.0) * t + d.1 * 8.0, a.1 + (b.1 - a.1) * t - d.0 * 8.0);
                let q = Vec3::new(p.0, p.1, 100.0);
                let covered = walls
                    .iter()
                    .any(|w| w.faces.iter().all(|f| w.face_normal(f).dot(q - w.vertices[f.indices[0]]) < 1e-6));
                assert!(covered, "gap outside edge {i} at t={t}: {p:?}");
            }
        }
    }
}
