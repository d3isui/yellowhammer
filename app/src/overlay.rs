//! Everything drawn over the 3D view: the handles on the selection and
//! their measurements, the view cube and navigation buttons, the cutaway
//! slider, the hint strip and the first-run tips.

use crate::handles::HandleKind;
use crate::state::{Editor, UiState};
use crate::theme::{self, color, icon};
use bevy::prelude::{Quat, Vec3};
use bevy_egui::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke};
use yellowhammer_core::Vec3 as SVec3;

fn pos(v: bevy::prelude::Vec2) -> Pos2 {
    Pos2::new(v.x, v.y)
}

/// Handles and measurements, painted under the panels and windows.
fn handles(ctx: &egui::Context, vp: Rect, st: &UiState) {
    if st.handles.is_empty() && st.readouts.is_empty() {
        return;
    }
    let painter = ctx.layer_painter(egui::LayerId::background()).with_clip_rect(vp);
    let ink = color::ON_ACCENT;
    for h in &st.handles {
        let hot = st.hot_handle == Some(h.kind);
        let fill = if hot { color::ACCENT } else { Color32::WHITE };
        let c = pos(h.screen);
        match h.kind {
            HandleKind::Size(..) | HandleKind::Height => {
                let half = if hot { 7.0 } else { 5.5 };
                let r = Rect::from_center_size(c, egui::vec2(half * 2.0, half * 2.0));
                painter.rect_filled(r, 2.0, fill);
                painter.rect_stroke(r, 2.0, Stroke::new(1.5_f32, ink), egui::StrokeKind::Middle);
            }
            HandleKind::Lift => {
                // an arrowhead pointing up, on a short stem down to the top handle
                let s = if hot { 10.0 } else { 8.5 };
                painter.line_segment([c + egui::vec2(0.0, s), c + egui::vec2(0.0, 28.0)], Stroke::new(2.0_f32, Color32::WHITE));
                let tri = vec![c + egui::vec2(0.0, -s), c + egui::vec2(s * 0.85, s * 0.7), c + egui::vec2(-s * 0.85, s * 0.7)];
                painter.add(egui::Shape::convex_polygon(tri, if hot { color::ACCENT } else { ink }, Stroke::new(1.5_f32, Color32::WHITE)));
            }
            HandleKind::Rotate => {
                let r = if hot { 12.0 } else { 10.5 };
                painter.circle(c, r, if hot { color::ACCENT } else { color::PANEL }, Stroke::new(1.5_f32, Color32::WHITE));
                painter.text(
                    c,
                    Align2::CENTER_CENTER,
                    icon::ARROWS_CLOCKWISE,
                    FontId::proportional(14.0),
                    if hot { ink } else { Color32::WHITE },
                );
            }
        }
    }
    for r in &st.readouts {
        let font = FontId::proportional(12.5);
        let galley = painter.layout_no_wrap(r.text.clone(), font, Color32::WHITE);
        let size = galley.size() + egui::vec2(14.0, 6.0);
        let mut rect = Rect::from_center_size(pos(r.screen), size);
        // keep it inside the view
        let dx = (vp.left() + 4.0 - rect.left()).max(0.0) - (rect.right() - (vp.right() - 4.0)).max(0.0);
        let dy = -(rect.bottom() - (vp.bottom() - 4.0)).max(0.0);
        rect = rect.translate(egui::vec2(dx, dy));
        painter.rect_filled(rect, 10.0, Color32::from_rgba_unmultiplied(0x17, 0x19, 0x1D, 235));
        painter.galley(rect.center() - galley.size() / 2.0, galley, Color32::WHITE);
    }
}

/// What dragging the hovered handle does, for the hint strip.
fn handle_hint(kind: HandleKind) -> &'static str {
    match kind {
        HandleKind::Size(sx, sy) if sx != 0 && sy != 0 => "Drag to resize. The opposite corner stays put. Hold Shift to keep the proportions.",
        HandleKind::Size(..) => "Drag to make it longer or shorter. The opposite side stays put.",
        HandleKind::Height => "Drag up or down to change the height.",
        HandleKind::Lift => "Drag to lift it off the ground or sink it in. D drops it back onto whatever is below.",
        HandleKind::Rotate => "Drag round to turn it in 15\u{00b0} steps. Hold Shift for single degrees.",
    }
}

/// One-line help for whatever the user is doing right now.
fn hint_text(editor: &Editor, st: &UiState) -> String {
    if st.dragging.is_some() {
        return "Release over the map to place it. Esc cancels.".into();
    }
    if st.pilot.is_some() {
        return "Looking through the camera: hold the right mouse button and use W A S D to fly it into place. Esc when it looks right.".into();
    }
    if let Some(k) = st.active_handle.or(st.hot_handle) {
        return handle_hint(k).into();
    }
    let Some(doc) = editor.doc.as_ref() else { return String::new() };
    let selected = editor.selected();
    if selected.is_empty() {
        return match st.cut_height {
            Some(z) => format!("Cutaway on: everything above {z:.0} is hidden, so you can work inside. Press C to show the whole map."),
            None => "Drag something in from the left to start building. Right-drag turns the view, middle-drag slides it, the wheel zooms.".into(),
        };
    }
    if selected.len() > 1 {
        return "Drag any of them to move them together. Ctrl+G groups them so one click selects them all.".into();
    }
    match doc.get(selected[0]) {
        Some(o) if o.locked => "This is part of the map's shell, so it can't move, but you can drag a texture onto it.".into(),
        Some(o) if o.is_hole() => "A cut-out: it removes whatever it overlaps. Move it into a wall, a hill or the ground. Press S to make it solid.".into(),
        Some(o) if matches!(o.kind, yellowhammer_core::ObjectKind::Brush(_)) => {
            if st.handles.iter().any(|h| matches!(h.kind, HandleKind::Size(..))) {
                "Drag to move. White squares resize, the arrow lifts, the round handle turns. Press H to turn it into a hole.".into()
            } else {
                "Drag to move. Zoom in (wheel, or F) for the squares that resize it.".into()
            }
        }
        Some(_) => "Drag to move. The arrow lifts it and the round handle turns it.".into(),
        None => String::new(),
    }
}

fn hint_strip(ctx: &egui::Context, vp: Rect, editor: &Editor, st: &UiState) {
    let text = hint_text(editor, st);
    if text.is_empty() || !st.show_hints {
        return;
    }
    egui::Area::new(egui::Id::new("hint_strip"))
        .order(egui::Order::Background)
        .interactable(false)
        .pivot(Align2::CENTER_BOTTOM)
        .fixed_pos(Pos2::new(vp.center().x, vp.bottom() - 12.0))
        .show(ctx, |ui| {
            theme::overlay_frame().inner_margin(egui::Margin::symmetric(12, 6)).show(ui, |ui| {
                ui.set_max_width((vp.width() - 220.0).max(260.0));
                ui.label(egui::RichText::new(text).size(13.0).color(color::TEXT));
            });
        });
}

struct CubeFace {
    label: &'static str,
    /// Outward normal, which is also where the camera goes to look at it.
    normal: SVec3,
    corners: [SVec3; 4],
}

fn cube_faces() -> [CubeFace; 6] {
    let v = SVec3::new;
    [
        CubeFace {
            label: "TOP",
            normal: v(0.0, 0.0, 1.0),
            corners: [v(-1.0, -1.0, 1.0), v(1.0, -1.0, 1.0), v(1.0, 1.0, 1.0), v(-1.0, 1.0, 1.0)],
        },
        CubeFace {
            label: "",
            normal: v(0.0, 0.0, -1.0),
            corners: [v(-1.0, 1.0, -1.0), v(1.0, 1.0, -1.0), v(1.0, -1.0, -1.0), v(-1.0, -1.0, -1.0)],
        },
        CubeFace {
            label: "FRONT",
            normal: v(0.0, -1.0, 0.0),
            corners: [v(-1.0, -1.0, -1.0), v(1.0, -1.0, -1.0), v(1.0, -1.0, 1.0), v(-1.0, -1.0, 1.0)],
        },
        CubeFace {
            label: "BACK",
            normal: v(0.0, 1.0, 0.0),
            corners: [v(1.0, 1.0, -1.0), v(-1.0, 1.0, -1.0), v(-1.0, 1.0, 1.0), v(1.0, 1.0, 1.0)],
        },
        CubeFace {
            label: "LEFT",
            normal: v(-1.0, 0.0, 0.0),
            corners: [v(-1.0, 1.0, -1.0), v(-1.0, -1.0, -1.0), v(-1.0, -1.0, 1.0), v(-1.0, 1.0, 1.0)],
        },
        CubeFace {
            label: "RIGHT",
            normal: v(1.0, 0.0, 0.0),
            corners: [v(1.0, -1.0, -1.0), v(1.0, 1.0, -1.0), v(1.0, 1.0, 1.0), v(1.0, -1.0, 1.0)],
        },
    ]
}

fn inside_quad(p: Pos2, q: &[Pos2]) -> bool {
    let mut sign = 0.0;
    for i in 0..q.len() {
        let (a, b) = (q[i], q[(i + 1) % q.len()]);
        let c = (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
        if c.abs() < 1e-6 {
            continue;
        }
        if sign == 0.0 {
            sign = c.signum();
        } else if c.signum() != sign {
            return false;
        }
    }
    true
}

/// A little cube that turns with the view; click a face to look from there.
fn view_cube(ui: &mut egui::Ui, st: &mut UiState) {
    let size = 84.0;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(size, size), Sense::click());
    let Some((_, angles)) = st.view else { return };
    let rot: Quat = crate::viewport::camera_rotation(angles).inverse();
    let scale = size * 0.27;
    let to_cam = |p: SVec3| -> Vec3 { rot * crate::scene::to_bevy(p) };
    let project = |p: SVec3| -> Pos2 {
        let c = to_cam(p);
        rect.center() + egui::vec2(c.x, -c.y) * scale
    };
    let pointer = resp.hover_pos();
    let painter = ui.painter_at(rect.expand(4.0));
    let mut clicked = None;
    for f in cube_faces() {
        let facing = to_cam(f.normal).z;
        if facing <= 0.02 {
            continue;
        }
        let pts: Vec<Pos2> = f.corners.iter().map(|c| project(*c)).collect();
        let hot = !f.label.is_empty() && pointer.is_some_and(|p| inside_quad(p, &pts));
        // lit from the front: faces turned away are darker
        let shade = 0.55 + 0.45 * facing;
        let base = if hot { color::ACCENT } else { Color32::from_rgb(0x4A, 0x50, 0x5C) };
        painter.add(egui::Shape::convex_polygon(pts.clone(), base.gamma_multiply(shade), Stroke::new(1.0_f32, color::SUNKEN)));
        if !f.label.is_empty() && facing > 0.35 {
            let c = Pos2::new(pts.iter().map(|p| p.x).sum::<f32>() / 4.0, pts.iter().map(|p| p.y).sum::<f32>() / 4.0);
            painter.text(
                c,
                Align2::CENTER_CENTER,
                f.label,
                FontId::proportional(9.5),
                if hot { color::ON_ACCENT } else { color::TEXT },
            );
        }
        if hot && resp.clicked() {
            clicked = Some(f.normal);
        }
    }
    if let Some(n) = clicked {
        st.view_dir_request = Some(n);
    }
    resp.on_hover_text("Click a side to look at the map from there. Right-drag in the map to turn the view freely.");
}

/// View cube, Home/Fit/zoom and the cutaway slider, down the right edge.
fn navigation(ctx: &egui::Context, vp: Rect, editor: &mut Editor, st: &mut UiState) {
    if st.pilot.is_some() {
        return;
    }
    egui::Area::new(egui::Id::new("nav_tools"))
        .order(egui::Order::Middle)
        .pivot(Align2::RIGHT_TOP)
        .fixed_pos(Pos2::new(vp.right() - 10.0, vp.top() + 10.0))
        .show(ctx, |ui| {
            ui.with_layout(egui::Layout::top_down(egui::Align::Max), |ui| {
                view_cube(ui, st);
                ui.add_space(2.0);
                theme::overlay_frame().show(ui, |ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                    if theme::icon_button(ui, icon::HOUSE, "Home: the whole map from a three-quarter angle (V)").clicked() {
                        st.angled_view_request = true;
                    }
                    if theme::icon_button(ui, icon::CORNERS_OUT, "Fit the selection in the view (F)").clicked() {
                        st.focus_request = true;
                    }
                    if theme::icon_button(ui, icon::PLUS, "Zoom in (mouse wheel)").clicked() {
                        st.zoom_request += 2.0;
                    }
                    if theme::icon_button(ui, icon::MINUS, "Zoom out (mouse wheel)").clicked() {
                        st.zoom_request -= 2.0;
                    }
                });
                ui.add_space(2.0);
                let (bottom, top) = editor
                    .doc
                    .as_ref()
                    .map(|d| (-d.settings.ground_depth + 16.0, d.settings.bounds.max.z))
                    .unwrap_or((16.0, 1024.0));
                theme::overlay_frame().show(ui, |ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(4.0, 6.0);
                    let on = st.cut_height.is_some();
                    let b = egui::Button::new(egui::RichText::new(icon::KNIFE).size(17.0).color(if on { color::ON_ACCENT } else { color::TEXT }))
                        .min_size(egui::vec2(30.0, 28.0))
                        .fill(if on { color::ACCENT } else { color::RAISED });
                    if ui
                        .add(b)
                        .on_hover_text("Cutaway (C): hide everything above a height, so you can see and work inside buildings and tunnels. [ and ] move it down and up.")
                        .clicked()
                    {
                        st.cut_height = if on { None } else { Some(st.last_cut.clamp(bottom, top)) };
                    }
                    if let Some(z) = st.cut_height.as_mut() {
                        // (a fixed-size slot: a vertical slider otherwise claims the whole width)
                        let (slot, _) = ui.allocate_exact_size(egui::vec2(30.0, 156.0), Sense::hover());
                        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(slot).layout(egui::Layout::top_down(egui::Align::Center)));
                        inner.spacing_mut().slider_width = 150.0;
                        inner
                            .add(egui::Slider::new(z, bottom..=top).vertical().step_by(16.0).show_value(false).trailing_fill(false))
                            .on_hover_text("Cutaway height: drag down to slice lower");
                        ui.label(egui::RichText::new(format!("{z:.0}")).size(12.0).color(color::MUTED));
                        st.last_cut = *z;
                    }
                });
            });
        });
}

const TIPS: [(&str, &str); 5] = [
    (icon::SHAPES, "Drag shapes, rooms and props in from the left. They land on whatever is under the cursor."),
    (icon::BOUNDING_BOX, "Click something to select it. Pull the white squares to resize it, the arrow to lift it, the round handle to turn it."),
    (
        icon::CUBE_TRANSPARENT,
        "Blue Cut-outs make openings: drop a Door on a wall, push a Tunnel cut through a hill, sink a Pit into the ground. Any shape becomes one with H.",
    ),
    (icon::KNIFE, "Working inside a building? The knife button on the right hides everything above a height (C)."),
    (icon::PLAY, "Compile & Play builds the map and opens it in Team Fortress 2."),
];

/// First-run tips, top left of the view. Dismissed for good with "Got it".
fn tips(ctx: &egui::Context, vp: Rect, st: &mut UiState) {
    if !st.show_tips || st.pilot.is_some() || vp.width() < 520.0 {
        return;
    }
    egui::Area::new(egui::Id::new("first_tips"))
        .order(egui::Order::Middle)
        .fixed_pos(Pos2::new(vp.left() + 12.0, vp.top() + 12.0))
        .show(ctx, |ui| {
            theme::overlay_frame().inner_margin(egui::Margin::same(12)).show(ui, |ui| {
                ui.set_max_width(360.0);
                ui.label(theme::strong("How building works"));
                ui.add_space(4.0);
                for (glyph, text) in TIPS {
                    ui.horizontal_top(|ui| {
                        ui.label(egui::RichText::new(glyph).size(17.0).color(color::ACCENT));
                        ui.add(egui::Label::new(egui::RichText::new(text).size(13.0)).wrap());
                    });
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.add(theme::primary_button("Got it")).clicked() {
                        st.show_tips = false;
                        crate::state::remember_tips_seen();
                    }
                    ui.label(theme::muted("Help brings these back."));
                });
            });
        });
}

pub fn draw(ctx: &egui::Context, vp: Rect, editor: &mut Editor, st: &mut UiState) {
    handles(ctx, vp, st);
    navigation(ctx, vp, editor, st);
    hint_strip(ctx, vp, editor, st);
    tips(ctx, vp, st);
    // the cursor says what a handle does
    if let Some(k) = st.active_handle.or(st.hot_handle) {
        ctx.set_cursor_icon(match k {
            HandleKind::Height | HandleKind::Lift => egui::CursorIcon::ResizeVertical,
            HandleKind::Rotate => egui::CursorIcon::Grab,
            HandleKind::Size(..) => egui::CursorIcon::Move,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cube_faces_wind_outward() {
        for f in cube_faces() {
            let n = (f.corners[1] - f.corners[0]).cross(f.corners[2] - f.corners[0]).normalized();
            assert!(n.dot(f.normal) > 0.99, "{}", f.label);
        }
    }

    #[test]
    fn quad_hit_test() {
        let q = [Pos2::new(0.0, 0.0), Pos2::new(10.0, 0.0), Pos2::new(10.0, 10.0), Pos2::new(0.0, 10.0)];
        assert!(inside_quad(Pos2::new(5.0, 5.0), &q));
        assert!(!inside_quad(Pos2::new(15.0, 5.0), &q));
    }
}
