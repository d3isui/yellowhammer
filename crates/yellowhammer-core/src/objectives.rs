//! Control point and payload objectives.
//!
//! * **Symmetric CP** (3CP / 5CP): a line of points from RED's base to BLU's.
//!   Each team owns the points on its side and the middle starts neutral; a
//!   team has to own the neighbouring point before it can capture the next.
//! * **Attack/Defend CP**: RED owns every point, BLU captures them in order
//!   before the clock runs out. BLU waits behind a setup gate at the start.
//! * **Payload**: BLU pushes a cart along a track past checkpoints to RED's
//!   base. Same clock and setup gate as attack/defend.
//!
//! The route these follow runs from RED's spawn door through the middle of the
//! map to BLU's, going round walls and holes in the floor plan.

use crate::catalog::{mat, model};
use crate::document::*;
use crate::footprint::{Footprint, Plan, P2, WALL};
use crate::geom::Vec3;
use crate::shapes::{Polyhedron, Shape};

/// Symmetric CP or attack/defend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CpStyle {
    Symmetric,
    AttackDefend,
}

impl CpStyle {
    pub const ALL: [CpStyle; 2] = [CpStyle::Symmetric, CpStyle::AttackDefend];
    pub fn label(self) -> &'static str {
        match self {
            CpStyle::Symmetric => "Symmetric (3CP / 5CP)",
            CpStyle::AttackDefend => "Attack / Defend",
        }
    }
    pub fn description(self) -> &'static str {
        match self {
            CpStyle::Symmetric => "Both teams start with the points on their side; the middle is neutral. Push through the enemy's points and capture their last one to win.",
            CpStyle::AttackDefend => "RED owns every point. BLU captures them in order before time runs out; each capture adds time.",
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            CpStyle::Symmetric => "symmetric",
            CpStyle::AttackDefend => "ad",
        }
    }
    pub fn from_key(s: &str) -> Option<CpStyle> {
        CpStyle::ALL.into_iter().find(|c| c.key() == s)
    }
    /// Allowed point counts.
    pub fn point_range(self) -> (u32, u32) {
        match self {
            CpStyle::Symmetric => (3, 5),
            CpStyle::AttackDefend => (1, 5),
        }
    }
    /// A valid point count near `n` (symmetric maps need an odd number).
    pub fn clamp_points(self, n: u32) -> u32 {
        let (lo, hi) = self.point_range();
        let n = n.clamp(lo, hi);
        if self == CpStyle::Symmetric && n % 2 == 0 {
            n + 1
        } else {
            n
        }
    }
}

/// Round settings shared by the timed modes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Timing {
    /// Seconds BLU has to attack (A/D and payload), or the round length (symmetric CP).
    pub round: u32,
    /// Setup before the gates open (A/D and payload).
    pub setup: u32,
    /// Seconds added for each point or checkpoint BLU takes.
    pub per_point: u32,
    /// `area_time_to_cap` for capture zones.
    pub cap_time: u32,
}

// ------------------------------------------------------------------ route

/// Is a `2*half`-wide strip from `a` to `b` inside the floor plan and clear
/// of the `blocked` rectangles?
fn strip_ok(fp: &Footprint, blocked: &[(P2, P2)], a: P2, b: P2, half: f64) -> bool {
    let len = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
    let n = (len / 32.0).ceil().max(1.0) as usize;
    (0..=n).all(|i| {
        let t = i as f64 / n as f64;
        let p = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
        let (lo, hi) = ((p.0 - half, p.1 - half), (p.0 + half, p.1 + half));
        fp.contains_rect(lo, hi) && blocked.iter().all(|(bl, bh)| hi.0 <= bl.0 || lo.0 >= bh.0 || hi.1 <= bl.1 || lo.1 >= bh.1)
    })
}

/// Shortest walkable path on a 64-unit grid (8-way), then pulled tight.
fn grid_path(fp: &Footprint, blocked: &[(P2, P2)], a: P2, b: P2, half: f64) -> Option<Vec<P2>> {
    const STEP: f64 = 64.0;
    let ((x0, y0), (x1, y1)) = fp.bounds();
    let (nx, ny) = (((x1 - x0) / STEP) as usize + 1, ((y1 - y0) / STEP) as usize + 1);
    let cell = |p: P2| (((p.0 - x0) / STEP).round() as isize, ((p.1 - y0) / STEP).round() as isize);
    let pos = |c: (isize, isize)| (x0 + c.0 as f64 * STEP, y0 + c.1 as f64 * STEP);
    let ok = |c: (isize, isize)| {
        c.0 >= 0 && c.1 >= 0 && (c.0 as usize) < nx && (c.1 as usize) < ny && strip_ok(fp, blocked, pos(c), pos(c), half)
    };
    let (start, goal) = (cell(a), cell(b));
    let idx = |c: (isize, isize)| c.1 as usize * nx + c.0 as usize;
    let mut dist = vec![f64::INFINITY; nx * ny];
    let mut prev = vec![usize::MAX; nx * ny];
    let mut open = std::collections::BinaryHeap::new();
    if !ok(start) || !ok(goal) {
        return None;
    }
    dist[idx(start)] = 0.0;
    // (negated cost-so-far + heuristic, cell)
    let h = |c: (isize, isize)| (((c.0 - goal.0).pow(2) + (c.1 - goal.1).pow(2)) as f64).sqrt();
    open.push((std::cmp::Reverse((h(start) * 1000.0) as i64), start));
    let mut usable = vec![None; nx * ny];
    while let Some((_, c)) = open.pop() {
        if c == goal {
            break;
        }
        let dc = dist[idx(c)];
        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)] {
            let n = (c.0 + dx, c.1 + dy);
            if n.0 < 0 || n.1 < 0 || n.0 as usize >= nx || n.1 as usize >= ny {
                continue;
            }
            let ni = idx(n);
            let walkable = *usable[ni].get_or_insert_with(|| ok(n));
            if !walkable {
                continue;
            }
            let nd = dc + if dx != 0 && dy != 0 { std::f64::consts::SQRT_2 } else { 1.0 };
            if nd < dist[ni] {
                dist[ni] = nd;
                prev[ni] = idx(c);
                open.push((std::cmp::Reverse(((nd + h(n)) * 1000.0) as i64), n));
            }
        }
    }
    if prev[idx(goal)] == usize::MAX && start != goal {
        return None;
    }
    let mut cells = vec![idx(goal)];
    while *cells.last().unwrap() != idx(start) {
        cells.push(prev[*cells.last().unwrap()]);
    }
    cells.reverse();
    let mut pts: Vec<P2> = cells.iter().map(|&i| pos(((i % nx) as isize, (i / nx) as isize))).collect();
    pts[0] = a;
    *pts.last_mut().unwrap() = b;
    // string pulling: skip every corner that has a clear straight line past it
    let mut out = vec![pts[0]];
    let mut i = 0;
    while i < pts.len() - 1 {
        let mut j = pts.len() - 1;
        while j > i + 1 && !strip_ok(fp, blocked, pts[i], pts[j], half) {
            j -= 1;
        }
        out.push(pts[j]);
        i = j;
    }
    Some(out)
}

fn leg(fp: &Footprint, blocked: &[(P2, P2)], a: P2, b: P2, half: f64) -> Option<Vec<P2>> {
    if strip_ok(fp, blocked, a, b, half) {
        Some(vec![a, b])
    } else {
        grid_path(fp, blocked, a, b, half)
    }
}

fn snap16(p: P2) -> P2 {
    ((p.0 / 16.0).round() * 16.0, (p.1 / 16.0).round() * 16.0)
}

/// The route from just outside RED's spawn door, through the objective, to
/// just outside BLU's. Near the middle it runs straight along X, so a payload
/// track climbs the central hill by its ramps.
pub fn route(fp: &Footprint, plan: &Plan) -> Vec<P2> {
    let red = snap16(plan.red.to_world(plan.red.depth + WALL + 192.0, 0.0));
    let blu = snap16(plan.blu.to_world(plan.blu.depth + WALL + 192.0, 0.0));
    let o = plan.objective;
    // the spawn rooms themselves are in the way
    let blocked = [plan.red.keep_out(0.0), plan.blu.keep_out(0.0)].map(|(lo, hi)| ((lo.0 - 32.0, lo.1 - 32.0), (hi.0 + 32.0, hi.1 + 32.0)));
    let half = 64.0;
    let mut waypoints = vec![red];
    let approach = 640.0;
    let west = (o.0 - approach, o.1);
    let east = (o.0 + approach, o.1);
    let with_approach = red.0 < west.0 && blu.0 > east.0 && strip_ok(fp, &blocked, west, east, half);
    if with_approach {
        waypoints.extend([west, o, east]);
    } else {
        waypoints.push(o);
    }
    waypoints.push(blu);
    let mut out: Vec<P2> = vec![red];
    for w in waypoints.windows(2) {
        let part = leg(fp, &blocked, w[0], w[1], half).unwrap_or_else(|| vec![w[0], w[1]]);
        out.extend(part.into_iter().skip(1));
    }
    out.dedup();
    out
}

/// Length of a 2D polyline.
pub fn length(path: &[P2]) -> f64 {
    path.windows(2).map(|w| ((w[1].0 - w[0].0).powi(2) + (w[1].1 - w[0].1).powi(2)).sqrt()).sum()
}

/// The point `d` units along a polyline.
pub fn point_along(path: &[P2], d: f64) -> P2 {
    let mut left = d.max(0.0);
    for w in path.windows(2) {
        let l = ((w[1].0 - w[0].0).powi(2) + (w[1].1 - w[0].1).powi(2)).sqrt();
        if left <= l && l > 0.0 {
            let t = left / l;
            return (w[0].0 + (w[1].0 - w[0].0) * t, w[0].1 + (w[1].1 - w[0].1) * t);
        }
        left -= l;
    }
    *path.last().unwrap()
}

// ------------------------------------------------------------------ floor height

/// Top of a convex solid straight above/below (x, y), if it covers that spot.
fn top_at(s: &Polyhedron, x: f64, y: f64) -> Option<f64> {
    let (mut top, mut bottom) = (f64::INFINITY, f64::NEG_INFINITY);
    for f in &s.faces {
        let n = s.face_normal(f);
        let p0 = s.vertices[f.indices[0]];
        let side = n.x * (x - p0.x) + n.y * (y - p0.y);
        if n.z.abs() < 1e-6 {
            if side > 1e-3 {
                return None;
            }
        } else {
            let z = p0.z - side / n.z;
            if n.z > 0.0 {
                top = top.min(z);
            } else {
                bottom = bottom.max(z);
            }
        }
    }
    (top.is_finite() && top >= bottom - 1e-6).then_some(top)
}

/// Height of the walkable surface at (x, y): the top of any solid layout
/// piece (hills, ramps, platforms) up to `max_z`, otherwise the floor (0).
pub fn floor_at(doc: &MapDocument, x: f64, y: f64, max_z: f64) -> f64 {
    let mut z: f64 = 0.0;
    for o in &doc.objects {
        let ObjectKind::Brush(b) = &o.kind else { continue };
        if o.locked || !(b.class.is_none() || b.class.as_deref() == Some("func_detail")) {
            continue;
        }
        for s in o.world_solids() {
            if let Some(t) = top_at(&s, x, y) {
                if t <= max_z + 1e-6 {
                    z = z.max(t);
                }
            }
        }
    }
    z
}

// ------------------------------------------------------------------ shared pieces

fn control_point(name: &str, print: &str, index: u32, owner: u8) -> EntityData {
    EntityData::new("team_control_point")
        .kv("targetname", name)
        .kv("point_printname", print)
        .kv("point_group", 0)
        .kv("point_default_owner", owner)
        .kv("point_index", index)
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
        .kv("team_bodygroup_3", 1)
}

fn master(restrict: u8, switch_teams: bool) -> EntityData {
    EntityData::new("team_control_point_master")
        .kv("targetname", "cp_master")
        .kv("cpm_restrict_team_cap_win", restrict)
        .kv("switch_teams", u8::from(switch_teams))
        .kv("score_style", 0)
        .kv("play_all_rounds", 0)
        .kv("partial_cap_points_rate", 0)
        .kv("custom_position_x", -1)
        .kv("custom_position_y", -1)
        .kv("caplayout", "")
}

/// Round clock for attack/defend and payload: setup, then BLU's time; RED
/// wins when it runs out.
fn attack_timer(doc: &mut MapDocument, g: &str, at: Vec3, t: Timing) {
    doc.add(MapObject::entity(
        "Round timer",
        g,
        Transform::at(at),
        EntityData::new("team_round_timer")
            .kv("targetname", "round_timer")
            .kv("timer_length", t.round)
            .kv("max_length", (t.round * 2).max(600))
            .kv("setup_length", t.setup)
            .kv("start_paused", 0)
            .kv("reset_time", 1)
            .kv("show_in_hud", 1)
            .kv("show_time_remaining", 1)
            .kv("auto_countdown", 1)
            .kv("StartDisabled", 0)
            .output(Output::new("OnSetupFinished", "setup_gate_blu", "Open", ""))
            .output(Output::new("OnFinished", "round_win_red", "RoundWin", "")),
    ));
    doc.add(MapObject::entity(
        "RED wins on time",
        g,
        Transform::at(at + Vec3::new(64.0, 0.0, 0.0)),
        EntityData::new("game_round_win")
            .kv("targetname", "round_win_red")
            .kv("TeamNum", 2)
            .kv("force_map_reset", 1)
            // teams swap sides every round, so both get to attack
            .kv("switch_teams", 1),
    ));
}

/// A gate across BLU's spawn door that opens when setup ends.
fn setup_gate(doc: &mut MapDocument, plan: &Plan, door_height: f64, door_width: f64) {
    let s = &plan.blu;
    let half = door_width / 2.0 + 16.0;
    let (a, b) = (s.to_world(s.depth + WALL, -half), s.to_world(s.depth + WALL + 16.0, half));
    let (lo, hi) = (Vec3::new(a.0.min(b.0), a.1.min(b.1), 0.0), Vec3::new(a.0.max(b.0), a.1.max(b.1), door_height));
    doc.add(
        MapObject::box_brush("Setup gate", "BLU Spawn", lo, hi, FaceMaterials::all(mat::DEV_ORANGE)).as_brush_entity(
            "func_door",
            &[
                ("targetname", "setup_gate_blu"),
                ("movedir", "-90 0 0"),
                ("speed", "120"),
                ("lip", "8"),
                ("wait", "-1"),
                ("spawnflags", "0"),
                ("forceclosed", "1"),
                ("dmg", "0"),
            ],
            vec![],
        ),
    );
}

fn gamerules_ad(doc: &mut MapDocument, g: &str, at: Vec3, red_goal: &str, blu_goal: &str) {
    doc.add(MapObject::entity(
        "Game rules",
        g,
        Transform::at(at),
        EntityData::new("tf_gamerules").kv("targetname", "tf_gamerules"),
    ));
    doc.add(MapObject::entity(
        "Map start logic",
        g,
        Transform::at(at + Vec3::new(64.0, 0.0, 0.0)),
        EntityData::new("logic_auto")
            .kv("spawnflags", 1)
            .output(Output::new("OnMapSpawn", "tf_gamerules", "SetRedTeamGoalString", red_goal))
            .output(Output::new("OnMapSpawn", "tf_gamerules", "SetBlueTeamGoalString", blu_goal))
            .output(Output::new("OnMapSpawn", "tf_gamerules", "SetRedTeamRespawnWaveTime", "8"))
            .output(Output::new("OnMapSpawn", "tf_gamerules", "SetBlueTeamRespawnWaveTime", "4")),
    ));
}

/// Where the logic entities sit: in a corner of the objective area, out of the way.
fn logic_spot(plan: &Plan, z: f64) -> Vec3 {
    let dy = (plan.objective_room - 48.0).min(256.0);
    Vec3::new(plan.objective.0 - 96.0, plan.objective.1 + dy, z + 32.0)
}

// ------------------------------------------------------------------ control points

/// Minimum gap between neighbouring points along the route.
const POINT_SPACING: f64 = 448.0;

/// The span of the route the points spread over, as fractions of its length.
fn spread(style: CpStyle) -> (f64, f64) {
    match style {
        CpStyle::Symmetric => (0.1, 0.9),
        CpStyle::AttackDefend => (0.12, 0.78),
    }
}

/// How many points fit on this map (at least the style's minimum).
pub fn max_points(fp: &Footprint, plan: &Plan, style: CpStyle) -> u32 {
    let len = length(&route(fp, plan));
    let (a, b) = spread(style);
    let (lo, hi) = style.point_range();
    let mut fit = ((len * (b - a) / POINT_SPACING).floor() as u32 + 1).clamp(lo, hi);
    if style == CpStyle::Symmetric && fit % 2 == 0 {
        fit -= 1; // symmetric maps need a middle point
    }
    fit.max(lo)
}

/// Where the points go along the route (RED's end first). Asking for more
/// than fit gives as many as fit.
pub fn cp_positions(fp: &Footprint, plan: &Plan, style: CpStyle, n: u32) -> Vec<P2> {
    let path = route(fp, plan);
    let len = length(&path);
    let n = style.clamp_points(n).min(max_points(fp, plan, style)) as usize;
    let (a, b) = spread(style);
    let fracs: Vec<f64> = match style {
        // ends near the spawns, evenly spaced, middle exactly in the middle
        CpStyle::Symmetric => (0..n).map(|i| a + (b - a) * i as f64 / (n - 1) as f64).collect(),
        // BLU's first point a third of the way in, RED's last near its base
        CpStyle::AttackDefend if n == 1 => vec![0.3],
        CpStyle::AttackDefend => (0..n).map(|i| a + (b - a) * i as f64 / (n - 1) as f64).collect(),
    };
    let blocked = [plan.red.keep_out(64.0), plan.blu.keep_out(64.0)];
    let o = plan.objective;
    // the point that ends up nearest the middle goes right on it (the hill)
    let dist_mid = |f: f64| {
        let p = point_along(&path, f * len);
        ((p.0 - o.0).powi(2) + (p.1 - o.1).powi(2)).sqrt()
    };
    let on_mid = (0..fracs.len()).min_by(|a, b| dist_mid(fracs[*a]).total_cmp(&dist_mid(fracs[*b]))).filter(|i| dist_mid(fracs[*i]) < 384.0);
    fracs
        .iter()
        .enumerate()
        .map(|(i, f)| {
            if Some(i) == on_mid {
                return o;
            }
            // nudge along the route until the capture zone fits
            let want = f * len;
            [0.0, 64.0, -64.0, 128.0, -128.0, 256.0, -256.0, 384.0, -384.0]
                .iter()
                .map(|d| snap16(point_along(&path, want + d)))
                .find(|p| strip_ok(fp, &blocked, *p, *p, 160.0))
                .unwrap_or_else(|| snap16(point_along(&path, want)))
        })
        .collect()
}

/// Square zones around the given points (for keeping layout pieces off them).
pub fn zones(points: &[P2], half: f64) -> Vec<(P2, P2)> {
    points.iter().map(|p| ((p.0 - half, p.1 - half), (p.0 + half, p.1 + half))).collect()
}

/// Builds the control points. `points` come from [`cp_positions`] and are
/// ordered from RED's base to BLU's.
pub fn build_cp(doc: &mut MapDocument, plan: &Plan, style: CpStyle, points: &[P2], t: Timing, door: (f64, f64)) {
    let g = "Objective";
    let n = points.len();
    let names: Vec<String> = (0..n).map(|i| format!("cp_{}", i + 1)).collect();
    for (i, p) in points.iter().enumerate() {
        let z = floor_at(doc, p.0, p.1, 160.0).round();
        let at = Vec3::new(p.0, p.1, z);
        let (owner, print) = match style {
            CpStyle::Symmetric => {
                let mid = n / 2;
                let owner = match i.cmp(&mid) {
                    std::cmp::Ordering::Less => 2,
                    std::cmp::Ordering::Equal => 0,
                    std::cmp::Ordering::Greater => 3,
                };
                let print = if i == mid {
                    "Middle".to_string()
                } else {
                    let (team, k) = if i < mid { ("RED", i) } else { ("BLU", n - 1 - i) };
                    match (k, mid) {
                        (0, _) => format!("{team} base"),
                        (1, 2) => format!("{team} second"),
                        _ => format!("{team} point {}", k + 1),
                    }
                };
                (owner, print)
            }
            // BLU attacks from the east: their first target is the last in this list
            CpStyle::AttackDefend => (2, ad_letter(n - 1 - i).to_string()),
        };
        let mut e = control_point(&names[i], &print, i as u32, owner);
        match style {
            CpStyle::Symmetric => {
                // RED pushes east (to higher indexes), BLU west; you need the
                // neighbouring point on your side first.
                if i > 0 {
                    set_kv(&mut e.keyvalues, "team_previouspoint_2_0", &names[i - 1]);
                }
                if i + 1 < n {
                    set_kv(&mut e.keyvalues, "team_previouspoint_3_0", &names[i + 1]);
                }
                if i == 0 || i + 1 == n {
                    set_kv(&mut e.keyvalues, "point_warn_on_cap", 1);
                }
            }
            CpStyle::AttackDefend => {
                if i + 1 < n {
                    set_kv(&mut e.keyvalues, "team_previouspoint_3_0", &names[i + 1]);
                }
                if i == 0 {
                    set_kv(&mut e.keyvalues, "point_warn_on_cap", 1);
                }
                if t.per_point > 0 && i > 0 {
                    e.outputs.push(Output::new("OnCapTeam2", "round_timer", "AddTime", &t.per_point.to_string()));
                }
            }
        }
        let prop_name = format!("prop_{}", names[i]);
        e.outputs.push(Output::new("OnCapTeam1", &prop_name, "Skin", "1"));
        e.outputs.push(Output::new("OnCapTeam2", &prop_name, "Skin", "2"));
        e.outputs.push(Output::new("OnCapReset", &prop_name, "Skin", "0"));
        let mut base = MapObject::prop(&format!("Point {} base", print), g, Transform::at(at), model::CAP_POINT_BASE);
        if let ObjectKind::Prop(pd) = &mut base.kind {
            pd.targetname = Some(prop_name);
            pd.skin = owner.saturating_sub(1) as u32;
        }
        doc.add(base);
        doc.add(MapObject::entity(&format!("Point {print}"), g, Transform::at(at), e));

        let (red_can, blu_can) = match style {
            CpStyle::Symmetric => ("1", "1"),
            CpStyle::AttackDefend => ("0", "1"),
        };
        doc.add(
            MapObject::brush(
                &format!("Capture zone {print}"),
                g,
                Transform::at(at),
                Shape::Block {
                    size: Vec3::new(320.0, 320.0, 256.0),
                },
                FaceMaterials::all(mat::TRIGGER),
            )
            .as_brush_entity(
                "trigger_capture_area",
                &[
                    ("targetname", &format!("capture_area_{}", i + 1)),
                    ("area_cap_point", &names[i]),
                    ("area_time_to_cap", &t.cap_time.to_string()),
                    ("team_cancap_2", red_can),
                    ("team_cancap_3", blu_can),
                    ("team_startcap_2", "1"),
                    ("team_startcap_3", "1"),
                    ("team_numcap_2", "1"),
                    ("team_numcap_3", "1"),
                    ("team_spawn_2", "0"),
                    ("team_spawn_3", "0"),
                ],
                vec![],
            ),
        );
    }

    let lz = floor_at(doc, plan.objective.0, plan.objective.1, 160.0);
    let at = logic_spot(plan, lz);
    match style {
        CpStyle::Symmetric => {
            doc.add(MapObject::entity("Control point master", g, Transform::at(at), master(0, false)));
            doc.add(MapObject::entity(
                "Round timer",
                g,
                Transform::at(at + Vec3::new(64.0, 0.0, 0.0)),
                EntityData::new("team_round_timer")
                    .kv("targetname", "round_timer")
                    .kv("timer_length", t.round)
                    .kv("max_length", 0)
                    .kv("setup_length", 0)
                    .kv("start_paused", 0)
                    .kv("reset_time", 1)
                    .kv("show_in_hud", 1)
                    .kv("show_time_remaining", 1)
                    .kv("auto_countdown", 1)
                    .kv("StartDisabled", 0)
                    // nobody finished the job: stalemate
                    .output(Output::new("OnFinished", "cp_master", "SetWinner", "0")),
            ));
            let goal = format!("Capture all {n} control points to win!");
            gamerules_ad(doc, g, at + Vec3::new(128.0, 0.0, 0.0), &goal, &goal);
        }
        CpStyle::AttackDefend => {
            // RED can't "win" by owning everything; it wins when time runs out.
            doc.add(MapObject::entity("Control point master", g, Transform::at(at), master(2, true)));
            attack_timer(doc, g, at + Vec3::new(64.0, 0.0, 0.0), t);
            setup_gate(doc, plan, door.1, door.0);
            gamerules_ad(
                doc,
                g,
                at + Vec3::new(192.0, 0.0, 0.0),
                "Defend the control points until time runs out!",
                "Capture every control point before time runs out!",
            );
        }
    }
}

fn ad_letter(i: usize) -> &'static str {
    ["A", "B", "C", "D", "E"].get(i).copied().unwrap_or("Last")
}

// ------------------------------------------------------------------ payload

pub const TRACK_PREFIX: &str = "pl_track_";
/// Outliner group of the cart's pieces. They're locked so they stay together
/// (the game moves the cart to the start of the track each round).
pub const CART_GROUP: &str = "Payload cart";
pub const CART_MODEL: &str = "models/props_trainyard/bomb_cart.mdl";
/// Height of the track nodes above the floor.
const TRACK_HEIGHT: f64 = 8.0;

/// Track node positions (BLU's end first) and, for each checkpoint, the
/// index of its node. The track follows the floor, including ramps and hills.
pub fn track_nodes(doc: &MapDocument, fp: &Footprint, plan: &Plan, checkpoints: u32) -> (Vec<Vec3>, Vec<usize>) {
    let mut path = route(fp, plan);
    path.reverse(); // BLU pushes toward RED
    // stop a little short of RED's door so the cart doesn't block it
    let len = length(&path) - 128.0;
    let n = checkpoints.clamp(1, 8) as usize;
    let cp_dist: Vec<f64> = (1..=n).map(|k| len * k as f64 / n as f64).collect();
    // sample every 32 units, plus the corners and checkpoints exactly
    let mut stops: Vec<(f64, bool)> = Vec::new();
    let mut d = 0.0;
    while d < len {
        stops.push((d, false));
        d += 32.0;
    }
    let mut acc = 0.0;
    for w in path.windows(2) {
        acc += ((w[1].0 - w[0].0).powi(2) + (w[1].1 - w[0].1).powi(2)).sqrt();
        if acc < len {
            stops.push((acc, true));
        }
    }
    for &c in &cp_dist {
        stops.push((c, true));
    }
    stops.push((0.0, true));
    stops.sort_by(|a, b| a.0.total_cmp(&b.0));
    stops.dedup_by(|b, a| {
        if (a.0 - b.0).abs() < 1e-6 {
            a.1 |= b.1;
            true
        } else {
            false
        }
    });
    let pts: Vec<Vec3> = stops
        .iter()
        .map(|(d, _)| {
            let p = point_along(&path, *d);
            let p = (p.0.round(), p.1.round());
            Vec3::new(p.0, p.1, (floor_at(doc, p.0, p.1, 160.0) + TRACK_HEIGHT).round())
        })
        .collect();
    let keep: Vec<bool> = stops.iter().map(|s| s.1).collect();
    // drop samples that lie on a straight line between kept neighbours
    let mut kept = vec![false; pts.len()];
    let simplify = |lo: usize, hi: usize, kept: &mut Vec<bool>| {
        let mut stack = vec![(lo, hi)];
        while let Some((a, b)) = stack.pop() {
            kept[a] = true;
            kept[b] = true;
            if b <= a + 1 {
                continue;
            }
            let (pa, pb) = (pts[a], pts[b]);
            let ab = pb - pa;
            let l2 = ab.dot(ab).max(1e-9);
            let (mut worst, mut wi) = (0.0, a);
            for (i, p) in pts.iter().enumerate().take(b).skip(a + 1) {
                let t = ((*p - pa).dot(ab) / l2).clamp(0.0, 1.0);
                let dist = (*p - (pa + ab * t)).length();
                if dist > worst {
                    worst = dist;
                    wi = i;
                }
            }
            if worst > 2.0 {
                stack.push((a, wi));
                stack.push((wi, b));
            }
        }
    };
    let forced: Vec<usize> = (0..pts.len()).filter(|&i| keep[i] || i + 1 == pts.len()).collect();
    for w in forced.windows(2) {
        simplify(w[0], w[1], &mut kept);
    }
    let mut nodes = Vec::new();
    let mut checkpoint_nodes = Vec::new();
    for (i, p) in pts.iter().enumerate() {
        if !kept[i] {
            continue;
        }
        if cp_dist.iter().any(|c| (stops[i].0 - c).abs() < 1e-6) {
            checkpoint_nodes.push(nodes.len());
        }
        nodes.push(*p);
    }
    (nodes, checkpoint_nodes)
}

/// The track as a 2D route, for keeping layout pieces off it.
pub fn track_corridor(fp: &Footprint, plan: &Plan) -> Vec<(P2, P2)> {
    let path = route(fp, plan);
    let mut out = Vec::new();
    let mut d = 0.0;
    let len = length(&path);
    while d <= len {
        let p = point_along(&path, d);
        out.push(((p.0 - 112.0, p.1 - 112.0), (p.0 + 112.0, p.1 + 112.0)));
        d += 96.0;
    }
    out
}

pub fn track_name(i: usize) -> String {
    format!("{TRACK_PREFIX}{:02}", i + 1)
}

/// Builds the payload track, cart, checkpoints and round logic.
pub fn build_payload(doc: &mut MapDocument, fp: &Footprint, plan: &Plan, checkpoints: u32, t: Timing, door: (f64, f64)) {
    let g = "Objective";
    let tg = "Payload track";
    let (nodes, cps) = track_nodes(doc, fp, plan, checkpoints);
    let n_cp = cps.len();
    let cp_name = |k: usize| format!("pl_cp_{}", k + 1);

    for (i, p) in nodes.iter().enumerate() {
        let mut e = EntityData::new("path_track").kv("targetname", track_name(i)).kv("orientationtype", 1);
        if i + 1 < nodes.len() {
            set_kv(&mut e.keyvalues, "target", track_name(i + 1));
        }
        if let Some(k) = cps.iter().position(|&c| c == i) {
            let last = k + 1 == n_cp;
            e.outputs.push(Output::new("OnPass", "pl_cart_area", "CaptureCurrentCP", "").once());
            e.outputs.push(Output::new("OnPass", &cp_name(k), "SetOwner", "3").after(0.1).once());
            if last {
                e.outputs.push(Output::new("OnPass", "pl_cart", "Stop", ""));
                e.outputs.push(Output::new("OnPass", "pl_cart_area", "Disable", "").after(0.2));
                e.outputs.push(Output::new("OnPass", "pl_explosion", "Start", "").after(0.5));
                e.outputs.push(Output::new("OnPass", "pl_shake", "StartShake", "").after(0.5));
                e.outputs.push(Output::new("OnPass", "pl_cart_model", "Kill", "").after(0.6));
            } else {
                e.outputs.push(Output::new("OnPass", "pl_cart_area", "SetControlPoint", &cp_name(k + 1)).after(0.2).once());
                if t.per_point > 0 {
                    e.outputs.push(Output::new("OnPass", "round_timer", "AddTeamTime", &format!("3 {}", t.per_point)).once());
                }
            }
        }
        let name = if i == 0 {
            "Track start".to_string()
        } else if i + 1 == nodes.len() {
            "Track end".to_string()
        } else {
            format!("Track {:02}", i + 1)
        };
        doc.add(MapObject::entity(&name, tg, Transform::at(*p), e));
    }

    // checkpoints (RED owns them until the cart passes)
    for (k, &ni) in cps.iter().enumerate() {
        let last = k + 1 == n_cp;
        let print = if last { "Final checkpoint".to_string() } else { format!("Checkpoint {}", k + 1) };
        let mut e = control_point(&cp_name(k), &print, k as u32, 2);
        set_kv(&mut e.keyvalues, "spawnflags", 6); // hidden hologram, no shadow
        set_kv(&mut e.keyvalues, "point_warn_on_cap", if last { 1 } else { 0 });
        if k > 0 {
            set_kv(&mut e.keyvalues, "team_previouspoint_3_0", cp_name(k - 1));
        }
        doc.add(MapObject::entity(&print, g, Transform::at(nodes[ni] + Vec3::new(0.0, 0.0, 24.0)), e));
    }

    // the cart: an invisible train that follows the track, with the bomb
    // model, the push zone and a dispenser riding on it
    let start = nodes[0];
    let cg = CART_GROUP;
    let train_kvs: Vec<(String, String)> = vec![
        ("targetname", "pl_cart".to_string()),
        ("target", track_name(0)),
        ("startspeed", "90".into()),
        ("speed", "0".into()),
        ("velocitytype", "1".into()),
        ("orientationtype", "1".into()),
        ("wheels", "20".into()),
        ("height", "4".into()),
        ("bank", "0".into()),
        ("dmg", "99999".into()),
        ("ManualSpeedChanges", "1".into()),
        ("ManualAccelSpeed", "70".into()),
        ("ManualDecelSpeed", "150".into()),
        ("MoveSound", "Cart.Roll".into()),
        ("StartSound", "Cart.RollStart".into()),
        ("StopSound", "Cart.RollStop".into()),
        ("volume", "10".into()),
        // no user control, unblockable by players
        ("spawnflags", "514".into()),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v))
    .collect();
    let mut train = MapObject::brush(
        "Cart (train)",
        cg,
        Transform::at(start),
        Shape::Block {
            size: Vec3::new(64.0, 64.0, 72.0),
        },
        FaceMaterials::all(mat::CLIP),
    );
    if let ObjectKind::Brush(b) = &mut train.kind {
        b.class = Some("func_tracktrain".into());
        b.keyvalues = train_kvs;
    }
    doc.add(train.locked());

    doc.add(MapObject::entity_locked(
        "Cart model",
        cg,
        Transform {
            origin: start,
            angles: crate::geom::Angles::new(0.0, 180.0, 0.0),
            scale: 1.0,
        },
        EntityData::new("prop_dynamic")
            .kv("targetname", "pl_cart_model")
            .kv("model", CART_MODEL)
            .kv("parentname", "pl_cart")
            .kv("solid", 0)
            .kv("disableshadows", 1)
            .kv("fadescale", 0)
            .kv("DisableBoneFollowers", 1),
    ));

    doc.add(
        MapObject::brush(
            "Cart push zone",
            cg,
            Transform::at(start),
            Shape::Block {
                size: Vec3::new(224.0, 224.0, 160.0),
            },
            FaceMaterials::all(mat::TRIGGER),
        )
        .as_brush_entity(
            "trigger_capture_area",
            &[
                ("targetname", "pl_cart_area"),
                ("parentname", "pl_cart"),
                ("area_cap_point", &cp_name(0)),
                ("team_cancap_2", "0"),
                ("team_cancap_3", "1"),
                ("team_startcap_2", "1"),
                ("team_startcap_3", "1"),
                ("team_numcap_2", "1"),
                ("team_numcap_3", "1"),
                ("team_spawn_2", "0"),
                ("team_spawn_3", "0"),
                // checkpoints are taken by the track, never by standing still
                ("area_time_to_cap", "99999"),
                ("StartDisabled", "0"),
            ],
            vec![Output::new("OnNumCappersChanged", "pl_watcher", "SetNumTrainCappers", "")],
        )
        .locked(),
    );
    doc.add(
        MapObject::brush(
            "Cart healing zone",
            cg,
            Transform::at(start),
            Shape::Block {
                size: Vec3::new(192.0, 192.0, 128.0),
            },
            FaceMaterials::all(mat::TRIGGER),
        )
        .as_brush_entity(
            "dispenser_touch_trigger",
            &[("targetname", "pl_cart_heal_zone"), ("parentname", "pl_cart"), ("spawnflags", "1")],
            vec![],
        )
        .locked(),
    );
    doc.add(MapObject::entity_locked(
        "Cart dispenser",
        cg,
        Transform::at(start + Vec3::new(0.0, 0.0, 32.0)),
        EntityData::new("mapobj_cart_dispenser")
            .kv("targetname", "pl_cart_dispenser")
            .kv("parentname", "pl_cart")
            .kv("TeamNum", 3)
            .kv("touch_trigger", "pl_cart_heal_zone")
            .kv("spawnflags", 12),
    ));

    let mut watcher = EntityData::new("team_train_watcher")
        .kv("targetname", "pl_watcher")
        .kv("TeamNum", 3)
        .kv("StartDisabled", 0)
        .kv("train", "pl_cart")
        .kv("start_node", track_name(0))
        .kv("goal_node", track_name(nodes.len() - 1))
        .kv("handle_train_movement", 1)
        .kv("train_can_recede", 1)
        .kv("train_recede_time", 30)
        .kv("speed_forward_modifier", 1)
        .kv("hud_min_speed_level_1", 30)
        .kv("hud_min_speed_level_2", 60)
        .kv("hud_min_speed_level_3", 80);
    for (k, &ni) in cps.iter().enumerate() {
        set_kv(&mut watcher.keyvalues, &format!("linked_pathtrack_{}", k + 1), track_name(ni));
        set_kv(&mut watcher.keyvalues, &format!("linked_cp_{}", k + 1), cp_name(k));
    }
    let lz = floor_at(doc, plan.objective.0, plan.objective.1, 160.0);
    let at = logic_spot(plan, lz);
    doc.add(MapObject::entity("Payload watcher", g, Transform::at(at + Vec3::new(-64.0, 0.0, 0.0)), watcher));

    // the bang at the end
    let end = *nodes.last().unwrap();
    doc.add(MapObject::entity(
        "Explosion effect",
        g,
        Transform::at(end + Vec3::new(0.0, 0.0, 32.0)),
        EntityData::new("info_particle_system")
            .kv("targetname", "pl_explosion")
            .kv("effect_name", "cinefx_goldrush")
            .kv("start_active", 0),
    ));
    doc.add(MapObject::entity(
        "Explosion shake",
        g,
        Transform::at(end + Vec3::new(0.0, 0.0, 64.0)),
        EntityData::new("env_shake")
            .kv("targetname", "pl_shake")
            .kv("amplitude", 16)
            .kv("radius", 2000)
            .kv("duration", 2)
            .kv("frequency", 150)
            .kv("spawnflags", 1),
    ));

    doc.add(MapObject::entity("Control point master", g, Transform::at(at), master(2, true)));
    attack_timer(doc, g, at + Vec3::new(64.0, 0.0, 0.0), t);
    setup_gate(doc, plan, door.1, door.0);
    gamerules_ad(
        doc,
        g,
        at + Vec3::new(192.0, 0.0, 0.0),
        "Stop BLU from pushing the cart into your base!",
        "Push the cart past every checkpoint into RED's base!",
    );
}

// ------------------------------------------------------------------ track editing

/// Path_track nodes in track order, following `target` from the watcher's
/// start node (or from a node nothing points at).
pub fn track_order(doc: &MapDocument) -> Vec<ObjectId> {
    let nodes: Vec<&MapObject> = doc.objects.iter().filter(|o| o.classname() == "path_track").collect();
    let name = |o: &MapObject| match &o.kind {
        ObjectKind::Entity(e) => e.get("targetname").map(str::to_string),
        _ => None,
    };
    let target = |o: &MapObject| match &o.kind {
        ObjectKind::Entity(e) => e.get("target").map(str::to_string),
        _ => None,
    };
    let start_name = doc
        .objects
        .iter()
        .find_map(|o| match &o.kind {
            ObjectKind::Entity(e) if e.classname == "team_train_watcher" => e.get("start_node").map(str::to_string),
            _ => None,
        })
        .or_else(|| {
            nodes
                .iter()
                .find(|n| {
                    let nm = name(n);
                    !nodes.iter().any(|m| target(m).is_some() && target(m) == nm)
                })
                .and_then(|n| name(n))
        });
    let mut out = Vec::new();
    let mut cur = start_name;
    while let Some(nm) = cur {
        let Some(n) = nodes.iter().find(|o| name(o).as_deref() == Some(nm.as_str())) else { break };
        if out.contains(&n.id) {
            break; // loop
        }
        out.push(n.id);
        cur = target(n);
    }
    out
}

fn unused_track_name(doc: &MapDocument) -> String {
    let used: Vec<String> = doc
        .objects
        .iter()
        .filter_map(|o| match &o.kind {
            ObjectKind::Entity(e) if e.classname == "path_track" => e.get("targetname").map(str::to_string),
            _ => None,
        })
        .collect();
    (1..).map(|i| format!("{TRACK_PREFIX}{i:02}")).find(|n| !used.contains(n)).unwrap()
}

/// Adds a node halfway between `id` and the next node (or a bit past the end),
/// and links it in. Returns the new node.
pub fn insert_node_after(doc: &mut MapDocument, id: ObjectId) -> Option<ObjectId> {
    let node = doc.get(id)?.clone();
    let ObjectKind::Entity(e) = &node.kind else { return None };
    if e.classname != "path_track" {
        return None;
    }
    let next_name = e.get("target").map(str::to_string);
    let next = next_name.as_ref().and_then(|n| {
        doc.objects
            .iter()
            .find(|o| matches!(&o.kind, ObjectKind::Entity(x) if x.classname == "path_track" && x.get("targetname") == Some(n.as_str())))
    });
    let at = match next {
        Some(nx) => (node.transform.origin + nx.transform.origin) * 0.5,
        None => {
            // continue in the direction the track was going
            let prev = doc.objects.iter().find(|o| {
                matches!(&o.kind, ObjectKind::Entity(x) if x.classname == "path_track" && x.get("target") == e.get("targetname"))
            });
            let dir = prev.map(|p| (node.transform.origin - p.transform.origin).normalized()).unwrap_or(Vec3::new(1.0, 0.0, 0.0));
            node.transform.origin + Vec3::new(dir.x, dir.y, 0.0) * 128.0
        }
    };
    let new_name = unused_track_name(doc);
    let mut data = EntityData::new("path_track").kv("targetname", &new_name).kv("orientationtype", 1);
    if let Some(n) = &next_name {
        set_kv(&mut data.keyvalues, "target", n);
    }
    let goal_was = next_name.is_none();
    let mut obj = MapObject::entity("Track node", &node.group, Transform::at(at.snapped(1.0)), data);
    obj.name = format!("Track {}", new_name.trim_start_matches(TRACK_PREFIX));
    let new_id = doc.add(obj);
    if let Some(ObjectKind::Entity(e)) = doc.get_mut(id).map(|o| &mut o.kind) {
        set_kv(&mut e.keyvalues, "target", &new_name);
    }
    // extending the end: the watcher's goal moves too
    if goal_was {
        let old = e.get("targetname").map(str::to_string);
        for o in doc.objects.iter_mut() {
            if let ObjectKind::Entity(w) = &mut o.kind {
                if w.classname == "team_train_watcher" && w.get("goal_node").map(str::to_string) == old {
                    set_kv(&mut w.keyvalues, "goal_node", &new_name);
                }
            }
        }
    }
    Some(new_id)
}

/// Why a node can't be removed, if it can't.
pub fn node_removal_blocker(doc: &MapDocument, id: ObjectId) -> Option<&'static str> {
    let o = doc.get(id)?;
    let ObjectKind::Entity(e) = &o.kind else { return None };
    let name = e.get("targetname")?;
    for w in doc.objects.iter() {
        if let ObjectKind::Entity(x) = &w.kind {
            if x.classname == "team_train_watcher" {
                if x.get("start_node") == Some(name) {
                    return Some("This is where the cart starts.");
                }
                if x.get("goal_node") == Some(name) {
                    return Some("This is the end of the track.");
                }
                if x.keyvalues.iter().any(|(k, v)| k.starts_with("linked_pathtrack_") && v == name) {
                    return Some("This node is a checkpoint.");
                }
            }
        }
    }
    None
}

/// Removes a node and joins its neighbours. Returns false if it can't be removed.
pub fn remove_node(doc: &mut MapDocument, id: ObjectId) -> bool {
    if node_removal_blocker(doc, id).is_some() {
        return false;
    }
    let Some(o) = doc.get(id) else { return false };
    let ObjectKind::Entity(e) = &o.kind else { return false };
    let (name, next) = (e.get("targetname").map(str::to_string), e.get("target").map(str::to_string));
    for other in doc.objects.iter_mut() {
        if let ObjectKind::Entity(x) = &mut other.kind {
            if x.classname == "path_track" && x.get("target").map(str::to_string) == name {
                match &next {
                    Some(n) => set_kv(&mut x.keyvalues, "target", n),
                    None => x.keyvalues.retain(|(k, _)| k != "target"),
                }
            }
        }
    }
    doc.remove(id);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::footprint::{MapShape, ShapeSpec};
    use crate::wizard::{generate, Layout, MapSize, WizardConfig};

    fn cfg(mode: GameMode, style: CpStyle, points: u32) -> WizardConfig {
        WizardConfig {
            mode,
            cp_style: style,
            cp_points: points,
            pl_checkpoints: points,
            ..Default::default()
        }
    }

    fn kv<'a>(o: &'a MapObject, k: &str) -> Option<&'a str> {
        match &o.kind {
            ObjectKind::Entity(e) => e.get(k),
            ObjectKind::Brush(b) => get_kv(&b.keyvalues, k),
            _ => None,
        }
    }

    #[test]
    fn symmetric_points_chain_from_red_to_blu() {
        for n in [3, 5] {
            let doc = generate(&cfg(GameMode::Cp, CpStyle::Symmetric, n));
            let mut pts: Vec<&MapObject> = doc.objects.iter().filter(|o| o.classname() == "team_control_point").collect();
            pts.sort_by_key(|p| kv(p, "point_index").unwrap().parse::<u32>().unwrap());
            assert_eq!(pts.len(), n as usize);
            let owners: Vec<&str> = pts.iter().map(|p| kv(p, "point_default_owner").unwrap()).collect();
            let mid = n as usize / 2;
            assert_eq!(owners[mid], "0");
            assert!(owners[..mid].iter().all(|o| *o == "2") && owners[mid + 1..].iter().all(|o| *o == "3"));
            // RED's points are on the west, nearer RED's spawn
            assert!(pts.windows(2).all(|w| w[0].transform.origin.x <= w[1].transform.origin.x + 1.0));
            assert_eq!(kv(pts[1], "team_previouspoint_2_0"), Some("cp_1"));
            assert_eq!(kv(pts[1], "team_previouspoint_3_0"), Some("cp_3"));
            assert!(crate::validate::validate(&doc).iter().all(|i| i.severity != crate::validate::Severity::Error));
        }
    }

    #[test]
    fn points_never_crowd_each_other() {
        for (style, n) in [(CpStyle::Symmetric, 3), (CpStyle::Symmetric, 5), (CpStyle::AttackDefend, 1), (CpStyle::AttackDefend, 3), (CpStyle::AttackDefend, 5)] {
            for size in MapSize::ALL {
                let mut c = cfg(GameMode::Cp, style, n);
                c.size = size;
                let (fp, plan) = c.layout_plan().unwrap();
                let pts = cp_positions(&fp, &plan, style, n);
                for (i, a) in pts.iter().enumerate() {
                    for b in &pts[i + 1..] {
                        let d = ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt();
                        assert!(d >= 320.0, "{style:?} x{n} {size:?}: points {d} apart");
                    }
                }
            }
        }
    }

    #[test]
    fn attack_defend_is_red_owned_and_ordered_for_blu() {
        let doc = generate(&cfg(GameMode::Cp, CpStyle::AttackDefend, 3));
        let pts: Vec<&MapObject> = doc.objects.iter().filter(|o| o.classname() == "team_control_point").collect();
        assert!(pts.iter().all(|p| kv(p, "point_default_owner") == Some("2")));
        let areas: Vec<&MapObject> = doc.objects.iter().filter(|o| o.classname() == "trigger_capture_area").collect();
        assert!(areas.iter().all(|a| kv(a, "team_cancap_2") == Some("0")));
        assert!(doc.objects.iter().any(|o| o.classname() == "func_door" && kv(o, "targetname") == Some("setup_gate_blu")));
        assert!(doc.objects.iter().any(|o| o.classname() == "game_round_win"));
        let names: Vec<&str> = pts.iter().filter_map(|p| kv(p, "point_printname")).collect();
        assert!(names.contains(&"A") && names.contains(&"C"));
        assert!(crate::validate::validate(&doc).iter().all(|i| i.severity != crate::validate::Severity::Error));
    }

    #[test]
    fn payload_track_is_connected_and_rides_the_floor() {
        for layout in Layout::ALL {
            let mut c = cfg(GameMode::Payload, CpStyle::Symmetric, 3);
            c.layout = layout;
            let doc = generate(&c);
            let order = track_order(&doc);
            let nodes: Vec<&MapObject> = order.iter().map(|id| doc.get(*id).unwrap()).collect();
            assert!(nodes.len() >= 2);
            assert_eq!(nodes.len(), doc.objects.iter().filter(|o| o.classname() == "path_track").count());
            // starts by BLU (east), ends by RED (west)
            assert!(nodes[0].transform.origin.x > nodes.last().unwrap().transform.origin.x);
            for w in nodes.windows(2) {
                let (a, b) = (w[0].transform.origin, w[1].transform.origin);
                let run = ((b.x - a.x).powi(2) + (b.y - a.y).powi(2)).sqrt();
                assert!((b.z - a.z).abs() <= run * 0.3 + 1.0, "{layout:?}: track too steep between {a:?} and {b:?}");
            }
            for n in &nodes {
                assert!(doc.settings.is_inside(n.transform.origin));
            }
            let issues = crate::validate::validate(&doc);
            assert!(issues.iter().all(|i| i.severity != crate::validate::Severity::Error), "{layout:?}: {issues:?}");
        }
    }

    #[test]
    fn every_shape_gets_a_working_route() {
        for shape in MapShape::PRESETS {
            for size in [MapSize::Small, MapSize::Medium, MapSize::Large] {
                for mode in [GameMode::Cp, GameMode::Payload] {
                    let c = WizardConfig {
                        mode,
                        size,
                        shape: ShapeSpec {
                            shape,
                            ..Default::default()
                        },
                        cp_style: CpStyle::Symmetric,
                        cp_points: 5,
                        ..Default::default()
                    };
                    let Ok(doc) = crate::wizard::try_generate(&c) else { continue };
                    let issues = crate::validate::validate(&doc);
                    let errs: Vec<_> = issues.iter().filter(|i| i.severity == crate::validate::Severity::Error).collect();
                    assert!(errs.is_empty(), "{shape:?} {size:?} {mode:?}: {errs:?}");
                    if mode == GameMode::Payload {
                        // every node on the floor plan
                        for o in doc.objects.iter().filter(|o| o.classname() == "path_track") {
                            let p = o.transform.origin;
                            assert!(doc.settings.plan_outline().contains((p.x, p.y)), "{shape:?} {size:?}: node off the map");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn track_nodes_can_be_added_and_removed() {
        let mut doc = generate(&cfg(GameMode::Payload, CpStyle::Symmetric, 2));
        let order = track_order(&doc);
        let n = order.len();
        let added = insert_node_after(&mut doc, order[0]).unwrap();
        let order2 = track_order(&doc);
        assert_eq!(order2.len(), n + 1);
        assert_eq!(order2[1], added);
        assert!(remove_node(&mut doc, added));
        assert_eq!(track_order(&doc).len(), n);
        // the start, end and checkpoints stay
        assert!(!remove_node(&mut doc, order[0]));
        assert!(!remove_node(&mut doc, *order.last().unwrap()));
        // extending the end moves the goal
        let end = *order.last().unwrap();
        let new_end = insert_node_after(&mut doc, end).unwrap();
        let goal = doc.objects.iter().find(|o| o.classname() == "team_train_watcher").and_then(|w| kv(w, "goal_node").map(str::to_string));
        assert_eq!(goal.as_deref(), kv(doc.get(new_end).unwrap(), "targetname"));
    }

    #[test]
    fn floor_height_follows_the_hill() {
        let doc = generate(&WizardConfig {
            mode: GameMode::Payload,
            layout: Layout::CentralHill,
            ..Default::default()
        });
        let o = doc.objects.iter().find(|o| o.name == "Hill platform").unwrap().transform.origin;
        assert_eq!(floor_at(&doc, o.x, o.y, 160.0), 48.0);
        assert_eq!(floor_at(&doc, o.x + 3000.0, o.y, 160.0), 0.0);
    }
}
