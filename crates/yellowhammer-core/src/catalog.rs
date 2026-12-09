//! Built-in catalog: shape presets for the asset explorer, skyboxes, lighting
//! presets and well-known TF2 materials/models/entities.
//!
//! Skybox names below are well-known TF2 sky names. The editor still checks
//! each one against the player's own install (see [`crate::vpk`]) and greys out
//! any that can't be found, so a wrong guess here can't break a map.

use crate::document::FaceMaterials;
use crate::geom::Vec3;
use crate::shapes::{FaceRole, Shape};

pub mod mat {
    //! Material paths (relative to `materials/`, no extension).
    pub const DEV_ORANGE: &str = "dev/dev_measuregeneric01";
    pub const DEV_GREY: &str = "dev/dev_measuregeneric01b";
    pub const NODRAW: &str = "tools/toolsnodraw";
    pub const SKYBOX: &str = "tools/toolsskybox";
    pub const TRIGGER: &str = "tools/toolstrigger";
    pub const CLIP: &str = "tools/toolsclip";
    pub const PLAYER_CLIP: &str = "tools/toolsplayerclip";
    pub const NO_ENTRY: &str = "overlays/no_entry";
}

/// Camera entity: spectator view, and (with `defaultwelcome` 1) the view
/// players see while picking a team. Without one, TF2 starts the view at the
/// world origin, which is usually under the floor.
pub const OBSERVER_CLASS: &str = "info_observer_point";
/// Field of view the editor previews when a camera doesn't set one.
pub const DEFAULT_CAMERA_FOV: f64 = 90.0;

pub mod model {
    pub const RESUPPLY_LOCKER: &str = "models/props_gameplay/resupply_locker.mdl";
    pub const CAP_POINT_BASE: &str = "models/props_gameplay/cap_point_base.mdl";
    pub const FLAG_BRIEFCASE: &str = "models/flag/briefcase.mdl";
}

#[derive(Debug, Clone)]
pub struct ShapePreset {
    pub key: &'static str,
    pub label: &'static str,
    pub category: &'static str,
    pub shape: Shape,
    pub materials: FaceMaterials,
    /// Brush entity class to apply (e.g. `func_detail`), if any.
    pub class: Option<&'static str>,
    /// A cut-out: it removes whatever it overlaps instead of being built.
    pub hole: bool,
    /// Brightness of the lights it adds for itself (0: none).
    pub auto_light: f64,
    pub place: Place,
    /// One line on what it's for (shown when hovering it in the explorer).
    pub tip: &'static str,
}

/// How a dropped shape settles where it lands.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Place {
    /// Sits on the surface under the cursor.
    OnSurface,
    /// Goes through the wall it's dropped on, turned to face out of it.
    /// `on_floor`: its bottom drops to the wall's base (doors); otherwise it
    /// stays at the height of the cursor (windows).
    InWall { on_floor: bool },
    /// Sinks this far below the surface it's dropped on (pits, trenches).
    Sunk(f64),
}

impl ShapePreset {
    /// A new object from this preset.
    pub fn to_object(&self, transform: crate::document::Transform) -> crate::document::MapObject {
        use crate::document::MapObject;
        let materials = if self.hole { FaceMaterials::all("") } else { self.materials.clone() };
        let mut o = MapObject::brush(self.label, "Placed", transform, self.shape.clone(), materials);
        if self.hole {
            o = o.as_hole();
        } else if let Some(c) = self.class {
            o = o.as_brush_entity(c, &[], vec![]);
        }
        crate::lights::set_auto_light(&mut o, self.auto_light);
        o
    }
}

pub fn shape_presets() -> Vec<ShapePreset> {
    let grey_top_orange = || FaceMaterials::all(mat::DEV_GREY).with(FaceRole::Top, mat::DEV_ORANGE);
    let grey = || FaceMaterials::all(mat::DEV_GREY);
    let orange = || FaceMaterials::all(mat::DEV_ORANGE);
    let v = Vec3::new;
    let preset = |key, label, category, shape, materials| ShapePreset {
        key,
        label,
        category,
        shape,
        materials,
        class: Some("func_detail"),
        hole: false,
        auto_light: 0.0,
        place: Place::OnSurface,
        tip: "",
    };
    let build = |key, label, category: &'static str, shape: Shape, tip| ShapePreset {
        key,
        label,
        category,
        shape,
        // buildings are plain grey so they stand out from the orange ground
        materials: if category == "Buildings" {
            FaceMaterials::all(mat::DEV_GREY)
        } else {
            FaceMaterials::all(mat::DEV_GREY).with(FaceRole::Top, mat::DEV_ORANGE)
        },
        class: None,
        hole: false,
        auto_light: 0.0,
        place: Place::OnSurface,
        tip,
    };
    let cut = |key, label, shape: Shape, place, tip| ShapePreset {
        key,
        label,
        category: "Cut-outs",
        shape,
        materials: FaceMaterials::all(""),
        class: None,
        hole: true,
        auto_light: 0.0,
        place,
        tip,
    };
    let lit = |mut p: ShapePreset| {
        p.auto_light = 300.0;
        p
    };
    let room = |size, floor, ceiling, open| Shape::Room {
        size,
        wall: 16.0,
        floor,
        ceiling,
        open,
    };
    let mut out = vec![
        lit(build(
            "room",
            "Room",
            "Buildings",
            room(v(512.0, 384.0, 192.0), false, true, 0),
            "A hollow room with a roof and its own lights. Drop a Door on a wall to get in.",
        )),
        build(
            "room_open",
            "Walled yard",
            "Buildings",
            room(v(512.0, 384.0, 192.0), false, false, 0),
            "Four walls and no roof: a courtyard, or a room you can see into while you build.",
        ),
        lit(build(
            "room_upper",
            "Upper floor",
            "Buildings",
            room(v(512.0, 384.0, 192.0), true, true, 0),
            "A room with its own floor, for stacking on top of another room.",
        )),
        lit(build(
            "corridor",
            "Corridor",
            "Buildings",
            room(v(512.0, 160.0, 160.0), false, true, Shape::OPEN_NEG_X | Shape::OPEN_POS_X),
            "A roofed passage, open at both ends.",
        )),
        lit(build(
            "tunnel_shell",
            "Tunnel",
            "Buildings",
            Shape::Arch {
                size: v(224.0, 512.0, 192.0),
                thickness: 32.0,
                sides: 8,
            },
            "A free-standing arched tunnel with its own lights. Stretch it to length.",
        )),
        build(
            "floor_slab",
            "Floor slab",
            "Buildings",
            Shape::Block { size: v(512.0, 384.0, 16.0) },
            "A flat slab: an upper floor, a roof, a balcony or a bridge deck.",
        ),
        build(
            "staircase",
            "Staircase",
            "Buildings",
            Shape::Stairs {
                size: v(256.0, 96.0, 192.0),
                steps: 12,
            },
            "Stairs one storey high (192 units).",
        ),
        cut(
            "door",
            "Door",
            Shape::Block { size: v(96.0, 64.0, 128.0) },
            Place::InWall { on_floor: true },
            "Cuts a doorway through the wall you drop it on.",
        ),
        cut(
            "door_wide",
            "Wide door",
            Shape::Block { size: v(192.0, 64.0, 144.0) },
            Place::InWall { on_floor: true },
            "A wide opening, like a garage or loading door.",
        ),
        cut(
            "door_arch",
            "Arched door",
            Shape::Vault {
                size: v(128.0, 64.0, 160.0),
                sides: 8,
            },
            Place::InWall { on_floor: true },
            "A round-topped doorway through the wall you drop it on.",
        ),
        cut(
            "window",
            "Window",
            Shape::Block { size: v(96.0, 64.0, 64.0) },
            Place::InWall { on_floor: false },
            "Cuts a window through the wall you drop it on, at the height you drop it.",
        ),
        lit(cut(
            "bore",
            "Tunnel cut",
            Shape::Vault {
                size: v(192.0, 768.0, 176.0),
                sides: 8,
            },
            Place::OnSurface,
            "Bores a round-topped tunnel through anything it passes through: a hill, a block, a building.",
        )),
        cut(
            "hole_box",
            "Box cut",
            Shape::Block { size: v(128.0, 128.0, 128.0) },
            Place::OnSurface,
            "Cuts a box-shaped opening out of anything it overlaps.",
        ),
        cut(
            "pit",
            "Pit",
            Shape::Block { size: v(256.0, 256.0, 144.0) },
            Place::Sunk(128.0),
            "Digs a pit into the ground.",
        ),
        cut(
            "trench",
            "Trench",
            Shape::Block { size: v(640.0, 128.0, 112.0) },
            Place::Sunk(96.0),
            "Digs a long trench into the ground.",
        ),
        cut(
            "ramp_down",
            "Ramp down",
            Shape::Overhang { size: v(384.0, 160.0, 128.0) },
            Place::Sunk(128.0),
            "Cuts a ramp leading down into the ground: the way into a pit or an underground tunnel.",
        ),
        lit(cut(
            "underpass",
            "Underground tunnel",
            Shape::Vault {
                size: v(160.0, 768.0, 144.0),
                sides: 8,
            },
            Place::Sunk(176.0),
            "Bores a tunnel under the ground, leaving the surface in place as its roof. Join it to a Ramp down or a Pit.",
        )),
        build(
            "raised_ground",
            "Raised ground",
            "Ground",
            Shape::Block { size: v(768.0, 768.0, 128.0) },
            "A big block of high ground. Add ramps or stairs up to it, or cut a tunnel through it.",
        ),
        build(
            "cliff",
            "Cliff wall",
            "Ground",
            Shape::Block { size: v(1024.0, 128.0, 320.0) },
            "A tall, thick wall of rock to split the map or back a building against.",
        ),
        build(
            "bridge",
            "Bridge",
            "Ground",
            Shape::Block { size: v(640.0, 160.0, 16.0) },
            "A deck to carry players over a pit or trench. Lift it with the arrow above it.",
        ),
    ];
    out.extend(vec![
        ShapePreset {
            key: "block",
            label: "Block",
            category: "Shapes",
            shape: Shape::Block {
                size: Vec3::new(128.0, 128.0, 128.0),
            },
            materials: grey_top_orange(),
            class: None,
            hole: false,
            auto_light: 0.0,
            place: Place::OnSurface,
            tip: "",
        },
        ShapePreset {
            key: "wall",
            label: "Wall",
            category: "Shapes",
            shape: Shape::Block {
                size: Vec3::new(512.0, 16.0, 256.0),
            },
            materials: FaceMaterials::all(mat::DEV_GREY),
            class: None,
            hole: false,
            auto_light: 0.0,
            place: Place::OnSurface,
            tip: "",
        },
        ShapePreset {
            key: "platform",
            label: "Platform",
            category: "Shapes",
            shape: Shape::Block {
                size: Vec3::new(256.0, 256.0, 16.0),
            },
            materials: grey_top_orange(),
            class: None,
            hole: false,
            auto_light: 0.0,
            place: Place::OnSurface,
            tip: "",
        },
        ShapePreset {
            key: "ramp",
            label: "Ramp",
            category: "Shapes",
            shape: Shape::Ramp {
                size: Vec3::new(256.0, 128.0, 128.0),
            },
            materials: grey_top_orange(),
            class: None,
            hole: false,
            auto_light: 0.0,
            place: Place::OnSurface,
            tip: "",
        },
        ShapePreset {
            key: "stairs",
            label: "Stairs",
            category: "Shapes",
            shape: Shape::Stairs {
                size: Vec3::new(256.0, 128.0, 128.0),
                steps: 8,
            },
            materials: grey_top_orange(),
            class: None,
            hole: false,
            auto_light: 0.0,
            place: Place::OnSurface,
            tip: "",
        },
        ShapePreset {
            key: "pillar",
            label: "Pillar",
            category: "Shapes",
            shape: Shape::Cylinder {
                radius: 48.0,
                height: 256.0,
                sides: 12,
            },
            materials: FaceMaterials::all(mat::DEV_GREY),
            // Round things should never cut visleafs.
            class: Some("func_detail"),
            hole: false,
            auto_light: 0.0,
            place: Place::OnSurface,
            tip: "",
        },
        // Everything below is round or detailed, so it's func_detail: lots of
        // small brushes in the world would slow down visibility compiling.
        preset(
            "sphere",
            "Sphere",
            "Shapes",
            Shape::Sphere {
                size: v(192.0, 192.0, 192.0),
                sides: 16,
                rings: 8,
            },
            grey(),
        ),
        preset(
            "dome",
            "Dome",
            "Shapes",
            Shape::Dome {
                size: v(384.0, 384.0, 192.0),
                sides: 16,
                rings: 6,
            },
            grey_top_orange(),
        ),
        preset(
            "cone",
            "Cone",
            "Shapes",
            Shape::Cone {
                size: v(128.0, 128.0, 192.0),
                sides: 16,
            },
            grey(),
        ),
        preset(
            "pyramid",
            "Pyramid",
            "Shapes",
            Shape::Cone {
                size: v(256.0, 256.0, 192.0),
                sides: 4,
            },
            grey_top_orange(),
        ),
        preset(
            "roof",
            "Roof",
            "Shapes",
            Shape::Roof {
                size: v(256.0, 384.0, 128.0),
            },
            grey_top_orange(),
        ),
        preset(
            "arch",
            "Arch",
            "Curves & arches",
            Shape::Arch {
                size: v(256.0, 32.0, 256.0),
                thickness: 32.0,
                sides: 8,
            },
            grey(),
        ),
        preset(
            "wide_arch",
            "Wide arch",
            "Curves & arches",
            Shape::Arch {
                size: v(512.0, 64.0, 288.0),
                thickness: 48.0,
                sides: 12,
            },
            grey(),
        ),
        preset(
            "curved_wall",
            "Curved wall",
            "Curves & arches",
            Shape::CurvedWall {
                size: v(384.0, 384.0, 256.0),
                thickness: 16.0,
                sides: 8,
            },
            grey(),
        ),
        preset(
            "tower",
            "Round tower",
            "Curves & arches",
            Shape::Tube {
                size: v(384.0, 384.0, 512.0),
                thickness: 32.0,
                sides: 16,
            },
            grey(),
        ),
        preset(
            "quarter_pipe",
            "Quarter pipe",
            "Curves & arches",
            Shape::QuarterPipe {
                size: v(192.0, 256.0, 192.0),
                sides: 8,
            },
            grey_top_orange(),
        ),
        preset(
            "rounded_platform",
            "Rounded platform",
            "Curves & arches",
            Shape::RoundedBlock {
                size: v(256.0, 256.0, 32.0),
                radius: 64.0,
                sides: 4,
            },
            grey_top_orange(),
        ),
        preset(
            "round_platform",
            "Round platform",
            "Curves & arches",
            Shape::Cylinder {
                radius: 128.0,
                height: 32.0,
                sides: 24,
            },
            grey_top_orange(),
        ),
        preset(
            "spiral_stairs",
            "Spiral stairs",
            "Curves & arches",
            Shape::SpiralStairs {
                size: v(256.0, 256.0, 256.0),
                steps: 16,
                turn: 360.0,
            },
            grey_top_orange(),
        ),
        preset(
            "hill",
            "Hill",
            "Terrain",
            Shape::Hill {
                size: v(768.0, 768.0, 128.0),
                sides: 16,
                rings: 6,
                flat: 0.15,
            },
            grey_top_orange(),
        ),
        preset(
            "mound",
            "Small mound",
            "Terrain",
            Shape::Hill {
                size: v(256.0, 256.0, 48.0),
                sides: 12,
                rings: 4,
                flat: 0.0,
            },
            grey_top_orange(),
        ),
        preset(
            "plateau",
            "Plateau",
            "Terrain",
            Shape::Hill {
                size: v(768.0, 768.0, 192.0),
                sides: 16,
                rings: 5,
                flat: 0.55,
            },
            grey_top_orange(),
        ),
        preset(
            "ridge",
            "Ridge",
            "Terrain",
            Shape::Hill {
                size: v(1024.0, 320.0, 112.0),
                sides: 16,
                rings: 5,
                flat: 0.1,
            },
            grey_top_orange(),
        ),
        preset(
            "boulder",
            "Boulder",
            "Terrain",
            Shape::Sphere {
                size: v(160.0, 128.0, 96.0),
                sides: 7,
                rings: 4,
            },
            grey(),
        ),
        preset(
            "star",
            "Star",
            "Decor",
            Shape::Star {
                size: v(192.0, 192.0, 24.0),
                points: 5,
                inner: 0.45,
            },
            orange(),
        ),
        preset(
            "star_tall",
            "Star pillar",
            "Decor",
            Shape::Star {
                size: v(96.0, 96.0, 192.0),
                points: 6,
                inner: 0.6,
            },
            grey(),
        ),
        preset(
            "obelisk",
            "Obelisk",
            "Decor",
            Shape::Cone {
                size: v(64.0, 64.0, 320.0),
                sides: 4,
            },
            grey(),
        ),
        ShapePreset {
            key: "crate",
            label: "Crate (detail)",
            category: "Cover",
            shape: Shape::Block {
                size: Vec3::new(64.0, 64.0, 64.0),
            },
            materials: FaceMaterials::all(mat::DEV_ORANGE),
            class: Some("func_detail"),
            hole: false,
            auto_light: 0.0,
            place: Place::OnSurface,
            tip: "",
        },
        ShapePreset {
            key: "low_cover",
            label: "Low cover wall",
            category: "Cover",
            shape: Shape::Block {
                size: Vec3::new(192.0, 32.0, 64.0),
            },
            materials: FaceMaterials::all(mat::DEV_GREY),
            class: Some("func_detail"),
            hole: false,
            auto_light: 0.0,
            place: Place::OnSurface,
            tip: "",
        },
        ShapePreset {
            key: "player_clip",
            label: "Player clip",
            category: "Tools",
            shape: Shape::Block {
                size: Vec3::new(128.0, 128.0, 128.0),
            },
            materials: FaceMaterials::all(mat::PLAYER_CLIP),
            class: None,
            hole: false,
            auto_light: 0.0,
            place: Place::OnSurface,
            tip: "",
        },
    ]);
    out
}

/// Point entities the user can drag in from the "Gameplay" category.
#[derive(Debug, Clone)]
pub struct EntityPreset {
    pub key: &'static str,
    pub label: &'static str,
    pub classname: &'static str,
    pub keyvalues: &'static [(&'static str, &'static str)],
    /// Editor-only approximate size for the viewport placeholder.
    pub preview_size: Vec3,
}

pub fn entity_presets() -> Vec<EntityPreset> {
    vec![
        EntityPreset {
            key: "health_small",
            label: "Health kit (small)",
            classname: "item_healthkit_small",
            keyvalues: &[],
            preview_size: Vec3::new(24.0, 24.0, 16.0),
        },
        EntityPreset {
            key: "health_medium",
            label: "Health kit (medium)",
            classname: "item_healthkit_medium",
            keyvalues: &[],
            preview_size: Vec3::new(32.0, 32.0, 20.0),
        },
        EntityPreset {
            key: "health_full",
            label: "Health kit (full)",
            classname: "item_healthkit_full",
            keyvalues: &[],
            preview_size: Vec3::new(40.0, 40.0, 24.0),
        },
        EntityPreset {
            key: "ammo_small",
            label: "Ammo pack (small)",
            classname: "item_ammopack_small",
            keyvalues: &[],
            preview_size: Vec3::new(24.0, 24.0, 16.0),
        },
        EntityPreset {
            key: "ammo_medium",
            label: "Ammo pack (medium)",
            classname: "item_ammopack_medium",
            keyvalues: &[],
            preview_size: Vec3::new(32.0, 32.0, 20.0),
        },
        EntityPreset {
            key: "ammo_full",
            label: "Ammo pack (full)",
            classname: "item_ammopack_full",
            keyvalues: &[],
            preview_size: Vec3::new(40.0, 40.0, 24.0),
        },
        EntityPreset {
            key: "spawn_red",
            label: "RED spawn point",
            classname: "info_player_teamspawn",
            keyvalues: &[("TeamNum", "2")],
            preview_size: Vec3::new(48.0, 48.0, 82.0),
        },
        EntityPreset {
            key: "spawn_blu",
            label: "BLU spawn point",
            classname: "info_player_teamspawn",
            keyvalues: &[("TeamNum", "3")],
            preview_size: Vec3::new(48.0, 48.0, 82.0),
        },
        EntityPreset {
            key: "intro_camera",
            label: "Intro camera",
            classname: OBSERVER_CLASS,
            keyvalues: &[("defaultwelcome", "1"), ("TeamNum", "0"), ("fov", "90"), ("StartDisabled", "0")],
            preview_size: Vec3::new(24.0, 24.0, 24.0),
        },
        EntityPreset {
            key: "spectator_camera",
            label: "Spectator camera",
            classname: OBSERVER_CLASS,
            keyvalues: &[("defaultwelcome", "0"), ("TeamNum", "0"), ("fov", "90"), ("StartDisabled", "0")],
            preview_size: Vec3::new(24.0, 24.0, 24.0),
        },
        EntityPreset {
            key: "light",
            label: "Point light",
            classname: "light",
            keyvalues: &[("_light", "255 236 204 300"), ("_fifty_percent_distance", "256"), ("_zero_percent_distance", "640")],
            preview_size: Vec3::new(16.0, 16.0, 16.0),
        },
        EntityPreset {
            key: "cubemap",
            label: "Cubemap",
            classname: "env_cubemap",
            keyvalues: &[],
            preview_size: Vec3::new(16.0, 16.0, 16.0),
        },
    ]
}

#[derive(Debug, Clone)]
pub struct Skybox {
    pub name: &'static str,
    pub label: &'static str,
    /// Suggested lighting preset key.
    pub lighting: &'static str,
}

pub fn skyboxes() -> Vec<Skybox> {
    vec![
        Skybox {
            name: "sky_tf2_04",
            label: "Classic TF2 day",
            lighting: "day",
        },
        Skybox {
            name: "sky_granary_01",
            label: "Granary (clear day)",
            lighting: "day",
        },
        Skybox {
            name: "sky_well_01",
            label: "Well (clear day)",
            lighting: "day",
        },
        Skybox {
            name: "sky_dustbowl_01",
            label: "Dustbowl (desert)",
            lighting: "day",
        },
        Skybox {
            name: "sky_badlands_01",
            label: "Badlands (desert)",
            lighting: "day",
        },
        Skybox {
            name: "sky_goldrush_01",
            label: "Gold Rush",
            lighting: "day",
        },
        Skybox {
            name: "sky_hydro_01",
            label: "Hydro",
            lighting: "day",
        },
        Skybox {
            name: "sky_harvest_01",
            label: "Harvest (farm)",
            lighting: "day",
        },
        Skybox {
            name: "sky_gravel_01",
            label: "Gravel Pit (hazy)",
            lighting: "overcast",
        },
        Skybox {
            name: "sky_upward",
            label: "Upward (overcast)",
            lighting: "overcast",
        },
        Skybox {
            name: "sky_trainyard_01",
            label: "Trainyard (dusk)",
            lighting: "sunset",
        },
        Skybox {
            name: "sky_nightfall_01",
            label: "Nightfall (dusk)",
            lighting: "sunset",
        },
        Skybox {
            name: "sky_alpine_01",
            label: "Alpine (snow)",
            lighting: "snow",
        },
        Skybox {
            name: "sky_morningsnow_01",
            label: "Morning snow",
            lighting: "snow",
        },
        Skybox {
            name: "sky_night_01",
            label: "Night",
            lighting: "night",
        },
        Skybox {
            name: "sky_harvest_night_01",
            label: "Harvest night",
            lighting: "night",
        },
        Skybox {
            name: "sky_stormfront_01",
            label: "Stormfront",
            lighting: "overcast",
        },
        Skybox {
            name: "sky_halloween",
            label: "Halloween",
            lighting: "night",
        },
    ]
}

/// Sun/ambient settings written to `light_environment` and `shadow_control`.
#[derive(Debug, Clone)]
pub struct LightingPreset {
    pub key: &'static str,
    pub label: &'static str,
    /// Sun pitch (negative = from above).
    pub pitch: f64,
    /// Sun yaw.
    pub yaw: f64,
    /// "R G B brightness"
    pub light: &'static str,
    pub ambient: &'static str,
    pub shadow_color: &'static str,
}

pub fn lighting_presets() -> Vec<LightingPreset> {
    vec![
        LightingPreset {
            key: "day",
            label: "Sunny day",
            pitch: -50.0,
            yaw: 135.0,
            light: "255 238 210 400",
            ambient: "158 185 214 120",
            shadow_color: "80 80 100",
        },
        LightingPreset {
            key: "overcast",
            label: "Overcast",
            pitch: -70.0,
            yaw: 120.0,
            light: "210 215 225 180",
            ambient: "170 175 190 160",
            shadow_color: "110 110 120",
        },
        LightingPreset {
            key: "sunset",
            label: "Sunset / dusk",
            pitch: -20.0,
            yaw: 200.0,
            light: "255 170 110 350",
            ambient: "120 110 160 110",
            shadow_color: "70 60 90",
        },
        LightingPreset {
            key: "night",
            label: "Night",
            pitch: -60.0,
            yaw: 60.0,
            light: "130 150 220 90",
            ambient: "50 60 100 60",
            shadow_color: "30 30 50",
        },
        LightingPreset {
            key: "snow",
            label: "Snowy morning",
            pitch: -35.0,
            yaw: 160.0,
            light: "250 245 255 330",
            ambient: "180 195 225 150",
            shadow_color: "100 105 130",
        },
    ]
}

pub fn lighting_preset(key: &str) -> LightingPreset {
    lighting_presets()
        .into_iter()
        .find(|p| p.key == key)
        .unwrap_or_else(|| lighting_presets().remove(0))
}

/// Brush materials offered before the user's install has been scanned.
pub fn default_materials() -> Vec<(&'static str, &'static str)> {
    vec![
        ("Dev orange", mat::DEV_ORANGE),
        ("Dev grey", mat::DEV_GREY),
        ("Nodraw", mat::NODRAW),
        ("Skybox", mat::SKYBOX),
        ("Player clip", mat::PLAYER_CLIP),
        ("Clip", mat::CLIP),
        ("Trigger", mat::TRIGGER),
    ]
}
