//! Handles drawn on the selected object, TinkerCAD style: squares on the
//! base to resize, a square on top for the height, an arrow above to lift and
//! a round handle to turn. Sizes are shown while you hover or drag.
//!
//! This module works out where the handles are on screen and which one the
//! cursor is over; the pointer code does the dragging and the UI draws them.
//! Every handle has a non-drag equivalent (the Size, Position and Rotation
//! fields, arrow keys, Q/E, PageUp/PageDown).

use crate::scene::{object_bounds, to_bevy};
use crate::state::{Editor, UiState};
use crate::viewport::FlyCam;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use yellowhammer_core::document::{MapObject, ObjectKind};
use yellowhammer_core::geom::{Angles, Vec3 as SVec3};
use yellowhammer_core::shapes::Shape;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HandleKind {
    /// Resize along X and/or Y. Each is -1, 0 or +1: which side is being
    /// pulled. The opposite side (or corner) stays where it is.
    Size(i8, i8),
    Height,
    Lift,
    Rotate,
}

#[derive(Debug, Clone, Copy)]
pub struct Handle {
    pub kind: HandleKind,
    /// Position in the window (logical pixels).
    pub screen: Vec2,
}

/// A measurement shown next to the selection.
#[derive(Debug, Clone)]
pub struct Readout {
    pub screen: Vec2,
    pub text: String,
}

/// How close (pixels) the cursor has to be to grab a handle.
pub const GRAB_RADIUS: f32 = 12.0;
/// Resize squares are hidden while the whole shape is narrower than this on
/// screen (they'd sit on top of each other); zoom in to get them back.
pub const MIN_SPREAD: f32 = 56.0;

/// Shapes whose X and Y sizes are tied together.
fn round_only(shape: &Shape) -> bool {
    matches!(shape, Shape::Cylinder { .. })
}

/// A local point (relative to the object's origin, unrotated) in the world.
pub fn local_to_world(o: &MapObject, p: SVec3) -> SVec3 {
    Angles::yaw(o.transform.angles.yaw).rotate(p) + o.transform.origin
}

pub fn fmt_len(v: f64) -> String {
    if (v - v.round()).abs() < 0.05 {
        format!("{}", v.round() as i64)
    } else {
        format!("{v:.1}")
    }
}

/// Works out the handles for the current selection and which one is hovered.
pub fn update_handles(
    windows: Query<&Window, With<PrimaryWindow>>,
    cams: Query<(&Camera, &GlobalTransform), With<FlyCam>>,
    editor: Res<Editor>,
    mut ui: ResMut<UiState>,
) {
    let ui = &mut *ui;
    ui.handles.clear();
    ui.readouts.clear();
    let (Some(doc), Some((camera, gt))) = (editor.doc.as_ref(), cams.iter().next()) else {
        ui.hot_handle = None;
        return;
    };
    if ui.pilot.is_some() || ui.dragging.is_some() || ui.wizard.is_some() {
        ui.hot_handle = None;
        return;
    }
    let project = |p: SVec3| camera.world_to_viewport(gt, to_bevy(p)).ok();
    let cam_pos = crate::scene::to_src(gt.translation());
    let movable = editor.movable_selected();
    let mut handles: Vec<Handle> = Vec::new();
    let add = |kind: HandleKind, screen: Option<Vec2>, handles: &mut Vec<Handle>| {
        if let Some(screen) = screen {
            handles.push(Handle { kind, screen });
        }
    };
    if let [id] = movable[..] {
        if let Some(o) = doc.get(id) {
            let bb = object_bounds(o);
            let pad = ((cam_pos - bb.center()).length() * 0.045).clamp(20.0, 600.0);
            match &o.kind {
                ObjectKind::Brush(b) => {
                    let s = b.shape.size();
                    let (hx, hy) = (s.x / 2.0, s.y / 2.0);
                    let at = |x: f64, y: f64, z: f64| project(local_to_world(o, SVec3::new(x, y, z)));
                    for (sx, sy) in [(-1i8, -1i8), (1, -1), (1, 1), (-1, 1)] {
                        add(HandleKind::Size(sx, sy), at(hx * sx as f64, hy * sy as f64, 0.0), &mut handles);
                    }
                    if !round_only(&b.shape) {
                        for (sx, sy) in [(1i8, 0i8), (-1, 0), (0, 1), (0, -1)] {
                            add(HandleKind::Size(sx, sy), at(hx * sx as f64, hy * sy as f64, 0.0), &mut handles);
                        }
                    }
                    let top = at(0.0, 0.0, s.z);
                    add(HandleKind::Height, top, &mut handles);
                    add(HandleKind::Lift, top.map(|p| p + Vec2::new(0.0, -34.0)), &mut handles);
                    add(HandleKind::Rotate, at(hx + pad, -hy - pad, 0.0), &mut handles);

                    // measurements: shown for the handle in use, or all three when idle
                    let kind = ui.active_handle.or(ui.hot_handle);
                    let text = match kind {
                        Some(HandleKind::Size(sx, 0)) if sx != 0 => format!("Length {}", fmt_len(s.x)),
                        Some(HandleKind::Size(0, _)) => format!("Width {}", fmt_len(s.y)),
                        Some(HandleKind::Size(..)) => format!("{} \u{00d7} {}", fmt_len(s.x), fmt_len(s.y)),
                        Some(HandleKind::Height) => format!("Height {}", fmt_len(s.z)),
                        Some(HandleKind::Lift) => format!("{} off the ground", fmt_len(o.transform.origin.z)),
                        Some(HandleKind::Rotate) => format!("{}\u{00b0}", fmt_len((o.transform.angles.yaw + 180.0).rem_euclid(360.0) - 180.0)),
                        None => format!("{} \u{00d7} {} \u{00d7} {}", fmt_len(s.x), fmt_len(s.y), fmt_len(s.z)),
                    };
                    // under the lowest point of the base on screen
                    let low = [(-hx, -hy), (hx, -hy), (hx, hy), (-hx, hy)]
                        .iter()
                        .filter_map(|(x, y)| at(*x, *y, 0.0))
                        .max_by(|a, b| a.y.total_cmp(&b.y));
                    if let Some(p) = low {
                        // ...and clear of the turn handle when that's down there too
                        let mut screen = p + Vec2::new(0.0, 22.0);
                        let turn = handles.iter().find(|h| h.kind == HandleKind::Rotate).map(|h| h.screen);
                        if let Some(t) = turn.filter(|t| (t.x - screen.x).abs() < 80.0 && (t.y - screen.y).abs() < 24.0) {
                            screen.y = t.y + 30.0;
                        }
                        ui.readouts.push(Readout { screen, text });
                    }
                }
                _ => {
                    let top = project(SVec3::new(bb.center().x, bb.center().y, bb.max.z));
                    add(HandleKind::Lift, top.map(|p| p + Vec2::new(0.0, -30.0)), &mut handles);
                    let r = (bb.size().x.max(bb.size().y) / 2.0).max(16.0) + pad;
                    let side = o.transform.origin + Angles::yaw(o.transform.angles.yaw).rotate(SVec3::new(r, 0.0, 0.0));
                    add(HandleKind::Rotate, project(SVec3::new(side.x, side.y, bb.min.z)), &mut handles);
                    if let Some(HandleKind::Lift) = ui.active_handle.or(ui.hot_handle) {
                        if let Some(p) = top {
                            ui.readouts.push(Readout {
                                screen: p + Vec2::new(0.0, -56.0),
                                text: format!("{} off the ground", fmt_len(o.transform.origin.z)),
                            });
                        }
                    }
                }
            }
        }
    } else if movable.len() > 1 {
        // several things: lift them together
        let all = movable
            .iter()
            .filter_map(|id| doc.get(*id))
            .map(object_bounds)
            .reduce(|a, b| yellowhammer_core::Aabb::new(a.min.min(b.min), a.max.max(b.max)));
        if let Some(bb) = all {
            let top = project(SVec3::new(bb.center().x, bb.center().y, bb.max.z));
            add(HandleKind::Lift, top.map(|p| p + Vec2::new(0.0, -34.0)), &mut handles);
        }
    }
    // Too small on screen to tell the squares apart: keep only lift and turn.
    let squares: Vec<Vec2> = handles.iter().filter(|h| matches!(h.kind, HandleKind::Size(..))).map(|h| h.screen).collect();
    if let Some(first) = squares.first() {
        let (lo, hi) = squares.iter().fold((*first, *first), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
        if (hi - lo).max_element() < MIN_SPREAD && ui.active_handle.is_none() {
            handles.retain(|h| matches!(h.kind, HandleKind::Lift | HandleKind::Rotate));
        }
    }
    ui.handles = handles;

    // which handle is the cursor on? (the one being dragged stays hot)
    if ui.active_handle.is_some() {
        ui.hot_handle = ui.active_handle;
        return;
    }
    let cursor = windows.iter().next().and_then(|w| w.cursor_position());
    ui.hot_handle = match cursor {
        Some(c) if !ui.over_ui(Some(c)) => ui
            .handles
            .iter()
            .map(|h| (h.kind, h.screen.distance(c)))
            .filter(|(_, d)| *d <= GRAB_RADIUS)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|h| h.0),
        _ => None,
    };
}

/// Where a ray comes closest to the vertical line through `(x, y)`: the
/// height on that line. `None` when looking almost straight down it.
pub fn height_on_axis(ray_o: SVec3, ray_d: SVec3, x: f64, y: f64) -> Option<f64> {
    let d = ray_d.normalized();
    let b = d.z;
    let denom = b * b - 1.0;
    if denom.abs() < 0.02 {
        return None;
    }
    let w0 = SVec3::new(x, y, 0.0) - ray_o;
    let t = (b * w0.z - d.dot(w0)) / denom;
    Some(t * b - w0.z)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn height_from_a_sideways_ray() {
        // a ray aimed level at the line x=0,y=0 from 100 units up
        let z = height_on_axis(SVec3::new(-500.0, 0.0, 100.0), SVec3::new(1.0, 0.0, 0.0), 0.0, 0.0).unwrap();
        assert!((z - 100.0).abs() < 1e-6);
        // tilted down 45 degrees from 500 away: meets the line at 100 - 500 = -400
        let z = height_on_axis(SVec3::new(-500.0, 0.0, 100.0), SVec3::new(1.0, 0.0, -1.0), 0.0, 0.0).unwrap();
        assert!((z + 400.0).abs() < 1e-6);
        // straight down: no answer
        assert!(height_on_axis(SVec3::new(10.0, 0.0, 100.0), SVec3::new(0.0, 0.0, -1.0), 0.0, 0.0).is_none());
    }

    #[test]
    fn lengths_read_cleanly() {
        assert_eq!(fmt_len(128.0), "128");
        assert_eq!(fmt_len(12.5), "12.5");
    }
}
