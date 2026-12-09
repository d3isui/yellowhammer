//! Pre-compile checks written in plain language, so problems are caught in the
//! editor instead of as a cryptic VBSP/in-game failure.

use crate::document::*;
use crate::geom::Aabb;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    /// The map won't compile or won't play.
    Error,
    /// It works, but probably not how you want.
    Warning,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Issue {
    pub severity: Severity,
    pub message: String,
    pub object: Option<ObjectId>,
}

fn err(msg: impl Into<String>, object: Option<ObjectId>) -> Issue {
    Issue {
        severity: Severity::Error,
        message: msg.into(),
        object,
    }
}
fn warn(msg: impl Into<String>, object: Option<ObjectId>) -> Issue {
    Issue {
        severity: Severity::Warning,
        message: msg.into(),
        object,
    }
}

fn class_count(doc: &MapDocument, class: &str) -> usize {
    doc.objects.iter().filter(|o| o.classname() == class).count()
}

fn by_class<'a>(doc: &'a MapDocument, class: &'a str) -> impl Iterator<Item = &'a MapObject> + 'a {
    doc.objects.iter().filter(move |o| o.classname() == class)
}

fn kv<'a>(o: &'a MapObject, k: &str) -> Option<&'a str> {
    match &o.kind {
        ObjectKind::Brush(b) => get_kv(&b.keyvalues, k),
        ObjectKind::Entity(e) => get_kv(&e.keyvalues, k),
        ObjectKind::Prop(_) => None,
    }
}

fn bounds_of(o: &MapObject) -> Option<Aabb> {
    let solids = o.world_solids();
    Aabb::from_points(solids.iter().flat_map(|p| p.vertices.iter().copied()))
}

pub fn validate(doc: &MapDocument) -> Vec<Issue> {
    let mut out = Vec::new();
    let s = &doc.settings;

    if !s.mode.is_supported() {
        out.push(err(
            format!("{} maps aren't supported yet; only KOTH and CTF are.", s.mode.label()),
            None,
        ));
    }
    if !s.name.starts_with(s.mode.prefix()) {
        out.push(warn(
            format!(
                "TF2 picks the game mode from the map name, so '{}' should start with '{}'.",
                s.name,
                s.mode.prefix()
            ),
            None,
        ));
    }

    // TF2 can't compile anything near the edge of its world.
    let lim = crate::footprint::WORLD_HALF;
    let b = s.bounds;
    if [b.min.x, b.min.y, b.max.x, b.max.y]
        .iter()
        .any(|v| v.abs() + crate::footprint::WALL > lim)
        || b.max.z + crate::footprint::WALL > lim
    {
        out.push(err(
            format!(
                "The map is bigger than TF2 can compile. Keep it within {} units each way.",
                crate::footprint::MAX_SIZE.x
            ),
            None,
        ));
    }

    // Leak check: anything that isn't a brush must be strictly inside the sealed hull.
    for o in &doc.objects {
        if matches!(o.kind, ObjectKind::Brush(_)) {
            if let Some(b) = bounds_of(o) {
                // expanded so the hull walls, which only touch the bounds, count as inside
                let mut playable = s.bounds.expanded(1.0);
                playable.min.z -= s.ground_depth;
                if !o.locked && !b.intersects(&playable) {
                    out.push(warn(
                        format!("'{}' is entirely outside the playable area; nobody will see it.", o.name),
                        Some(o.id),
                    ));
                }
                let size = b.size();
                if size.x < 1.0 || size.y < 1.0 || size.z < 1.0 {
                    out.push(err(
                        format!("'{}' is flat (thinner than 1 unit) and will break the compile.", o.name),
                        Some(o.id),
                    ));
                }
            }
        } else if !s.is_inside(o.transform.origin) {
            out.push(err(
                format!(
                    "'{}' is outside the sealed map. This causes a leak: lighting and visibility won't compile.",
                    o.name
                ),
                Some(o.id),
            ));
        }
    }

    // Holes: they should cut something, and digging needs ground to dig in.
    let holes = crate::carve::holes(doc);
    for h in &holes {
        let Some(o) = doc.get(h.id) else { continue };
        let cuts = doc.objects.iter().any(|t| {
            crate::carve::can_be_cut(doc, t)
                && bounds_of(t).is_some_and(|b| b.intersects(&h.bounds))
                && crate::carve::resolved(doc, t, std::slice::from_ref(h)) != crate::carve::plain_pieces(t)
        });
        if !cuts {
            let digging = h.bounds.min.z < -1.0 && s.ground_depth <= 0.0;
            out.push(warn(
                if digging {
                    format!(
                        "'{}' digs below the floor, but this map's floor is flat. Set Map settings > Ground to Shallow or deeper to dig pits and tunnels.",
                        o.name
                    )
                } else {
                    format!("'{}' is a hole, but it isn't touching anything it can cut. Move it into a wall, a shape or the ground.", o.name)
                },
                Some(o.id),
            ));
        }
    }

    // Things players spawn on or pick up shouldn't be buried in solid world geometry.
    // (name, convex pieces) of solid world brushes
    let solid_world: Vec<(String, Vec<crate::shapes::Polyhedron>)> = doc
        .objects
        .iter()
        .filter(|o| match &o.kind {
            ObjectKind::Brush(b) => b.class.is_none() || b.class.as_deref() == Some("func_detail"),
            _ => false,
        })
        .filter(|o| !o.is_hole())
        .map(|o| (o.name.clone(), crate::carve::resolved(doc, o, &holes).into_iter().map(|p| p.poly).collect()))
        .collect();
    let inside_solid = |p: crate::geom::Vec3| {
        solid_world.iter().find(|(_, solids)| {
            solids
                .iter()
                .any(|s| s.faces.iter().all(|f| s.face_normal(f).dot(p - s.vertices[f.indices[0]]) < -1e-6))
        })
    };
    for o in &doc.objects {
        let c = o.classname();
        if c == "info_player_teamspawn" || c.starts_with("item_") {
            let mut feet = o.transform.origin;
            feet.z += 1.0;
            if let Some((name, _)) = inside_solid(feet) {
                out.push(warn(format!("'{}' is inside '{}' and will be stuck.", o.name, name), Some(o.id)));
            }
        }
        if o.is_camera() {
            if let Some((name, _)) = inside_solid(o.transform.origin) {
                out.push(warn(
                    format!("'{}' is inside '{}', so its view will be blocked.", o.name, name),
                    Some(o.id),
                ));
            }
        }
    }

    // Intro camera: without one players join looking at the map from the world origin.
    let intros: Vec<&MapObject> = doc.objects.iter().filter(|o| o.is_intro_camera()).collect();
    if intros.is_empty() {
        out.push(warn(
            "No intro camera, so players joining the map will see it from below the floor. Click 'Intro camera' in the toolbar to add one from your current view.",
            None,
        ));
    } else if intros.len() > 1 {
        out.push(warn(
            format!(
                "There are {} intro cameras; TF2 only uses one. Untick 'Intro view' on the extras.",
                intros.len()
            ),
            Some(intros[1].id),
        ));
    }

    // Spawns
    for team in [Team::Red, Team::Blu] {
        let spawns: Vec<&MapObject> = by_class(doc, "info_player_teamspawn").filter(|o| o.team() == Some(team)).collect();
        if spawns.is_empty() {
            out.push(err(format!("{} has no spawn points.", team.label()), None));
        } else if spawns.len() < 16 {
            out.push(warn(
                format!(
                    "{} has {} spawn points; 16 or more is recommended so full servers don't spawn-block.",
                    team.label(),
                    spawns.len()
                ),
                None,
            ));
        }
        let rooms: Vec<Aabb> = by_class(doc, "func_respawnroom")
            .filter(|o| o.team() == Some(team))
            .filter_map(bounds_of)
            .collect();
        if rooms.is_empty() {
            out.push(warn(
                format!("{} has no respawn room, so players can't change class without dying.", team.label()),
                None,
            ));
        } else {
            for sp in &spawns {
                if !rooms.iter().any(|r| r.contains(sp.transform.origin)) {
                    out.push(warn(
                        format!("'{}' is outside {}'s respawn room.", sp.name, team.label()),
                        Some(sp.id),
                    ));
                }
            }
        }
    }

    // Respawn visualizers must name an existing respawn room.
    let room_names: Vec<String> = by_class(doc, "func_respawnroom")
        .filter_map(|o| kv(o, "targetname").map(String::from))
        .collect();
    for v in by_class(doc, "func_respawnroomvisualizer") {
        match kv(v, "respawnroomname") {
            Some(n) if room_names.iter().any(|r| r == n) => {}
            _ => out.push(err(format!("'{}' isn't linked to a respawn room.", v.name), Some(v.id))),
        }
    }

    match s.mode {
        crate::document::GameMode::Koth => {
            let points: Vec<&MapObject> = by_class(doc, "team_control_point").collect();
            match points.len() {
                0 => out.push(err("KOTH needs a control point (team_control_point).", None)),
                1 => {}
                n => out.push(warn(format!("KOTH maps normally have exactly one control point; found {n}."), None)),
            }
            let point_names: Vec<&str> = points.iter().filter_map(|p| kv(p, "targetname")).collect();
            let areas: Vec<&MapObject> = by_class(doc, "trigger_capture_area").collect();
            if areas.is_empty() {
                out.push(err("The control point needs a capture zone (trigger_capture_area).", None));
            }
            for a in areas {
                if !kv(a, "area_cap_point").map(|n| point_names.contains(&n)).unwrap_or(false) {
                    out.push(err(format!("'{}' isn't linked to a control point.", a.name), Some(a.id)));
                }
            }
            if class_count(doc, "tf_logic_koth") == 0 {
                out.push(err("KOTH needs a tf_logic_koth entity (it runs the KOTH timers).", None));
            }
            if class_count(doc, "team_control_point_master") == 0 {
                out.push(err("A team_control_point_master is required for control points to work.", None));
            }
        }
        crate::document::GameMode::Ctf => {
            for team in [Team::Red, Team::Blu] {
                if !by_class(doc, "item_teamflag").any(|o| o.team() == Some(team)) {
                    out.push(err(format!("CTF needs a {} intelligence (item_teamflag).", team.label()), None));
                }
                if !by_class(doc, "func_capturezone").any(|o| o.team() == Some(team)) {
                    out.push(err(format!("CTF needs a {} capture zone (func_capturezone).", team.label()), None));
                }
            }
        }
        crate::document::GameMode::Cp => {
            check_points(doc, &mut out, true);
            if class_count(doc, "team_control_point") == 0 {
                out.push(err("Control point maps need at least one control point (team_control_point).", None));
            }
            let owners: Vec<&str> = by_class(doc, "team_control_point").filter_map(|p| kv(p, "point_default_owner")).collect();
            let attack_defend = !owners.is_empty() && owners.iter().all(|o| *o == "2");
            if attack_defend && class_count(doc, "team_round_timer") == 0 {
                out.push(warn(
                    "RED owns every point (attack/defend) but there's no round timer, so RED can never win. Add a team_round_timer that triggers a game_round_win for RED.",
                    None,
                ));
            }
        }
        crate::document::GameMode::Payload => {
            check_points(doc, &mut out, false);
            check_payload(doc, &mut out, &|p| inside_solid(p).map(|(n, _)| n.clone()));
        }
    }

    if class_count(doc, "light_environment") == 0 && class_count(doc, "light") == 0 {
        out.push(warn(
            "There are no lights; the map will be pitch black (fullbright only in dev mode).",
            None,
        ));
    }
    if class_count(doc, "light_environment") > 1 {
        out.push(warn("Only one light_environment is used by the compiler; remove the extras.", None));
    }

    out.sort_by_key(|i| i.severity);
    out
}

/// Control points, their capture zones and the master that runs them.
/// `zones_required`: every point needs its own capture zone (not payload).
fn check_points(doc: &MapDocument, out: &mut Vec<Issue>, zones_required: bool) {
    let points: Vec<&MapObject> = by_class(doc, "team_control_point").collect();
    let names: Vec<&str> = points.iter().filter_map(|p| kv(p, "targetname")).collect();
    if !points.is_empty() && class_count(doc, "team_control_point_master") == 0 {
        out.push(err("A team_control_point_master is required for control points to work.", None));
    }
    // indexes must be unique and run 0, 1, 2, ...
    let mut idx: Vec<i64> = points.iter().filter_map(|p| kv(p, "point_index")?.trim().parse().ok()).collect();
    idx.sort();
    let dupes = idx.windows(2).any(|w| w[0] == w[1]);
    if dupes {
        out.push(err("Two control points have the same index; each needs its own (0, 1, 2, ...).", None));
    } else if idx.iter().enumerate().any(|(i, v)| *v != i as i64) {
        out.push(warn("Control point indexes should run 0, 1, 2, ... with no gaps, or the HUD shows them oddly.", None));
    }
    for p in &points {
        for k in ["team_previouspoint_2_0", "team_previouspoint_3_0"] {
            if let Some(prev) = kv(p, k).filter(|v| !v.is_empty()) {
                if !names.contains(&prev) {
                    out.push(err(
                        format!("'{}' requires a point named '{prev}' to be captured first, but there's no such point.", p.name),
                        Some(p.id),
                    ));
                }
            }
        }
    }
    let areas: Vec<&MapObject> = by_class(doc, "trigger_capture_area").collect();
    for a in &areas {
        if !kv(a, "area_cap_point").map(|n| names.contains(&n)).unwrap_or(false) {
            out.push(err(format!("'{}' isn't linked to a control point.", a.name), Some(a.id)));
        }
    }
    if zones_required {
        for p in &points {
            let name = kv(p, "targetname").unwrap_or_default();
            if !areas.iter().any(|a| kv(a, "area_cap_point") == Some(name)) {
                out.push(err(format!("'{}' has no capture zone (trigger_capture_area), so nobody can capture it.", p.name), Some(p.id)));
            }
        }
    }
}

fn check_payload(doc: &MapDocument, out: &mut Vec<Issue>, inside_solid: &dyn Fn(crate::geom::Vec3) -> Option<String>) {
    let watchers: Vec<&MapObject> = by_class(doc, "team_train_watcher").collect();
    let Some(w) = watchers.first() else {
        out.push(err("Payload needs a team_train_watcher (it runs the cart and the HUD).", None));
        return;
    };
    let trains: Vec<&MapObject> = by_class(doc, "func_tracktrain").collect();
    let train_name = kv(w, "train").unwrap_or_default();
    let Some(train) = trains.iter().find(|t| kv(t, "targetname") == Some(train_name)) else {
        out.push(err("The payload watcher's cart (func_tracktrain) is missing.", Some(w.id)));
        return;
    };
    let tracks: Vec<&MapObject> = by_class(doc, "path_track").collect();
    let find = |n: &str| tracks.iter().find(|t| kv(t, "targetname") == Some(n)).copied();
    let start = kv(w, "start_node").unwrap_or_default();
    let goal = kv(w, "goal_node").unwrap_or_default();
    if find(start).is_none() {
        out.push(err("The payload track has no start (the watcher's start node is missing).", Some(w.id)));
        return;
    }
    if kv(train, "target") != Some(start) {
        out.push(warn("The cart doesn't start at the start of the track.", Some(train.id)));
    }
    // walk the track
    let mut seen: Vec<&str> = Vec::new();
    let mut cur = Some(start);
    while let Some(n) = cur {
        if seen.contains(&n) {
            out.push(err("The payload track loops back on itself, so the cart would never reach the end.", None));
            break;
        }
        let Some(node) = find(n) else {
            out.push(err(format!("The payload track points to a node named '{n}' that doesn't exist."), None));
            break;
        };
        seen.push(n);
        if let Some(solid) = inside_solid(node.transform.origin + crate::geom::Vec3::new(0.0, 0.0, 24.0)) {
            out.push(warn(format!("'{}' is inside '{}', so the cart will drive through it.", node.name, solid), Some(node.id)));
        }
        cur = kv(node, "target").filter(|t| !t.is_empty());
    }
    if !seen.contains(&goal) {
        out.push(err("The payload track never reaches its end (the watcher's goal node).", Some(w.id)));
    }
    let point_names: Vec<&str> = by_class(doc, "team_control_point").filter_map(|p| kv(p, "targetname")).collect();
    for i in 1..=8 {
        let (pt, cp) = (kv(w, &format!("linked_pathtrack_{i}")), kv(w, &format!("linked_cp_{i}")));
        if let Some(pt) = pt.filter(|v| !v.is_empty()) {
            if !seen.contains(&pt) {
                out.push(err(format!("Checkpoint {i} is linked to a track node ('{pt}') that isn't on the track."), Some(w.id)));
            }
            if !cp.is_some_and(|c| point_names.contains(&c)) {
                out.push(err(format!("Checkpoint {i} isn't linked to a control point."), Some(w.id)));
            }
        }
    }
    let rides: Vec<&MapObject> = by_class(doc, "trigger_capture_area").filter(|a| kv(a, "parentname") == Some(train_name)).collect();
    if rides.is_empty() {
        out.push(err("The cart has no push zone (a trigger_capture_area parented to it), so BLU can't push it.", Some(train.id)));
    }
    if class_count(doc, "team_round_timer") == 0 {
        out.push(warn("There's no round timer, so RED can never win.", None));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::Vec3;
    use crate::wizard::{generate, Layout, MapSize, WizardConfig};

    #[test]
    fn generated_maps_have_no_errors() {
        for mode in [GameMode::Koth, GameMode::Ctf] {
            for size in MapSize::ALL {
                for layout in Layout::ALL {
                    let doc = generate(&WizardConfig {
                        mode,
                        size,
                        layout,
                        name: "test".into(),
                        ..Default::default()
                    });
                    let issues = validate(&doc);
                    assert!(issues.is_empty(), "{mode:?} {size:?} {layout:?}: {issues:#?}");
                }
            }
        }
    }

    #[test]
    fn detects_leaking_entity() {
        let mut doc = generate(&WizardConfig::default());
        doc.add(MapObject::entity(
            "Lost health kit",
            "Test",
            Transform::at(Vec3::new(99999.0, 0.0, 0.0)),
            EntityData::new("item_healthkit_small"),
        ));
        let issues = validate(&doc);
        assert!(issues.iter().any(|i| i.severity == Severity::Error && i.message.contains("leak")));
    }

    #[test]
    fn detects_missing_objective() {
        let mut doc = generate(&WizardConfig::default());
        let ids: Vec<_> = doc
            .objects
            .iter()
            .filter(|o| o.classname() == "tf_logic_koth")
            .map(|o| o.id)
            .collect();
        for id in ids {
            doc.remove(id);
        }
        assert!(validate(&doc).iter().any(|i| i.message.contains("tf_logic_koth")));
    }

    #[test]
    fn detects_buried_spawn() {
        let mut doc = generate(&WizardConfig {
            layout: Layout::CentralHill,
            ..Default::default()
        });
        doc.add(MapObject::entity(
            "Buried",
            "Test",
            Transform::at(Vec3::new(0.0, 0.0, 0.0)),
            EntityData::new("item_ammopack_small"),
        ));
        assert!(validate(&doc).iter().any(|i| i.message.contains("stuck")));
    }
}
