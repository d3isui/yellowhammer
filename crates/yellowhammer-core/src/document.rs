//! The editable map document: settings chosen in the wizard plus a flat list of
//! objects (brushes, props, entities). This is what the editor manipulates and
//! what gets exported to VMF.

use crate::geom::{Aabb, Angles, Vec3};
use crate::shapes::{FaceRole, Polyhedron, Shape};

pub type ObjectId = u64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Team {
    Any,
    Red,
    Blu,
}

impl Team {
    /// Value for TF2's `TeamNum` keyvalue.
    pub fn team_num(self) -> u8 {
        match self {
            Team::Any => 0,
            Team::Red => 2,
            Team::Blu => 3,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Team::Any => "Any",
            Team::Red => "RED",
            Team::Blu => "BLU",
        }
    }
    pub fn lower(self) -> &'static str {
        match self {
            Team::Any => "any",
            Team::Red => "red",
            Team::Blu => "blu",
        }
    }
    pub fn from_num(n: u8) -> Team {
        match n {
            2 => Team::Red,
            3 => Team::Blu,
            _ => Team::Any,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform {
    pub origin: Vec3,
    pub angles: Angles,
    /// Uniform scale. Only meaningful for props (exported as `modelscale`);
    /// brushes are resized through their shape instead.
    pub scale: f64,
}

impl Default for Transform {
    fn default() -> Self {
        Transform {
            origin: Vec3::ZERO,
            angles: Angles::default(),
            scale: 1.0,
        }
    }
}

impl Transform {
    pub fn at(origin: Vec3) -> Self {
        Transform {
            origin,
            ..Default::default()
        }
    }
    pub fn with_yaw(mut self, yaw: f64) -> Self {
        self.angles.yaw = yaw;
        self
    }
}

/// Which material goes on which face of a brush.
#[derive(Debug, Clone, PartialEq)]
pub struct FaceMaterials {
    pub base: String,
    pub overrides: Vec<(FaceRole, String)>,
}

impl FaceMaterials {
    pub fn all(m: impl Into<String>) -> Self {
        FaceMaterials {
            base: m.into(),
            overrides: Vec::new(),
        }
    }
    pub fn with(mut self, role: FaceRole, m: impl Into<String>) -> Self {
        self.overrides.retain(|(r, _)| *r != role);
        self.overrides.push((role, m.into()));
        self
    }
    /// Tool materials that are invisible in game (nodraw, sky, clips, triggers).
    pub fn is_tool(m: &str) -> bool {
        use crate::catalog::mat;
        [mat::NODRAW, mat::SKYBOX, mat::TRIGGER, mat::CLIP, mat::PLAYER_CLIP].contains(&m.to_lowercase().as_str())
    }

    /// The material of the first visible face (what the brush "looks like").
    pub fn visible_material(&self, roles: &[FaceRole]) -> &str {
        roles
            .iter()
            .map(|r| self.for_role(*r))
            .find(|m| !Self::is_tool(m))
            .unwrap_or(&self.base)
    }

    /// Paint `m` onto every visible face, leaving hidden tool faces (a floor's
    /// nodraw underside, sky) alone. Painting a tool material, or a brush
    /// that is all tool faces, replaces every face.
    pub fn paint_visible(&self, roles: &[FaceRole], m: &str) -> FaceMaterials {
        if Self::is_tool(m) || roles.iter().all(|r| Self::is_tool(self.for_role(*r))) {
            return FaceMaterials::all(m);
        }
        let mut out = if Self::is_tool(&self.base) {
            FaceMaterials::all(self.base.clone())
        } else {
            FaceMaterials::all(m)
        };
        for &r in roles {
            let cur = self.for_role(r);
            let want = if Self::is_tool(cur) { cur.to_string() } else { m.to_string() };
            if out.for_role(r) != want {
                out = out.with(r, want);
            }
        }
        out
    }

    /// Material for a face role. `Slope` falls back to the `Top` override.
    pub fn for_role(&self, role: FaceRole) -> &str {
        if let Some((_, m)) = self.overrides.iter().find(|(r, _)| *r == role) {
            return m;
        }
        if role == FaceRole::Slope {
            if let Some((_, m)) = self.overrides.iter().find(|(r, _)| *r == FaceRole::Top) {
                return m;
            }
        }
        &self.base
    }
}

/// An entity I/O connection, e.g. `OnCapTeam1 -> cp_koth,SetOwner,2`.
#[derive(Debug, Clone, PartialEq)]
pub struct Output {
    pub event: String,
    pub target: String,
    pub input: String,
    pub param: String,
    pub delay: f64,
    /// -1 = fire every time.
    pub times: i32,
}

impl Output {
    pub fn new(event: &str, target: &str, input: &str, param: &str) -> Self {
        Output {
            event: event.into(),
            target: target.into(),
            input: input.into(),
            param: param.into(),
            delay: 0.0,
            times: -1,
        }
    }

    /// Fire this many seconds after the event.
    pub fn after(mut self, seconds: f64) -> Self {
        self.delay = seconds;
        self
    }

    /// Fire only the first time.
    pub fn once(mut self) -> Self {
        self.times = 1;
        self
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct BrushData {
    pub shape: Shape,
    pub materials: FaceMaterials,
    /// `None` = plain world geometry; otherwise a brush entity class such as
    /// `func_detail`, `func_respawnroom` or `trigger_capture_area`.
    pub class: Option<String>,
    pub keyvalues: Vec<(String, String)>,
    pub outputs: Vec<Output>,
    /// A hole is never built itself: it cuts an opening in every solid it
    /// overlaps (see [`crate::carve`]). Its base material, if set, lines the cut.
    pub hole: bool,
}

impl BrushData {
    /// The distinct face roles this brush's shape has.
    pub fn face_roles(&self) -> Vec<FaceRole> {
        let mut roles = Vec::new();
        for p in self.shape.solids() {
            for f in p.faces {
                if !roles.contains(&f.role) {
                    roles.push(f.role);
                }
            }
        }
        roles
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PropData {
    pub model: String,
    pub skin: u32,
    pub solid: bool,
    /// Force `prop_dynamic` (needed for names, animation or non-1 scale).
    pub dynamic: bool,
    pub targetname: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EntityData {
    pub classname: String,
    pub keyvalues: Vec<(String, String)>,
    pub outputs: Vec<Output>,
}

impl EntityData {
    pub fn new(classname: &str) -> Self {
        EntityData {
            classname: classname.into(),
            keyvalues: Vec::new(),
            outputs: Vec::new(),
        }
    }
    pub fn kv(mut self, k: &str, v: impl ToString) -> Self {
        set_kv(&mut self.keyvalues, k, v);
        self
    }
    pub fn output(mut self, o: Output) -> Self {
        self.outputs.push(o);
        self
    }
    pub fn get(&self, k: &str) -> Option<&str> {
        get_kv(&self.keyvalues, k)
    }
}

pub fn set_kv(kvs: &mut Vec<(String, String)>, k: &str, v: impl ToString) {
    if let Some(e) = kvs.iter_mut().find(|(key, _)| key.eq_ignore_ascii_case(k)) {
        e.1 = v.to_string();
    } else {
        kvs.push((k.to_string(), v.to_string()));
    }
}

pub fn get_kv<'a>(kvs: &'a [(String, String)], k: &str) -> Option<&'a str> {
    kvs.iter().find(|(key, _)| key.eq_ignore_ascii_case(k)).map(|(_, v)| v.as_str())
}

#[derive(Debug, Clone, PartialEq)]
pub enum ObjectKind {
    Brush(BrushData),
    Prop(PropData),
    Entity(EntityData),
}

#[derive(Debug, Clone, PartialEq)]
pub struct MapObject {
    pub id: ObjectId,
    pub name: String,
    pub transform: Transform,
    pub kind: ObjectKind,
    /// Outliner group, e.g. "RED Spawn" or "Layout".
    pub group: String,
    /// Locked objects can't be selected/moved in the viewport (the sealed hull).
    pub locked: bool,
    /// Objects sharing a non-zero `set` were grouped by the user: clicking
    /// one selects them all, so they move, copy and delete together.
    pub set: u32,
}

impl MapObject {
    pub fn brush(name: &str, group: &str, transform: Transform, shape: Shape, materials: FaceMaterials) -> Self {
        MapObject {
            id: 0,
            name: name.into(),
            transform,
            kind: ObjectKind::Brush(BrushData {
                shape,
                materials,
                class: None,
                keyvalues: Vec::new(),
                outputs: Vec::new(),
                hole: false,
            }),
            group: group.into(),
            locked: false,
            set: 0,
        }
    }

    /// The same brush as a hole (see [`BrushData::hole`]).
    pub fn as_hole(mut self) -> Self {
        if let ObjectKind::Brush(b) = &mut self.kind {
            b.hole = true;
        }
        self
    }

    pub fn is_hole(&self) -> bool {
        matches!(&self.kind, ObjectKind::Brush(b) if b.hole)
    }

    /// A box brush covering a world-space AABB (convenience for generators).
    pub fn box_brush(name: &str, group: &str, min: Vec3, max: Vec3, materials: FaceMaterials) -> Self {
        let bb = Aabb::new(min, max);
        let size = bb.size();
        let origin = Vec3::new(bb.center().x, bb.center().y, bb.min.z);
        MapObject::brush(name, group, Transform::at(origin), Shape::Block { size }, materials)
    }

    pub fn prop(name: &str, group: &str, transform: Transform, model: &str) -> Self {
        MapObject {
            id: 0,
            name: name.into(),
            transform,
            kind: ObjectKind::Prop(PropData {
                model: model.into(),
                skin: 0,
                solid: true,
                dynamic: false,
                targetname: None,
            }),
            group: group.into(),
            locked: false,
            set: 0,
        }
    }

    pub fn entity_locked(name: &str, group: &str, transform: Transform, data: EntityData) -> Self {
        MapObject::entity(name, group, transform, data).locked()
    }

    pub fn entity(name: &str, group: &str, transform: Transform, data: EntityData) -> Self {
        MapObject {
            id: 0,
            name: name.into(),
            transform,
            kind: ObjectKind::Entity(data),
            group: group.into(),
            locked: false,
            set: 0,
        }
    }

    /// Turn a brush into a brush entity.
    pub fn as_brush_entity(mut self, class: &str, kvs: &[(&str, &str)], outputs: Vec<Output>) -> Self {
        if let ObjectKind::Brush(b) = &mut self.kind {
            b.class = Some(class.into());
            for (k, v) in kvs {
                set_kv(&mut b.keyvalues, k, v);
            }
            b.outputs = outputs;
        }
        self
    }

    /// An `info_observer_point` (intro or spectator camera).
    pub fn is_camera(&self) -> bool {
        self.classname() == crate::catalog::OBSERVER_CLASS
    }
    /// The camera players see when they join (before picking a team).
    pub fn is_intro_camera(&self) -> bool {
        matches!(&self.kind, ObjectKind::Entity(e) if e.classname == crate::catalog::OBSERVER_CLASS
            && get_kv(&e.keyvalues, "defaultwelcome").is_some_and(|v| v.trim() == "1"))
    }
    /// Field of view of a camera entity (0 or unset means the player's own, 90 by default).
    pub fn camera_fov(&self) -> f64 {
        match &self.kind {
            ObjectKind::Entity(e) => get_kv(&e.keyvalues, "fov")
                .and_then(|v| v.trim().parse::<f64>().ok())
                .filter(|f| *f > 1.0)
                .unwrap_or(crate::catalog::DEFAULT_CAMERA_FOV),
            _ => crate::catalog::DEFAULT_CAMERA_FOV,
        }
    }

    /// Why a locked object can't move, in plain words.
    pub fn locked_reason(&self) -> &'static str {
        if self.group == crate::objectives::CART_GROUP {
            "it's part of the payload cart, which rides the track; move the track's nodes instead"
        } else {
            "it's part of the sealed outer hull"
        }
    }

    pub fn locked(mut self) -> Self {
        self.locked = true;
        self
    }

    /// World-space convex solids (brushes only).
    pub fn world_solids(&self) -> Vec<Polyhedron> {
        match &self.kind {
            ObjectKind::Brush(b) => b
                .shape
                .solids()
                .into_iter()
                .map(|p| p.transformed(self.transform.origin, self.transform.angles))
                .collect(),
            _ => Vec::new(),
        }
    }

    /// Classname this object exports as.
    pub fn classname(&self) -> String {
        match &self.kind {
            ObjectKind::Brush(b) => b.class.clone().unwrap_or_else(|| "worldspawn".into()),
            ObjectKind::Prop(p) => {
                if p.dynamic || p.targetname.is_some() || (self.transform.scale - 1.0).abs() > 1e-6 {
                    "prop_dynamic".into()
                } else {
                    "prop_static".into()
                }
            }
            ObjectKind::Entity(e) => e.classname.clone(),
        }
    }

    /// TeamNum keyvalue if this object has one.
    pub fn team(&self) -> Option<Team> {
        let kvs = match &self.kind {
            ObjectKind::Brush(b) => &b.keyvalues,
            ObjectKind::Entity(e) => &e.keyvalues,
            ObjectKind::Prop(_) => return None,
        };
        get_kv(kvs, "TeamNum").and_then(|v| v.parse().ok()).map(Team::from_num)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameMode {
    Koth,
    Ctf,
    /// Control points: symmetric (3CP/5CP) or attack/defend.
    Cp,
    /// Payload: BLU pushes a cart along a track.
    Payload,
}

impl GameMode {
    pub const ALL: [GameMode; 4] = [GameMode::Koth, GameMode::Ctf, GameMode::Cp, GameMode::Payload];
    pub fn prefix(self) -> &'static str {
        match self {
            GameMode::Koth => "koth_",
            GameMode::Ctf => "ctf_",
            GameMode::Cp => "cp_",
            GameMode::Payload => "pl_",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            GameMode::Koth => "King of the Hill",
            GameMode::Ctf => "Capture the Flag",
            GameMode::Cp => "Control Points",
            GameMode::Payload => "Payload",
        }
    }
    pub fn is_supported(self) -> bool {
        true
    }
    pub fn key(self) -> &'static str {
        match self {
            GameMode::Koth => "koth",
            GameMode::Ctf => "ctf",
            GameMode::Cp => "cp",
            GameMode::Payload => "pl",
        }
    }
    pub fn from_key(s: &str) -> Option<GameMode> {
        GameMode::ALL.into_iter().find(|m| m.key() == s)
    }
}

/// Global map settings (what the wizard collects).
#[derive(Debug, Clone, PartialEq)]
pub struct MapSettings {
    /// File name without extension, e.g. `koth_meadow`.
    pub name: String,
    pub mode: GameMode,
    pub skyname: String,
    /// Key of a [`crate::catalog::LightingPreset`].
    pub lighting: String,
    /// Box around the sealed playable area (floor at z = 0).
    pub bounds: Aabb,
    pub grid: f64,
    /// Floor plan inside `bounds` (empty: the whole box).
    pub footprint: crate::footprint::Footprint,
    /// How far the ground goes down below z = 0 before the sealed bottom.
    /// With 0 the floor is a thin sealed slab; anything more can be dug into
    /// with holes (pits, trenches, underground tunnels). See [`crate::ground`].
    pub ground_depth: f64,
}

impl MapSettings {
    /// The floor plan, with the bounds rectangle standing in for an empty one.
    pub fn plan_outline(&self) -> crate::footprint::Footprint {
        if self.footprint.is_empty() {
            crate::footprint::Footprint::rect((self.bounds.min.x, self.bounds.min.y), (self.bounds.max.x, self.bounds.max.y))
        } else {
            self.footprint.clone()
        }
    }

    /// Is a point inside the sealed playable space?
    pub fn is_inside(&self, p: Vec3) -> bool {
        p.z >= self.bounds.min.z - self.ground_depth && p.z <= self.bounds.max.z && self.plan_outline().contains((p.x, p.y))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct MapDocument {
    pub settings: MapSettings,
    pub objects: Vec<MapObject>,
    next_id: ObjectId,
}

impl MapDocument {
    pub fn new(settings: MapSettings) -> Self {
        MapDocument {
            settings,
            objects: Vec::new(),
            next_id: 1,
        }
    }

    pub fn add(&mut self, mut obj: MapObject) -> ObjectId {
        obj.id = self.next_id;
        self.next_id += 1;
        let id = obj.id;
        self.objects.push(obj);
        id
    }

    /// Insert an object keeping its existing id (used by undo and loading).
    pub fn insert_with_id(&mut self, obj: MapObject) {
        self.next_id = self.next_id.max(obj.id + 1);
        self.objects.push(obj);
    }

    pub fn remove(&mut self, id: ObjectId) -> Option<MapObject> {
        let i = self.objects.iter().position(|o| o.id == id)?;
        Some(self.objects.remove(i))
    }

    pub fn get(&self, id: ObjectId) -> Option<&MapObject> {
        self.objects.iter().find(|o| o.id == id)
    }

    pub fn get_mut(&mut self, id: ObjectId) -> Option<&mut MapObject> {
        self.objects.iter_mut().find(|o| o.id == id)
    }

    /// Duplicate an object, offset by `offset`; returns the new id.
    pub fn duplicate(&mut self, id: ObjectId, offset: Vec3) -> Option<ObjectId> {
        let mut copy = self.get(id)?.clone();
        copy.transform.origin += offset;
        copy.locked = false;
        copy.set = 0;
        copy.name = format!("{} copy", copy.name);
        Some(self.add(copy))
    }

    /// Everything grouped with this object (itself included).
    pub fn set_members(&self, id: ObjectId) -> Vec<ObjectId> {
        match self.get(id).map(|o| o.set) {
            Some(set) if set != 0 => self.objects.iter().filter(|o| o.set == set).map(|o| o.id).collect(),
            Some(_) => vec![id],
            None => vec![],
        }
    }

    /// Groups the objects (two or more) so they select together. Returns the set number.
    pub fn group_objects(&mut self, ids: &[ObjectId]) -> Option<u32> {
        let members: Vec<ObjectId> = ids.iter().copied().filter(|id| self.get(*id).is_some_and(|o| !o.locked)).collect();
        if members.len() < 2 {
            return None;
        }
        let set = self.objects.iter().map(|o| o.set).max().unwrap_or(0) + 1;
        for o in self.objects.iter_mut().filter(|o| members.contains(&o.id)) {
            o.set = set;
        }
        Some(set)
    }

    /// Splits up every group that any of these objects belongs to. Returns how many objects were freed.
    pub fn ungroup_objects(&mut self, ids: &[ObjectId]) -> usize {
        let sets: Vec<u32> = ids.iter().filter_map(|id| self.get(*id).map(|o| o.set)).filter(|s| *s != 0).collect();
        let mut n = 0;
        for o in self.objects.iter_mut().filter(|o| sets.contains(&o.set)) {
            o.set = 0;
            n += 1;
        }
        n
    }

    pub fn groups(&self) -> Vec<String> {
        let mut g: Vec<String> = Vec::new();
        for o in &self.objects {
            if !g.contains(&o.group) {
                g.push(o.group.clone());
            }
        }
        g
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::mat;

    #[test]
    fn painting_keeps_hidden_faces_hidden() {
        // like the generated floor: nodraw everywhere except a dev top
        let floor = FaceMaterials::all(mat::NODRAW).with(FaceRole::Top, mat::DEV_ORANGE);
        let roles = [
            FaceRole::Top,
            FaceRole::Bottom,
            FaceRole::PosX,
            FaceRole::NegX,
            FaceRole::PosY,
            FaceRole::NegY,
        ];
        let painted = floor.paint_visible(&roles, "wood/wood_floor001");
        assert_eq!(painted.for_role(FaceRole::Top), "wood/wood_floor001");
        assert_eq!(painted.for_role(FaceRole::Bottom), mat::NODRAW);
        assert_eq!(painted.visible_material(&roles), "wood/wood_floor001");

        // ordinary wall: every face changes
        let wall = FaceMaterials::all(mat::DEV_GREY).with(FaceRole::Top, mat::DEV_ORANGE);
        let painted = wall.paint_visible(&roles, "brick/brickwall001");
        assert!(roles.iter().all(|r| painted.for_role(*r) == "brick/brickwall001"));
        assert!(painted.overrides.is_empty());

        // tool brush or tool paint: everything
        assert_eq!(
            FaceMaterials::all(mat::PLAYER_CLIP).paint_visible(&roles, "brick/x"),
            FaceMaterials::all("brick/x")
        );
        assert_eq!(wall.paint_visible(&roles, mat::NODRAW), FaceMaterials::all(mat::NODRAW));
    }
}
