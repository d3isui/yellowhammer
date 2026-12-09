//! All egui panels and windows: welcome screen, new-map wizard, toolbar,
//! asset explorer (left), inspector + outliner (right), problems (bottom),
//! compile, open, settings and help windows.

use crate::assets::{AssetService, ThumbKey};
use crate::state::{projects_dir, CompileJob, Editor, ExplorerTab, Library, Placeable, UiState, WizardUi};
use bevy::prelude::*;
use bevy_egui::{egui, EguiContexts};
use yellowhammer_compile::{CompileOptions, Quality};
use yellowhammer_core::catalog;
use yellowhammer_core::document::{get_kv, set_kv, MapDocument, MapObject, ObjectKind};
use yellowhammer_core::footprint::{left_half_path, mirror_path, MapShape, ShapeSpec, Symmetry};
use yellowhammer_core::shapes::ShapeParam;
use yellowhammer_core::validate::Severity;
use yellowhammer_core::wizard::{self, CpStyle, Layout, MapSize, WizardConfig};
use yellowhammer_core::{GameMode, ObjectId, Team};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[allow(clippy::too_many_arguments)]
pub fn ui_system(
    mut contexts: EguiContexts,
    mut editor: ResMut<Editor>,
    mut st: ResMut<UiState>,
    mut lib: ResMut<Library>,
    mut job: ResMut<CompileJob>,
    mut service: ResMut<AssetService>,
    mut thumbs: ResMut<ThumbTextures>,
    preview: Res<crate::preview::CameraPreview>,
) -> Result {
    let ctx = contexts.ctx_mut()?.clone();
    editor.refresh_issues();
    thumbs.upload(&ctx);

    if editor.doc.is_some() {
        toolbar(&ctx, &mut editor, &mut st);
        bottom_panel(&ctx, &mut editor, &mut st);
        explorer(&ctx, &mut st, &mut lib, &mut thumbs, &mut service);
        inspector(&ctx, &mut editor, &mut st, &lib, &mut thumbs, &mut service);
        let r = ctx.available_rect();
        st.viewport_rect = Some([r.min.x, r.min.y, r.max.x, r.max.y]);
        camera_overlays(&ctx, r, &mut editor, &mut st, &preview);
        if let Some([x0, y0, x1, y1]) = st.marquee {
            let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("marquee")));
            let rect = egui::Rect::from_min_max(egui::pos2(x0, y0), egui::pos2(x1, y1));
            painter.rect_filled(rect, 0.0, egui::Color32::from_rgba_unmultiplied(240, 180, 60, 28));
            painter.rect_stroke(
                rect,
                0.0,
                egui::Stroke::new(1.5_f32, egui::Color32::from_rgb(240, 180, 60)),
                egui::StrokeKind::Middle,
            );
        }
    } else {
        st.viewport_rect = None;
        if st.wizard.is_none() {
            welcome(&ctx, &mut editor, &mut st, &lib);
        }
    }

    wizard_window(&ctx, &mut editor, &mut st, &lib);
    open_window(&ctx, &mut editor, &mut st);
    compile_window(&ctx, &mut editor, &mut st, &lib, &mut job);
    settings_window(&ctx, &mut editor, &mut st, &mut lib, &mut thumbs, &service);
    help_window(&ctx, &mut st);

    if st.dragging.is_some() {
        ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
        // the dragged item's picture follows the cursor
        if let (Some(key), Some(pos)) = (st.drag_thumb.clone(), ctx.pointer_latest_pos()) {
            if let Thumb::Ready(id) = thumbs.get(&key, &mut service) {
                egui::Area::new(egui::Id::new("drag_preview"))
                    .fixed_pos(pos + egui::vec2(14.0, 14.0))
                    .order(egui::Order::Tooltip)
                    .interactable(false)
                    .show(&ctx, |ui| {
                        ui.image((id, egui::vec2(72.0, 72.0)));
                    });
            }
        }
    } else {
        st.drag_thumb = None;
    }
    st.pointer_over_ui = ctx.is_pointer_over_area();
    st.keyboard_busy = ctx.wants_keyboard_input();
    Ok(())
}

fn open_folder(path: &Path) {
    let _ = std::fs::create_dir_all(path);
    let opener = if cfg!(windows) { "explorer" } else { "xdg-open" };
    let _ = std::process::Command::new(opener).arg(path).spawn();
}

fn start_wizard(st: &mut UiState) {
    st.wizard = Some(WizardUi::new());
}

// ---------------------------------------------------------------- welcome

fn welcome(ctx: &egui::Context, editor: &mut Editor, st: &mut UiState, lib: &Library) {
    egui::Window::new("Yellowhammer")
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .default_width(460.0)
        .title_bar(false)
        .frame(egui::Frame::window(&ctx.style()).fill(egui::Color32::from_rgb(30, 31, 35)))
        .show(ctx, |ui| {
            if let Some(logo) = crate::branding::logo_texture(ctx) {
                let w = ui.available_width().min(460.0);
                let h = w * logo.size()[1] as f32 / logo.size()[0] as f32;
                ui.add(egui::Image::new(&logo).fit_to_exact_size(egui::vec2(w, h)));
                ui.add_space(4.0);
            }
            ui.heading("Make a Team Fortress 2 map");
            ui.label("Pick a game mode, size and look, and Yellowhammer builds a sealed, playable starting map. Then drag in shapes, props and gameplay items, and press Compile & Play.");
            ui.add_space(8.0);
            if ui.add_sized([ui.available_width(), 36.0], egui::Button::new(egui::RichText::new("Create a new map").strong().color(egui::Color32::from_rgb(43, 42, 46))).fill(egui::Color32::from_rgb(244, 182, 63))).clicked() {
                start_wizard(st);
            }
            if ui.add_sized([ui.available_width(), 28.0], egui::Button::new("Open a project")).clicked() {
                st.show_open = true;
            }
            ui.add_space(8.0);
            ui.separator();
            match &lib.install {
                Some(i) => ui.label(format!("TF2 found: {}", i.root.display())),
                None => ui.colored_label(egui::Color32::from_rgb(230, 160, 60), "TF2 wasn't found. You can still build maps; set the folder in Settings to compile and use stock props."),
            };
            ui.label(format!(
                "{} props, {} materials, {} skyboxes available",
                lib.assets.props.len(),
                lib.assets.materials.len(),
                lib.assets.skies.len()
            ));
            if !editor.status.is_empty() {
                ui.weak(&editor.status);
            }
        });
}

// ---------------------------------------------------------------- wizard

const STEPS: [&str; 7] = [
    "Game mode",
    "Name & size",
    "Map shape",
    "Layout",
    "Sky & lighting",
    "Spawns & rules",
    "Review",
];

fn mode_blurb(m: GameMode) -> &'static str {
    match m {
        GameMode::Koth => "One control point in the middle. A team wins by owning it for a total of 3 minutes.",
        GameMode::Ctf => "Each team keeps an intelligence briefcase in its base. Steal the enemy's and carry it home to score.",
        GameMode::Cp => "A chain of control points between the bases: symmetric (3CP / 5CP), or attack/defend where BLU takes RED's points in order.",
        GameMode::Payload => "BLU pushes a bomb cart along a track past checkpoints into RED's base before time runs out.",
    }
}

/// Sensible round length when the mode or CP style changes.
fn default_round_time(mode: GameMode, style: CpStyle) -> u32 {
    match (mode, style) {
        (GameMode::Cp, CpStyle::Symmetric) => 600,
        _ => 300,
    }
}

/// Setup and attack time sliders (attack/defend and payload).
fn attack_timing(ui: &mut egui::Ui, cfg: &mut WizardConfig) {
    ui.add(egui::Slider::new(&mut cfg.setup_time, 0..=120).step_by(5.0).text("seconds of setup (BLU waits behind a gate)"));
    ui.add(egui::Slider::new(&mut cfg.round_time, 60..=900).step_by(30.0).text("seconds for BLU to reach the first point"));
    ui.add(egui::Slider::new(&mut cfg.time_per_point, 0..=600).step_by(30.0).text("seconds added per point taken"));
    ui.weak("RED wins if the clock runs out.");
}

fn objective_summary(cfg: &WizardConfig) -> String {
    let mins = |s: u32| if s.is_multiple_of(60) { format!("{} min", s / 60) } else { format!("{}:{:02}", s / 60, s % 60) };
    match cfg.mode {
        GameMode::Koth => format!("Hold the point for {}", mins(cfg.koth_timer)),
        GameMode::Ctf => format!("Flags return after {} s", cfg.flag_return),
        GameMode::Cp => match cfg.cp_style {
            CpStyle::Symmetric => format!("{} points, {} rounds", cfg.cp_points, mins(cfg.round_time)),
            CpStyle::AttackDefend => format!(
                "Attack/defend, {} points; {} setup, {} + {} per capture",
                cfg.cp_points,
                mins(cfg.setup_time),
                mins(cfg.round_time),
                mins(cfg.time_per_point)
            ),
        },
        GameMode::Payload => format!(
            "{} checkpoints; {} setup, {} + {} per checkpoint",
            cfg.pl_checkpoints,
            mins(cfg.setup_time),
            mins(cfg.round_time),
            mins(cfg.time_per_point)
        ),
    }
}

fn wizard_window(ctx: &egui::Context, editor: &mut Editor, st: &mut UiState, lib: &Library) {
    let Some(w) = st.wizard.as_mut() else { return };
    let mut close = false;
    let mut create = false;
    egui::Window::new("Create a new TF2 map")
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .default_width(540.0)
        .show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (i, s) in STEPS.iter().enumerate() {
                    let text = egui::RichText::new(format!("{}. {}", i + 1, s));
                    let text = if i == w.step { text.strong().color(egui::Color32::from_rgb(240, 180, 60)) } else { text.weak() };
                    ui.label(text);
                }
            });
            ui.separator();
            match w.step {
                0 => {
                    let cfg = &mut w.cfg;
                    ui.heading("What kind of map?");
                    for m in GameMode::ALL {
                        if ui.radio_value(&mut cfg.mode, m, egui::RichText::new(m.label()).strong()).changed() {
                            cfg.name = wizard::normalize_map_name(&cfg.name, m);
                            cfg.round_time = default_round_time(cfg.mode, cfg.cp_style);
                        }
                        ui.indent(m.key(), |ui| ui.weak(mode_blurb(m)));
                        if m == GameMode::Cp && cfg.mode == GameMode::Cp {
                            ui.indent("cp_style", |ui| {
                                for style in CpStyle::ALL {
                                    if ui.radio_value(&mut cfg.cp_style, style, style.label()).changed() {
                                        cfg.cp_points = style.clamp_points(if style == CpStyle::Symmetric { 5 } else { 3 });
                                        cfg.round_time = default_round_time(cfg.mode, style);
                                    }
                                }
                                ui.weak(cfg.cp_style.description());
                            });
                        }
                    }
                }
                1 => {
                    let cfg = &mut w.cfg;
                    ui.heading("Name and size");
                    ui.horizontal(|ui| {
                        ui.label("Map name");
                        ui.text_edit_singleline(&mut cfg.name);
                    });
                    ui.weak(format!("File name: {}.bsp (TF2 uses the '{}' prefix to pick the game mode)", wizard::normalize_map_name(&cfg.name, cfg.mode), cfg.mode.prefix()));
                    ui.add_space(6.0);
                    for s in MapSize::ALL {
                        let d = s.dimensions();
                        ui.radio_value(&mut cfg.size, s, egui::RichText::new(s.label()).strong());
                        ui.indent(s.key(), |ui| {
                            ui.weak(format!("{} x {} units playable area, about {:.0} x {:.0} metres", d.x, d.y, d.x * 0.01905, d.y * 0.01905))
                        });
                    }
                    if ui.radio(cfg.size == MapSize::Custom, egui::RichText::new(MapSize::Custom.label()).strong()).clicked() && cfg.size != MapSize::Custom {
                        // start from the size that was selected
                        cfg.custom_size = cfg.dims();
                        cfg.size = MapSize::Custom;
                    }
                    if cfg.size == MapSize::Custom {
                        ui.indent("custom_size", |ui| custom_size_editor(ui, cfg));
                    }
                }
                2 => {
                    shape_step(ui, w);
                }
                3 => {
                    let cfg = &mut w.cfg;
                    ui.heading("What goes in the middle");
                    ui.label("Yellowhammer blocks out the space for you. Everything it adds can be moved, resized or deleted afterwards.");
                    for l in Layout::ALL {
                        ui.radio_value(&mut cfg.layout, l, egui::RichText::new(l.label()).strong());
                        ui.indent(l.key(), |ui| ui.weak(l.description()));
                    }
                }
                4 => {
                    let cfg = &mut w.cfg;
                    ui.heading("Sky and lighting");
                    egui::ComboBox::from_id_salt("wiz_sky").width(320.0).selected_text(sky_label(&cfg.skyname, lib)).show_ui(ui, |ui| {
                        for s in catalog::skyboxes() {
                            if ui.selectable_label(cfg.skyname == s.name, sky_label(s.name, lib)).clicked() {
                                cfg.skyname = s.name.to_string();
                                cfg.lighting = s.lighting.to_string();
                            }
                        }
                    });
                    ui.weak("Lighting is matched to the sky automatically; change it if you like.");
                    for p in catalog::lighting_presets() {
                        ui.radio_value(&mut cfg.lighting, p.key.to_string(), p.label);
                    }
                }
                5 => {
                    // how many control points this map has room for
                    let room = match w.plan() {
                        Ok((fp, plan)) if w.cfg.mode == GameMode::Cp => Some(yellowhammer_core::objectives::max_points(&fp, &plan, w.cfg.cp_style)),
                        _ => None,
                    };
                    let cfg = &mut w.cfg;
                    ui.heading("Spawns and rules");
                    ui.add(egui::Slider::new(&mut cfg.spawns_per_team, 1..=32).text("spawn points per team"));
                    ui.weak("16 or more is recommended so full 24-player servers don't block spawns.");
                    ui.checkbox(&mut cfg.resupply, "Add a resupply locker to each spawn room");
                    ui.horizontal(|ui| {
                        ui.label("Spawn room lights");
                        brightness_combo(ui, "wiz_spawn_light", &mut cfg.spawn_light);
                    })
                    .response
                    .on_hover_text("Spawn rooms have a roof, so the sun doesn't reach inside. These ceiling lights do.");
                    ui.add_space(6.0);
                    match cfg.mode {
                        GameMode::Koth => {
                            ui.add(egui::Slider::new(&mut cfg.koth_timer, 60..=600).step_by(30.0).text("seconds to hold the point to win"));
                            ui.add(egui::Slider::new(&mut cfg.koth_unlock, 0..=120).step_by(5.0).text("seconds before the point unlocks"));
                            ui.add(egui::Slider::new(&mut cfg.cap_time, 1..=30).text("capture time setting"));
                            ui.weak("One player captures in about twice the capture time setting; more players are faster.");
                        }
                        GameMode::Ctf => {
                            ui.add(egui::Slider::new(&mut cfg.flag_return, 10..=120).step_by(5.0).text("seconds before a dropped flag returns"));
                        }
                        GameMode::Cp => {
                            match cfg.cp_style {
                                CpStyle::Symmetric => {
                                    ui.horizontal(|ui| {
                                        ui.label("Control points");
                                        ui.radio_value(&mut cfg.cp_points, 3, "3");
                                        ui.radio_value(&mut cfg.cp_points, 5, "5");
                                    });
                                    ui.add(egui::Slider::new(&mut cfg.round_time, 180..=1200).step_by(30.0).text("seconds per round"));
                                    ui.weak("If nobody captures everything in time, the round ends in a stalemate.");
                                }
                                CpStyle::AttackDefend => {
                                    ui.add(egui::Slider::new(&mut cfg.cp_points, 1..=5).text("control points for BLU to capture"));
                                    attack_timing(ui, cfg);
                                }
                            }
                            if let Some(max) = room.filter(|m| cfg.cp_points > *m) {
                                ui.colored_label(
                                    egui::Color32::from_rgb(230, 160, 60),
                                    format!("This map only has room for {max} points, so you'll get {max}. Make it longer (Name and size) for more."),
                                );
                            }
                            ui.add(egui::Slider::new(&mut cfg.cap_time, 1..=30).text("capture time setting"));
                            ui.weak("One player captures in about twice the capture time setting; more players are faster.");
                        }
                        GameMode::Payload => {
                            ui.add(egui::Slider::new(&mut cfg.pl_checkpoints, 1..=5).text("checkpoints (the last is the end of the track)"));
                            attack_timing(ui, cfg);
                            ui.weak("The track runs from BLU's door to RED's base; you can reshape it in the editor by dragging its nodes.");
                        }
                    }
                }
                _ => {
                    let plan_error = w.plan().err();
                    let cfg = &mut w.cfg;
                    ui.heading("Ready to build");
                    egui::Grid::new("wiz_review").num_columns(2).striped(true).show(ui, |ui| {
                        let rows = [
                            ("Map", wizard::normalize_map_name(&cfg.name, cfg.mode)),
                            ("Mode", cfg.mode.label().to_string()),
                            ("Size", {
                                let d = cfg.dims();
                                format!("{} ({} x {} x {} units)", cfg.size.label(), d.x, d.y, d.z)
                            }),
                            ("Shape", match cfg.shape.shape {
                                MapShape::Custom if cfg.shape.custom_symmetry == Symmetry::Mirror => "Your own (mirrored)".to_string(),
                                MapShape::Custom => "Your own".to_string(),
                                s => s.label().to_string(),
                            }),
                            ("Middle", cfg.layout.label().to_string()),
                            ("Sky", cfg.skyname.clone()),
                            ("Lighting", catalog::lighting_preset(&cfg.lighting).label.to_string()),
                            ("Spawns", format!("{} per team{}", cfg.spawns_per_team, if cfg.resupply { ", with resupply" } else { "" })),
                            ("Objective", objective_summary(cfg)),
                        ];
                        for (k, v) in rows {
                            ui.label(k);
                            ui.label(v);
                            ui.end_row();
                        }
                    });
                    ui.weak("You get a sealed outer hull (locked), two spawn rooms with doors, the objective entities and lighting. It already compiles and plays.");
                    if let Some(e) = plan_error {
                        ui.colored_label(egui::Color32::from_rgb(240, 100, 90), format!("The map shape doesn't work yet: {e}"));
                    }
                }
            }
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("Cancel").clicked() {
                    close = true;
                }
                if w.step > 0 && ui.button("Back").clicked() {
                    w.step -= 1;
                }
                let blocked = w.step >= 2 && w.plan().is_err();
                if w.step + 1 < STEPS.len() {
                    if ui
                        .add_enabled(!blocked, egui::Button::new(egui::RichText::new("Next").strong()))
                        .on_disabled_hover_text("Fix the map shape first (see the message above).")
                        .clicked()
                    {
                        w.step += 1;
                    }
                } else if ui
                    .add_enabled(!blocked, egui::Button::new(egui::RichText::new("Create map").strong()))
                    .clicked()
                {
                    create = true;
                }
            });
        });
    if create {
        let doc = match wizard::try_generate(&w.cfg) {
            Ok(d) => d,
            Err(e) => {
                editor.status = format!("Couldn't build that shape: {e}");
                return;
            }
        };
        editor.set_doc(doc, None);
        editor.status = "Your map is ready. Drag shapes from the left onto the map, or press Compile & Play to try it in TF2.".into();
        st.angled_view_request = true;
        close = true;
    }
    if close {
        st.wizard = None;
    }
}

/// Length / width / height fields for a custom map size, kept within what
/// TF2 can compile.
fn custom_size_editor(ui: &mut egui::Ui, cfg: &mut WizardConfig) {
    use yellowhammer_core::footprint::{clamp_size, MAX_SIZE, MIN_SIZE};
    let mut changed_done = false;
    egui::Grid::new("custom_size_grid").num_columns(3).show(ui, |ui| {
        for (label, v, lo, hi, what) in [
            ("Length", &mut cfg.custom_size.x, MIN_SIZE.x, MAX_SIZE.x, "base to base"),
            ("Width", &mut cfg.custom_size.y, MIN_SIZE.y, MAX_SIZE.y, "side to side"),
            ("Height", &mut cfg.custom_size.z, MIN_SIZE.z, MAX_SIZE.z, "floor to sky"),
        ] {
            ui.label(label);
            let r = ui.add(
                egui::DragValue::new(v)
                    .range(lo..=hi)
                    .speed(64.0)
                    .fixed_decimals(0)
                    .suffix(" units"),
            );
            changed_done |= r.drag_stopped() || r.lost_focus();
            ui.weak(format!("{what}, about {:.0} m", *v * 0.01905));
            ui.end_row();
        }
    });
    if changed_done {
        cfg.custom_size = clamp_size(cfg.custom_size);
    }
    ui.weak(format!(
        "Sizes snap to 64 units. TF2's world is 32,768 units across, and the map compiler fails near its edge, so Yellowhammer caps maps at {:.0} x {:.0} x {:.0}.",
        MAX_SIZE.x, MAX_SIZE.y, MAX_SIZE.z
    ));
    let d = cfg.dims();
    if d.x.max(d.y) > 16384.0 {
        ui.colored_label(
            egui::Color32::from_rgb(230, 180, 80),
            "That's huge: classes take a long time to cross it and it will compile slowly. Most TF2 maps are under 8,000 units long.",
        );
    }
    if d.x / d.y.max(1.0) >= 4.0 {
        ui.weak("Long and narrow: good for one-lane maps. Pick the Rectangle shape next for a straight corridor.");
    }
}

// ------------------------------------------------------------ map shape step

type P2 = (f64, f64);

/// Fill a polygon with holes (even-odd) by horizontal spans; works for any
/// simple outline, convex or not.
fn fill_polygon(painter: &egui::Painter, polys: &[Vec<egui::Pos2>], clip: egui::Rect, color: egui::Color32) {
    let mut y = clip.top();
    while y < clip.bottom() {
        let yc = y + 1.0;
        let mut xs: Vec<f32> = Vec::new();
        for p in polys {
            for i in 0..p.len() {
                let (a, b) = (p[i], p[(i + 1) % p.len()]);
                if (a.y > yc) != (b.y > yc) {
                    xs.push(a.x + (yc - a.y) / (b.y - a.y) * (b.x - a.x));
                }
            }
        }
        xs.sort_by(|a, b| a.total_cmp(b));
        for pair in xs.chunks(2) {
            if let [x0, x1] = pair {
                painter.rect_filled(egui::Rect::from_min_max(egui::pos2(*x0, y), egui::pos2(*x1, y + 2.0)), 0.0, color);
            }
        }
        y += 2.0;
    }
}

/// Screen mapping for the normalized square on a canvas of the map's aspect.
struct ShapeView {
    center: egui::Pos2,
    half: egui::Vec2,
}

impl ShapeView {
    fn new(area: egui::Rect, dims: yellowhammer_core::Vec3) -> Self {
        let aspect = (dims.x / dims.y) as f32;
        let (w, h) = if area.width() / area.height() > aspect {
            (area.height() * aspect, area.height())
        } else {
            (area.width(), area.width() / aspect)
        };
        ShapeView {
            center: area.center(),
            half: egui::vec2(w / 2.0, h / 2.0),
        }
    }
    fn to_screen(&self, (u, v): P2) -> egui::Pos2 {
        egui::pos2(self.center.x + u as f32 * self.half.x, self.center.y - v as f32 * self.half.y)
    }
    fn to_norm(&self, p: egui::Pos2) -> P2 {
        (
            ((p.x - self.center.x) / self.half.x) as f64,
            (-(p.y - self.center.y) / self.half.y) as f64,
        )
    }
    fn rect(&self) -> egui::Rect {
        egui::Rect::from_center_size(self.center, self.half * 2.0)
    }
}

/// Small picture of a preset outline for the picker.
fn shape_thumb(ui: &mut egui::Ui, shape: MapShape, dims: yellowhammer_core::Vec3, selected: bool) -> egui::Response {
    let size = egui::vec2(92.0, 74.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let painter = ui.painter_at(rect);
    let bg = if selected {
        egui::Color32::from_rgb(70, 60, 30)
    } else if resp.hovered() {
        egui::Color32::from_gray(48)
    } else {
        egui::Color32::from_gray(32)
    };
    painter.rect_filled(rect, 6.0, bg);
    if selected {
        painter.rect_stroke(
            rect,
            6.0,
            egui::Stroke::new(2.0_f32, egui::Color32::from_rgb(240, 180, 60)),
            egui::StrokeKind::Inside,
        );
    }
    let area = egui::Rect::from_min_max(rect.min + egui::vec2(10.0, 8.0), rect.max - egui::vec2(10.0, 22.0));
    let view = ShapeView::new(area, dims);
    let (outline, holes) = shape.normalized();
    if shape == MapShape::Custom {
        painter.text(
            view.center,
            egui::Align2::CENTER_CENTER,
            "✏",
            egui::FontId::proportional(26.0),
            egui::Color32::from_gray(200),
        );
    } else {
        let mut polys = vec![outline.iter().map(|&p| view.to_screen(p)).collect::<Vec<_>>()];
        polys.extend(holes.iter().map(|h| h.iter().map(|&p| view.to_screen(p)).collect()));
        fill_polygon(&painter, &polys, area.expand(1.0), egui::Color32::from_rgb(200, 120, 40));
    }
    painter.text(
        egui::pos2(rect.center().x, rect.bottom() - 11.0),
        egui::Align2::CENTER_CENTER,
        shape.label(),
        egui::FontId::proportional(12.0),
        egui::Color32::from_gray(220),
    );
    resp.on_hover_text(shape.description())
}

/// Start drawing from a preset (or a rectangle).
fn seed_custom(spec: &mut ShapeSpec, from: MapShape) {
    let (outline, _) = from.normalized();
    if from.symmetry() == Symmetry::Mirror {
        spec.custom = left_half_path(&outline);
        spec.custom_symmetry = Symmetry::Mirror;
    } else {
        spec.custom = outline;
        spec.custom_symmetry = Symmetry::Free;
    }
}

fn shape_step(ui: &mut egui::Ui, w: &mut WizardUi) {
    ui.heading("Map shape");
    ui.label("Pick an outline for the playable area, or draw your own. RED's base is on the left, BLU's on the right.");
    let dims = w.cfg.dims();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
        for shape in MapShape::PRESETS.into_iter().chain([MapShape::Custom]) {
            if shape_thumb(ui, shape, dims, w.cfg.shape.shape == shape).clicked() && w.cfg.shape.shape != shape {
                if shape == MapShape::Custom && w.cfg.shape.custom.is_empty() {
                    let from = w.cfg.shape.shape;
                    seed_custom(&mut w.cfg.shape, from);
                }
                w.cfg.shape.shape = shape;
            }
        }
    });
    ui.add_space(4.0);
    ui.weak(w.cfg.shape.shape.description());

    let custom = w.cfg.shape.shape == MapShape::Custom;
    if custom {
        ui.horizontal(|ui| {
            let spec = &mut w.cfg.shape;
            let before = spec.custom_symmetry;
            ui.radio_value(&mut spec.custom_symmetry, Symmetry::Mirror, "Mirrored")
                .on_hover_text("Draw the left (RED) half; the right half copies it. Fair for both teams.");
            ui.radio_value(&mut spec.custom_symmetry, Symmetry::Free, "Free")
                .on_hover_text("Draw the whole outline. The two sides can differ, which may favour one team.");
            if spec.custom_symmetry != before {
                // keep the drawing: convert between half path and full outline
                spec.custom = if spec.custom_symmetry == Symmetry::Free {
                    mirror_path(&spec.custom)
                } else {
                    left_half_path(&spec.custom)
                };
            }
            ui.separator();
            egui::ComboBox::from_id_salt("seed_shape")
                .selected_text("Start from...")
                .show_ui(ui, |ui| {
                    for s in MapShape::PRESETS {
                        if ui.selectable_label(false, s.label()).clicked() {
                            seed_custom(spec, s);
                        }
                    }
                });
            if ui.button("Undo corner").clicked() {
                spec.custom.pop();
            }
            if ui.button("Clear").clicked() {
                spec.custom.clear();
            }
            ui.label("Snap");
            egui::ComboBox::from_id_salt("shape_snap")
                .width(70.0)
                .selected_text(format!("{}", w.snap))
                .show_ui(ui, |ui| {
                    for g in [32.0, 64.0, 128.0, 256.0, 512.0] {
                        ui.selectable_value(&mut w.snap, g, format!("{g}"));
                    }
                });
        });
        ui.weak(match w.cfg.shape.custom_symmetry {
            Symmetry::Mirror => "Click to add corners on the left half (clicks on the right are mirrored). Start and end on the centre line. Drag corners to move them, right-click to delete, click an edge to add a corner there.",
            _ => "Click to add corners in order around the outline. Drag corners to move them, right-click to delete, click an edge to add a corner there.",
        });
    }

    // canvas
    let plan = w.plan();
    let avail = egui::vec2(ui.available_width().max(480.0), 300.0);
    let (rect, resp) = ui.allocate_exact_size(
        avail,
        if custom {
            egui::Sense::click_and_drag()
        } else {
            egui::Sense::hover()
        },
    );
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 4.0, egui::Color32::from_gray(22));
    let view = ShapeView::new(
        egui::Rect::from_min_max(rect.min + egui::vec2(12.0, 12.0), rect.max - egui::vec2(12.0, 24.0)),
        dims,
    );
    let box_rect = view.rect();
    // grid every 512 units
    let grid = egui::Stroke::new(1.0_f32, egui::Color32::from_gray(38));
    let mut gx = 512.0;
    while gx < dims.x / 2.0 {
        for s in [-1.0, 1.0] {
            let x = view.to_screen((s * gx / (dims.x / 2.0), 0.0)).x;
            painter.line_segment([egui::pos2(x, box_rect.top()), egui::pos2(x, box_rect.bottom())], grid);
        }
        gx += 512.0;
    }
    let mut gy = 512.0;
    while gy < dims.y / 2.0 {
        for s in [-1.0, 1.0] {
            let y = view.to_screen((0.0, s * gy / (dims.y / 2.0))).y;
            painter.line_segment([egui::pos2(box_rect.left(), y), egui::pos2(box_rect.right(), y)], grid);
        }
        gy += 512.0;
    }
    painter.rect_stroke(
        box_rect,
        0.0,
        egui::Stroke::new(1.0_f32, egui::Color32::from_gray(70)),
        egui::StrokeKind::Middle,
    );
    if custom && w.cfg.shape.custom_symmetry == Symmetry::Mirror {
        let c = view.center;
        painter.line_segment(
            [egui::pos2(c.x, box_rect.top()), egui::pos2(c.x, box_rect.bottom())],
            egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(90, 130, 200)),
        );
    }
    let (outline, holes) = w.cfg.shape.normalized();
    if outline.len() >= 3 {
        let mut polys = vec![outline.iter().map(|&p| view.to_screen(p)).collect::<Vec<_>>()];
        polys.extend(holes.iter().map(|h| h.iter().map(|&p| view.to_screen(p)).collect()));
        let fill = if plan.is_ok() {
            egui::Color32::from_rgb(120, 78, 36)
        } else {
            egui::Color32::from_rgb(110, 45, 40)
        };
        fill_polygon(&painter, &polys, rect, fill);
        for p in &polys {
            let mut closed = p.clone();
            closed.push(p[0]);
            painter.add(egui::Shape::line(
                closed,
                egui::Stroke::new(2.0_f32, egui::Color32::from_rgb(240, 170, 80)),
            ));
        }
    }
    // grid on top of the fill, faintly
    let faint = egui::Stroke::new(1.0_f32, egui::Color32::from_white_alpha(14));
    let mut gx = 512.0;
    while gx < dims.x / 2.0 {
        for sgn in [-1.0, 1.0] {
            let x = view.to_screen((sgn * gx / (dims.x / 2.0), 0.0)).x;
            painter.line_segment([egui::pos2(x, box_rect.top()), egui::pos2(x, box_rect.bottom())], faint);
        }
        gx += 512.0;
    }
    let mut gy = 512.0;
    while gy < dims.y / 2.0 {
        for sgn in [-1.0, 1.0] {
            let y = view.to_screen((0.0, sgn * gy / (dims.y / 2.0))).y;
            painter.line_segment([egui::pos2(box_rect.left(), y), egui::pos2(box_rect.right(), y)], faint);
        }
        gy += 512.0;
    }
    // planned bases and objective
    if let Ok((_, plan)) = &plan {
        let to_norm = |p: P2| (p.0 / (dims.x / 2.0), p.1 / (dims.y / 2.0));
        for (slot, color) in [
            (plan.red, egui::Color32::from_rgb(220, 70, 60)),
            (plan.blu, egui::Color32::from_rgb(70, 120, 230)),
        ] {
            let (lo, hi) = slot.keep_out(0.0);
            let r = egui::Rect::from_two_pos(view.to_screen(to_norm(lo)), view.to_screen(to_norm(hi)));
            painter.rect_filled(r, 2.0, color.gamma_multiply(0.6));
            painter.rect_stroke(r, 2.0, egui::Stroke::new(1.5_f32, color), egui::StrokeKind::Inside);
            let door = view.to_screen(to_norm(slot.to_world(slot.depth + 40.0, 0.0)));
            painter.circle_filled(door, 3.5, egui::Color32::WHITE);
        }
        let o = view.to_screen(to_norm(plan.objective));
        let zone = egui::vec2(
            (192.0 / (dims.x / 2.0)) as f32 * view.half.x,
            (192.0 / (dims.y / 2.0)) as f32 * view.half.y,
        );
        painter.rect_stroke(
            egui::Rect::from_center_size(o, zone * 2.0),
            2.0,
            egui::Stroke::new(1.5_f32, egui::Color32::from_rgb(250, 220, 90)),
            egui::StrokeKind::Middle,
        );
        painter.circle_filled(o, 5.0, egui::Color32::from_rgb(250, 220, 90));
    }
    painter.text(
        rect.right_bottom() - egui::vec2(8.0, 6.0),
        egui::Align2::RIGHT_BOTTOM,
        format!("{} x {} units", dims.x, dims.y),
        egui::FontId::proportional(12.0),
        egui::Color32::from_gray(150),
    );

    if custom {
        edit_custom_shape(ui, &painter, &resp, &view, w, dims);
    }

    match &plan {
        Ok(_) => {
            ui.horizontal(|ui| {
                ui.colored_label(egui::Color32::from_rgb(220, 70, 60), "■ RED base");
                ui.colored_label(egui::Color32::from_rgb(70, 120, 230), "■ BLU base");
                ui.colored_label(egui::Color32::from_rgb(250, 220, 90), "● objective");
                ui.weak("(white dots are the spawn doors)");
            });
        }
        Err(e) => {
            ui.colored_label(egui::Color32::from_rgb(240, 100, 90), e);
        }
    }
}

/// Mouse editing of the drawn outline on the canvas.
fn edit_custom_shape(
    ui: &egui::Ui,
    painter: &egui::Painter,
    resp: &egui::Response,
    view: &ShapeView,
    w: &mut WizardUi,
    dims: yellowhammer_core::Vec3,
) {
    let mirror = w.cfg.shape.custom_symmetry == Symmetry::Mirror;
    let (du, dv) = (w.snap / (dims.x / 2.0), w.snap / (dims.y / 2.0));
    let snap = |(u, v): P2| {
        let s = |x: f64, d: f64| {
            let r = (x / d).round() * d;
            // let the edges of the box be reachable even off-grid
            if (x.abs() - 1.0).abs() < d / 2.0 {
                x.signum()
            } else {
                r.clamp(-1.0, 1.0)
            }
        };
        let mut p = (s(u, du), s(v, dv));
        if mirror {
            p.0 = -p.0.abs();
        }
        p
    };
    let pts = &mut w.cfg.shape.custom;
    let pointer = ui.ctx().pointer_latest_pos();
    let near = |q: egui::Pos2, pts: &[P2]| pts.iter().position(|&p| view.to_screen(p).distance(q) < 9.0);

    // handles
    for (i, &p) in pts.iter().enumerate() {
        let sp = view.to_screen(p);
        let hot = w.drag_point == Some(i) || pointer.is_some_and(|q| sp.distance(q) < 9.0);
        painter.circle_filled(sp, if hot { 6.5 } else { 5.0 }, egui::Color32::WHITE);
        painter.circle_stroke(sp, 5.0, egui::Stroke::new(1.5_f32, egui::Color32::from_rgb(240, 170, 80)));
        if mirror && p.0 != 0.0 {
            painter.circle_stroke(
                view.to_screen((-p.0, p.1)),
                4.0,
                egui::Stroke::new(1.0_f32, egui::Color32::from_gray(160)),
            );
        }
    }
    if mirror && pts.len() >= 2 {
        // the open path as drawn
        let line: Vec<egui::Pos2> = pts.iter().map(|&p| view.to_screen(p)).collect();
        painter.add(egui::Shape::line(line, egui::Stroke::new(2.5_f32, egui::Color32::WHITE)));
    }

    if resp.drag_started_by(egui::PointerButton::Primary) {
        // where the button went down, not where the drag was recognised
        let origin = ui.input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos());
        w.drag_point = origin.and_then(|q| near(q, pts));
    }
    if let (Some(i), Some(q)) = (w.drag_point, resp.interact_pointer_pos()) {
        if resp.dragged() && i < pts.len() {
            pts[i] = snap(view.to_norm(q));
        }
    }
    if resp.drag_stopped() {
        w.drag_point = None;
    }
    if resp.secondary_clicked() {
        if let Some(i) = resp.interact_pointer_pos().and_then(|q| near(q, pts)) {
            pts.remove(i);
        }
    }
    if resp.clicked() {
        if let Some(q) = resp.interact_pointer_pos() {
            if near(q, pts).is_none() {
                let p = snap(view.to_norm(q));
                // on an edge: insert there, otherwise add at the end
                let n = pts.len();
                let edge_count = if mirror { n.saturating_sub(1) } else { n };
                let on_edge = (0..edge_count).find(|&i| {
                    let (a, b) = (view.to_screen(pts[i]), view.to_screen(pts[(i + 1) % n]));
                    let ab = b - a;
                    let t = ((q - a).dot(ab) / ab.length_sq().max(1e-6)).clamp(0.0, 1.0);
                    (a + ab * t).distance(q) < 6.0 && t > 0.05 && t < 0.95
                });
                match on_edge {
                    Some(i) => pts.insert(i + 1, p),
                    None => pts.push(p),
                }
            }
        }
    }
}

fn sky_label(name: &str, lib: &Library) -> String {
    let label = catalog::skyboxes()
        .into_iter()
        .find(|s| s.name == name)
        .map(|s| s.label)
        .unwrap_or(name);
    if lib.install.is_some() && !lib.assets.has_sky(name) {
        format!("{label} ({name}) - not found in your TF2")
    } else {
        format!("{label} ({name})")
    }
}

// ---------------------------------------------------------------- toolbar

fn toolbar(ctx: &egui::Context, editor: &mut Editor, st: &mut UiState) {
    egui::TopBottomPanel::top("toolbar").show(ctx, |ui| {
        ui.horizontal_wrapped(|ui| {
            let name = editor.doc.as_ref().map(|d| d.settings.name.clone()).unwrap_or_default();
            ui.label(egui::RichText::new(format!("{name}{}", if editor.dirty { " *" } else { "" })).strong());
            ui.separator();
            if ui.button("New").clicked() {
                start_wizard(st);
            }
            if ui.button("Open").clicked() {
                st.show_open = true;
            }
            if ui.button("Save").on_hover_text("Ctrl+S").clicked() {
                if let Err(e) = editor.save() {
                    editor.status = format!("Save failed: {e}");
                }
            }
            if ui
                .button("Export VMF")
                .on_hover_text("Write a .vmf you can also open in Hammer")
                .clicked()
            {
                if let Err(e) = editor.export_vmf() {
                    editor.status = format!("Export failed: {e}");
                }
            }
            ui.separator();
            if ui
                .add_enabled(editor.can_undo(), egui::Button::new("Undo"))
                .on_hover_text("Ctrl+Z")
                .clicked()
            {
                editor.undo();
            }
            if ui
                .add_enabled(editor.can_redo(), egui::Button::new("Redo"))
                .on_hover_text("Ctrl+Y")
                .clicked()
            {
                editor.redo();
            }
            ui.separator();
            ui.checkbox(&mut editor.snap, "Snap").on_hover_text("G toggles grid snapping");
            if let Some(doc) = editor.doc.as_mut() {
                egui::ComboBox::from_id_salt("grid")
                    .width(60.0)
                    .selected_text(format!("{}", doc.settings.grid))
                    .show_ui(ui, |ui| {
                        for g in [1.0, 4.0, 8.0, 16.0, 32.0, 64.0, 128.0] {
                            ui.selectable_value(&mut doc.settings.grid, g, format!("{g}"));
                        }
                    });
            }
            if ui.button("Top view").on_hover_text("T").clicked() {
                st.top_view_request = true;
            }
            if ui.button("3D view").on_hover_text("V: angled view of the whole map").clicked() {
                st.angled_view_request = true;
            }
            if ui.button("Focus").on_hover_text("F: frame the selection").clicked() {
                st.focus_request = true;
            }
            if ui
                .button("Intro camera")
                .on_hover_text("Set what players see when they join the map (before picking a team). Opens the camera so you can fly it into position.")
                .clicked()
            {
                crate::viewport::intro_camera_from_view(editor, st);
            }
            ui.checkbox(&mut st.show_triggers, "Zones")
                .on_hover_text("Show respawn rooms, capture zones and other trigger volumes (H). Hidden zones can't be clicked.");
            ui.separator();
            let play = egui::Button::new(
                egui::RichText::new("Compile & Play")
                    .strong()
                    .color(egui::Color32::from_rgb(120, 220, 120)),
            );
            if ui.add(play).on_hover_text("F9").clicked() {
                st.show_compile = true;
            }
            ui.separator();
            if ui.button("Settings").clicked() {
                st.show_settings = true;
            }
            if ui.button("Help").clicked() {
                st.show_help = true;
            }
        });
    });
}

// ---------------------------------------------------------------- explorer

/// Explorer thumbnails as egui textures.
#[derive(Resource, Default)]
pub struct ThumbTextures {
    /// Finished renders waiting to be uploaded (filled by the scene system).
    pub pending: Vec<(ThumbKey, Option<image::RgbaImage>)>,
    ready: HashMap<ThumbKey, Option<egui::TextureHandle>>,
}

#[derive(Clone, Copy)]
enum Thumb {
    Loading,
    Ready(egui::TextureId),
    Missing,
}

impl ThumbTextures {
    pub fn clear(&mut self) {
        self.pending.clear();
        self.ready.clear();
    }

    fn upload(&mut self, ctx: &egui::Context) {
        for (k, img) in std::mem::take(&mut self.pending) {
            let tex = img.map(|i| {
                let ci = egui::ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], i.as_raw());
                ctx.load_texture(format!("thumb:{k:?}"), ci, egui::TextureOptions::LINEAR)
            });
            self.ready.insert(k, tex);
        }
    }

    /// The thumbnail for `key`, asking the workers for it the first time.
    fn get(&mut self, key: &ThumbKey, service: &mut AssetService) -> Thumb {
        match self.ready.get(key) {
            Some(Some(t)) => Thumb::Ready(t.id()),
            Some(None) => Thumb::Missing,
            None => {
                service.request_thumb(key.clone());
                Thumb::Loading
            }
        }
    }
}

struct Item {
    key: ThumbKey,
    label: String,
    hint: String,
    place: Placeable,
}

fn short(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let t: String = s.chars().take(n.saturating_sub(1)).collect();
        format!("{t}…")
    }
}

fn paint_thumb(ui: &egui::Ui, rect: egui::Rect, thumb: Thumb) {
    let p = ui.painter();
    match thumb {
        Thumb::Ready(id) => {
            p.image(
                id,
                rect,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
        }
        Thumb::Loading => {
            p.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "…",
                egui::FontId::proportional(18.0),
                ui.visuals().weak_text_color(),
            );
        }
        Thumb::Missing => {
            p.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "?",
                egui::FontId::proportional(18.0),
                ui.visuals().weak_text_color(),
            );
        }
    }
}

/// One explorer entry, as a grid tile or a list row. Drag it onto the map,
/// double-click to drop it in front of the camera, hover for a big preview.
fn item_widget(ui: &mut egui::Ui, st: &mut UiState, thumbs: &mut ThumbTextures, service: &mut AssetService, it: Item) {
    let grid = st.grid_view;
    let size = if grid { st.tile_size } else { 30.0 };
    let desired = if grid {
        egui::vec2(size, size + 16.0)
    } else {
        egui::vec2(ui.available_width(), size)
    };
    let (rect, resp) = ui.allocate_exact_size(desired, egui::Sense::click_and_drag());
    let visible = ui.is_rect_visible(rect);
    let thumb = if visible { thumbs.get(&it.key, service) } else { Thumb::Loading };
    if visible {
        let bg = if resp.hovered() || resp.dragged() {
            ui.visuals().widgets.hovered.weak_bg_fill
        } else {
            ui.visuals().extreme_bg_color
        };
        if grid {
            let img = egui::Rect::from_min_size(rect.min, egui::vec2(size, size));
            ui.painter().rect_filled(img, 6.0, bg);
            paint_thumb(ui, img.shrink(3.0), thumb);
            ui.painter().text(
                egui::pos2(rect.center().x, img.bottom() + 1.0),
                egui::Align2::CENTER_TOP,
                short(&it.label, (size / 6.2) as usize),
                egui::FontId::proportional(11.0),
                ui.visuals().text_color(),
            );
        } else {
            ui.painter().rect_filled(rect, 4.0, bg);
            let icon = egui::Rect::from_min_size(rect.min + egui::vec2(2.0, 1.0), egui::vec2(size - 2.0, size - 2.0));
            paint_thumb(ui, icon, thumb);
            ui.painter().text(
                egui::pos2(icon.right() + 8.0, rect.center().y),
                egui::Align2::LEFT_CENTER,
                &it.label,
                egui::FontId::proportional(13.0),
                ui.visuals().text_color(),
            );
        }
    }
    if resp.drag_started() {
        st.dragging = Some(it.place.clone());
        st.drag_thumb = Some(it.key.clone());
    }
    if resp.double_clicked() {
        st.place_at_view = Some(it.place.clone());
    }
    let hint = it.hint.clone();
    resp.on_hover_ui(move |ui| {
        if let Thumb::Ready(id) = thumb {
            ui.image((id, egui::vec2(crate::assets::THUMB_SIZE as f32, crate::assets::THUMB_SIZE as f32)));
        }
        ui.label(hint);
        ui.weak("Drag onto the map, or double-click");
    });
}

fn item_grid(ui: &mut egui::Ui, st: &mut UiState, thumbs: &mut ThumbTextures, service: &mut AssetService, items: Vec<Item>) {
    if st.grid_view {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
            for it in items {
                item_widget(ui, st, thumbs, service, it);
            }
        });
    } else {
        ui.spacing_mut().item_spacing.y = 2.0;
        for it in items {
            item_widget(ui, st, thumbs, service, it);
        }
    }
}

fn matches(filter: &str, text: &str) -> bool {
    filter.is_empty() || text.to_lowercase().contains(filter)
}

/// Gibs (breakable pieces), 3D-skybox copies and LOD variants clutter the list.
fn is_clutter(path: &str) -> bool {
    path.contains("/gibs/") || path.contains("_gib") || path.contains("skybox") || path.contains("_sb.") || path.contains("_lod")
}

fn prop_item(p: &yellowhammer_core::assets::PropAsset) -> Item {
    Item {
        key: ThumbKey::Prop(p.path.clone()),
        label: p.name.clone(),
        hint: p.path.clone(),
        place: Placeable::Prop(p.path.clone()),
    }
}

fn material_item(path: &str, label: &str) -> Item {
    Item {
        key: ThumbKey::Material(path.to_lowercase()),
        label: label.to_string(),
        hint: path.to_string(),
        place: Placeable::Material(path.to_string()),
    }
}

fn explorer(ctx: &egui::Context, st: &mut UiState, lib: &mut Library, thumbs: &mut ThumbTextures, service: &mut AssetService) {
    egui::SidePanel::left("explorer")
        .resizable(true)
        .default_width(300.0)
        .show(ctx, |ui| {
            ui.heading("Assets");
            ui.horizontal_wrapped(|ui| {
                for (tab, label) in [
                    (ExplorerTab::Shapes, "Shapes"),
                    (ExplorerTab::Gameplay, "Gameplay"),
                    (ExplorerTab::Props, "Props"),
                    (ExplorerTab::Materials, "Materials"),
                ] {
                    ui.selectable_value(&mut st.tab, tab, label);
                }
            });
            ui.add(egui::TextEdit::singleline(&mut st.filter).hint_text("Search..."));
            ui.horizontal(|ui| {
                ui.selectable_value(&mut st.grid_view, true, "Icons");
                ui.selectable_value(&mut st.grid_view, false, "List");
                if st.grid_view {
                    ui.add(egui::Slider::new(&mut st.tile_size, 56.0..=160.0).show_value(false))
                        .on_hover_text("Icon size");
                }
            });
            if st.tab == ExplorerTab::Props {
                ui.checkbox(&mut st.show_clutter, "Show gibs and skybox props");
            }
            ui.separator();
            let filter = st.filter.to_lowercase();
            let tab = st.tab;
            let mut rescan = false;
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match tab {
                ExplorerTab::Shapes => {
                    let presets = catalog::shape_presets();
                    let mut cats: Vec<&str> = presets.iter().map(|p| p.category).collect();
                    cats.dedup();
                    for cat in cats {
                        ui.label(egui::RichText::new(cat).strong());
                        let items = presets
                            .iter()
                            .filter(|p| p.category == cat && matches(&filter, p.label))
                            .map(|p| {
                                let s = p.shape.size();
                                let detail = if p.class == Some("func_detail") {
                                    "\nDetail: doesn't block visibility"
                                } else {
                                    ""
                                };
                                Item {
                                    key: ThumbKey::Shape(p.key),
                                    label: p.label.to_string(),
                                    hint: format!("{} x {} x {} units{detail}", s.x, s.y, s.z),
                                    place: Placeable::Shape(p.key),
                                }
                            })
                            .collect();
                        item_grid(ui, st, thumbs, service, items);
                        ui.add_space(6.0);
                    }
                }
                ExplorerTab::Gameplay => {
                    let items = catalog::entity_presets()
                        .into_iter()
                        .filter(|p| matches(&filter, p.label))
                        .map(|p| Item {
                            key: ThumbKey::Entity(p.key),
                            label: p.label.to_string(),
                            hint: p.classname.to_string(),
                            place: Placeable::Entity(p.key),
                        })
                        .collect();
                    item_grid(ui, st, thumbs, service, items);
                }
                ExplorerTab::Props => {
                    if lib.assets.props.is_empty() {
                        ui.label("No props found. Set your TF2 folder in Settings, or add .mdl files to your assets folder.");
                    }
                    let clutter_ok = st.show_clutter;
                    if !filter.is_empty() {
                        let items: Vec<Item> = lib
                            .assets
                            .props
                            .iter()
                            .filter(|p| (clutter_ok || !is_clutter(&p.path)) && matches(&filter, &p.path))
                            .take(400)
                            .map(prop_item)
                            .collect();
                        if items.is_empty() {
                            ui.weak("Nothing matches.");
                        }
                        item_grid(ui, st, thumbs, service, items);
                    } else {
                        for folder in lib.assets.prop_folders() {
                            let in_folder =
                                |p: &&yellowhammer_core::assets::PropAsset| p.folder == folder && (clutter_ok || !is_clutter(&p.path));
                            let n = lib.assets.props.iter().filter(in_folder).count();
                            if n == 0 {
                                continue;
                            }
                            egui::CollapsingHeader::new(format!("{folder} ({n})"))
                                .default_open(false)
                                .show(ui, |ui| {
                                    let items = lib.assets.props.iter().filter(in_folder).map(prop_item).collect();
                                    item_grid(ui, st, thumbs, service, items);
                                });
                        }
                    }
                    ui.separator();
                    rescan |= custom_assets_box(ui, lib);
                }
                ExplorerTab::Materials => {
                    ui.label(egui::RichText::new("Basics").strong());
                    let basics = catalog::default_materials()
                        .into_iter()
                        .filter(|(l, _)| matches(&filter, l))
                        .map(|(l, m)| material_item(m, l))
                        .collect();
                    item_grid(ui, st, thumbs, service, basics);
                    ui.weak("Drop a material onto a shape to paint it, or double-click to paint the selection.");
                    if !filter.is_empty() {
                        let items = lib
                            .assets
                            .materials
                            .iter()
                            .filter(|m| matches(&filter, &m.path))
                            .take(400)
                            .map(|m| material_item(&m.path, m.path.rsplit('/').next().unwrap_or(&m.path)))
                            .collect();
                        item_grid(ui, st, thumbs, service, items);
                    } else {
                        for folder in lib.assets.material_folders() {
                            let n = lib.assets.materials.iter().filter(|m| m.folder == folder).count();
                            egui::CollapsingHeader::new(format!("{folder} ({n})"))
                                .default_open(false)
                                .show(ui, |ui| {
                                    let items = lib
                                        .assets
                                        .materials
                                        .iter()
                                        .filter(|m| m.folder == folder)
                                        .map(|m| material_item(&m.path, m.path.rsplit('/').next().unwrap_or(&m.path)))
                                        .collect();
                                    item_grid(ui, st, thumbs, service, items);
                                });
                        }
                    }
                    ui.separator();
                    rescan |= custom_assets_box(ui, lib);
                }
            });
            if rescan {
                lib.rescan();
            }
        });
}

/// Returns true if the user asked for a rescan.
fn custom_assets_box(ui: &mut egui::Ui, lib: &Library) -> bool {
    ui.label(egui::RichText::new("Your own assets").strong());
    ui.weak("Drag image files (PNG/JPG) onto the window to turn them into materials, or .mdl/.vmt/.vtf files to add them as-is.");
    ui.weak(format!("Folder: {}", lib.custom_dir.display()));
    let mut rescan = false;
    ui.horizontal(|ui| {
        if ui.button("Open folder").clicked() {
            open_folder(&lib.custom_dir);
        }
        rescan = ui.button("Rescan").clicked();
    });
    rescan
}

// ---------------------------------------------------------------- inspector

fn vec_row(ui: &mut egui::Ui, label: &str, v: &mut yellowhammer_core::Vec3, speed: f64) {
    ui.label(label);
    ui.horizontal(|ui| {
        ui.add(egui::DragValue::new(&mut v.x).speed(speed).prefix("x "));
        ui.add(egui::DragValue::new(&mut v.y).speed(speed).prefix("y "));
        ui.add(egui::DragValue::new(&mut v.z).speed(speed).prefix("z "));
    });
    ui.end_row();
}

fn team_combo(ui: &mut egui::Ui, kvs: &mut Vec<(String, String)>) {
    let Some(cur) = get_kv(kvs, "TeamNum").and_then(|v| v.parse::<u8>().ok()) else {
        return;
    };
    let mut team = Team::from_num(cur);
    ui.label("Team");
    egui::ComboBox::from_id_salt("team").selected_text(team.label()).show_ui(ui, |ui| {
        for t in [Team::Any, Team::Red, Team::Blu] {
            ui.selectable_value(&mut team, t, t.label());
        }
    });
    ui.end_row();
    if team.team_num() != cur {
        set_kv(kvs, "TeamNum", team.team_num());
    }
}

fn kv_grid(ui: &mut egui::Ui, kvs: &mut [(String, String)]) {
    egui::CollapsingHeader::new(format!("Keyvalues ({})", kvs.len()))
        .default_open(false)
        .show(ui, |ui| {
            egui::Grid::new("kvs").num_columns(2).striped(true).show(ui, |ui| {
                for (k, v) in kvs.iter_mut() {
                    ui.label(k.as_str());
                    ui.add(egui::TextEdit::singleline(v).desired_width(150.0));
                    ui.end_row();
                }
            });
        });
}

/// The material a brush shows. Editing it repaints the visible faces and
/// leaves hidden tool faces (nodraw undersides, sky) alone.
fn material_row(ui: &mut egui::Ui, b: &mut yellowhammer_core::document::BrushData) {
    let roles = b.face_roles();
    let shown = b.materials.visible_material(&roles).to_string();
    ui.label("Material")
        .on_hover_text("Drag a material from the explorer onto the shape, or type its path. Hold Shift while dropping to paint one face.");
    let mut text = shown.clone();
    if ui.add(egui::TextEdit::singleline(&mut text).desired_width(170.0)).lost_focus() && text.trim() != shown && !text.trim().is_empty() {
        b.materials = b.materials.paint_visible(&roles, text.trim());
    }
    ui.end_row();
    let differing = roles
        .iter()
        .filter(|r| {
            let m = b.materials.for_role(**r);
            m != shown && !yellowhammer_core::document::FaceMaterials::is_tool(m)
        })
        .count();
    if differing > 0 {
        ui.label("");
        if ui.small_button(format!("Use it on all faces ({differing} differ)")).clicked() {
            b.materials = b.materials.paint_visible(&roles, &shown);
        }
        ui.end_row();
    }
}

/// A brightness picker using the named levels. `0` shows as "None".
/// Returns true when the user picked a level.
fn brightness_combo(ui: &mut egui::Ui, id: &str, value: &mut f64) -> bool {
    use yellowhammer_core::lights;
    let text = if *value <= 0.0 { "None" } else { lights::level_label(*value) };
    let mut picked = false;
    egui::ComboBox::from_id_salt(id).selected_text(text).show_ui(ui, |ui| {
        for (label, b) in lights::LEVELS {
            if ui.selectable_label(text == label, label).clicked() {
                *value = b;
                picked = true;
            }
        }
    });
    picked
}

/// Friendly controls for a light's brightness, colour and reach.
fn light_section(ui: &mut egui::Ui, o: &mut MapObject) {
    use yellowhammer_core::lights::{self, LightParams};
    let ObjectKind::Entity(e) = &mut o.kind else { return };
    ui.separator();
    ui.strong("Light");
    let before = LightParams::read(&e.keyvalues);
    let mut p = before;
    egui::Grid::new("light_params").num_columns(2).show(ui, |ui| {
        ui.label("Brightness");
        ui.add(egui::Slider::new(&mut p.brightness, 10.0..=1500.0).logarithmic(true).step_by(10.0));
        ui.end_row();
        ui.label("");
        ui.horizontal(|ui| {
            for (label, b) in lights::LEVELS {
                if ui.small_button(label).clicked() {
                    p.brightness = b;
                }
            }
        });
        ui.end_row();
        ui.label("Colour");
        ui.horizontal(|ui| {
            ui.color_edit_button_srgb(&mut p.color);
            for (label, c) in [("Warm", lights::WARM_WHITE), ("White", [255, 255, 255]), ("Cool", [200, 220, 255]), ("RED", [255, 170, 150]), ("BLU", [160, 190, 255])] {
                if ui.small_button(label).clicked() {
                    p.color = c;
                }
            }
        });
        ui.end_row();
        ui.label("Reach");
        ui.add(egui::Slider::new(&mut p.reach, 128.0..=2048.0).step_by(16.0).suffix(" units"))
            .on_hover_text("Distance where the light fades to nothing. It's at half strength 40% of the way out (the inner ring in the viewport).");
        ui.end_row();
    });
    ui.weak("Lighting is worked out when you compile, so check it with Compile & Play.");
    if p != before {
        p.write(&mut e.keyvalues);
    }
}

/// Payload track node: add a node after it, or remove it.
fn track_section(ui: &mut egui::Ui, editor: &mut Editor, id: yellowhammer_core::ObjectId) {
    use yellowhammer_core::objectives;
    ui.separator();
    ui.strong("Payload track");
    ui.weak("Drag nodes to reshape the track; the cart follows it from the first node to the last, and climbs ramps with it.");
    let Some(doc) = editor.doc.as_ref() else { return };
    let order = objectives::track_order(doc);
    if let Some(i) = order.iter().position(|n| *n == id) {
        ui.label(format!("Node {} of {}", i + 1, order.len()));
    }
    let blocker = objectives::node_removal_blocker(doc, id);
    let mut new_sel = None;
    ui.horizontal(|ui| {
        if ui.button("Add node after").on_hover_text("Adds a node halfway to the next one (or past the end), to bend the track there.").clicked() {
            editor.checkpoint();
            if let Some(d) = editor.doc.as_mut() {
                new_sel = objectives::insert_node_after(d, id);
            }
            editor.structure_version += 1;
        }
        let r = ui.add_enabled(blocker.is_none(), egui::Button::new("Remove node"));
        let r = match blocker {
            Some(why) => r.on_disabled_hover_text(format!("{why} It can be moved but not removed.")),
            None => r.on_hover_text("Joins the nodes on either side."),
        };
        if r.clicked() {
            editor.checkpoint();
            if let Some(d) = editor.doc.as_mut() {
                objectives::remove_node(d, id);
            }
            editor.select(None);
            editor.structure_version += 1;
        }
    });
    if let Some(n) = new_sel {
        editor.select(Some(n));
        editor.status = "Added a track node. Drag it to bend the track.".into();
    }
}

/// "Light this area": fills the selection's bounds with ceiling lights.
fn light_area_button(ui: &mut egui::Ui, editor: &mut Editor) {
    use yellowhammer_core::lights::{self, LightParams};
    let r = ui
        .button("Light this area")
        .on_hover_text("Adds a grid of lights inside the selection: just under the top of a room or building, or above a floor or platform. Select all the walls and the roof of an enclosure to light the whole space.");
    if !r.clicked() {
        return;
    }
    let Some(doc) = editor.doc.as_ref() else { return };
    let bounds = editor
        .selected()
        .iter()
        .filter_map(|id| doc.get(*id))
        .map(crate::scene::object_bounds)
        .reduce(|a, b| yellowhammer_core::geom::Aabb::new(a.min.min(b.min), a.max.max(b.max)));
    let Some(area) = bounds else { return };
    let lights = lights::fill(&area, "Light", lights::LIGHTS_GROUP, LightParams::default());
    let outside = lights.iter().filter(|l| !doc.settings.is_inside(l.transform.origin)).count();
    if lights.len() > 64 {
        editor.status = "That area is very large; select one room or building to light it.".into();
        return;
    }
    editor.checkpoint();
    let doc = editor.doc.as_mut().unwrap();
    let keep: Vec<MapObject> = lights.into_iter().filter(|l| doc.settings.is_inside(l.transform.origin)).collect();
    let ids: Vec<_> = keep.into_iter().map(|l| doc.add(l)).collect();
    editor.structure_version += 1;
    let n = ids.len();
    editor.select_many(&ids, false);
    editor.status = if n == 0 {
        "Those lights would all be outside the sealed map, so none were added.".into()
    } else if outside > 0 {
        format!("Added {n} lights ({outside} would have been outside the map, so were skipped). Adjust them together in the Selection panel.")
    } else {
        format!("Added {n} lights. They're selected, so you can move or delete them together.")
    };
}

/// Friendly controls for an `info_observer_point`. Returns true when the
/// camera was just made the intro camera (the others must be demoted).
fn camera_section(ui: &mut egui::Ui, o: &mut MapObject, st: &mut UiState) -> bool {
    ui.separator();
    ui.strong("Camera");
    let ObjectKind::Entity(e) = &mut o.kind else { return false };
    let was_intro = get_kv(&e.keyvalues, "defaultwelcome").is_some_and(|v| v.trim() == "1");
    let mut intro = was_intro;
    ui.checkbox(&mut intro, "Intro view").on_hover_text(
        "What players see when they join, while picking a team. A map uses one intro camera; every camera is also a spectator view.",
    );
    if intro != was_intro {
        set_kv(&mut e.keyvalues, "defaultwelcome", if intro { 1 } else { 0 });
    }
    let mut fov = get_kv(&e.keyvalues, "fov")
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|f| *f > 1.0)
        .unwrap_or(90.0);
    ui.horizontal(|ui| {
        ui.label("Field of view");
        if ui
            .add(egui::Slider::new(&mut fov, 50.0..=120.0).step_by(1.0).suffix("°"))
            .on_hover_text("90 matches most players' setting. Wider shows more of the map.")
            .changed()
        {
            set_kv(&mut e.keyvalues, "fov", fov.round());
        }
    });
    ui.horizontal(|ui| {
        let piloting = st.pilot == Some(o.id);
        if piloting {
            if ui.button("Done").on_hover_text("Stop looking through this camera (Esc)").clicked() {
                st.pilot = None;
            }
        } else if ui
            .button("Look through")
            .on_hover_text("See exactly what this camera sees. Fly with right mouse + WASD and the camera moves with you.")
            .clicked()
        {
            st.pilot = Some(o.id);
            st.pilot_enter = true;
        }
        if !piloting {
            if let Some((origin, angles)) = st.view {
                if ui
                    .button("Move to my view")
                    .on_hover_text("Put the camera where the viewport is looking from now.")
                    .clicked()
                {
                    o.transform.origin = yellowhammer_core::Vec3::new(origin.x.round(), origin.y.round(), origin.z.round());
                    o.transform.angles =
                        yellowhammer_core::Angles::new((angles.pitch * 10.0).round() / 10.0, (angles.yaw * 10.0).round() / 10.0, 0.0);
                }
            }
        }
    });
    ui.weak("Ctrl+drag the camera in the map to aim it; drag to move, Shift+drag for height.");
    intro && !was_intro
}

/// Live camera preview (bottom right of the viewport) and the "looking
/// through a camera" banner with a 16:9 frame guide.
fn camera_overlays(ctx: &egui::Context, vp: egui::Rect, editor: &mut Editor, st: &mut UiState, preview: &crate::preview::CameraPreview) {
    if let Some(id) = st.pilot {
        let name = editor
            .doc
            .as_ref()
            .and_then(|d| d.get(id))
            .map(|o| o.name.clone())
            .unwrap_or_default();
        // what a 16:9 screen shows; everything outside is shaded
        let ([x0, y0, x1, y1], _) = crate::viewport::pilot_frame([vp.min.x, vp.min.y, vp.max.x, vp.max.y]);
        let fr = egui::Rect::from_min_max(egui::pos2(x0, y0), egui::pos2(x1, y1));
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Background, egui::Id::new("pilot_frame")));
        let shade = egui::Color32::from_black_alpha(160);
        for band in [
            egui::Rect::from_min_max(vp.min, egui::pos2(fr.min.x, vp.max.y)),
            egui::Rect::from_min_max(egui::pos2(fr.max.x, vp.min.y), vp.max),
            egui::Rect::from_min_max(vp.min, egui::pos2(vp.max.x, fr.min.y)),
            egui::Rect::from_min_max(egui::pos2(vp.min.x, fr.max.y), vp.max),
        ] {
            if band.width() > 0.5 && band.height() > 0.5 {
                painter.rect_filled(band, 0.0, shade);
            }
        }
        painter.rect_stroke(
            fr,
            0.0,
            egui::Stroke::new(1.5_f32, egui::Color32::from_rgb(255, 205, 60)),
            egui::StrokeKind::Inside,
        );
        // rule-of-thirds guide
        let thirds = egui::Stroke::new(1.0_f32, egui::Color32::from_white_alpha(40));
        for i in 1..3 {
            let x = fr.min.x + fr.width() * i as f32 / 3.0;
            let y = fr.min.y + fr.height() * i as f32 / 3.0;
            painter.line_segment([egui::pos2(x, fr.min.y), egui::pos2(x, fr.max.y)], thirds);
            painter.line_segment([egui::pos2(fr.min.x, y), egui::pos2(fr.max.x, y)], thirds);
        }
        egui::Area::new(egui::Id::new("pilot_banner"))
            .fixed_pos(egui::pos2(vp.center().x - 270.0, vp.max.y - 84.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width(520.0);
                    ui.horizontal(|ui| {
                        ui.strong(format!("Looking through {name}"));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Done").on_hover_text("Esc").clicked() {
                                st.pilot = None;
                                editor.status = "Camera set. Press Compile & Play to see it in game.".into();
                            }
                        });
                    });
                    ui.weak("Right mouse + WASD to fly (Space/Ctrl up/down), wheel to move forward. The camera follows. The yellow frame is what a 16:9 screen shows.");
                });
            });
        return;
    }
    let (Some(tex), Some(subject)) = (preview.texture, preview.showing.as_ref()) else {
        return;
    };
    let size = egui::vec2(384.0, 216.0);
    // bottom right, unless something is being dragged over that side
    let cursor_right = st.dragging.is_some() && ctx.pointer_latest_pos().is_some_and(|p| p.x > vp.center().x);
    let x = if cursor_right { vp.min.x + 20.0 } else { vp.max.x - size.x - 20.0 };
    let pos = egui::pos2(x, vp.max.y - size.y - 52.0);
    egui::Area::new(egui::Id::new("camera_preview"))
        .fixed_pos(pos)
        .order(egui::Order::Middle)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.strong(&subject.name);
                    if subject.intro {
                        ui.weak("what players see when they join");
                    } else {
                        ui.weak("spectator view");
                    }
                });
                ui.image((tex, size));
                if let Some(id) = subject.id {
                    ui.horizontal(|ui| {
                        if ui.button("Look through").clicked() {
                            st.pilot = Some(id);
                            st.pilot_enter = true;
                        }
                        ui.weak("Ctrl+drag the camera to aim");
                    });
                }
            });
        });
}

/// Inspector for several selected objects: what's selected and what can be
/// done to all of them at once.
fn multi_selection_panel(ui: &mut egui::Ui, editor: &mut Editor, st: &mut UiState) {
    let ids = editor.selected();
    let Some(doc) = editor.doc.as_ref() else { return };
    let objs: Vec<&MapObject> = ids.iter().filter_map(|id| doc.get(*id)).collect();
    let locked = objs.iter().filter(|o| o.locked).count();
    ui.label(egui::RichText::new(format!("{} objects selected", objs.len())).strong());
    if locked > 0 {
        ui.weak(format!(
            "{locked} of them are locked (hull or cart pieces): they won't move, but can be painted."
        ));
    }
    let mut pick = None;
    egui::ScrollArea::vertical().id_salt("multi_list").max_height(140.0).show(ui, |ui| {
        for o in &objs {
            if ui
                .selectable_label(editor.selection == Some(o.id), &o.name)
                .on_hover_text("Click to select just this one")
                .clicked()
            {
                pick = Some(o.id);
            }
        }
    });
    // shared group name
    let common = objs.first().map(|o| o.group.clone()).filter(|g| objs.iter().all(|o| &o.group == g));
    let mut group = common.clone().unwrap_or_default();
    ui.horizontal(|ui| {
        ui.label("Group");
        let r = ui.add(egui::TextEdit::singleline(&mut group).hint_text("(mixed)").desired_width(150.0));
        if r.lost_focus() && !group.trim().is_empty() && Some(group.trim().to_string()) != common {
            let g = group.trim().to_string();
            editor.checkpoint();
            if let Some(doc) = editor.doc.as_mut() {
                for id in &ids {
                    if let Some(o) = doc.get_mut(*id).filter(|o| !o.locked) {
                        o.group = g.clone();
                    }
                }
            }
            editor.status = format!("Grouped as '{g}'. Right-click the group in the outliner to select it again.");
        }
    })
    .response
    .on_hover_text("Put these in one named group, so the outliner can select them all again later.");
    ui.horizontal(|ui| {
        if ui.button("Turn 90°").on_hover_text("Q/E turn 15°, Shift+Q/E 90°").clicked() {
            editor.rotate_selected(90.0);
        }
        if ui.button("Duplicate").on_hover_text("Ctrl+D").clicked() {
            editor.duplicate_selected();
        }
        if ui.button("Delete").on_hover_text("Delete key").clicked() {
            editor.delete_selected();
        }
        if ui.button("Focus").on_hover_text("F").clicked() {
            st.focus_request = true;
        }
        if ui.button("Clear").on_hover_text("Esc").clicked() {
            editor.select(None);
        }
    });
    // set the brightness of every selected light at once
    let light_ids: Vec<_> = editor
        .doc
        .as_ref()
        .map(|d| ids.iter().filter(|id| d.get(**id).is_some_and(|o| matches!(o.classname().as_str(), "light" | "light_spot"))).copied().collect())
        .unwrap_or_default();
    if !light_ids.is_empty() {
        ui.horizontal(|ui| {
            ui.label(format!("{} lights:", light_ids.len()));
            for (label, b) in yellowhammer_core::lights::LEVELS {
                if ui.small_button(label).clicked() {
                    editor.checkpoint();
                    if let Some(doc) = editor.doc.as_mut() {
                        for id in &light_ids {
                            if let Some(ObjectKind::Entity(e)) = doc.get_mut(*id).map(|o| &mut o.kind) {
                                let mut p = yellowhammer_core::lights::LightParams::read(&e.keyvalues);
                                p.brightness = b;
                                p.write(&mut e.keyvalues);
                            }
                        }
                    }
                    editor.status = format!("{} lights set to {}.", light_ids.len(), label.to_lowercase());
                }
            }
        });
    }
    light_area_button(ui, editor);
    ui.weak("Drag any selected object to move them all. Shift+click adds or removes objects.");
    if let Some(id) = pick {
        editor.select(Some(id));
    }
    ui.separator();
}

fn object_editor(ui: &mut egui::Ui, o: &mut MapObject) {
    ui.label(egui::RichText::new(o.classname()).monospace().weak());
    if o.locked {
        let reason = o.locked_reason();
        ui.label(format!("Locked: {reason}, so it can't move. You can still change how it looks."));
        if let ObjectKind::Brush(b) = &mut o.kind {
            egui::Grid::new("locked_mat").num_columns(2).show(ui, |ui| material_row(ui, b));
        }
        return;
    }
    egui::Grid::new("obj").num_columns(2).show(ui, |ui| {
        ui.label("Name");
        ui.text_edit_singleline(&mut o.name);
        ui.end_row();
        ui.label("Group");
        ui.text_edit_singleline(&mut o.group);
        ui.end_row();
        vec_row(ui, "Position", &mut o.transform.origin, 1.0);
        ui.label("Rotation");
        ui.horizontal(|ui| {
            ui.add(egui::DragValue::new(&mut o.transform.angles.yaw).speed(1.0).suffix(" yaw"));
            if !matches!(o.kind, ObjectKind::Brush(_)) {
                ui.add(egui::DragValue::new(&mut o.transform.angles.pitch).speed(1.0).suffix(" pitch"));
                ui.add(egui::DragValue::new(&mut o.transform.angles.roll).speed(1.0).suffix(" roll"));
            }
        });
        ui.end_row();

        match &mut o.kind {
            ObjectKind::Brush(b) => {
                let mut size = b.shape.size();
                vec_row(ui, "Size", &mut size, 1.0);
                if size != b.shape.size() {
                    b.shape.set_size(size);
                }
                for param in b.shape.params_mut() {
                    match param {
                        ShapeParam::Int { label, value, min, max } => {
                            ui.label(label);
                            ui.add(egui::DragValue::new(value).range(min..=max));
                        }
                        ShapeParam::Float {
                            label,
                            value,
                            min,
                            max,
                            speed,
                        } => {
                            ui.label(label);
                            ui.add(egui::DragValue::new(value).range(min..=max).speed(speed));
                        }
                    }
                    ui.end_row();
                }
                material_row(ui, b);
                let class = b.class.clone();
                let editable = matches!(class.as_deref(), None | Some("func_detail"));
                ui.label("Type");
                if editable {
                    let mut detail = class.is_some();
                    if ui
                        .checkbox(&mut detail, "Detail")
                        .on_hover_text("Detail brushes don't block visibility. Use for small or round things; keep big walls as world.")
                        .changed()
                    {
                        b.class = detail.then(|| "func_detail".to_string());
                    }
                } else {
                    ui.label(class.unwrap_or_default());
                }
                ui.end_row();
                team_combo(ui, &mut b.keyvalues);
            }
            ObjectKind::Prop(p) => {
                ui.label("Model");
                ui.add(egui::TextEdit::singleline(&mut p.model).desired_width(170.0));
                ui.end_row();
                ui.label("Scale");
                ui.add(egui::DragValue::new(&mut o.transform.scale).speed(0.01).range(0.05..=10.0));
                ui.end_row();
                ui.label("Skin");
                ui.add(egui::DragValue::new(&mut p.skin).range(0..=32));
                ui.end_row();
                ui.label("Solid");
                ui.checkbox(&mut p.solid, "Players collide with it");
                ui.end_row();
            }
            ObjectKind::Entity(e) => {
                team_combo(ui, &mut e.keyvalues);
            }
        }
    });

    match &mut o.kind {
        ObjectKind::Brush(b) if !b.keyvalues.is_empty() => kv_grid(ui, &mut b.keyvalues),
        ObjectKind::Entity(e) => kv_grid(ui, &mut e.keyvalues),
        _ => {}
    }
    let outputs = match &o.kind {
        ObjectKind::Brush(b) => &b.outputs,
        ObjectKind::Entity(e) => &e.outputs,
        _ => return,
    };
    if !outputs.is_empty() {
        egui::CollapsingHeader::new(format!("Outputs ({})", outputs.len()))
            .default_open(false)
            .show(ui, |ui| {
                for out in outputs {
                    ui.label(
                        egui::RichText::new(format!("{} -> {}.{}({})", out.event, out.target, out.input, out.param))
                            .monospace()
                            .small(),
                    );
                }
            });
    }
}

fn apply_lighting(doc: &mut MapDocument, key: &str) {
    let p = catalog::lighting_preset(key);
    doc.settings.lighting = key.to_string();
    for o in doc.objects.iter_mut() {
        let class = o.classname();
        if let ObjectKind::Entity(e) = &mut o.kind {
            if class == "light_environment" {
                set_kv(&mut e.keyvalues, "pitch", p.pitch);
                set_kv(&mut e.keyvalues, "_light", p.light);
                set_kv(&mut e.keyvalues, "_ambient", p.ambient);
                o.transform.angles.yaw = p.yaw;
            } else if class == "shadow_control" {
                set_kv(&mut e.keyvalues, "color", p.shadow_color);
                o.transform.angles.pitch = -p.pitch.abs();
                o.transform.angles.yaw = p.yaw;
            }
        }
    }
}

fn inspector(
    ctx: &egui::Context,
    editor: &mut Editor,
    st: &mut UiState,
    lib: &Library,
    thumbs: &mut ThumbTextures,
    service: &mut AssetService,
) {
    egui::SidePanel::right("inspector")
        .resizable(true)
        .default_width(320.0)
        .show(ctx, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.heading("Selection");
                if !editor.multi.is_empty() {
                    multi_selection_panel(ui, editor, st);
                }
                let sel = if editor.multi.is_empty() {
                    editor.selection.and_then(|id| editor.doc.as_ref()?.get(id).cloned())
                } else {
                    None
                };
                match sel {
                    None if !editor.multi.is_empty() => {}
                    None => {
                        ui.weak("Click something in the map to edit it.");
                    }
                    Some(orig) => {
                        let mut o = orig.clone();
                        let key = match &o.kind {
                            ObjectKind::Brush(b) => Some(ThumbKey::Material(b.materials.visible_material(&b.face_roles()).to_lowercase())),
                            ObjectKind::Prop(p) => Some(ThumbKey::Prop(yellowhammer_core::vpk::normalize(&p.model))),
                            ObjectKind::Entity(_) => None,
                        };
                        if let Some(key) = key {
                            if let Thumb::Ready(id) = thumbs.get(&key, service) {
                                ui.image((id, egui::vec2(96.0, 96.0)));
                            }
                        }
                        object_editor(ui, &mut o);
                        let intro_on = if o.is_camera() { camera_section(ui, &mut o, st) } else { false };
                        if matches!(o.classname().as_str(), "light" | "light_spot") {
                            light_section(ui, &mut o);
                        }
                        if o.classname() == "path_track" {
                            track_section(ui, editor, o.id);
                        }
                        // A drag on a number or typing in a text field is one undo step.
                        let pointer_down = ui.ctx().input(|i| i.pointer.any_down()) || ui.ctx().wants_keyboard_input();
                        if o != orig {
                            if !(pointer_down && st.edit_session) {
                                editor.checkpoint();
                            }
                            st.edit_session = pointer_down;
                            let rebuild = o.kind != orig.kind || o.transform.scale != orig.transform.scale;
                            let id = o.id;
                            if let Some(slot) = editor.doc.as_mut().and_then(|d| d.get_mut(id)) {
                                *slot = o;
                            }
                            if intro_on {
                                if let Some(d) = editor.doc.as_mut() {
                                    crate::viewport::make_only_intro_camera(d, id);
                                }
                            }
                            if rebuild {
                                editor.touch(id);
                            } else {
                                editor.moved();
                            }
                        }
                        if !pointer_down {
                            st.edit_session = false;
                        }
                        let locked = orig.locked;
                        ui.horizontal(|ui| {
                            if !locked && ui.button("Duplicate").on_hover_text("Ctrl+D").clicked() {
                                editor.duplicate_selected();
                            }
                            if !locked && ui.button("Delete").on_hover_text("Delete key").clicked() {
                                editor.delete_selected();
                            }
                            if ui.button("Focus").on_hover_text("F").clicked() {
                                st.focus_request = true;
                            }
                        });
                        if !matches!(orig.kind, ObjectKind::Entity(_)) {
                            light_area_button(ui, editor);
                        }
                    }
                }

                ui.separator();
                ui.heading("Map");
                let mut light_change = None;
                let mut spawn_relight = None;
                if let Some(doc) = editor.doc.as_mut() {
                    let mut changed = false;
                    egui::Grid::new("map_settings").num_columns(2).show(ui, |ui| {
                        ui.label("Name");
                        changed |= ui.text_edit_singleline(&mut doc.settings.name).changed();
                        ui.end_row();
                        ui.label("Mode");
                        ui.label(doc.settings.mode.label());
                        ui.end_row();
                        ui.label("Sky");
                        egui::ComboBox::from_id_salt("map_sky")
                            .width(180.0)
                            .selected_text(doc.settings.skyname.clone())
                            .show_ui(ui, |ui| {
                                for s in catalog::skyboxes() {
                                    if ui
                                        .selectable_label(doc.settings.skyname == s.name, sky_label(s.name, lib))
                                        .clicked()
                                    {
                                        doc.settings.skyname = s.name.to_string();
                                        changed = true;
                                    }
                                }
                            });
                        ui.end_row();
                        ui.label("Spawn lights");
                        let current = yellowhammer_core::lights::spawn_brightness(doc);
                        let mut b = current.unwrap_or(0.0);
                        if brightness_combo(ui, "map_spawn_light", &mut b) && Some(b) != current {
                            spawn_relight = Some(b);
                        }
                        ui.end_row();
                        ui.label("Lighting");
                        egui::ComboBox::from_id_salt("map_light")
                            .selected_text(catalog::lighting_preset(&doc.settings.lighting).label)
                            .show_ui(ui, |ui| {
                                for p in catalog::lighting_presets() {
                                    if ui.selectable_label(doc.settings.lighting == p.key, p.label).clicked() {
                                        light_change = Some(p.key);
                                    }
                                }
                            });
                        ui.end_row();
                    });
                    if changed {
                        editor.dirty = true;
                        editor.issues_stale = true;
                    }
                }
                if let Some(b) = spawn_relight {
                    editor.checkpoint();
                    if let Some(doc) = editor.doc.as_mut() {
                        let n = yellowhammer_core::lights::relight_spawns(doc, b);
                        editor.status = format!(
                            "Spawn rooms: {n} lights set to {}. Compile to see it in game.",
                            yellowhammer_core::lights::level_label(b).to_lowercase()
                        );
                    }
                    editor.structure_version += 1;
                }
                if let Some(key) = light_change {
                    editor.checkpoint();
                    if let Some(doc) = editor.doc.as_mut() {
                        apply_lighting(doc, key);
                    }
                    editor.structure_version += 1;
                }

                ui.separator();
                ui.heading("Outliner");
                let groups = editor.doc.as_ref().map(|d| d.groups()).unwrap_or_default();
                let mut clicked: Option<(ObjectId, bool, bool)> = None;
                let mut select_group: Option<Vec<ObjectId>> = None;
                for g in groups {
                    let items: Vec<(u64, String, bool)> = editor
                        .doc
                        .as_ref()
                        .map(|d| {
                            d.objects
                                .iter()
                                .filter(|o| o.group == g)
                                .map(|o| (o.id, o.name.clone(), o.locked))
                                .collect()
                        })
                        .unwrap_or_default();
                    let all: Vec<ObjectId> = items.iter().filter(|(_, _, locked)| !locked).map(|(id, _, _)| *id).collect();
                    let header = egui::CollapsingHeader::new(format!("{g} ({})", items.len()))
                        .default_open(g != "Hull" && items.len() <= 12)
                        .show(ui, |ui| {
                            for (id, name, locked) in items {
                                let text = if locked { format!("{name} (locked)") } else { name };
                                let r = ui.selectable_label(editor.is_selected(id), text);
                                if r.clicked() {
                                    let shift = ui.input(|i| i.modifiers.shift);
                                    clicked = Some((id, false, shift));
                                }
                                if r.double_clicked() {
                                    clicked = Some((id, true, false));
                                }
                            }
                        });
                    header.header_response.context_menu(|ui| {
                        if ui.button("Select everything in this group").clicked() {
                            select_group = Some(all.clone());
                            ui.close();
                        }
                    });
                }
                if let Some((id, focus, shift)) = clicked {
                    if shift {
                        editor.toggle_selected(id);
                    } else {
                        editor.select(Some(id));
                    }
                    st.focus_request |= focus;
                }
                if let Some(ids) = select_group {
                    editor.select_many(&ids, false);
                    editor.status = format!("Selected {} objects in the group.", ids.len());
                }
            });
        });
}

// ---------------------------------------------------------------- problems

fn bottom_panel(ctx: &egui::Context, editor: &mut Editor, st: &mut UiState) {
    egui::TopBottomPanel::bottom("problems")
        .resizable(true)
        .default_height(110.0)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                let (errs, warns) = editor.issues.iter().fold(
                    (0, 0),
                    |(e, w), i| if i.severity == Severity::Error { (e + 1, w) } else { (e, w + 1) },
                );
                if errs + warns == 0 {
                    ui.colored_label(egui::Color32::from_rgb(120, 220, 120), "No problems: ready to compile");
                } else {
                    ui.colored_label(egui::Color32::from_rgb(240, 100, 90), format!("{errs} errors"));
                    ui.colored_label(egui::Color32::from_rgb(240, 190, 80), format!("{warns} warnings"));
                }
                ui.separator();
                ui.weak(&editor.status);
                if st.dragging.is_some() {
                    ui.separator();
                    ui.strong("Release over the map to place it (Esc cancels)");
                }
            });
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                let mut select = None;
                for i in &editor.issues {
                    let (c, tag) = match i.severity {
                        Severity::Error => (egui::Color32::from_rgb(240, 100, 90), "Error"),
                        Severity::Warning => (egui::Color32::from_rgb(240, 190, 80), "Warning"),
                    };
                    ui.horizontal(|ui| {
                        ui.colored_label(c, tag);
                        if let Some(id) = i.object {
                            if ui.link(&i.message).clicked() {
                                select = Some(id);
                            }
                        } else {
                            ui.label(&i.message);
                        }
                    });
                }
                if let Some(id) = select {
                    editor.select(Some(id));
                    st.focus_request = true;
                }
            });
        });
}

// ---------------------------------------------------------------- windows

fn list_projects() -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut dirs = Vec::new();
    // projects saved before the rename live in Documents/Mapsmith
    let legacy = projects_dir().with_file_name("Mapsmith");
    for root in [projects_dir(), legacy] {
        dirs.push(root.clone());
        if let Ok(rd) = std::fs::read_dir(&root) {
            dirs.extend(rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()));
        }
    }
    for d in dirs {
        if let Ok(rd) = std::fs::read_dir(&d) {
            out.extend(
                rd.flatten()
                    .map(|e| e.path())
                    .filter(|p| p.extension().is_some_and(yellowhammer_core::project::is_project_ext)),
            );
        }
    }
    out.sort();
    out
}

fn open_window(ctx: &egui::Context, editor: &mut Editor, st: &mut UiState) {
    if !st.show_open {
        return;
    }
    let mut open = true;
    let mut chosen: Option<PathBuf> = None;
    egui::Window::new("Open project")
        .open(&mut open)
        .default_width(480.0)
        .show(ctx, |ui| {
            ui.weak(format!("Projects in {}", projects_dir().display()));
            let projects = list_projects();
            if projects.is_empty() {
                ui.label("No saved projects yet.");
            }
            for p in projects {
                if ui
                    .button(p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default())
                    .on_hover_text(p.display().to_string())
                    .clicked()
                {
                    chosen = Some(p);
                }
            }
            ui.separator();
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut st.open_path)
                        .hint_text("/path/to/map.yhmap")
                        .desired_width(320.0),
                );
                if ui.button("Open").clicked() {
                    chosen = Some(PathBuf::from(st.open_path.trim()));
                }
            });
        });
    if let Some(p) = chosen {
        match editor.open(p) {
            Ok(()) => {
                open = false;
                st.angled_view_request = true;
            }
            Err(e) => editor.status = format!("Couldn't open: {e}"),
        }
    }
    st.show_open = open;
}

fn compile_window(ctx: &egui::Context, editor: &mut Editor, st: &mut UiState, lib: &Library, job: &mut CompileJob) {
    if !st.show_compile {
        st.doctor = None;
        return;
    }
    if st.doctor.is_none() {
        st.doctor = Some(yellowhammer_compile::diagnose());
    }
    let mut open = true;
    egui::Window::new("Compile & Play")
        .open(&mut open)
        .default_width(620.0)
        .show(ctx, |ui| {
            if let Some(d) = &st.doctor {
                for (what, res) in d {
                    match res {
                        Ok(v) => ui.label(format!("OK  {what}: {v}")),
                        Err(e) => ui.colored_label(egui::Color32::from_rgb(240, 120, 90), format!("Missing  {what}: {e}")),
                    };
                }
            }
            ui.separator();
            ui.horizontal(|ui| {
                ui.radio_value(&mut st.quality, Quality::Fast, "Quick test")
                    .on_hover_text("Fast visibility and low-quality lighting: seconds");
                ui.radio_value(&mut st.quality, Quality::Normal, "Normal");
                ui.radio_value(&mut st.quality, Quality::Final, "Final")
                    .on_hover_text("Best lighting: use for releases");
            });
            ui.checkbox(&mut st.launch_after, "Launch TF2 on the map when done");
            let can = !job.running && lib.install.is_some() && !editor.has_errors();
            if editor.has_errors() {
                ui.colored_label(egui::Color32::from_rgb(240, 100, 90), "Fix the errors listed at the bottom first.");
            }
            if ui
                .add_enabled(can, egui::Button::new(egui::RichText::new("Compile").strong()))
                .clicked()
            {
                match editor.export_vmf() {
                    Ok(vmf) => {
                        let opts = CompileOptions {
                            quality: st.quality,
                            install: true,
                            launch: st.launch_after,
                        };
                        job.start(lib.install.clone().unwrap(), vmf, opts);
                    }
                    Err(e) => editor.status = format!("Export failed: {e}"),
                }
            }
            if job.running {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(&job.step);
                });
            }
            match &job.result {
                Some(Ok(p)) => {
                    ui.colored_label(egui::Color32::from_rgb(120, 220, 120), format!("Done: {p}"));
                }
                Some(Err(e)) => {
                    ui.colored_label(egui::Color32::from_rgb(240, 100, 90), e);
                }
                None => {}
            }
            egui::ScrollArea::vertical()
                .max_height(320.0)
                .stick_to_bottom(true)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for l in &job.log {
                        ui.label(egui::RichText::new(l).monospace().small());
                    }
                });
        });
    st.show_compile = open;
}

fn settings_window(
    ctx: &egui::Context,
    editor: &mut Editor,
    st: &mut UiState,
    lib: &mut Library,
    thumbs: &mut ThumbTextures,
    service: &AssetService,
) {
    if !st.show_settings {
        return;
    }
    let mut open = true;
    egui::Window::new("Settings").open(&mut open).default_width(520.0).show(ctx, |ui| {
        ui.heading("Team Fortress 2");
        match &lib.install {
            Some(i) => ui.label(format!("Using {}", i.root.display())),
            None => ui.colored_label(egui::Color32::from_rgb(240, 160, 60), "Not found automatically."),
        };
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut st.tf2_path).hint_text(".../steamapps/common/Team Fortress 2").desired_width(340.0));
            if ui.button("Use this folder").clicked() {
                let ok = lib.set_tf2_dir(PathBuf::from(st.tf2_path.trim()));
                editor.status = if ok { "TF2 folder set.".into() } else { "That folder doesn't contain a 'tf' directory.".into() };
                st.doctor = None;
            }
        });
        ui.weak("Tip: set YELLOWHAMMER_TF2_DIR to make this permanent. On Linux, map compilers run through Wine; set YELLOWHAMMER_WINE to use a specific Wine/Proton build, or YELLOWHAMMER_TOOLS_DIR for a custom compiler folder.");
        ui.separator();
        ui.heading("Assets");
        ui.label(format!(
            "{} props, {} materials, {} skyboxes",
            lib.assets.props.len(),
            lib.assets.materials.len(),
            lib.assets.skies.len()
        ));
        for w in &lib.assets.warnings {
            ui.colored_label(egui::Color32::from_rgb(240, 160, 60), w);
        }
        ui.label(format!("Your assets folder: {}", lib.custom_dir.display()));
        ui.horizontal(|ui| {
            if ui.button("Open folder").clicked() {
                open_folder(&lib.custom_dir);
            }
            if ui.button("Rescan").clicked() {
                lib.rescan();
            }
            if ui.button("Clear thumbnail cache").on_hover_text("Re-render all explorer icons").clicked() {
                service.clear_disk_cache();
                thumbs.clear();
            }
        });
        ui.separator();
        ui.heading("Projects");
        ui.label(format!("Saved in {}", projects_dir().display()));
        if ui.button("Open projects folder").clicked() {
            open_folder(&projects_dir());
        }
    });
    st.show_settings = open;
}

fn help_window(ctx: &egui::Context, st: &mut UiState) {
    if !st.show_help {
        return;
    }
    let mut open = true;
    egui::Window::new("Controls").open(&mut open).default_width(420.0).show(ctx, |ui| {
        egui::Grid::new("help").num_columns(2).striped(true).show(ui, |ui| {
            for (k, v) in [
                ("Right mouse + WASD", "Fly (Space/Ctrl up/down, Shift faster)"),
                ("Middle mouse drag", "Pan"),
                ("Mouse wheel", "Zoom"),
                ("Left click", "Select (click again to cycle through overlapping things)"),
                ("Shift + click", "Add to / remove from the selection"),
                ("Drag from empty floor", "Box select (Shift: add to the selection)"),
                ("Ctrl+A", "Select everything movable"),
                ("Left drag", "Move along the floor (moves the whole selection)"),
                ("Shift + drag", "Move up/down"),
                ("Ctrl + drag", "Resize shapes / scale props"),
                ("Ctrl + Shift + drag", "Change height of shapes"),
                ("Q / E", "Rotate 15 degrees (Shift: 90)"),
                ("Ctrl+D / Delete", "Duplicate / delete"),
                ("Ctrl+Z / Ctrl+Y", "Undo / redo"),
                ("F / T", "Focus selection / top view"),
                ("G", "Toggle grid snapping"),
                ("F9", "Compile & play"),
            ] {
                ui.strong(k);
                ui.label(v);
                ui.end_row();
            }
        });
    });
    st.show_help = open;
}
