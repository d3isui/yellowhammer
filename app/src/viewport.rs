//! 3D viewport: fly camera, picking, drag-to-move/resize, dropping explorer
//! items onto the map, keyboard shortcuts and overlay drawing.
//!
//! Controls
//! * Hold right mouse + WASD to fly (Space/Ctrl up/down, Shift faster)
//! * Middle mouse drag to pan, wheel to zoom
//! * Left click to select, left drag to move along the floor (the whole
//!   selection moves); Shift+click adds/removes; drag from empty floor or the
//!   locked hull to box-select (Shift adds); Ctrl+A selects everything movable
//! * Shift + drag: move up/down.  Ctrl + drag: resize (brushes) / scale (props)
//! * Q / E rotate 15 degrees (Shift for 90), Delete, Ctrl+D duplicate,
//!   Ctrl+Z / Ctrl+Y undo/redo, F focus selection, T top view, G toggle snapping

use crate::handles::HandleKind;
use crate::picking;
use crate::scene::{object_bounds, to_bevy, to_src};
use crate::state::{Editor, Placeable, UiState};
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll};
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use yellowhammer_core::catalog;
use yellowhammer_core::document::{EntityData, MapDocument, MapObject, ObjectKind, Transform as MTransform};
use yellowhammer_core::geom::{Aabb, Vec3 as SVec3};
use yellowhammer_core::shapes::FaceRole;
use yellowhammer_core::ObjectId;

#[derive(Component)]
pub struct FlyCam {
    pub yaw: f32,
    pub pitch: f32,
}

/// Render layer for things only the editor shows (trigger zones, tool brushes,
/// entity markers, gizmos). The camera preview only renders layer 0, so it
/// looks like the game.
pub const EDITOR_LAYER: usize = 1;

/// Editor field of view (vertical).
const EDITOR_FOV_DEG: f32 = 70.0;

/// Lines drawn through everything: outlines of cut-outs buried in walls and
/// under the ground, which would otherwise be impossible to find.
#[derive(Default, Reflect, GizmoConfigGroup)]
pub struct XRay;

pub fn setup_camera(mut commands: Commands, mut gizmo_store: ResMut<GizmoConfigStore>) {
    let (cfg, _) = gizmo_store.config_mut::<DefaultGizmoConfigGroup>();
    cfg.render_layers = bevy::render::view::RenderLayers::layer(EDITOR_LAYER);
    let (cfg, _) = gizmo_store.config_mut::<XRay>();
    cfg.render_layers = bevy::render::view::RenderLayers::layer(EDITOR_LAYER);
    cfg.depth_bias = -1.0;
    let pos = Vec3::new(-1800.0, 2200.0, 2600.0);
    let mut t = Transform::from_translation(pos);
    t.look_at(Vec3::ZERO, Vec3::Y);
    let (yaw, pitch, _) = t.rotation.to_euler(EulerRot::YXZ);
    commands.spawn((
        Camera3d::default(),
        Projection::Perspective(PerspectiveProjection {
            near: 2.0,
            far: 200_000.0,
            fov: EDITOR_FOV_DEG.to_radians(),
            ..default()
        }),
        t,
        FlyCam { yaw, pitch },
        bevy::render::view::RenderLayers::from_layers(&[0, EDITOR_LAYER]),
    ));
    // The UI draws through its own camera covering the whole window, on top
    // of the 3D view (which only fills the space between the panels).
    commands.spawn((
        Camera2d,
        Camera {
            order: 1,
            clear_color: ClearColorConfig::None,
            ..default()
        },
        bevy::render::view::RenderLayers::layer(30),
        bevy_egui::PrimaryEguiContext,
    ));
}

/// Fly-camera yaw/pitch (radians, Bevy space) for Source angles.
pub fn flycam_from_angles(a: yellowhammer_core::Angles) -> (f32, f32) {
    ((a.yaw - 90.0).to_radians() as f32, (-a.pitch).to_radians() as f32)
}

/// Source angles (degrees) for a fly-camera yaw/pitch.
pub fn angles_from_flycam(yaw: f32, pitch: f32) -> yellowhammer_core::Angles {
    let mut y = yaw.to_degrees() as f64 + 90.0;
    y = (y + 180.0).rem_euclid(360.0) - 180.0;
    yellowhammer_core::Angles::new(-(pitch.to_degrees() as f64), y, 0.0)
}

/// Bevy rotation of a camera with Source angles (roll ignored).
pub fn camera_rotation(a: yellowhammer_core::Angles) -> Quat {
    let (yaw, pitch) = flycam_from_angles(a);
    Quat::from_euler(EulerRot::YXZ, yaw, pitch, 0.0)
}

/// TF2's `fov` is horizontal at 4:3 and the vertical angle stays fixed on
/// wider screens. Returns the vertical field of view in radians.
pub fn source_vertical_fov(fov_deg: f64) -> f32 {
    (2.0 * ((fov_deg.to_radians() / 2.0).tan() * 0.75).atan()) as f32
}

/// While looking through a camera: the part of the viewport `[x0,y0,x1,y1]`
/// a 16:9 screen shows, and how much taller the viewport is than that frame
/// (to widen the editor's field of view so the frame matches the game).
pub fn pilot_frame(vp: [f32; 4]) -> ([f32; 4], f32) {
    let (w, h) = (vp[2] - vp[0], vp[3] - vp[1]);
    let (cx, cy) = ((vp[0] + vp[2]) / 2.0, (vp[1] + vp[3]) / 2.0);
    if w / h >= 16.0 / 9.0 {
        let fw = h * 16.0 / 9.0;
        ([cx - fw / 2.0, vp[1], cx + fw / 2.0, vp[3]], 1.0)
    } else {
        let fh = w * 9.0 / 16.0;
        ([vp[0], cy - fh / 2.0, vp[2], cy + fh / 2.0], h / fh)
    }
}

/// Where a camera dropped on surface point `at` goes: eye height above it,
/// aimed at the middle of the map.
fn camera_view_from(at: SVec3) -> MTransform {
    let origin = SVec3::new(at.x.round(), at.y.round(), (at.z + 192.0).round());
    let target = SVec3::new(0.0, 0.0, 64.0);
    let flat = ((target.x - origin.x).powi(2) + (target.y - origin.y).powi(2)).sqrt();
    let mut angles = if flat < 64.0 {
        yellowhammer_core::Angles::new(20.0, 0.0, 0.0)
    } else {
        yellowhammer_core::Angles::look_at(origin, target)
    };
    angles.pitch = angles.pitch.round();
    angles.yaw = angles.yaw.round();
    MTransform {
        origin,
        angles,
        scale: 1.0,
    }
}

fn speed_mult(keys: &ButtonInput<KeyCode>) -> f32 {
    if keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight) {
        3.0
    } else {
        1.0
    }
}

/// A view change being eased into (so you can see where the camera went).
struct CamAnim {
    from: (Vec3, f32, f32),
    to: (Vec3, f32, f32),
    t: f32,
}

/// Navigation state kept between frames.
#[derive(Default)]
pub struct Nav {
    /// Point the view turns about while the right button is held.
    pivot: Option<Vec3>,
    /// WASD was pressed during this right-button hold: fly instead of orbit.
    flying: bool,
    anim: Option<CamAnim>,
}

/// Where the middle of the view meets the ground (or the map's middle).
fn view_target(t: &Transform, editor: &Editor) -> Vec3 {
    let fwd = t.forward().as_vec3();
    if fwd.y < -0.05 {
        let k = -t.translation.y / fwd.y;
        if k > 0.0 && k < 60_000.0 {
            return t.translation + fwd * k;
        }
    }
    editor
        .doc
        .as_ref()
        .map(|d| to_bevy(SVec3::new(d.settings.bounds.center().x, d.settings.bounds.center().y, 0.0)))
        .unwrap_or(Vec3::ZERO)
}

/// Yaw and pitch that look along `fwd` (Bevy space).
fn look_angles(fwd: Vec3) -> (f32, f32) {
    ((-fwd.x).atan2(-fwd.z), fwd.y.clamp(-1.0, 1.0).asin().clamp(-1.55, 1.55))
}

#[allow(clippy::too_many_arguments)]
pub fn camera_controls(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    buttons: Res<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    mut ui: ResMut<UiState>,
    mut editor: ResMut<Editor>,
    mut cams: Query<(&mut Transform, &mut FlyCam, &mut Projection, &mut Camera)>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut piloting: Local<Option<(yellowhammer_core::ObjectId, bool, MTransform)>>,
    mut nav: Local<Nav>,
) {
    let Some((mut t, mut cam, mut proj, mut camera)) = cams.iter_mut().next() else {
        return;
    };

    // Render only into the area between the panels, so the view is centred
    // there (and a camera's framing can be shown exactly).
    if let (Some(w), Some(vp)) = (windows.iter().next(), ui.viewport_rect) {
        let sf = w.scale_factor();
        let (pw, ph) = (w.physical_width(), w.physical_height());
        let x0 = ((vp[0] * sf).max(0.0) as u32).min(pw.saturating_sub(1));
        let y0 = ((vp[1] * sf).max(0.0) as u32).min(ph.saturating_sub(1));
        let x1 = ((vp[2] * sf) as u32).clamp(x0 + 1, pw.max(x0 + 1));
        let y1 = ((vp[3] * sf) as u32).clamp(y0 + 1, ph.max(y0 + 1));
        let pos = UVec2::new(x0, y0);
        let size = UVec2::new(x1 - x0, y1 - y0);
        if pw > 1 && ph > 1 && camera.viewport.as_ref().map(|v| (v.physical_position, v.physical_size)) != Some((pos, size)) {
            camera.viewport = Some(bevy::render::camera::Viewport {
                physical_position: pos,
                physical_size: size,
                ..default()
            });
        }
    } else if camera.viewport.is_some() {
        camera.viewport = None;
    }

    // Looking through a camera entity: jump to it once, use its field of view.
    if ui.pilot.is_some() && editor.selection != ui.pilot {
        ui.pilot = None; // selected something else
    }
    let pilot_obj = ui
        .pilot
        .and_then(|id| editor.doc.as_ref()?.get(id).filter(|o| o.is_camera()).cloned());
    if ui.pilot.is_some() && pilot_obj.is_none() {
        ui.pilot = None;
    }
    if let Some(o) = &pilot_obj {
        // (re)attach when piloting starts, or when the camera was changed
        // elsewhere (undo, inspector)
        let moved_elsewhere = piloting.as_ref().is_some_and(|(id, _, last)| *id == o.id && *last != o.transform);
        if ui.pilot_enter || moved_elsewhere || piloting.as_ref().map(|p| p.0) != Some(o.id) {
            ui.pilot_enter = false;
            t.translation = to_bevy(o.transform.origin);
            (cam.yaw, cam.pitch) = flycam_from_angles(o.transform.angles);
            let dirty = moved_elsewhere && piloting.as_ref().is_some_and(|p| p.1);
            *piloting = Some((o.id, dirty, o.transform));
        }
        let scale = ui.viewport_rect.map(|vp| pilot_frame(vp).1).unwrap_or(1.0);
        if let Projection::Perspective(p) = &mut *proj {
            p.fov = 2.0 * ((source_vertical_fov(o.camera_fov()) / 2.0).tan() * scale).atan();
        }
    } else if piloting.take().is_some() {
        if let Projection::Perspective(p) = &mut *proj {
            p.fov = EDITOR_FOV_DEG.to_radians();
        }
    }
    let over = ui.over_ui(windows.iter().next().and_then(|w| w.cursor_position()));
    let dt = time.delta_secs();

    let fov = match &*proj {
        Projection::Perspective(p) => p.fov,
        _ => EDITOR_FOV_DEG.to_radians(),
    };
    let view_h = ui.viewport_rect.map(|v| v[3] - v[1]).unwrap_or(800.0).max(100.0);
    let hover = ui.hover_point.map(to_bevy);
    // any hands-on navigation takes over from a view change in progress
    if buttons.any_pressed([MouseButton::Left, MouseButton::Right, MouseButton::Middle]) || scroll.delta.y != 0.0 {
        nav.anim = None;
    }

    if buttons.just_pressed(MouseButton::Right) && !over {
        // turn about what's under the cursor, or failing that the middle of the view
        nav.pivot = Some(hover.unwrap_or_else(|| view_target(&t, &editor)));
        nav.flying = false;
    }
    if buttons.pressed(MouseButton::Right) && !over {
        let moving = [KeyCode::KeyW, KeyCode::KeyA, KeyCode::KeyS, KeyCode::KeyD, KeyCode::Space]
            .iter()
            .any(|k| keys.pressed(*k));
        nav.flying |= moving;
        let (yaw0, pitch0) = (cam.yaw, cam.pitch);
        cam.yaw -= motion.delta.x * 0.003;
        cam.pitch = (cam.pitch - motion.delta.y * 0.003).clamp(-1.55, 1.55);
        match nav.pivot {
            // orbit: swing the camera round the pivot by the same turn
            Some(pivot) if !nav.flying && pilot_obj.is_none() => {
                let before = Quat::from_euler(EulerRot::YXZ, yaw0, pitch0, 0.0);
                let after = Quat::from_euler(EulerRot::YXZ, cam.yaw, cam.pitch, 0.0);
                t.translation = pivot + (after * before.inverse()) * (t.translation - pivot);
            }
            // fly: look around in place and move with WASD
            _ => {
                let speed = 900.0 * speed_mult(&keys) * dt;
                let (fwd, right) = (t.forward().as_vec3(), t.right().as_vec3());
                let mut mv = Vec3::ZERO;
                if keys.pressed(KeyCode::KeyW) {
                    mv += fwd;
                }
                if keys.pressed(KeyCode::KeyS) {
                    mv -= fwd;
                }
                if keys.pressed(KeyCode::KeyD) {
                    mv += right;
                }
                if keys.pressed(KeyCode::KeyA) {
                    mv -= right;
                }
                if keys.pressed(KeyCode::Space) {
                    mv += Vec3::Y;
                }
                if keys.pressed(KeyCode::ControlLeft) {
                    mv -= Vec3::Y;
                }
                t.translation += mv * speed;
            }
        }
    }
    if buttons.just_pressed(MouseButton::Middle) && !over {
        nav.pivot = Some(hover.unwrap_or_else(|| view_target(&t, &editor)));
    }
    if buttons.pressed(MouseButton::Middle) && !over {
        // pan so the point you grabbed stays under the cursor
        let dist = nav.pivot.map(|p| (p - t.translation).length()).unwrap_or(1000.0).clamp(64.0, 40_000.0);
        let k = 2.0 * dist * (fov / 2.0).tan() / view_h;
        let (right, up) = (t.right().as_vec3(), t.up().as_vec3());
        t.translation += (-right * motion.delta.x + up * motion.delta.y) * k;
    }
    let button_zoom = std::mem::take(&mut ui.zoom_request);
    if button_zoom != 0.0 && pilot_obj.is_none() {
        // the + and - buttons zoom on the middle of the view
        let target = view_target(&t, &editor);
        let to = target - t.translation;
        let keep = 0.85f32.powf(button_zoom);
        if to.length() * keep > 96.0 || button_zoom < 0.0 {
            t.translation = target - to * keep;
        }
    }
    if !over && scroll.delta.y != 0.0 {
        // zoom toward what's under the cursor
        let steps = scroll.delta.y.clamp(-6.0, 6.0) * speed_mult(&keys);
        match hover.filter(|_| pilot_obj.is_none()) {
            Some(target) => {
                let to = target - t.translation;
                let keep = 0.85f32.powf(steps);
                if to.length() * keep > 48.0 || steps < 0.0 {
                    t.translation = target - to * keep;
                }
            }
            None => {
                let fwd = t.forward().as_vec3();
                t.translation += fwd * steps * 120.0;
            }
        }
    }

    if pilot_obj.is_some() {
        // view jumps would drag the camera along
        ui.top_view_request = false;
        ui.focus_request = false;
        ui.angled_view_request = false;
        ui.view_dir_request = None;
        nav.anim = None;
    }
    let here = (t.translation, cam.yaw, cam.pitch);
    let go = |to: (Vec3, f32, f32), nav: &mut Nav| {
        nav.anim = Some(CamAnim { from: here, to, t: 0.0 });
    };
    // Frame something from a three-quarter angle (Home / Fit).
    let frame = |target: SVec3, radius: f64| {
        let dir = to_bevy(SVec3::new(-0.45, -1.0, 0.95)).normalize();
        let pos = to_bevy(target) + dir * (radius as f32 * 2.2).max(220.0);
        let (yaw, pitch) = look_angles((to_bevy(target) - pos).normalize());
        (pos, yaw, pitch)
    };
    if ui.top_view_request {
        ui.top_view_request = false;
        let b = editor.doc.as_ref().map(|d| d.settings.bounds);
        let h = b.map(|b| (b.size().x.max(b.size().y) as f32) * 0.75).unwrap_or(4000.0);
        let c = b.map(|b| to_bevy(SVec3::new(b.center().x, b.center().y, 0.0))).unwrap_or(Vec3::ZERO);
        go((c + Vec3::new(0.0, h, 1.0), 0.0, -1.55), &mut nav);
    }
    if ui.focus_request {
        ui.focus_request = false;
        let bounds: Vec<Aabb> = editor
            .selected()
            .into_iter()
            .filter_map(|id| editor.doc.as_ref()?.get(id).map(object_bounds))
            .collect();
        match bounds.into_iter().reduce(|a, b| Aabb::new(a.min.min(b.min), a.max.max(b.max))) {
            Some(b) => go(frame(b.center(), b.size().length() / 2.0), &mut nav),
            // nothing selected: fit the whole map
            None => ui.angled_view_request = true,
        }
    }
    if ui.angled_view_request {
        ui.angled_view_request = false;
        if let Some(b) = editor.doc.as_ref().map(|d| d.settings.bounds) {
            let radius = (b.size().x.powi(2) + b.size().y.powi(2)).sqrt() * 0.36;
            go(frame(SVec3::new(b.center().x, b.center().y, 0.0), radius), &mut nav);
        }
    }
    if let Some(dir) = ui.view_dir_request.take() {
        // look at the same spot from this side (the view cube)
        let target = view_target(&t, &editor);
        let dist = (t.translation - target).length().clamp(400.0, 30_000.0);
        let d = to_bevy(dir).normalize();
        let pos = target + d * dist + if d.y.abs() > 0.99 { Vec3::new(0.0, 0.0, 1.0) } else { Vec3::ZERO };
        let (yaw, pitch) = look_angles((target - pos).normalize());
        go((pos, if d.y.abs() > 0.99 { 0.0 } else { yaw }, pitch), &mut nav);
    }
    if let Some(a) = nav.anim.as_mut() {
        a.t = if ui.smooth_views { (a.t + dt / 0.22).min(1.0) } else { 1.0 };
        let k = 1.0 - (1.0 - a.t).powi(3); // ease out
        let turn = (a.to.1 - a.from.1 + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
        t.translation = a.from.0.lerp(a.to.0, k);
        cam.yaw = a.from.1 + turn * k;
        cam.pitch = a.from.2 + (a.to.2 - a.from.2) * k;
        if a.t >= 1.0 {
            nav.anim = None;
        }
    }
    t.rotation = Quat::from_euler(EulerRot::YXZ, cam.yaw, cam.pitch, 0.0);
    // a piloted camera can't leave the sealed map (that would be a leak)
    if let (Some(_), Some(b)) = (&pilot_obj, editor.doc.as_ref().map(|d| d.settings.bounds)) {
        let p = to_src(t.translation);
        let inset = 24.0;
        let clamped = SVec3::new(
            p.x.clamp(b.min.x + inset, b.max.x - inset),
            p.y.clamp(b.min.y + inset, b.max.y - inset),
            p.z.clamp(b.min.z + inset, b.max.z - inset),
        );
        if clamped != p {
            t.translation = to_bevy(clamped);
        }
    }
    let here = to_src(t.translation);
    ui.view = Some((here, angles_from_flycam(cam.yaw, cam.pitch)));

    // Moving the view moves the piloted camera.
    if let (Some(o), Some((id, dirty, last))) = (&pilot_obj, piloting.as_mut()) {
        let mut a = angles_from_flycam(cam.yaw, cam.pitch);
        a.pitch = (a.pitch * 10.0).round() / 10.0;
        a.yaw = (a.yaw * 10.0).round() / 10.0;
        a.roll = o.transform.angles.roll;
        let origin = SVec3::new(here.x.round(), here.y.round(), here.z.round());
        let old = o.transform;
        let turned = (a.pitch - old.angles.pitch).abs() > 0.06 || ((a.yaw - old.angles.yaw + 540.0).rem_euclid(360.0) - 180.0).abs() > 0.06;
        // only write when the view really moved (rounding alone isn't an edit)
        if (here - old.origin).length() > 0.75 || turned {
            if !*dirty {
                editor.checkpoint();
                *dirty = true;
            }
            if let Some(obj) = editor.doc.as_mut().and_then(|d| d.get_mut(*id)) {
                obj.transform.origin = origin;
                obj.transform.angles = a;
                *last = obj.transform;
            }
            editor.moved();
        }
    }
}

/// Ray from the cursor, in Source coordinates.
fn cursor_ray(
    windows: &Query<&Window, With<PrimaryWindow>>,
    cams: &Query<(&Camera, &GlobalTransform), With<FlyCam>>,
    at: Option<Vec2>,
) -> Option<(SVec3, SVec3)> {
    let window = windows.iter().next()?;
    let cursor = at.or_else(|| window.cursor_position())?;
    let (camera, gt) = cams.iter().next()?;
    let ray = camera.viewport_to_world(gt, cursor).ok()?;
    Some((to_src(ray.origin), to_src(*ray.direction)))
}

fn ray_plane_z(o: SVec3, d: SVec3, z: f64) -> Option<SVec3> {
    if d.z.abs() < 1e-9 {
        return None;
    }
    let t = (z - o.z) / d.z;
    (t > 0.0).then(|| o + d * t)
}

fn snap(v: f64, g: f64) -> f64 {
    (v / g).round() * g
}

/// Build the object for an explorer item at `at` (Source coords, on a surface).
pub fn make_placeable(p: &Placeable, at: SVec3) -> Option<MapObject> {
    let tr = MTransform::at(at);
    match p {
        Placeable::Shape(key) => {
            let preset = catalog::shape_presets().into_iter().find(|s| s.key == *key)?;
            Some(preset.to_object(tr))
        }
        Placeable::Entity(key) => {
            let preset = catalog::entity_presets().into_iter().find(|s| s.key == *key)?;
            let mut d = EntityData::new(preset.classname);
            for (k, v) in preset.keyvalues {
                d = d.kv(k, v);
            }
            let mut t = tr;
            if preset.classname == "info_player_teamspawn" {
                t.origin.z += 8.0;
            }
            if preset.classname == catalog::OBSERVER_CLASS {
                t = camera_view_from(at);
            }
            let group = if preset.classname == catalog::OBSERVER_CLASS {
                "Cameras"
            } else {
                "Gameplay"
            };
            Some(MapObject::entity(preset.label, group, t, d))
        }
        Placeable::Prop(model) => {
            let name = model.rsplit('/').next().unwrap_or(model).trim_end_matches(".mdl");
            Some(MapObject::prop(name, "Props", tr, model))
        }
        Placeable::Material(_) => None,
    }
}

/// How a dragged shape settles (see [`catalog::Place`]); everything else sits on the surface.
fn place_rule(p: &Placeable) -> catalog::Place {
    match p {
        Placeable::Shape(key) => catalog::shape_presets()
            .into_iter()
            .find(|s| s.key == *key)
            .map(|s| s.place)
            .unwrap_or(catalog::Place::OnSurface),
        _ => catalog::Place::OnSurface,
    }
}

/// Where to put an item dropped on surface point `hit` with normal `n`, and
/// which way to turn it. Most things are pushed out of walls and ceilings,
/// settled onto the floor below and snapped to the grid along the surface.
/// Doors and windows go *into* the wall they're dropped on, facing out of
/// it; pits and trenches sink into the ground.
pub fn placement(doc: &MapDocument, p: &Placeable, hit: SVec3, n: SVec3, target: Option<ObjectId>, grid: f64) -> (SVec3, f64) {
    let g = grid.max(1.0);
    let snap_axis = |v: f64, axis_normal: f64| if axis_normal.abs() > 0.5 { v } else { snap(v, g) };
    match place_rule(p) {
        catalog::Place::InWall { on_floor } if n.z.abs() < 0.5 => {
            // the opening runs along the shape's Y axis: point that out of the wall
            let yaw = ((n.y.atan2(n.x).to_degrees() - 90.0) * 100.0).round() / 100.0;
            let height = make_placeable(p, hit).map(|o| object_bounds(&o).size().z).unwrap_or(128.0);
            let z = if on_floor {
                // down to the foot of the wall (or the floor inside a room that has one)
                match target.and_then(|id| doc.get(id)) {
                    Some(wall) => {
                        let base = object_bounds(wall).min.z;
                        match &wall.kind {
                            ObjectKind::Brush(b) => match b.shape {
                                yellowhammer_core::shapes::Shape::Room {
                                    size,
                                    wall: w,
                                    floor,
                                    ceiling,
                                    open,
                                } => base + yellowhammer_core::shapes::room_interior(size, w, floor, ceiling, open).0.z,
                                _ => base,
                            },
                            _ => base,
                        }
                    }
                    None => crate::picking::floor_below(doc, hit + n * 8.0).unwrap_or(0.0),
                }
            } else {
                snap(hit.z - height / 2.0, g)
            };
            (SVec3::new(snap_axis(hit.x, n.x), snap_axis(hit.y, n.y), z), yaw.rem_euclid(360.0))
        }
        catalog::Place::Sunk(depth) if n.z > 0.5 => (SVec3::new(snap(hit.x, g), snap(hit.y, g), hit.z - depth), 0.0),
        _ => {
            let Some(probe) = make_placeable(p, hit) else { return (hit, 0.0) };
            let bb = object_bounds(&probe);
            let mut at = hit;
            if n.x > 0.5 {
                at.x += hit.x - bb.min.x;
            } else if n.x < -0.5 {
                at.x += hit.x - bb.max.x;
            }
            if n.y > 0.5 {
                at.y += hit.y - bb.min.y;
            } else if n.y < -0.5 {
                at.y += hit.y - bb.max.y;
            }
            let up = n.z > 0.5;
            if !up {
                // walls and ceilings: rest on whatever floor is below, if any
                if n.z < -0.5 {
                    at.z += hit.z - bb.max.z;
                }
                if let Some(z) = crate::picking::floor_below(doc, SVec3::new(at.x, at.y, hit.z.min(at.z + (bb.max.z - bb.min.z)))) {
                    at.z = z;
                }
            }
            (SVec3::new(snap_axis(at.x, n.x), snap_axis(at.y, n.y), at.z), 0.0)
        }
    }
}

/// The object an explorer item becomes when dropped at `at`, turned by `yaw`.
pub fn placed_object(p: &Placeable, at: SVec3, yaw: f64) -> Option<MapObject> {
    let mut o = make_placeable(p, at)?;
    if yaw != 0.0 && !o.is_camera() {
        o.transform.angles.yaw = yaw;
    }
    Some(o)
}

/// Paint `m` onto a brush: every visible face, or just `face` if given.
/// Locked hull pieces can be painted too (they just can't move).
pub fn paint_brush(editor: &mut Editor, id: ObjectId, m: &str, face: Option<FaceRole>) -> bool {
    let is_brush = matches!(
        editor.doc.as_ref().and_then(|d| d.get(id)).map(|o| &o.kind),
        Some(ObjectKind::Brush(_))
    );
    if !is_brush {
        editor.status = "Materials go on shapes (walls, floors, blocks); props use their own textures.".into();
        return false;
    }
    editor.checkpoint();
    if let Some(ObjectKind::Brush(b)) = editor.doc.as_mut().and_then(|d| d.get_mut(id)).map(|o| &mut o.kind) {
        b.materials = match face {
            Some(role) => b.materials.clone().with(role, m),
            None => b.materials.paint_visible(&b.face_roles(), m),
        };
    }
    editor.touch(id);
    editor.select(Some(id));
    editor.status = if face.is_some() {
        "Painted one face. Drop without Shift to paint the whole shape.".into()
    } else {
        "Painted. Hold Shift while dropping to paint just one face.".into()
    };
    true
}

/// Paint every selected shape (locked hull pieces included).
fn paint_selection(editor: &mut Editor, m: &str) {
    let ids = editor.selected();
    if ids.len() == 1 {
        paint_brush(editor, ids[0], m, None);
        return;
    }
    editor.checkpoint();
    let mut n = 0;
    for id in &ids {
        if let Some(ObjectKind::Brush(b)) = editor.doc.as_mut().and_then(|d| d.get_mut(*id)).map(|o| &mut o.kind) {
            b.materials = b.materials.paint_visible(&b.face_roles(), m);
            n += 1;
        }
    }
    for id in ids {
        editor.touch(id);
    }
    editor.status = format!("Painted {n} shapes.");
}

/// Drop `p` at `at` (already placed by [`placement`]), or paint a
/// material onto `target` (one face only if `face` is set).
fn drop_item(editor: &mut Editor, p: &Placeable, at: SVec3, yaw: f64, target: Option<ObjectId>, face: Option<FaceRole>) {
    if let Placeable::Material(m) = p {
        match target {
            Some(id) => {
                paint_brush(editor, id, m, face);
            }
            None => editor.status = "Drop materials onto a shape to paint it.".into(),
        }
        return;
    }
    if let Some(obj) = placed_object(p, at, yaw) {
        editor.checkpoint();
        let (is_camera, is_intro, is_hole) = (obj.is_camera(), obj.is_intro_camera(), obj.is_hole());
        let rule = place_rule(p);
        let mut dug = false;
        if let Some(d) = editor.doc.as_mut() {
            // sinking something into a flat floor: give the map ground to dig in
            if is_hole && at.z < -1.0 {
                dug = yellowhammer_core::ground::ensure_diggable(d);
            }
            let id = d.add(obj);
            if is_intro {
                make_only_intro_camera(d, id);
            }
            editor.select_single(Some(id));
            editor.touch(id);
            editor.status = if is_camera {
                "Camera placed. Click 'Look through' to fly it into position.".into()
            } else if dug {
                "Added ground to dig into (change how deep under Map settings > Ground).".into()
            } else if matches!(rule, catalog::Place::InWall { .. }) && yaw == 0.0 && target.is_none() {
                "Doors and windows cut openings: drag this onto a wall, or move it into one.".into()
            } else if is_hole {
                "Cut-out placed: it removes whatever it overlaps. Drag it to move, use the squares to resize.".into()
            } else {
                "Placed. Drag it to move; use the squares to resize, the arrow to lift, the round handle to turn.".into()
            };
        }
        if dug {
            editor.structure_version += 1;
        }
    }
}

/// Make `id` the map's intro camera; any other intro camera becomes a plain
/// spectator camera.
pub fn make_only_intro_camera(doc: &mut MapDocument, id: ObjectId) {
    for o in &mut doc.objects {
        let is_target = o.id == id;
        if !o.is_camera() || (!is_target && !o.is_intro_camera()) {
            continue;
        }
        if let ObjectKind::Entity(e) = &mut o.kind {
            yellowhammer_core::document::set_kv(&mut e.keyvalues, "defaultwelcome", if is_target { 1 } else { 0 });
        }
        if !is_target && o.name == "Intro camera" {
            o.name = "Spectator camera".into();
        }
    }
}

/// Add an intro camera at the current view (or select the existing one) and
/// start looking through it.
pub fn intro_camera_from_view(editor: &mut Editor, ui: &mut UiState) {
    let Some(doc) = editor.doc.as_ref() else { return };
    if let Some(existing) = doc.objects.iter().find(|o| o.is_intro_camera()).map(|o| o.id) {
        editor.select(Some(existing));
        ui.pilot = Some(existing);
        ui.pilot_enter = true;
        editor.status = "Looking through the intro camera. Fly to frame the shot (right mouse + WASD), then press Done or Esc.".into();
        return;
    }
    let Some((origin, angles)) = ui.view else { return };
    let b = doc.settings.bounds;
    let inside = SVec3::new(
        origin.x.clamp(b.min.x + 32.0, b.max.x - 32.0),
        origin.y.clamp(b.min.y + 32.0, b.max.y - 32.0),
        origin.z.clamp(b.min.z + 64.0, b.max.z - 32.0),
    );
    let mut cam = yellowhammer_core::wizard::intro_camera(inside, inside + angles.forward() * 100.0);
    cam.transform.angles = yellowhammer_core::Angles::new((angles.pitch * 10.0).round() / 10.0, (angles.yaw * 10.0).round() / 10.0, 0.0);
    editor.checkpoint();
    let d = editor.doc.as_mut().unwrap();
    let id = d.add(cam);
    make_only_intro_camera(d, id);
    editor.touch(id);
    editor.select(Some(id));
    ui.pilot = Some(id);
    ui.pilot_enter = true;
    editor.status = "Added an intro camera at your view. Fly to adjust it (right mouse + WASD), then press Done or Esc.".into();
}

#[derive(Clone, Copy, PartialEq)]
enum DragMode {
    Move,
    Vertical,
    Resize,
    ResizeHeight,
    /// Pulling one of the handles drawn on the selection.
    Handle(HandleKind),
    /// Box selection (dragging from empty space or the locked hull).
    Marquee,
}

/// What a press does if the mouse is released without moving.
#[derive(Clone, Copy, PartialEq)]
enum ClickAction {
    Nothing,
    SelectOnly(Option<ObjectId>),
    Toggle(ObjectId),
}

pub struct ActiveDrag {
    /// The object under the cursor (moved directly); None for box selection.
    id: Option<ObjectId>,
    mode: DragMode,
    start_hit: SVec3,
    start_cursor: Vec2,
    start: Option<MapObject>,
    /// Other selected objects moving along, as they were at the start.
    others: Vec<MapObject>,
    checkpointed: bool,
    /// Past the few-pixel threshold that turns a click into a drag.
    moved: bool,
    on_click: ClickAction,
    /// Box selection adds to the selection (Shift).
    add: bool,
    /// Handle drags: the height the cursor was at on the object's vertical
    /// axis when the drag began, and the angle it was at round the object.
    start_axis_z: Option<f64>,
    start_angle: f64,
}

/// The drag in progress, and the last click (position, hits, chosen index)
/// for click-to-cycle.
#[derive(Default)]
pub struct DragLocal(Option<ActiveDrag>, Option<(Vec2, Vec<ObjectId>, usize)>);

#[allow(clippy::too_many_arguments)]
pub fn pointer_interaction(
    buttons: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    cams: Query<(&Camera, &GlobalTransform), With<FlyCam>>,
    mut editor: ResMut<Editor>,
    mut ui: ResMut<UiState>,
    mut drag: Local<DragLocal>,
) {
    if editor.doc.is_none() {
        return;
    }
    let ray = cursor_ray(&windows, &cams, None);
    let over = ui.over_ui(windows.iter().next().and_then(|w| w.cursor_position()));
    let grid = editor.grid();

    // Where would the dragged item land?
    let surface_hit = ray.and_then(|(o, d)| picking::surface(editor.doc.as_ref()?, o, d));
    ui.hover_point = surface_hit.map(|h| h.point);
    ui.hover_target = surface_hit.and_then(|h| h.id.map(|id| (id, h.role)));
    let drop = match (&ui.dragging, surface_hit) {
        (Some(p), Some(h)) if !matches!(p, Placeable::Material(_)) => {
            Some(placement(editor.doc.as_ref().unwrap(), p, h.point, h.normal, h.id, grid))
        }
        _ => None,
    };
    ui.drop_origin = drop.map(|d| d.0);
    ui.drop_yaw = drop.map(|d| d.1).unwrap_or(0.0);
    let shift_held = keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight);

    // Double-clicked explorer item: place where the camera is looking.
    if let Some(p) = ui.place_at_view.take() {
        let center = match ui.viewport_rect {
            Some(vp) => Some(Vec2::new((vp[0] + vp[2]) / 2.0, (vp[1] + vp[3]) / 2.0)),
            None => windows.iter().next().map(|w| Vec2::new(w.width() / 2.0, w.height() / 2.0)),
        };
        if let Some((o, d)) = cursor_ray(&windows, &cams, center) {
            if let (Placeable::Material(m), true) = (&p, editor.selection.is_some()) {
                // double-clicking a material paints everything selected
                paint_selection(&mut editor, m);
            } else if let Some(h) = picking::surface(editor.doc.as_ref().unwrap(), o, d) {
                let target = h.id;
                let (at, yaw) = placement(editor.doc.as_ref().unwrap(), &p, h.point, h.normal, h.id, grid);
                drop_item(&mut editor, &p, at, yaw, target, None);
            }
        }
    }

    // Finishing a drag from the explorer.
    if ui.dragging.is_some() && buttons.just_released(MouseButton::Left) {
        let p = ui.dragging.take().unwrap();
        if !over {
            if let (Some(h), Some(origin)) = (surface_hit, ui.drop_origin) {
                let yaw = ui.drop_yaw;
                drop_item(&mut editor, &p, origin, yaw, h.id, None);
            } else if let (Placeable::Material(_), Some(h)) = (&p, surface_hit) {
                let face = if shift_held { h.role } else { None };
                drop_item(&mut editor, &p, h.point, 0.0, h.id, face);
            }
        }
        ui.drop_origin = None;
        return;
    }
    if ui.dragging.is_some() || ui.pilot.is_some() {
        return;
    }

    let ctrl = keys.pressed(KeyCode::ControlLeft) || keys.pressed(KeyCode::ControlRight);
    let shift = keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight);
    let alt = keys.pressed(KeyCode::AltLeft) || keys.pressed(KeyCode::AltRight);
    let cursor = windows.iter().next().and_then(|w| w.cursor_position()).unwrap_or_default();

    if buttons.just_pressed(MouseButton::Left) && !over {
        let Some((o, d)) = ray else { return };
        let hits = picking::select_candidates(editor.doc.as_ref().unwrap(), o, d, ui.show_triggers);
        // Clicking the same spot again picks the next thing behind it.
        let ids: Vec<ObjectId> = hits.iter().map(|h| h.id).collect();
        let index = match &drag.1 {
            Some((pos, prev_ids, i)) if pos.distance(cursor) < 4.0 && *prev_ids == ids && !ids.is_empty() => (i + 1) % ids.len(),
            _ => 0,
        };
        drag.1 = Some((cursor, ids, index));
        if hits.len() > 1 && index > 0 {
            editor.status = format!(
                "Selected item {} of {} under the cursor (click again to cycle).",
                index + 1,
                hits.len()
            );
        }
        let hit = hits.get(index).map(|h| (h.id, h.point));
        let movable = |editor: &Editor, id: ObjectId| editor.doc.as_ref().and_then(|d| d.get(id)).is_some_and(|o| !o.locked);
        let mut ad = ActiveDrag {
            id: None,
            mode: DragMode::Marquee,
            start_hit: hit.map(|h| h.1).unwrap_or_default(),
            start_cursor: cursor,
            start: None,
            others: Vec::new(),
            checkpointed: false,
            moved: false,
            on_click: ClickAction::Nothing,
            add: shift,
            start_axis_z: None,
            start_angle: 0.0,
        };
        // a handle on the selection wins over whatever is behind it
        if let (Some(kind), [id]) = (ui.hot_handle, &editor.movable_selected()[..]) {
            if let Some(obj) = editor.doc.as_ref().and_then(|d| d.get(*id)).cloned() {
                let c = obj.transform.origin;
                ad.id = Some(*id);
                ad.mode = DragMode::Handle(kind);
                ad.start_hit = c;
                ad.start_axis_z = crate::handles::height_on_axis(o, d, c.x, c.y);
                ad.start_angle = ray_plane_z(o, d, c.z).map(|p| (p.y - c.y).atan2(p.x - c.x).to_degrees()).unwrap_or(0.0);
                if matches!(kind, HandleKind::Lift | HandleKind::Rotate) {
                    // the openings cut in it come along
                    let doc = editor.doc.as_ref().unwrap();
                    ad.others = editor.riders(&[*id]).iter().filter_map(|i| doc.get(*i).cloned()).collect();
                }
                ad.start = Some(obj);
                ui.active_handle = Some(kind);
                drag.0 = Some(ad);
                return;
            }
        } else if let (Some(HandleKind::Lift), true) = (ui.hot_handle, editor.movable_selected().len() > 1) {
            // lifting several things at once: the first leads, the rest follow
            let ids = editor.moving();
            let doc = editor.doc.as_ref().unwrap();
            if let Some(lead) = doc.get(ids[0]).cloned() {
                let c = lead.transform.origin;
                ad.id = Some(lead.id);
                ad.mode = DragMode::Handle(HandleKind::Lift);
                ad.start_hit = c;
                ad.start_axis_z = crate::handles::height_on_axis(o, d, c.x, c.y);
                ad.others = ids[1..].iter().filter_map(|i| doc.get(*i).cloned()).collect();
                ad.start = Some(lead);
                ui.active_handle = Some(HandleKind::Lift);
                drag.0 = Some(ad);
                return;
            }
        }
        match hit {
            Some((id, _)) if movable(&editor, id) => {
                let was_selected = editor.is_selected(id);
                ad.mode = match (ctrl, shift) {
                    (true, true) => DragMode::ResizeHeight,
                    (true, false) => DragMode::Resize,
                    (false, true) => DragMode::Vertical,
                    _ => DragMode::Move,
                };
                if ctrl {
                    // resizing works on one object
                    editor.select(Some(id));
                } else if shift && !was_selected {
                    editor.toggle_selected(id);
                    editor.status = selection_status(&editor);
                } else if shift {
                    ad.on_click = ClickAction::Toggle(id);
                } else if !was_selected && alt {
                    // Alt+click reaches inside a group
                    editor.select_single(Some(id));
                } else if !was_selected {
                    editor.select(Some(id));
                } else {
                    // a plain click on part of a group narrows to this object
                    ad.on_click = ClickAction::SelectOnly(Some(id));
                }
                ad.id = Some(id);
                ad.start = editor.doc.as_ref().unwrap().get(id).cloned();
                if !ctrl {
                    let doc = editor.doc.as_ref().unwrap();
                    ad.others = editor
                        .moving()
                        .into_iter()
                        .filter(|o| *o != id)
                        .filter_map(|o| doc.get(o).cloned())
                        .collect();
                }
            }
            // the locked hull or nothing: click selects, drag draws a box
            other => {
                ad.on_click = match (shift, other) {
                    (true, Some((id, _))) => ClickAction::Toggle(id),
                    (true, None) => ClickAction::Nothing,
                    (false, h) => ClickAction::SelectOnly(h.map(|h| h.0)),
                };
            }
        }
        drag.0 = Some(ad);
    }

    if buttons.pressed(MouseButton::Left) {
        let Some(ad) = drag.0.as_mut() else { return };
        if !ad.moved && cursor.distance(ad.start_cursor) > 4.0 {
            ad.moved = true;
        }
        if !ad.moved {
            return;
        }
        if ad.mode == DragMode::Marquee {
            let (a, b) = (ad.start_cursor, cursor);
            ui.marquee = Some([a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y)]);
            return;
        }
        let (Some(id), Some(start)) = (ad.id, ad.start.clone()) else {
            return;
        };
        let Some((o, d)) = ray else { return };
        let g = editor.grid();
        let mut new = start.clone();
        let cam_dist = cams
            .iter()
            .next()
            .map(|(_, gt)| (to_src(gt.translation()) - ad.start_hit).length())
            .unwrap_or(1000.0);
        let px = cam_dist / 900.0; // Hammer units per pixel, roughly
        match ad.mode {
            DragMode::Move => {
                if let Some(p) = ray_plane_z(o, d, ad.start_hit.z) {
                    let delta = p - ad.start_hit;
                    new.transform.origin.x = snap(start.transform.origin.x + delta.x, g);
                    new.transform.origin.y = snap(start.transform.origin.y + delta.y, g);
                }
            }
            DragMode::Vertical => {
                let dz = -(cursor.y - ad.start_cursor.y) as f64 * px;
                new.transform.origin.z = snap(start.transform.origin.z + dz, g);
            }
            DragMode::Resize | DragMode::ResizeHeight if new.is_camera() => {
                // Ctrl+drag aims a camera: left/right turns, up/down tilts.
                let a = &mut new.transform.angles;
                let d = cursor - ad.start_cursor;
                a.yaw = ((start.transform.angles.yaw - d.x as f64 * 0.3) * 2.0).round() / 2.0;
                a.yaw = (a.yaw + 180.0).rem_euclid(360.0) - 180.0;
                a.pitch = (((start.transform.angles.pitch + d.y as f64 * 0.3) * 2.0).round() / 2.0).clamp(-89.0, 89.0);
            }
            DragMode::Resize | DragMode::ResizeHeight => match &mut new.kind {
                ObjectKind::Brush(b) => {
                    let mut size = b.shape.size();
                    if ad.mode == DragMode::ResizeHeight {
                        size.z = (snap(size.z - (cursor.y - ad.start_cursor.y) as f64 * px, g)).max(g);
                    } else if let Some(p) = ray_plane_z(o, d, ad.start_hit.z) {
                        // Work in the brush's local (unrotated) axes. The side
                        // you grabbed follows the mouse; the opposite side stays put.
                        let yaw = yellowhammer_core::Angles::yaw(start.transform.angles.yaw);
                        let inv = yellowhammer_core::Angles::yaw(-start.transform.angles.yaw);
                        let local_delta = inv.rotate(p - ad.start_hit);
                        let local_start = inv.rotate(ad.start_hit - start.transform.origin);
                        let sx = if local_start.x >= 0.0 { 1.0 } else { -1.0 };
                        let sy = if local_start.y >= 0.0 { 1.0 } else { -1.0 };
                        let start_size = size;
                        size.x = snap(start_size.x + local_delta.x * sx, g).max(g);
                        size.y = snap(start_size.y + local_delta.y * sy, g).max(g);
                        let shift = SVec3::new((size.x - start_size.x) / 2.0 * sx, (size.y - start_size.y) / 2.0 * sy, 0.0);
                        new.transform.origin = start.transform.origin + yaw.rotate(shift);
                    }
                    b.shape.set_size(size);
                }
                ObjectKind::Prop(_) => {
                    let f = 1.0 + (cursor.x - ad.start_cursor.x) as f64 / 250.0;
                    new.transform.scale = ((start.transform.scale * f) * 20.0).round().clamp(1.0, 200.0) / 20.0;
                }
                ObjectKind::Entity(_) => {}
            },
            DragMode::Handle(HandleKind::Size(sx, sy)) => {
                if let (ObjectKind::Brush(b), Some(p)) = (&mut new.kind, ray_plane_z(o, d, start.transform.origin.z)) {
                    // In the shape's own (unrotated) axes: the side being pulled
                    // follows the cursor, the opposite side stays where it is.
                    let yaw = yellowhammer_core::Angles::yaw(start.transform.angles.yaw);
                    let inv = yellowhammer_core::Angles::yaw(-start.transform.angles.yaw);
                    let local = inv.rotate(p - start.transform.origin);
                    let old = b.shape.size();
                    let mut size = old;
                    let pull = |cursor: f64, side: i8, old: f64| -> f64 {
                        if side == 0 {
                            return old;
                        }
                        let fixed = -(side as f64) * old / 2.0;
                        snap((cursor - fixed) * side as f64, g).max(g)
                    };
                    size.x = pull(local.x, sx, old.x);
                    size.y = pull(local.y, sy, old.y);
                    if matches!(b.shape, yellowhammer_core::shapes::Shape::Cylinder { .. }) {
                        // round things stay round
                        let m = size.x.max(size.y);
                        size.x = m;
                        size.y = m;
                    } else if shift && sx != 0 && sy != 0 {
                        // Shift keeps the proportions (height included)
                        let f = (size.x / old.x).max(size.y / old.y);
                        size = SVec3::new(snap(old.x * f, g).max(g), snap(old.y * f, g).max(g), snap(old.z * f, g).max(g));
                    }
                    let shift_by = SVec3::new((size.x - old.x) / 2.0 * sx as f64, (size.y - old.y) / 2.0 * sy as f64, 0.0);
                    new.transform.origin = start.transform.origin + yaw.rotate(shift_by);
                    b.shape.set_size(size);
                }
            }
            DragMode::Handle(kind @ (HandleKind::Height | HandleKind::Lift)) => {
                // how far the cursor has moved up the object's vertical axis
                // (from above, where that can't be told, by screen distance)
                let c = start.transform.origin;
                let dz = match (ad.start_axis_z, crate::handles::height_on_axis(o, d, c.x, c.y)) {
                    (Some(z0), Some(z1)) => z1 - z0,
                    _ => -(cursor.y - ad.start_cursor.y) as f64 * px,
                };
                if kind == HandleKind::Lift {
                    new.transform.origin.z = snap(c.z + dz, g);
                } else if let ObjectKind::Brush(b) = &mut new.kind {
                    let mut size = b.shape.size();
                    size.z = snap(size.z + dz, g).max(g);
                    b.shape.set_size(size);
                }
            }
            DragMode::Handle(HandleKind::Rotate) => {
                let c = start.transform.origin;
                if let Some(p) = ray_plane_z(o, d, c.z) {
                    let now = (p.y - c.y).atan2(p.x - c.x).to_degrees();
                    // 15 degree steps; hold Shift for single degrees
                    let step = if shift { 1.0 } else { 15.0 };
                    let turned = start.transform.angles.yaw + (now - ad.start_angle);
                    new.transform.angles.yaw = ((turned / step).round() * step).rem_euclid(360.0);
                }
            }
            DragMode::Marquee => {}
        }
        let current = editor.doc.as_ref().and_then(|d| d.get(id)).cloned();
        if current.as_ref() != Some(&new) {
            if !ad.checkpointed {
                // undo restores the state from before the drag
                editor.checkpoint();
                ad.checkpointed = true;
            }
            let resized = matches!(
                ad.mode,
                DragMode::Resize | DragMode::ResizeHeight | DragMode::Handle(HandleKind::Size(..) | HandleKind::Height)
            );
            // the rest of the selection moves by the same amount
            let delta = new.transform.origin - start.transform.origin;
            let turn = new.transform.angles.yaw - start.transform.angles.yaw;
            let rot = yellowhammer_core::Angles::yaw(turn);
            if let Some(doc) = editor.doc.as_mut() {
                if !resized {
                    for other in &ad.others {
                        if let Some(obj) = doc.get_mut(other.id) {
                            if turn.abs() > 1e-9 {
                                // turning: go round the thing being turned
                                let r = rot.rotate(other.transform.origin - start.transform.origin);
                                let p = start.transform.origin + r;
                                obj.transform.origin = SVec3::new((p.x * 1000.0).round() / 1000.0, (p.y * 1000.0).round() / 1000.0, other.transform.origin.z);
                                obj.transform.angles.yaw = (other.transform.angles.yaw + turn).rem_euclid(360.0);
                            } else {
                                obj.transform.origin = other.transform.origin + delta;
                                obj.transform.angles.yaw = other.transform.angles.yaw;
                            }
                        }
                    }
                }
                if let Some(obj) = doc.get_mut(id) {
                    *obj = new;
                }
            }
            if resized {
                editor.touch(id);
            } else {
                editor.moved();
            }
        }
    }

    if buttons.just_released(MouseButton::Left) {
        if let Some(ad) = drag.0.take() {
            if !ad.moved {
                match ad.on_click {
                    ClickAction::Nothing => {}
                    ClickAction::SelectOnly(id) => editor.select(id),
                    ClickAction::Toggle(id) => {
                        editor.toggle_selected(id);
                        editor.status = selection_status(&editor);
                    }
                }
            } else if ad.mode == DragMode::Marquee {
                let picked = objects_in_box(&editor, &cams, &ui, ad.start_cursor, cursor);
                editor.select_many(&picked, ad.add);
                let n = editor.selected().len();
                editor.status = match n {
                    0 => "Nothing movable in that box (the outer hull and payload cart are locked).".into(),
                    1 => "Selected 1 object.".into(),
                    n => format!("Selected {n} objects. Drag any of them to move them together, Q/E to turn them, Delete to remove."),
                };
            }
        }
        ui.marquee = None;
        ui.active_handle = None;
    }
}

fn selection_status(editor: &Editor) -> String {
    match editor.selected().len() {
        0 => "Nothing selected.".into(),
        1 => "1 object selected. Shift+click more to add them.".into(),
        n => format!("{n} objects selected. Drag any of them to move them together."),
    }
}

/// Unlocked objects whose middle is inside the screen rectangle a..b.
fn objects_in_box(
    editor: &Editor,
    cams: &Query<(&Camera, &GlobalTransform), With<FlyCam>>,
    ui: &UiState,
    a: Vec2,
    b: Vec2,
) -> Vec<ObjectId> {
    let (Some(doc), Some((camera, gt))) = (editor.doc.as_ref(), cams.iter().next()) else {
        return vec![];
    };
    let (lo, hi) = (a.min(b), a.max(b));
    doc.objects
        .iter()
        .filter(|o| !o.locked)
        .filter(|o| ui.show_triggers || !matches!(&o.kind, ObjectKind::Brush(b) if crate::scene::is_translucent_class(b.class.as_deref())))
        .filter(|o| {
            camera
                .world_to_viewport(gt, to_bevy(object_bounds(o).center()))
                .is_ok_and(|p| p.x >= lo.x && p.x <= hi.x && p.y >= lo.y && p.y <= hi.y)
        })
        .map(|o| o.id)
        .collect()
}

pub fn keyboard_shortcuts(
    keys: Res<ButtonInput<KeyCode>>,
    buttons: Res<ButtonInput<MouseButton>>,
    mut editor: ResMut<Editor>,
    mut ui: ResMut<UiState>,
) {
    if ui.keyboard_busy || buttons.pressed(MouseButton::Right) {
        return;
    }
    let ctrl = keys.pressed(KeyCode::ControlLeft) || keys.pressed(KeyCode::ControlRight);
    let shift = keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight);
    let jp = |k| keys.just_pressed(k);

    if ctrl && jp(KeyCode::KeyZ) {
        if shift {
            editor.redo()
        } else {
            editor.undo()
        }
    } else if ctrl && jp(KeyCode::KeyY) {
        editor.redo();
    } else if ctrl && jp(KeyCode::KeyS) {
        if let Err(e) = editor.save() {
            editor.status = format!("Save failed: {e}");
        }
    } else if ctrl && jp(KeyCode::KeyD) {
        editor.duplicate_selected();
    } else if ctrl && jp(KeyCode::KeyC) {
        editor.copy_selected();
    } else if ctrl && jp(KeyCode::KeyX) {
        editor.copy_selected();
        editor.delete_selected();
    } else if ctrl && jp(KeyCode::KeyV) {
        let at = ui.hover_point.filter(|_| !ui.pointer_over_ui);
        editor.paste(at);
    } else if ctrl && jp(KeyCode::KeyG) {
        if shift {
            editor.ungroup_selected();
        } else {
            editor.group_selected();
        }
    } else if !ctrl && jp(KeyCode::KeyH) {
        editor.set_hole(true);
    } else if !ctrl && jp(KeyCode::KeyS) {
        editor.set_hole(false);
    } else if !ctrl && jp(KeyCode::KeyD) {
        editor.drop_to_floor();
    } else if jp(KeyCode::KeyC) || jp(KeyCode::BracketLeft) || jp(KeyCode::BracketRight) {
        // cutaway: C toggles, [ and ] lower and raise it
        let top = editor.doc.as_ref().map(|d| d.settings.bounds.max.z).unwrap_or(1024.0);
        let bottom = editor.doc.as_ref().map(|d| -d.settings.ground_depth).unwrap_or(0.0);
        ui.cut_height = if jp(KeyCode::KeyC) {
            match ui.cut_height {
                Some(_) => None,
                None => Some(ui.last_cut.clamp(bottom + 16.0, top)),
            }
        } else {
            let step = if jp(KeyCode::BracketLeft) { -32.0 } else { 32.0 };
            Some((ui.cut_height.unwrap_or(ui.last_cut) + step).clamp(bottom + 16.0, top))
        };
        if let Some(z) = ui.cut_height {
            ui.last_cut = z;
        }
        editor.status = match ui.cut_height {
            Some(z) => format!("Cutaway at {z:.0}: everything above is hidden. [ and ] move it, C shows the whole map."),
            None => "Showing the whole map.".into(),
        };
    } else if [KeyCode::ArrowLeft, KeyCode::ArrowRight, KeyCode::ArrowUp, KeyCode::ArrowDown, KeyCode::PageUp, KeyCode::PageDown]
        .iter()
        .any(|k| jp(*k))
    {
        // nudge by one grid step, relative to how the map is turned on screen
        let g = editor.grid().max(1.0) * if shift { 4.0 } else { 1.0 };
        let yaw = ui.view.map(|v| v.1.yaw).unwrap_or(90.0);
        // "up" on screen, snapped to the nearest map axis
        let quarter = (yaw / 90.0).round() * 90.0;
        let fwd = yellowhammer_core::Angles::yaw(quarter).rotate(SVec3::new(1.0, 0.0, 0.0));
        let right = SVec3::new(fwd.y, -fwd.x, 0.0);
        let round = |v: SVec3| SVec3::new(v.x.round(), v.y.round(), v.z.round());
        let delta = if jp(KeyCode::PageUp) || (ctrl && jp(KeyCode::ArrowUp)) {
            SVec3::new(0.0, 0.0, g)
        } else if jp(KeyCode::PageDown) || (ctrl && jp(KeyCode::ArrowDown)) {
            SVec3::new(0.0, 0.0, -g)
        } else if jp(KeyCode::ArrowUp) {
            round(fwd) * g
        } else if jp(KeyCode::ArrowDown) {
            round(fwd) * -g
        } else if jp(KeyCode::ArrowRight) {
            round(right) * g
        } else {
            round(right) * -g
        };
        editor.nudge(delta);
    } else if ctrl && jp(KeyCode::KeyA) {
        let ids: Vec<ObjectId> = editor
            .doc
            .as_ref()
            .map(|d| d.objects.iter().filter(|o| !o.locked).map(|o| o.id).collect())
            .unwrap_or_default();
        editor.select_many(&ids, false);
        editor.status = format!("Selected all {} movable objects.", ids.len());
    } else if jp(KeyCode::Delete) || jp(KeyCode::Backspace) {
        editor.delete_selected();
    } else if jp(KeyCode::Escape) && ui.pilot.is_some() {
        ui.pilot = None;
        editor.status = "Camera set. Press Compile & Play to see it in game.".into();
    } else if jp(KeyCode::Escape) {
        editor.select(None);
        ui.dragging = None;
    } else if jp(KeyCode::KeyF) {
        ui.focus_request = true;
    } else if jp(KeyCode::KeyT) {
        ui.top_view_request = true;
    } else if jp(KeyCode::KeyV) {
        ui.angled_view_request = true;
    } else if jp(KeyCode::KeyG) {
        editor.snap = !editor.snap;
        editor.status = if editor.snap {
            "Grid snapping on".into()
        } else {
            "Grid snapping off".into()
        };
    } else if jp(KeyCode::F9) {
        ui.show_compile = true;
    } else if !ctrl && (jp(KeyCode::KeyQ) || jp(KeyCode::KeyE)) {
        let step = if shift { 90.0 } else { 15.0 };
        let dir = if jp(KeyCode::KeyQ) { 1.0 } else { -1.0 };
        editor.rotate_selected(step * dir);
    }
}

pub fn draw_overlays(mut gizmos: Gizmos, mut xray: Gizmos<XRay>, editor: Res<Editor>, ui: Res<UiState>) {
    let Some(doc) = &editor.doc else { return };
    let b = doc.settings.bounds;

    // floor grid every 128 units, stronger every 1024
    let step = 128.0;
    let mut x = (b.min.x / step).ceil() * step;
    while x <= b.max.x {
        let c = if (x / 1024.0).fract() == 0.0 {
            Color::srgba(1.0, 1.0, 1.0, 0.18)
        } else {
            Color::srgba(1.0, 1.0, 1.0, 0.06)
        };
        gizmos.line(to_bevy(SVec3::new(x, b.min.y, 0.5)), to_bevy(SVec3::new(x, b.max.y, 0.5)), c);
        x += step;
    }
    let mut y = (b.min.y / step).ceil() * step;
    while y <= b.max.y {
        let c = if (y / 1024.0).fract() == 0.0 {
            Color::srgba(1.0, 1.0, 1.0, 0.18)
        } else {
            Color::srgba(1.0, 1.0, 1.0, 0.06)
        };
        gizmos.line(to_bevy(SVec3::new(b.min.x, y, 0.5)), to_bevy(SVec3::new(b.max.x, y, 0.5)), c);
        y += step;
    }

    // playable area: the floor plan's outline at floor and sky height
    let fp = doc.settings.plan_outline();
    let c = Color::srgba(0.4, 0.8, 1.0, 0.45);
    for poly in std::iter::once(&fp.outline).chain(&fp.holes) {
        for i in 0..poly.len() {
            let (p, q) = (poly[i], poly[(i + 1) % poly.len()]);
            for z in [1.0, b.max.z] {
                gizmos.line(to_bevy(SVec3::new(p.0, p.1, z)), to_bevy(SVec3::new(q.0, q.1, z)), c);
            }
            gizmos.line(to_bevy(SVec3::new(p.0, p.1, 1.0)), to_bevy(SVec3::new(p.0, p.1, b.max.z)), c);
        }
    }

    // every cut-out gets a faint outline, so you can find the ones buried
    // in walls and under the ground
    let hole_color = Color::srgba(0.42, 0.77, 1.0, 0.55);
    let cut = crate::geometry::cut();
    for o in doc.objects.iter().filter(|o| o.is_hole()) {
        if cut.is_some_and(|z| object_bounds(o).min.z >= z) {
            // wholly above the cutaway, like the walls it's in
            continue;
        }
        if !editor.is_selected(o.id) {
            draw_wire(&mut gizmos, o, hole_color);
        }
        // ...and a fainter one that shows through whatever is in front
        let c = if editor.is_selected(o.id) { Color::srgba(1.0, 0.72, 0.25, 0.5) } else { hole_color.with_alpha(0.2) };
        draw_wire(&mut xray, o, c);
    }
    // where rooms and tunnels will put their own lights
    for o in editor.selected().iter().filter_map(|id| doc.get(*id)) {
        for p in yellowhammer_core::lights::auto_light_positions(doc, o) {
            gizmos.sphere(Isometry3d::from_translation(to_bevy(p)), 8.0, Color::srgb(1.0, 0.93, 0.6));
        }
    }
    // the rest of a multiple selection
    for o in editor.multi.iter().filter_map(|id| doc.get(*id)) {
        draw_outline(&mut gizmos, o, Color::srgb(1.0, 0.6, 0.15));
    }
    // selection (not the camera you're looking through)
    if let Some(o) = editor.selection.filter(|id| ui.pilot != Some(*id)).and_then(|id| doc.get(id)) {
        draw_outline(&mut gizmos, o, Color::srgb(0.96, 0.71, 0.25));
        if !matches!(o.kind, ObjectKind::Brush(_)) {
            // which way a prop, spawn or camera faces
            let bb = object_bounds(o);
            let c = to_bevy(SVec3::new(o.transform.origin.x, o.transform.origin.y, bb.max.z + 8.0));
            let f = o.transform.angles.rotate(SVec3::new(1.0, 0.0, 0.0));
            let len = (bb.size().x.max(bb.size().y) / 2.0 + 48.0) as f32;
            gizmos.arrow(c, c + to_bevy(f).normalize_or_zero() * len, Color::srgb(1.0, 0.3, 0.2));
        }
    }

    // selected lights: rings on the floor below them at half strength and
    // at their full reach, in the light's colour
    for o in editor.selected().iter().filter_map(|id| doc.get(*id)) {
        let ObjectKind::Entity(e) = &o.kind else { continue };
        if !matches!(e.classname.as_str(), "light" | "light_spot") {
            continue;
        }
        let p = yellowhammer_core::lights::LightParams::read(&e.keyvalues);
        let [r, g, b] = p.color;
        let c = Color::srgb_u8(r, g, b);
        let at = o.transform.origin;
        let floor = to_bevy(SVec3::new(at.x, at.y, 1.0));
        let flat = Isometry3d::new(floor, Quat::from_rotation_x(std::f32::consts::FRAC_PI_2));
        gizmos.circle(flat, (p.reach * 0.4) as f32, c);
        gizmos.circle(flat, p.reach as f32, c.with_alpha(0.35));
        gizmos.line(to_bevy(at), floor, c.with_alpha(0.5));
    }

    // payload track: a line through its nodes, rings at the checkpoints
    {
        let track_color = Color::srgb(0.95, 0.6, 0.15);
        let nodes: Vec<(&str, SVec3, Option<&str>)> = doc
            .objects
            .iter()
            .filter_map(|o| match &o.kind {
                ObjectKind::Entity(e) if e.classname == "path_track" => Some((e.get("targetname")?, o.transform.origin, e.get("target"))),
                _ => None,
            })
            .collect();
        let checkpoints: Vec<&str> = doc
            .objects
            .iter()
            .filter_map(|o| match &o.kind {
                ObjectKind::Entity(e) if e.classname == "team_train_watcher" => Some(e),
                _ => None,
            })
            .flat_map(|e| e.keyvalues.iter().filter(|(k, _)| k.starts_with("linked_pathtrack_")).map(|(_, v)| v.as_str()))
            .collect();
        for (name, at, target) in &nodes {
            if let Some(next) = target.and_then(|t| nodes.iter().find(|n| n.0 == t)) {
                gizmos.line(to_bevy(*at), to_bevy(next.1), track_color);
                // a second rail so the track reads from above
                let d = next.1 - *at;
                let side = SVec3::new(-d.y, d.x, 0.0).normalized() * 12.0;
                gizmos.line(to_bevy(*at + side), to_bevy(next.1 + side), track_color.with_alpha(0.5));
            }
            if checkpoints.contains(name) {
                let flat = Isometry3d::new(to_bevy(*at), Quat::from_rotation_x(std::f32::consts::FRAC_PI_2));
                gizmos.circle(flat, 56.0, Color::srgb(1.0, 0.85, 0.2));
                gizmos.circle(flat, 64.0, Color::srgb(1.0, 0.85, 0.2));
            }
        }
    }

    // cameras: a little frustum showing what they see
    for o in doc.objects.iter().filter(|o| o.is_camera()) {
        if ui.pilot == Some(o.id) {
            continue;
        }
        let color = if o.is_intro_camera() {
            Color::srgb(1.0, 0.8, 0.2)
        } else {
            Color::srgb(0.75, 0.8, 0.9)
        };
        draw_frustum(&mut gizmos, o.transform.origin, o.transform.angles, o.camera_fov(), color);
    }
    if let (Some(p @ Placeable::Entity(_)), Some(at), false) = (&ui.dragging, ui.drop_origin, ui.pointer_over_ui) {
        if let Some(obj) = make_placeable(p, at).filter(|o| o.is_camera()) {
            draw_frustum(
                &mut gizmos,
                obj.transform.origin,
                obj.transform.angles,
                obj.camera_fov(),
                Color::srgb(0.3, 1.0, 0.4),
            );
        }
    }

    // material drag: outline the shape that would be painted
    if let (Some(Placeable::Material(_)), Some((id, _))) = (&ui.dragging, ui.hover_target) {
        if let Some(o) = doc.get(id) {
            if !ui.pointer_over_ui {
                draw_box(&mut gizmos, &object_bounds(o).expanded(3.0), Color::srgb(0.3, 1.0, 0.4));
            }
        }
    }

    // drop preview while dragging from the explorer
    if let (Some(p), Some(at)) = (
        &ui.dragging,
        ui.drop_origin
            .or(ui.hover_point)
            .filter(|_| !matches!(ui.dragging, Some(Placeable::Material(_)))),
    ) {
        if !ui.pointer_over_ui {
            match placed_object(p, at, ui.drop_yaw) {
                Some(obj) if matches!(obj.kind, ObjectKind::Brush(_)) => {
                    let c = if obj.is_hole() { Color::srgb(0.42, 0.77, 1.0) } else { Color::srgb(0.3, 1.0, 0.4) };
                    draw_wire(&mut gizmos, &obj, c);
                }
                Some(obj) => draw_box(&mut gizmos, &object_bounds(&obj), Color::srgb(0.3, 1.0, 0.4)),
                None => {
                    gizmos.sphere(Isometry3d::from_translation(to_bevy(at)), 24.0, Color::srgb(0.3, 1.0, 0.4));
                }
            }
        }
    }
}

/// Camera pyramid: apex at the camera, a 16:9 frame in front of it and a
/// tick on top so you can tell which way is up.
fn draw_frustum(g: &mut Gizmos, origin: SVec3, angles: yellowhammer_core::Angles, fov: f64, c: Color) {
    let rot = camera_rotation(angles);
    let apex = to_bevy(origin);
    let depth = 96.0;
    let half_h = (source_vertical_fov(fov) / 2.0).tan() * depth;
    let half_w = half_h * 16.0 / 9.0;
    let corner = |x: f32, y: f32| apex + rot * Vec3::new(x * half_w, y * half_h, -depth);
    let cs = [corner(-1.0, -1.0), corner(1.0, -1.0), corner(1.0, 1.0), corner(-1.0, 1.0)];
    for i in 0..4 {
        g.line(apex, cs[i], c);
        g.line(cs[i], cs[(i + 1) % 4], c);
    }
    let top = apex + rot * Vec3::new(0.0, half_h * 1.35, -depth);
    g.line(cs[2], top, c);
    g.line(cs[3], top, c);
}

/// The edges of a brush's own shape (before any cutting), following its turn.
fn draw_wire<G: GizmoConfigGroup>(g: &mut Gizmos<G>, o: &MapObject, c: Color) {
    for solid in o.world_solids() {
        for f in &solid.faces {
            let pts = solid.face_points(f);
            for i in 0..pts.len() {
                let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
                // each edge belongs to two faces: draw it once
                if (a.x, a.y, a.z) < (b.x, b.y, b.z) {
                    g.line(to_bevy(a), to_bevy(b), c);
                }
            }
        }
    }
}

/// Selection outline: the shape's own edges for brushes (so a turned wall
/// gets a turned outline), a box for everything else.
fn draw_outline(g: &mut Gizmos, o: &MapObject, c: Color) {
    match &o.kind {
        ObjectKind::Brush(b) if b.shape.solids().len() <= 12 => draw_wire(g, o, c),
        _ => draw_box(g, &object_bounds(o).expanded(2.0), c),
    }
}

fn draw_box(g: &mut Gizmos, b: &Aabb, c: Color) {
    let size = to_bevy(b.size()).abs();
    let t = Transform::from_translation(to_bevy(b.center())).with_scale(size.max(Vec3::splat(0.5)));
    g.cuboid(t, c);
}

#[cfg(test)]
mod tests {
    use super::*;
    use yellowhammer_core::wizard::{generate, WizardConfig};

    /// The bug report: with the camera inside a spawn room, drops landed on
    /// the room's invisible respawn trigger at the camera position.
    #[test]
    fn drops_inside_a_spawn_room_land_on_the_floor() {
        let doc = generate(&WizardConfig::default());
        let room = doc.objects.iter().find(|o| o.classname() == "func_respawnroom").unwrap();
        let bb = object_bounds(room);
        let cam = SVec3::new(bb.center().x, bb.center().y, bb.max.z - 20.0);
        let down = SVec3::new(0.3, 0.2, -1.0).normalized();
        let h = picking::surface(&doc, cam, down).expect("hits something");
        let (id, hit, n) = (h.id, h.point, h.normal);
        assert_eq!(
            doc.get(id.expect("hit a real object, not the fallback plane")).unwrap().name,
            "Floor"
        );
        assert!(hit.z.abs() < 1e-6, "should land on the floor, landed at z={}", hit.z);
        assert!(n.z > 0.9);
        let at = placement(&doc, &Placeable::Shape("crate"), hit, n, None, 16.0).0;
        assert!(at.z.abs() < 1e-6);
    }

    #[test]
    fn drops_against_a_wall_are_pushed_out_and_rest_on_the_floor() {
        let doc = generate(&WizardConfig::default());
        let room = doc.objects.iter().find(|o| o.classname() == "func_respawnroom").unwrap();
        let bb = object_bounds(room);
        let cam = SVec3::new(bb.center().x, bb.center().y, 100.0);
        // look sideways at the room's +Y side wall
        let h = picking::surface(&doc, cam, SVec3::new(0.0, 1.0, 0.0)).unwrap();
        let (hit, n) = (h.point, h.normal);
        assert!(n.y < -0.9, "hit the inside of the side wall, normal {n:?}");
        let at = placement(&doc, &Placeable::Shape("crate"), hit, n, None, 16.0).0;
        let placed = make_placeable(&Placeable::Shape("crate"), at).unwrap();
        let pb = object_bounds(&placed);
        assert!(pb.max.y <= hit.y + 1e-6, "crate pokes into the wall: {} > {}", pb.max.y, hit.y);
        assert!(at.z.abs() < 1e-6, "crate should sit on the floor, z={}", at.z);
    }

    #[test]
    fn locked_floor_can_be_painted_and_keeps_its_hidden_faces() {
        let doc = generate(&WizardConfig::default());
        let mut editor = Editor::new();
        editor.set_doc(doc, None);
        let floor = editor.doc.as_ref().unwrap().objects.iter().find(|o| o.name == "Floor").unwrap().id;
        assert!(paint_brush(&mut editor, floor, "wood/wood_floor001", None));
        let o = editor.doc.as_ref().unwrap().get(floor).unwrap();
        let ObjectKind::Brush(b) = &o.kind else { panic!() };
        assert!(o.locked, "still locked against moving");
        assert_eq!(b.materials.for_role(FaceRole::Top), "wood/wood_floor001");
        assert_eq!(b.materials.for_role(FaceRole::Bottom), yellowhammer_core::catalog::mat::NODRAW);
        // one face only
        let wall = editor
            .doc
            .as_ref()
            .unwrap()
            .objects
            .iter()
            .find(|o| o.name == "Spawn side wall")
            .unwrap()
            .id;
        paint_brush(&mut editor, wall, "brick/brickwall001", Some(FaceRole::NegY));
        let ObjectKind::Brush(b) = &editor.doc.as_ref().unwrap().get(wall).unwrap().kind else {
            panic!()
        };
        assert_eq!(b.materials.for_role(FaceRole::NegY), "brick/brickwall001");
        assert_ne!(b.materials.for_role(FaceRole::PosY), "brick/brickwall001");
    }

    #[test]
    fn camera_angles_roundtrip_and_match_source_forward() {
        for a in [
            yellowhammer_core::Angles::new(20.0, 135.0, 0.0),
            yellowhammer_core::Angles::new(-30.0, -60.0, 0.0),
            yellowhammer_core::Angles::new(0.0, 0.0, 0.0),
        ] {
            let (yaw, pitch) = flycam_from_angles(a);
            let back = angles_from_flycam(yaw, pitch);
            assert!(
                (back.pitch - a.pitch).abs() < 1e-3 && (back.yaw - a.yaw).abs() < 1e-3,
                "{a:?} -> {back:?}"
            );
            let fwd = camera_rotation(a) * Vec3::NEG_Z;
            let want = to_bevy(a.forward()).normalize();
            assert!((fwd - want).length() < 1e-4, "{fwd:?} vs {want:?}");
        }
        // fov 90 at 4:3 is about 73.7 degrees vertically
        assert!((source_vertical_fov(90.0).to_degrees() - 73.74).abs() < 0.01);
    }

    #[test]
    fn intro_camera_from_view_replaces_nothing_and_selects_existing() {
        let mut editor = Editor::new();
        editor.set_doc(generate(&WizardConfig::default()), None);
        let mut ui = UiState::default();
        let existing = editor
            .doc
            .as_ref()
            .unwrap()
            .objects
            .iter()
            .find(|o| o.is_intro_camera())
            .unwrap()
            .id;
        intro_camera_from_view(&mut editor, &mut ui);
        assert_eq!(ui.pilot, Some(existing));

        // without one, it's created at the current view
        let d = editor.doc.as_mut().unwrap();
        d.remove(existing);
        ui.pilot = None;
        ui.view = Some((SVec3::new(100.0, 200.0, 300.0), yellowhammer_core::Angles::new(15.0, 45.0, 0.0)));
        intro_camera_from_view(&mut editor, &mut ui);
        let cams: Vec<_> = editor
            .doc
            .as_ref()
            .unwrap()
            .objects
            .iter()
            .filter(|o| o.is_intro_camera())
            .collect();
        assert_eq!(cams.len(), 1);
        assert_eq!(cams[0].transform.origin, SVec3::new(100.0, 200.0, 300.0));
        assert_eq!(cams[0].transform.angles, yellowhammer_core::Angles::new(15.0, 45.0, 0.0));
    }

    #[test]
    fn dropping_a_second_intro_camera_demotes_the_first() {
        let mut editor = Editor::new();
        editor.set_doc(generate(&WizardConfig::default()), None);
        drop_item(
            &mut editor,
            &Placeable::Entity("intro_camera"),
            SVec3::new(-500.0, 300.0, 0.0),
            0.0,
            None,
            None,
        );
        let doc = editor.doc.as_ref().unwrap();
        let intros: Vec<_> = doc.objects.iter().filter(|o| o.is_intro_camera()).collect();
        assert_eq!(intros.len(), 1);
        assert_eq!(Some(intros[0].id), editor.selection);
        assert_eq!(intros[0].transform.origin.z, 192.0, "placed at eye height above the drop point");
        assert!(doc.objects.iter().any(|o| o.is_camera() && o.name == "Spectator camera"));
    }

    #[test]
    fn multiple_selection_moves_turns_copies_and_deletes_together() {
        let mut editor = Editor::new();
        editor.set_doc(generate(&WizardConfig::default()), None);
        let ramps: Vec<ObjectId> = editor
            .doc
            .as_ref()
            .unwrap()
            .objects
            .iter()
            .filter(|o| o.name == "Hill ramp")
            .map(|o| o.id)
            .collect();
        let floor = editor.doc.as_ref().unwrap().objects.iter().find(|o| o.name == "Floor").unwrap().id;
        editor.select_many(&ramps, false);
        editor.toggle_selected(floor);
        assert_eq!(editor.selected().len(), 5);
        assert_eq!(editor.movable_selected().len(), 4, "the locked floor doesn't move");
        // toggling again removes it
        editor.toggle_selected(floor);
        assert!(!editor.is_selected(floor));

        // turning 90 degrees about the middle swaps the ramps' places
        let before: Vec<SVec3> = ramps
            .iter()
            .map(|id| editor.doc.as_ref().unwrap().get(*id).unwrap().transform.origin)
            .collect();
        editor.rotate_selected(90.0);
        let after: Vec<SVec3> = ramps
            .iter()
            .map(|id| editor.doc.as_ref().unwrap().get(*id).unwrap().transform.origin)
            .collect();
        for b in &before {
            let turned = SVec3::new(-b.y, b.x, b.z);
            assert!(after.iter().any(|a| (*a - turned).length() < 0.01), "{turned:?} not in {after:?}");
        }
        editor.undo();
        assert_eq!(
            ramps
                .iter()
                .map(|id| editor.doc.as_ref().unwrap().get(*id).unwrap().transform.origin)
                .collect::<Vec<_>>(),
            before
        );

        // duplicating selects the copies; deleting removes them all
        let n = editor.doc.as_ref().unwrap().objects.len();
        editor.select_many(&ramps, false);
        editor.duplicate_selected();
        assert_eq!(editor.doc.as_ref().unwrap().objects.len(), n + 4);
        assert_eq!(editor.selected().len(), 4);
        assert!(editor.selected().iter().all(|id| !ramps.contains(id)));
        editor.delete_selected();
        assert_eq!(editor.doc.as_ref().unwrap().objects.len(), n);
        assert!(editor.selected().is_empty());
    }

    #[test]
    fn drops_on_raised_platforms_stay_on_top() {
        let doc = generate(&WizardConfig::default()); // central hill, 48 units high
        let h = picking::surface(&doc, SVec3::new(10.0, 300.0, 1000.0), SVec3::new(0.0, 0.0, -1.0)).unwrap();
        let (id, hit, n) = (h.id, h.point, h.normal);
        assert_eq!(doc.get(id.unwrap()).unwrap().name, "Hill platform");
        let at = placement(&doc, &Placeable::Prop("models/props_farm/tree001.mdl".into()), hit, n, None, 16.0).0;
        assert!((at.z - 48.0).abs() < 1e-6, "z={}", at.z);
    }

    #[test]
    fn clicks_prefer_solid_objects_over_trigger_volumes() {
        let doc = generate(&WizardConfig::default());
        // looking straight down at the capture point: the capture zone trigger
        // is nearer, but the hill platform should be offered first
        let hits = picking::select_candidates(&doc, SVec3::new(0.0, 100.0, 2000.0), SVec3::new(0.0, 0.0, -1.0), true);
        assert!(hits.len() >= 2);
        assert!(!hits[0].trigger);
        assert!(hits.iter().any(|h| h.trigger));
    }
    fn empty_map() -> Editor {
        let mut editor = Editor::new();
        let mut doc = generate(&WizardConfig::default());
        doc.objects.retain(|o| o.group != "Layout");
        editor.set_doc(doc, None);
        editor
    }

    #[test]
    fn doors_go_into_the_wall_they_are_dropped_on() {
        let mut editor = empty_map();
        drop_item(&mut editor, &Placeable::Shape("room"), SVec3::new(0.0, 800.0, 0.0), 0.0, None, None);
        let room = editor.selection.unwrap();
        // the room's -Y wall, seen from outside: its face is at y = 800 - 192, normal -Y
        let hit = SVec3::new(37.0, 608.0, 90.0);
        let n = SVec3::new(0.0, -1.0, 0.0);
        let doc = editor.doc.as_ref().unwrap();
        let (at, yaw) = placement(doc, &Placeable::Shape("door"), hit, n, Some(room), 16.0);
        assert_eq!(at, SVec3::new(32.0, 608.0, 0.0), "snapped along the wall, on the wall's face, at its foot");
        assert_eq!(yaw, 180.0, "its through-wall axis points out of the wall");
        // a window stays at the height it was dropped
        let (at, _) = placement(doc, &Placeable::Shape("window"), hit, n, Some(room), 16.0);
        assert_eq!(at.z, 64.0);
        // dropped, the door cuts the wall in three and isn't solid itself
        drop_item(&mut editor, &Placeable::Shape("door"), SVec3::new(32.0, 608.0, 0.0), 180.0, Some(room), None);
        let doc = editor.doc.as_ref().unwrap();
        let holes = yellowhammer_core::carve::holes(doc);
        assert_eq!(holes.len(), 1);
        assert_eq!(yellowhammer_core::carve::resolved(doc, doc.get(room).unwrap(), &holes).len(), 5 + 2);
        // on a wall running the other way the door turns with it
        let (_, yaw) = placement(doc, &Placeable::Shape("door"), SVec3::new(256.0, 800.0, 50.0), SVec3::new(1.0, 0.0, 0.0), Some(room), 16.0);
        assert_eq!(yaw, 270.0);
    }

    #[test]
    fn pits_sink_in_and_give_flat_maps_ground() {
        let mut editor = Editor::new();
        let mut doc = generate(&WizardConfig {
            ground_depth: 0.0,
            ..Default::default()
        });
        doc.objects.retain(|o| o.group != "Layout");
        editor.set_doc(doc, None);
        let doc = editor.doc.as_ref().unwrap();
        let (at, _) = placement(doc, &Placeable::Shape("pit"), SVec3::new(403.0, 290.0, 0.0), SVec3::UP, None, 16.0);
        assert_eq!(at, SVec3::new(400.0, 288.0, -128.0));
        drop_item(&mut editor, &Placeable::Shape("pit"), at, 0.0, None, None);
        let doc = editor.doc.as_ref().unwrap();
        assert_eq!(doc.settings.ground_depth, yellowhammer_core::ground::DEFAULT_DEPTH);
        assert!(yellowhammer_core::validate::validate(doc).iter().all(|i| i.severity != yellowhammer_core::validate::Severity::Error));
        // one undo takes back both the pit and the ground
        editor.undo();
        assert_eq!(editor.doc.as_ref().unwrap().settings.ground_depth, 0.0);
    }

    #[test]
    fn groups_select_copy_and_split_together() {
        let mut editor = empty_map();
        drop_item(&mut editor, &Placeable::Shape("block"), SVec3::new(0.0, 600.0, 0.0), 0.0, None, None);
        let a = editor.selection.unwrap();
        drop_item(&mut editor, &Placeable::Shape("block"), SVec3::new(200.0, 600.0, 0.0), 0.0, None, None);
        let b = editor.selection.unwrap();
        editor.select_many(&[a, b], false);
        editor.group_selected();
        // clicking one selects both; Alt+click (select_single) reaches inside
        editor.select(Some(a));
        assert_eq!(editor.selected().len(), 2);
        editor.select_single(Some(a));
        assert_eq!(editor.selected().len(), 1);
        // copies of a group are a new group of their own
        editor.select(Some(b));
        editor.copy_selected();
        editor.paste(Some(SVec3::new(100.0, -600.0, 0.0)));
        let copies = editor.selected();
        assert_eq!(copies.len(), 2);
        let doc = editor.doc.as_ref().unwrap();
        let set = |id| doc.get(id).unwrap().set;
        assert!(set(copies[0]) != 0 && set(copies[0]) == set(copies[1]) && set(copies[0]) != set(a));
        // pasted centred on the cursor
        let mid = (doc.get(copies[0]).unwrap().transform.origin + doc.get(copies[1]).unwrap().transform.origin) * 0.5;
        assert_eq!((mid.x, mid.y), (100.0, -600.0));
        editor.ungroup_selected();
        editor.select(Some(copies[0]));
        assert_eq!(editor.selected().len(), 1);
    }

    #[test]
    fn holes_toggle_and_things_drop_onto_what_is_below() {
        let mut editor = empty_map();
        drop_item(&mut editor, &Placeable::Shape("raised_ground"), SVec3::new(0.0, 700.0, 0.0), 0.0, None, None);
        drop_item(&mut editor, &Placeable::Shape("block"), SVec3::new(0.0, 700.0, 400.0), 0.0, None, None);
        let block = editor.selection.unwrap();
        // (the viewport hasn't drawn anything in a test, so picking uses plain shapes)
        editor.drop_to_floor();
        assert_eq!(editor.doc.as_ref().unwrap().get(block).unwrap().transform.origin.z, 128.0, "rests on the raised ground");
        assert_eq!(editor.selection_is_hole(), Some(false));
        editor.set_hole(true);
        assert_eq!(editor.selection_is_hole(), Some(true));
        editor.set_hole(false);
        assert!(!editor.doc.as_ref().unwrap().get(block).unwrap().is_hole());
        // lining two things up
        drop_item(&mut editor, &Placeable::Shape("block"), SVec3::new(300.0, -500.0, 0.0), 0.0, None, None);
        let other = editor.selection.unwrap();
        editor.select_many(&[block, other], false);
        editor.align_selected(2, -1);
        let doc = editor.doc.as_ref().unwrap();
        assert_eq!(doc.get(block).unwrap().transform.origin.z, doc.get(other).unwrap().transform.origin.z);
    }
    #[test]
    fn a_door_goes_where_its_room_goes() {
        let mut editor = empty_map();
        drop_item(&mut editor, &Placeable::Shape("room"), SVec3::new(0.0, 800.0, 0.0), 0.0, None, None);
        let room = editor.selection.unwrap();
        drop_item(&mut editor, &Placeable::Shape("door"), SVec3::new(32.0, 608.0, 0.0), 180.0, Some(room), None);
        let door = editor.selection.unwrap();
        // a pit beside the room cuts only the ground, so it stays where it is
        drop_item(&mut editor, &Placeable::Shape("pit"), SVec3::new(900.0, 0.0, -128.0), 0.0, None, None);
        let pit = editor.selection.unwrap();
        let at = |e: &Editor, id| e.doc.as_ref().unwrap().get(id).unwrap().transform;
        let pit_at = at(&editor, pit);

        editor.select(Some(room));
        assert_eq!(editor.riders(&[room]), vec![door]);
        assert_eq!(editor.selected(), vec![room], "the door isn't selected, it just comes along");
        editor.nudge(SVec3::new(64.0, -32.0, 0.0));
        assert_eq!(at(&editor, door).origin, SVec3::new(96.0, 576.0, 0.0));
        // a quarter turn swings the door round the room's middle
        editor.rotate_selected(90.0);
        let room_at = at(&editor, room).origin;
        assert_eq!(at(&editor, door).origin, SVec3::new(room_at.x + 192.0, room_at.y + 32.0, 0.0));
        assert_eq!(at(&editor, door).angles.yaw, 270.0);
        let doc = editor.doc.as_ref().unwrap();
        let holes = yellowhammer_core::carve::holes(doc);
        assert_eq!(yellowhammer_core::carve::resolved(doc, doc.get(room).unwrap(), &holes).len(), 7, "still cutting the same wall");
        assert_eq!(at(&editor, pit), pit_at);

        // a copy of the room has a door of its own
        let before = editor.doc.as_ref().unwrap().objects.len();
        editor.duplicate_selected();
        assert_eq!(editor.doc.as_ref().unwrap().objects.len(), before + 2);
        assert_eq!(editor.selected().len(), 1, "only the room's copy is selected");
        // and deleting it takes that door with it
        editor.delete_selected();
        assert_eq!(editor.doc.as_ref().unwrap().objects.len(), before);
        // a door on its own moves on its own
        editor.select(Some(door));
        editor.nudge(SVec3::new(0.0, 0.0, 16.0));
        assert_eq!(at(&editor, room).origin, room_at);
    }
}
