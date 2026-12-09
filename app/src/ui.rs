//! All egui panels and windows: welcome screen, new-map wizard, toolbar,
//! asset explorer (left), inspector + outliner (right), problems (bottom),
//! compile, open, settings and help windows.

use crate::assets::{AssetService, ThumbKey};
use crate::state::{projects_dir, CompileJob, Editor, ExplorerTab, Library, Placeable, UiState, WizardUi};
use crate::theme::{self, color, icon};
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
    if !st.theme_installed {
        // new fonts only exist from the next frame on, so draw nothing in this one
        theme::install(&ctx);
        st.theme_installed = true;
        return Ok(());
    }
    editor.refresh_issues();
    thumbs.upload(&ctx);

    if editor.doc.is_some() {
        top_bar(&ctx, &mut editor, &mut st);
        status_bar(&ctx, &mut editor, &mut st);
        explorer(&ctx, &mut st, &mut lib, &mut thumbs, &mut service);
        inspector(&ctx, &mut editor, &mut st, &lib, &mut thumbs, &mut service);
        let r = ctx.available_rect();
        st.viewport_rect = Some([r.min.x, r.min.y, r.max.x, r.max.y]);
        camera_overlays(&ctx, r, &mut editor, &mut st, &preview);
        crate::overlay::draw(&ctx, r, &mut editor, &mut st);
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
            // where you are: "Step 3 of 7", the step's name, and a bar of dots
            ui.horizontal(|ui| {
                ui.label(theme::muted(format!("Step {} of {}", w.step + 1, STEPS.len())));
                ui.label(theme::strong(STEPS[w.step]));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    for i in (0..STEPS.len()).rev() {
                        let (r, _) = ui.allocate_exact_size(egui::vec2(18.0, 6.0), egui::Sense::hover());
                        let fill = if i == w.step {
                            color::ACCENT
                        } else if i < w.step {
                            color::MUTED
                        } else {
                            color::BORDER
                        };
                        ui.painter().rect_filled(r, 3.0, fill);
                    }
                });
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
                    ui.add_space(8.0);
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.label("Ground you can dig into");
                        egui::ComboBox::from_id_salt("wiz_ground")
                            .selected_text(yellowhammer_core::ground::depth_label(cfg.ground_depth))
                            .show_ui(ui, |ui| {
                                for (label, d) in yellowhammer_core::ground::DEPTHS {
                                    let text = if d > 0.0 { format!("{label} ({d:.0} units)") } else { label.to_string() };
                                    ui.selectable_value(&mut cfg.ground_depth, d, text);
                                }
                            });
                    });
                    ui.weak("With depth under the surface you can sink pits and trenches and bore tunnels underground later. You can change this at any time.");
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
                            ("Ground", yellowhammer_core::ground::depth_label(cfg.ground_depth).to_string()),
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
                // the way forward sits on the right, where the eye ends up
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let blocked = w.step >= 2 && w.plan().is_err();
                    if w.step + 1 < STEPS.len() {
                        if ui
                            .add_enabled(!blocked, theme::primary_button("Next").min_size(egui::vec2(96.0, 30.0)))
                            .on_disabled_hover_text("Fix the map shape first (see the message above).")
                            .clicked()
                        {
                            w.step += 1;
                        }
                    } else if ui.add_enabled(!blocked, theme::primary_button("Create map").min_size(egui::vec2(120.0, 30.0))).clicked() {
                        create = true;
                    }
                    if w.step > 0 && ui.add(egui::Button::new("Back").min_size(egui::vec2(72.0, 30.0))).clicked() {
                        w.step -= 1;
                    }
                });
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

/// A toolbar action: icon and label, or just the icon when space is tight.
fn action(ui: &mut egui::Ui, enabled: bool, compact: bool, glyph: &str, label: &str, tip: &str) -> bool {
    let text = if compact { egui::RichText::new(glyph).size(17.0) } else { egui::RichText::new(theme::labelled(glyph, label)) };
    let mut b = egui::Button::new(text);
    if compact {
        b = b.min_size(egui::vec2(30.0, 28.0));
    }
    let tip = if compact { format!("{label}: {tip}") } else { tip.to_string() };
    ui.add_enabled(enabled, b).on_hover_text(&tip).on_disabled_hover_text(format!("{tip}\nSelect something first.")).clicked()
}

/// The bar along the top: the map and its file menu on the left, what you
/// can do with the selection in the middle, and Compile & Play (the one main
/// action) on the right.
fn top_bar(ctx: &egui::Context, editor: &mut Editor, st: &mut UiState) {
    egui::TopBottomPanel::top("toolbar")
        .exact_height(46.0)
        .frame(egui::Frame::new().fill(color::PANEL).inner_margin(egui::Margin::symmetric(10, 0)))
        .show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                let compact = ui.available_width() < 1500.0;
                let name = editor.doc.as_ref().map(|d| d.settings.name.clone()).unwrap_or_default();
                ui.label(egui::RichText::new(icon::BIRD).size(22.0).color(color::ACCENT));
                ui.label(theme::strong(&name)).on_hover_text(if editor.dirty { "There are unsaved changes (Ctrl+S saves)" } else { "Saved" });
                if editor.dirty {
                    ui.label(egui::RichText::new("\u{25cf}").size(10.0).color(color::ACCENT)).on_hover_text("Unsaved changes");
                }
                ui.menu_button(theme::labelled(icon::LIST, "File"), |ui| {
                    ui.set_min_width(210.0);
                    if ui.button(theme::labelled(icon::FILE_PLUS, "New map...")).clicked() {
                        start_wizard(st);
                        ui.close();
                    }
                    if ui.button(theme::labelled(icon::FOLDER_OPEN, "Open...")).clicked() {
                        st.show_open = true;
                        ui.close();
                    }
                    if ui.add(egui::Button::new(theme::labelled(icon::FLOPPY_DISK, "Save")).shortcut_text("Ctrl+S")).clicked() {
                        if let Err(e) = editor.save() {
                            editor.status = format!("Save failed: {e}");
                        }
                        ui.close();
                    }
                    if ui
                        .button(theme::labelled(icon::EXPORT, "Export for Hammer (.vmf)"))
                        .on_hover_text("Writes a .vmf next to the project, which Hammer can open too")
                        .clicked()
                    {
                        if let Err(e) = editor.export_vmf() {
                            editor.status = format!("Export failed: {e}");
                        }
                        ui.close();
                    }
                    ui.separator();
                    if ui.button(theme::labelled(icon::GEAR, "Settings...")).clicked() {
                        st.show_settings = true;
                        ui.close();
                    }
                });
                ui.separator();
                if ui
                    .add_enabled(editor.can_undo(), egui::Button::new(egui::RichText::new(icon::ARROW_COUNTER_CLOCKWISE).size(17.0)).min_size(egui::vec2(30.0, 28.0)))
                    .on_hover_text("Undo (Ctrl+Z)")
                    .clicked()
                {
                    editor.undo();
                }
                if ui
                    .add_enabled(editor.can_redo(), egui::Button::new(egui::RichText::new(icon::ARROW_CLOCKWISE).size(17.0)).min_size(egui::vec2(30.0, 28.0)))
                    .on_hover_text("Redo (Ctrl+Y)")
                    .clicked()
                {
                    editor.redo();
                }
                ui.separator();

                // --- what you can do with the selection
                let movable = editor.movable_selected().len();
                let has = movable > 0;
                if action(ui, has, compact, icon::COPY, "Duplicate", "Make a copy next to it (Ctrl+D). Ctrl+C and Ctrl+V copy and paste.") {
                    editor.duplicate_selected();
                }
                if action(ui, has, compact, icon::TRASH, "Delete", "Remove it (Delete). Undo brings it back.") {
                    editor.delete_selected();
                }
                // Solid or hole
                let hole = editor.selection_is_hole();
                ui.add_enabled_ui(hole.is_some(), |ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let solid = ui
                        .selectable_label(hole == Some(false), theme::labelled(icon::CUBE, "Solid"))
                        .on_hover_text("Solid (S): a normal shape that gets built.")
                        .on_disabled_hover_text("Select a shape to choose whether it's solid or a hole.");
                    if solid.clicked() {
                        editor.set_hole(false);
                    }
                    let cutout = ui
                        .selectable_label(hole == Some(true), egui::RichText::new(theme::labelled(icon::CUBE_TRANSPARENT, "Hole")).color(color::HOLE))
                        .on_hover_text("Hole (H): instead of being built, it cuts an opening in whatever it overlaps: a doorway, a window, a tunnel, a pit.")
                        .on_disabled_hover_text("Select a shape to choose whether it's solid or a hole.");
                    if cutout.clicked() {
                        editor.set_hole(true);
                    }
                });
                if editor.selection_grouped() {
                    if action(ui, true, compact, icon::LINK_BREAK, "Ungroup", "Split the group back into separate pieces (Ctrl+Shift+G).") {
                        editor.ungroup_selected();
                    }
                } else if action(ui, movable > 1, compact, icon::LINK, "Group", "Join the selected pieces so one click selects them all (Ctrl+G). Select two or more first.") {
                    editor.group_selected();
                }
                ui.add_enabled_ui(movable > 1, |ui| {
                    let text = if compact { egui::RichText::new(icon::ALIGN_LEFT).size(17.0) } else { egui::RichText::new(theme::labelled(icon::ALIGN_LEFT, "Align")) };
                    ui.menu_button(text, |ui| {
                        ui.set_min_width(190.0);
                        ui.label(theme::muted("Line the selected pieces up"));
                        for (glyph, label, axis, side) in [
                            (icon::ALIGN_LEFT, "Left edges", 0usize, -1i8),
                            (icon::ALIGN_CENTER_HORIZONTAL, "Centres, left to right", 0, 0),
                            (icon::ALIGN_RIGHT, "Right edges", 0, 1),
                            (icon::ALIGN_TOP, "Back edges", 1, 1),
                            (icon::ALIGN_CENTER_VERTICAL, "Centres, front to back", 1, 0),
                            (icon::ALIGN_BOTTOM, "Front edges", 1, -1),
                            (icon::ARROW_LINE_DOWN, "Bottoms (same floor)", 2, -1),
                            (icon::ARROW_FAT_UP, "Tops (same height)", 2, 1),
                        ] {
                            if ui.button(theme::labelled(glyph, label)).clicked() {
                                editor.align_selected(axis, side);
                                ui.close();
                            }
                        }
                    })
                    .response
                    .on_hover_text("Align: line the selected pieces up with each other")
                    .on_disabled_hover_text("Align: select two or more pieces to line them up");
                });
                if action(ui, has, compact, icon::ARROW_LINE_DOWN, "Drop", "Let it fall (or rise) to rest on whatever is below it (D).") {
                    editor.drop_to_floor();
                }

                // --- right side
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(theme::primary_button(theme::labelled(icon::PLAY, "Compile & Play")).min_size(egui::vec2(0.0, 30.0)))
                        .on_hover_text("Build the map and open it in Team Fortress 2 (F9)")
                        .clicked()
                    {
                        st.show_compile = true;
                    }
                    if theme::icon_button(ui, icon::QUESTION, "Help: controls, shortcuts and the getting-started tips").clicked() {
                        st.show_help = true;
                    }
                    ui.menu_button(theme::labelled(icon::EYE, "View"), |ui| {
                        ui.set_min_width(230.0);
                        if ui.add(egui::Button::new(theme::labelled(icon::HOUSE, "Whole map")).shortcut_text("V")).clicked() {
                            st.angled_view_request = true;
                            ui.close();
                        }
                        if ui.add(egui::Button::new(theme::labelled(icon::SQUARES_FOUR, "From above")).shortcut_text("T")).clicked() {
                            st.top_view_request = true;
                            ui.close();
                        }
                        if ui.add(egui::Button::new(theme::labelled(icon::CORNERS_OUT, "Fit selection")).shortcut_text("F")).clicked() {
                            st.focus_request = true;
                            ui.close();
                        }
                        ui.separator();
                        ui.checkbox(&mut st.show_triggers, "Show zones")
                            .on_hover_text("Respawn rooms, capture zones and other invisible areas. Hidden zones can't be clicked.");
                        let mut cut = st.cut_height.is_some();
                        if ui
                            .checkbox(&mut cut, "Cutaway (see inside)")
                            .on_hover_text("Hides everything above a height (C). The slider is on the right edge of the map view.")
                            .changed()
                        {
                            st.cut_height = cut.then_some(st.last_cut);
                        }
                        ui.checkbox(&mut st.show_hints, "Show hints under the map");
                        ui.checkbox(&mut st.smooth_views, "Glide between views")
                            .on_hover_text("Turn this off to jump straight to a view instead of sliding there.");
                        ui.separator();
                        if ui
                            .button(theme::labelled(icon::VIDEO_CAMERA, "Set the intro camera"))
                            .on_hover_text("What players see when they join, before picking a team. Opens the camera so you can fly it into position.")
                            .clicked()
                        {
                            crate::viewport::intro_camera_from_view(editor, st);
                            ui.close();
                        }
                    });
                    // snapping
                    if let Some(doc) = editor.doc.as_mut() {
                        egui::ComboBox::from_id_salt("grid")
                            .width(58.0)
                            .selected_text(format!("{}", doc.settings.grid))
                            .show_ui(ui, |ui| {
                                for g in [1.0, 4.0, 8.0, 16.0, 32.0, 64.0, 128.0] {
                                    ui.selectable_value(&mut doc.settings.grid, g, format!("{g}"));
                                }
                            })
                            .response
                            .on_hover_text("Grid size: how far things move and grow per step. 16 suits most building; 64 for laying out big pieces.");
                    }
                    if ui
                        .selectable_label(editor.snap, theme::labelled(icon::MAGNET, "Snap"))
                        .on_hover_text("Snap to the grid (G). Turn it off to place things freely.")
                        .clicked()
                    {
                        editor.snap = !editor.snap;
                    }
                });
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
    /// A cut-out: shown with a blue edge so it reads as "removes" not "adds".
    cutout: bool,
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
        egui::vec2(size, size + 18.0)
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
            if it.cutout {
                ui.painter().rect_stroke(img.shrink(1.0), 6.0, egui::Stroke::new(1.5_f32, color::HOLE), egui::StrokeKind::Inside);
                ui.painter().text(
                    img.right_top() + egui::vec2(-5.0, 4.0),
                    egui::Align2::RIGHT_TOP,
                    icon::SCISSORS,
                    egui::FontId::proportional(14.0),
                    color::HOLE,
                );
            }
            ui.painter().text(
                egui::pos2(rect.center().x, img.bottom() + 1.0),
                egui::Align2::CENTER_TOP,
                short(&it.label, (size / 6.4) as usize),
                egui::FontId::proportional(12.0),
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
        ui.label(theme::muted("Drag it onto the map, or double-click to place it in the middle of the view."));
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
        cutout: false,
    }
}

fn material_item(path: &str, label: &str) -> Item {
    Item {
        key: ThumbKey::Material(path.to_lowercase()),
        label: label.to_string(),
        hint: path.to_string(),
        place: Placeable::Material(path.to_string()),
        cutout: false,
    }
}

fn explorer(ctx: &egui::Context, st: &mut UiState, lib: &mut Library, thumbs: &mut ThumbTextures, service: &mut AssetService) {
    egui::SidePanel::left("explorer")
        .resizable(true)
        .default_width(318.0)
        .width_range(250.0..=560.0)
        .show(ctx, |ui| {
            ui.add_space(6.0);
            let tabs = [
                (ExplorerTab::Build, icon::BUILDINGS, "Build", "Rooms, corridors, cut-outs for doors and tunnels, and ground"),
                (ExplorerTab::Shapes, icon::SHAPES, "Shapes", "Blocks, ramps, stairs, curves and cover"),
                (ExplorerTab::Gameplay, icon::FIRST_AID, "Items", "Health, ammo, spawn points, lights and cameras"),
                (ExplorerTab::Props, icon::TREE, "Props", "Team Fortress 2's models: crates, trees, fences..."),
                (ExplorerTab::Materials, icon::PAINT_ROLLER, "Textures", "Drag a texture onto any shape to paint it"),
            ];
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                let w = ((ui.available_width() - 2.0 * (tabs.len() - 1) as f32) / tabs.len() as f32).floor();
                for (tab, glyph, label, tip) in tabs {
                    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 46.0), egui::Sense::click());
                    let on = st.tab == tab;
                    let fg = if on {
                        color::ACCENT
                    } else if resp.hovered() {
                        egui::Color32::WHITE
                    } else {
                        color::MUTED
                    };
                    if on || resp.hovered() {
                        ui.painter().rect_filled(rect, 6.0, if on { color::RAISED } else { color::HOVER });
                    }
                    if resp.has_focus() {
                        ui.painter().rect_stroke(rect, 6.0, egui::Stroke::new(1.5_f32, color::ACCENT), egui::StrokeKind::Inside);
                    }
                    ui.painter().text(rect.center_top() + egui::vec2(0.0, 5.0), egui::Align2::CENTER_TOP, glyph, egui::FontId::proportional(20.0), fg);
                    ui.painter().text(
                        rect.center_bottom() + egui::vec2(0.0, -4.0),
                        egui::Align2::CENTER_BOTTOM,
                        label,
                        egui::FontId::proportional(11.5),
                        if on { color::TEXT } else { fg },
                    );
                    if resp.on_hover_text(tip).clicked() {
                        st.tab = tab;
                    }
                }
            });
            ui.add(
                egui::TextEdit::singleline(&mut st.filter)
                    .hint_text(format!("{}  Search", icon::MAGNIFYING_GLASS))
                    .desired_width(f32::INFINITY),
            );
            ui.horizontal(|ui| {
                if ui
                    .selectable_label(st.grid_view, egui::RichText::new(icon::SQUARES_FOUR).size(16.0))
                    .on_hover_text("Show as pictures")
                    .clicked()
                {
                    st.grid_view = true;
                }
                if ui
                    .selectable_label(!st.grid_view, egui::RichText::new(icon::ROWS).size(16.0))
                    .on_hover_text("Show as a list")
                    .clicked()
                {
                    st.grid_view = false;
                }
                if st.grid_view {
                    ui.spacing_mut().slider_width = 110.0;
                    ui.add(egui::Slider::new(&mut st.tile_size, 56.0..=160.0).show_value(false))
                        .on_hover_text("Picture size");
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
                ExplorerTab::Build | ExplorerTab::Shapes => {
                    let presets = catalog::shape_presets();
                    let building = |cat: &str| matches!(cat, "Buildings" | "Cut-outs" | "Ground");
                    let mut cats: Vec<&str> = presets.iter().map(|p| p.category).filter(|c| building(c) == (tab == ExplorerTab::Build)).collect();
                    cats.dedup();
                    let mut shown = 0;
                    for cat in cats {
                        let items: Vec<Item> = presets
                            .iter()
                            .filter(|p| p.category == cat && (matches(&filter, p.label) || matches(&filter, p.tip)))
                            .map(|p| {
                                let sz = p.shape.size();
                                let size = format!("{} \u{00d7} {} \u{00d7} {} units", sz.x, sz.y, sz.z);
                                Item {
                                    key: ThumbKey::Shape(p.key),
                                    label: p.label.to_string(),
                                    hint: if p.tip.is_empty() { size } else { format!("{}\n{size}", p.tip) },
                                    place: Placeable::Shape(p.key),
                                    cutout: p.hole,
                                }
                            })
                            .collect();
                        if items.is_empty() {
                            continue;
                        }
                        shown += items.len();
                        theme::section(ui, cat);
                        let about = match cat {
                            "Buildings" => "Hollow pieces you can walk into. They light themselves.",
                            "Cut-outs" => "These cut openings in whatever they touch.",
                            "Ground" => "High ground, and ways over the low ground.",
                            _ => "",
                        };
                        if !about.is_empty() {
                            ui.label(theme::muted(about));
                        }
                        item_grid(ui, st, thumbs, service, items);
                        ui.add_space(6.0);
                    }
                    if shown == 0 {
                        ui.add_space(12.0);
                        ui.label(theme::muted(format!("Nothing here matches \u{201c}{}\u{201d}. Try another tab, or clear the search.", st.filter)));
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
                            cutout: false,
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
    ui.label("Material path")
        .on_hover_text("The texture's path in the game files. Type one to use a texture that isn't in the Textures tab.");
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
        if ui.small_button(format!("Use it on every side ({differing} differ)")).clicked() {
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
fn multi_selection_panel(ui: &mut egui::Ui, editor: &mut Editor) {
    let ids = editor.selected();
    let Some(doc) = editor.doc.as_ref() else { return };
    let objs: Vec<&MapObject> = ids.iter().filter_map(|id| doc.get(*id)).collect();
    let locked = objs.iter().filter(|o| o.locked).count();
    ui.label(theme::strong(format!("{} things selected", objs.len())));
    if editor.selection_grouped() {
        ui.horizontal(|ui| {
            theme::chip(ui, "Grouped", color::ACCENT);
            ui.label(theme::muted("Alt+click picks one piece."));
        });
    }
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
        ui.label("Folder");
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
            editor.status = format!("Moved to the '{g}' folder in the list. Right-click the folder to select everything in it.");
        }
    })
    .response
    .on_hover_text("Which heading these are listed under below. To make them select and move as one, use Group in the top bar (Ctrl+G).");
    ui.horizontal_wrapped(|ui| {
        if ui.button(theme::labelled(icon::ARROW_ARC_LEFT, "Quarter turn")).on_hover_text("Turn them all 90\u{00b0} about their middle (Q and E turn 15\u{00b0})").clicked() {
            editor.rotate_selected(90.0);
        }
        if ui.button("Select none").on_hover_text("Esc").clicked() {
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
    ui.label(theme::muted("Drag any of them to move them all. Shift+click adds or removes one. Duplicate, Delete, Group and Align are in the top bar."));
    if let Some(id) = pick {
        editor.select(Some(id));
    }
    ui.separator();
}

/// What kind of thing this is, in plain words (and a colour for its tag).
fn kind_label(o: &MapObject) -> (String, egui::Color32) {
    match &o.kind {
        ObjectKind::Brush(b) if b.hole => (format!("Cut-out \u{00b7} {}", b.shape.kind_name()), color::HOLE),
        ObjectKind::Brush(b) => match b.class.as_deref() {
            None | Some("func_detail") => (b.shape.kind_name().to_string(), color::MUTED),
            Some("func_respawnroom") => ("Spawn room zone".into(), color::WARN),
            Some("trigger_capture_area") => ("Capture zone".into(), color::WARN),
            Some("func_regenerate") => ("Resupply zone".into(), color::WARN),
            Some("func_capturezone") => ("Flag capture zone".into(), color::WARN),
            Some("func_door") => ("Gate".into(), color::WARN),
            Some("func_tracktrain") => ("Payload cart".into(), color::WARN),
            Some(c) if c.starts_with("trigger_") => ("Trigger zone".into(), color::WARN),
            Some(c) => (c.to_string(), color::WARN),
        },
        ObjectKind::Prop(_) => ("Prop".into(), color::MUTED),
        ObjectKind::Entity(e) => {
            let label = catalog::entity_presets()
                .into_iter()
                .find(|p| p.classname == e.classname && !matches!(e.classname.as_str(), "info_player_teamspawn" | "info_observer_point"))
                .map(|p| p.label.to_string())
                .unwrap_or_else(|| match e.classname.as_str() {
                    "info_player_teamspawn" => "Spawn point".into(),
                    "info_observer_point" => "Camera".into(),
                    "light_environment" => "Sun".into(),
                    "team_control_point" => "Control point".into(),
                    "path_track" => "Track node".into(),
                    "item_teamflag" => "Flag".into(),
                    _ => "Game logic".into(),
                });
            (label, color::MUTED)
        }
    }
}

/// A row of a two-column form: the label, then whatever `add` puts in.
fn row(ui: &mut egui::Ui, label: &str, tip: &str, add: impl FnOnce(&mut egui::Ui)) {
    let l = ui.label(label);
    if !tip.is_empty() {
        l.on_hover_text(tip);
    }
    ui.horizontal(add);
    ui.end_row();
}

/// A number with its unit, wide enough to read and grab.
fn number(ui: &mut egui::Ui, v: &mut f64, speed: f64, min: f64, suffix: &str) -> egui::Response {
    ui.add_sized(
        egui::vec2(64.0, 24.0),
        egui::DragValue::new(v).speed(speed).range(min..=f64::MAX).suffix(suffix).max_decimals(1),
    )
}

/// Brightness picker for the lights a room or tunnel adds for itself.
fn auto_light_combo(ui: &mut egui::Ui, id: &str, value: &mut f64) {
    use yellowhammer_core::lights;
    let text = if *value <= 0.0 { "None" } else { lights::level_label(*value) };
    egui::ComboBox::from_id_salt(id).selected_text(text).show_ui(ui, |ui| {
        if ui.selectable_label(*value <= 0.0, "None").clicked() {
            *value = 0.0;
        }
        for (label, b) in lights::LEVELS {
            if ui.selectable_label(text == label, label).clicked() {
                *value = b;
            }
        }
    });
}

/// A texture's picture and plain name.
fn texture_swatch(ui: &mut egui::Ui, path: &str, thumbs: &mut ThumbTextures, service: &mut AssetService) {
    if !path.is_empty() {
        if let Thumb::Ready(id) = thumbs.get(&ThumbKey::Material(path.to_lowercase()), service) {
            ui.add(egui::Image::new((id, egui::vec2(40.0, 40.0))).corner_radius(4));
        }
    }
    ui.label(theme::short_material(path)).on_hover_text(if path.is_empty() { "No texture of its own".to_string() } else { path.to_string() });
}

/// The selected object's settings, in the words a builder would use.
/// Source's own terms (class names, key-values) are under Advanced.
fn object_editor(ui: &mut egui::Ui, o: &mut MapObject, thumbs: &mut ThumbTextures, service: &mut AssetService) {
    ui.add(egui::TextEdit::singleline(&mut o.name).desired_width(f32::INFINITY).font(egui::TextStyle::Heading))
        .on_hover_text("Its name in the list below. Call it whatever helps you find it.");
    ui.horizontal_wrapped(|ui| {
        let (kind, c) = kind_label(o);
        theme::chip(ui, &kind, c);
        match o.team() {
            Some(Team::Red) => theme::chip(ui, "RED", color::RED_TEAM),
            Some(Team::Blu) => theme::chip(ui, "BLU", color::BLU_TEAM),
            _ => {}
        }
        if o.set != 0 {
            theme::chip(ui, "In a group", color::ACCENT);
        }
        if o.locked {
            theme::chip(ui, &format!("{}  Locked", icon::LOCK), color::MUTED);
        }
    });
    if o.locked {
        ui.label(theme::muted(format!("It can't move: {}. You can still change how it looks.", o.locked_reason())));
        if let ObjectKind::Brush(b) = &mut o.kind {
            look_section(ui, b, thumbs, service);
        }
        return;
    }
    let is_hole = o.is_hole();
    let mut light = yellowhammer_core::lights::auto_light(o);
    let light_before = light;
    let can_light = yellowhammer_core::lights::can_auto_light(o);

    if let ObjectKind::Brush(b) = &mut o.kind {
        theme::section(ui, "Size");
        egui::Grid::new("size").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
            let mut size = b.shape.size();
            let before = size;
            row(ui, "Length", "How long it is, left to right (before turning)", |ui| {
                number(ui, &mut size.x, 1.0, 1.0, "");
            });
            row(ui, "Width", "How deep it is, front to back", |ui| {
                number(ui, &mut size.y, 1.0, 1.0, "");
            });
            row(ui, "Height", "How tall it is. A player is about 83 units tall; a storey is about 192.", |ui| {
                number(ui, &mut size.z, 1.0, 1.0, "");
            });
            if size != before {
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
        });
    }

    theme::section(ui, "Position");
    egui::Grid::new("place").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
        let t = &mut o.transform;
        row(ui, "Where", "Across the map (X: RED's side is negative) and along it (Y)", |ui| {
            number(ui, &mut t.origin.x, 1.0, f64::MIN, "").on_hover_text("Across (X)");
            number(ui, &mut t.origin.y, 1.0, f64::MIN, "").on_hover_text("Along (Y)");
        });
        row(ui, "Off the ground", "How high its base is above the ground. Negative is below it.", |ui| {
            number(ui, &mut t.origin.z, 1.0, f64::MIN, "");
        });
        row(ui, "Turned", "Which way it faces (Q and E turn it 15\u{00b0})", |ui| {
            number(ui, &mut t.angles.yaw, 1.0, f64::MIN, "\u{00b0}");
            if ui.small_button(icon::ARROW_ARC_LEFT).on_hover_text("Quarter turn left").clicked() {
                t.angles.yaw = (t.angles.yaw + 90.0).rem_euclid(360.0);
            }
            if ui.small_button(icon::ARROW_ARC_RIGHT).on_hover_text("Quarter turn right").clicked() {
                t.angles.yaw = (t.angles.yaw - 90.0).rem_euclid(360.0);
            }
        });
        if !matches!(o.kind, ObjectKind::Brush(_)) && !o.is_camera() {
            row(ui, "Tilted", "Lean it forward/back and side to side", |ui| {
                number(ui, &mut o.transform.angles.pitch, 1.0, f64::MIN, "\u{00b0}");
                number(ui, &mut o.transform.angles.roll, 1.0, f64::MIN, "\u{00b0}");
            });
        }
    });

    match &mut o.kind {
        ObjectKind::Brush(b) => {
            if let yellowhammer_core::shapes::Shape::Room { floor, ceiling, open, .. } = &mut b.shape {
                use yellowhammer_core::shapes::Shape;
                theme::section(ui, "Room");
                ui.horizontal(|ui| {
                    ui.checkbox(ceiling, "Roof").on_hover_text("Without a roof it's a walled yard, open to the sky");
                    ui.checkbox(floor, "Its own floor").on_hover_text("Needed for upper storeys. On the ground, the ground is the floor.");
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label("Open sides").on_hover_text("Leave whole walls out. Two opposite open sides make a corridor.");
                    for (bit, label) in [(Shape::OPEN_NEG_X, "Left"), (Shape::OPEN_POS_X, "Right"), (Shape::OPEN_NEG_Y, "Front"), (Shape::OPEN_POS_Y, "Back")] {
                        let on = *open & bit != 0;
                        if ui.add(egui::Button::new(label).selected(on)).clicked() {
                            *open = if on { *open & !bit } else { *open | bit };
                        }
                    }
                });
            }
            if can_light {
                egui::Grid::new("auto_light").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                    row(
                        ui,
                        "Lights",
                        "Indoor spaces get no sunlight, so this adds ceiling lights when the map is compiled. You don't have to place them.",
                        |ui| auto_light_combo(ui, "auto_light_level", &mut light),
                    );
                });
            }
            if is_hole {
                theme::section(ui, "What the cut looks like");
                ui.horizontal(|ui| {
                    texture_swatch(ui, &b.materials.base, thumbs, service);
                    if !b.materials.base.is_empty() && ui.small_button("Clear").on_hover_text("Go back to matching whatever it cuts").clicked() {
                        b.materials = yellowhammer_core::document::FaceMaterials::all("");
                    }
                });
                ui.label(theme::muted("Drag a texture onto the cut-out to line the opening with it."));
            } else {
                look_section(ui, b, thumbs, service);
                let class = b.class.clone();
                if matches!(class.as_deref(), None | Some("func_detail")) {
                    let mut detail = class.is_some();
                    if ui
                        .checkbox(&mut detail, "Small detail piece")
                        .on_hover_text("Tick this for small or round things (crates, pillars, railings). The game then leaves them out when it works out what can be seen from where, which keeps compiling fast. Leave big walls and floors unticked.")
                        .changed()
                    {
                        b.class = detail.then(|| "func_detail".to_string());
                    }
                }
            }
            egui::Grid::new("brush_team").num_columns(2).show(ui, |ui| team_combo(ui, &mut b.keyvalues));
        }
        ObjectKind::Prop(p) => {
            theme::section(ui, "Prop");
            egui::Grid::new("prop").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                row(ui, "Scale", "1 is its normal size", |ui| {
                    ui.add(egui::DragValue::new(&mut o.transform.scale).speed(0.01).range(0.05..=10.0).suffix("\u{00d7}"));
                });
                row(ui, "Look", "Some props come in several paint jobs (often RED and BLU)", |ui| {
                    ui.add(egui::DragValue::new(&mut p.skin).range(0..=32).prefix("Skin "));
                });
                row(ui, "Solid", "", |ui| {
                    ui.checkbox(&mut p.solid, "Players bump into it");
                });
            });
        }
        ObjectKind::Entity(e) => {
            egui::Grid::new("ent_team").num_columns(2).show(ui, |ui| team_combo(ui, &mut e.keyvalues));
        }
    }
    if light != light_before {
        yellowhammer_core::lights::set_auto_light(o, light);
    }

    egui::CollapsingHeader::new(theme::muted("Advanced")).id_salt("advanced").default_open(false).show(ui, |ui| {
        ui.label(theme::muted("Source engine details, for people who know Hammer."));
        egui::Grid::new("adv").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
            ui.label("Entity class");
            ui.label(egui::RichText::new(o.classname()).monospace());
            ui.end_row();
            ui.label("Folder").on_hover_text("Which heading it's listed under below");
            ui.add(egui::TextEdit::singleline(&mut o.group).desired_width(150.0));
            ui.end_row();
            match &mut o.kind {
                ObjectKind::Prop(p) => {
                    ui.label("Model");
                    ui.add(egui::TextEdit::singleline(&mut p.model).desired_width(170.0));
                    ui.end_row();
                }
                ObjectKind::Brush(b) if !b.hole => {
                    material_row(ui, b);
                }
                _ => {}
            }
        });
        match &mut o.kind {
            ObjectKind::Brush(b) if !b.keyvalues.is_empty() => kv_grid(ui, &mut b.keyvalues),
            ObjectKind::Entity(e) => kv_grid(ui, &mut e.keyvalues),
            _ => {}
        }
        let outputs = match &o.kind {
            ObjectKind::Brush(b) => &b.outputs[..],
            ObjectKind::Entity(e) => &e.outputs[..],
            _ => &[],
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
    });
}

/// The texture a shape wears.
fn look_section(ui: &mut egui::Ui, b: &mut yellowhammer_core::document::BrushData, thumbs: &mut ThumbTextures, service: &mut AssetService) {
    theme::section(ui, "Look");
    let roles = b.face_roles();
    let shown = b.materials.visible_material(&roles).to_string();
    ui.horizontal(|ui| {
        texture_swatch(ui, &shown, thumbs, service);
    });
    let differing = roles
        .iter()
        .filter(|r| {
            let m = b.materials.for_role(**r);
            m != shown && !yellowhammer_core::document::FaceMaterials::is_tool(m)
        })
        .count();
    if differing > 0 && ui.small_button(format!("Use it on every side ({differing} differ)")).clicked() {
        b.materials = b.materials.paint_visible(&roles, &shown);
    }
    ui.label(theme::muted("Drag a texture from the Textures tab onto it. Hold Shift as you drop to paint just one side."));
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
                ui.add_space(6.0);
                if !editor.multi.is_empty() {
                    multi_selection_panel(ui, editor);
                }
                let sel = if editor.multi.is_empty() {
                    editor.selection.and_then(|id| editor.doc.as_ref()?.get(id).cloned())
                } else {
                    None
                };
                match sel {
                    None if !editor.multi.is_empty() => {}
                    None => {
                        // nothing selected: say what to do next
                        ui.label(theme::strong("Nothing selected"));
                        ui.label(theme::muted(
                            "Click something in the map to change it, or drag a piece in from the left. Hold Shift to select several, or drag a box round them.",
                        ));
                    }
                    Some(orig) => {
                        let mut o = orig.clone();
                        object_editor(ui, &mut o, thumbs, service);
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
                            if !rebuild && o.transform != orig.transform {
                                // moved or turned by typing: its openings come along
                                let riders = editor.riders(&[id]);
                                editor.carry(&riders, &orig.transform, &o.transform);
                            }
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
                        if !matches!(orig.kind, ObjectKind::Entity(_)) && !orig.is_hole() && !yellowhammer_core::lights::can_auto_light(&orig) {
                            ui.add_space(4.0);
                            light_area_button(ui, editor);
                        }
                    }
                }

                ui.add_space(8.0);
                ui.separator();
                theme::section(ui, "Map settings");
                let mut light_change = None;
                let mut spawn_relight = None;
                let mut ground_change = None;
                if let Some(doc) = editor.doc.as_mut() {
                    let mut changed = false;
                    egui::Grid::new("map_settings").num_columns(2).show(ui, |ui| {
                        ui.label("Name");
                        changed |= ui.text_edit_singleline(&mut doc.settings.name).changed();
                        ui.end_row();
                        ui.label("Game mode");
                        ui.label(doc.settings.mode.label());
                        ui.end_row();
                        ui.label("Ground").on_hover_text(
                            "How deep the ground goes. Flat maps have a thin floor you can't cut. With depth, Pits, Trenches and Underground tunnels dig into it.",
                        );
                        egui::ComboBox::from_id_salt("map_ground")
                            .selected_text(yellowhammer_core::ground::depth_label(doc.settings.ground_depth))
                            .show_ui(ui, |ui| {
                                for (label, d) in yellowhammer_core::ground::DEPTHS {
                                    let text = if d > 0.0 { format!("{label} ({d:.0} deep)") } else { label.to_string() };
                                    if ui.selectable_label((doc.settings.ground_depth - d).abs() < 1.0, text).clicked() {
                                        ground_change = Some(d);
                                    }
                                }
                            });
                        ui.end_row();
                        ui.label("Sky");
                        egui::ComboBox::from_id_salt("map_sky")
                            .width(180.0)
                            .selected_text(
                                catalog::skyboxes()
                                    .into_iter()
                                    .find(|s| s.name == doc.settings.skyname)
                                    .map(|s| s.label.to_string())
                                    .unwrap_or_else(|| doc.settings.skyname.clone()),
                            )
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
                        ui.label("Time of day");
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
                if let Some(d) = ground_change {
                    editor.checkpoint();
                    if let Some(doc) = editor.doc.as_mut() {
                        yellowhammer_core::ground::set_depth(doc, d);
                    }
                    editor.structure_version += 1;
                    editor.status = if d > 0.0 {
                        format!("The ground is now {d:.0} units deep. Sink a Pit, Trench or Underground tunnel into it.")
                    } else {
                        "The ground is flat again. Anything dug into it no longer cuts.".into()
                    };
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

                ui.add_space(8.0);
                ui.separator();
                theme::section(ui, "Everything in the map");
                let groups = editor.doc.as_ref().map(|d| d.groups()).unwrap_or_default();
                let mut clicked: Option<(ObjectId, bool, bool)> = None;
                let mut select_group: Option<Vec<ObjectId>> = None;
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.spacing_mut().interact_size.y = 22.0;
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
                    let title = if g == "Hull" { "Shell (floor, walls, sky)".to_string() } else { g.clone() };
                    let header = egui::CollapsingHeader::new(format!("{title} ({})", items.len()))
                        .id_salt(&g)
                        .default_open(g != "Hull" && items.len() <= 12)
                        .show(ui, |ui| {
                            for (id, name, locked) in items {
                                let text = if locked { format!("{}  {name}", icon::LOCK) } else { name };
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
                        // from the list you can pick one piece out of a group
                        editor.select_single(Some(id));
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

/// One line along the bottom: whether the map is ready to compile, and what
/// just happened. Problems open in a list above it.
fn status_bar(ctx: &egui::Context, editor: &mut Editor, st: &mut UiState) {
    let (errs, warns) = editor.issues.iter().fold(
        (0, 0),
        |(e, w), i| if i.severity == Severity::Error { (e + 1, w) } else { (e, w + 1) },
    );
    egui::TopBottomPanel::bottom("problems")
        .frame(egui::Frame::new().fill(color::PANEL).inner_margin(egui::Margin::symmetric(10, 4)))
        .show(ctx, |ui| {
            if st.show_problems && errs + warns > 0 {
                egui::ScrollArea::vertical().max_height(132.0).auto_shrink([false, true]).show(ui, |ui| {
                    let mut select = None;
                    for i in &editor.issues {
                        let (c, glyph, tag) = match i.severity {
                            Severity::Error => (color::DANGER, icon::WARNING_CIRCLE, "Must fix"),
                            Severity::Warning => (color::WARN, icon::WARNING, "Worth a look"),
                        };
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(glyph).color(c).size(16.0));
                            ui.label(egui::RichText::new(tag).color(c).size(12.0));
                            if let Some(id) = i.object {
                                if ui.link(&i.message).on_hover_text("Click to select it and bring it into view").clicked() {
                                    select = Some(id);
                                }
                            } else {
                                ui.label(&i.message);
                            }
                        });
                    }
                    if let Some(id) = select {
                        editor.select_single(Some(id));
                        st.focus_request = true;
                    }
                });
                ui.separator();
            }
            ui.horizontal(|ui| {
                if errs + warns == 0 {
                    ui.label(egui::RichText::new(theme::labelled(icon::CHECK_CIRCLE, "Ready to compile")).color(color::OK));
                } else {
                    let (c, glyph) = if errs > 0 { (color::DANGER, icon::WARNING_CIRCLE) } else { (color::WARN, icon::WARNING) };
                    let mut parts = Vec::new();
                    if errs > 0 {
                        parts.push(format!("{errs} to fix"));
                    }
                    if warns > 0 {
                        parts.push(format!("{warns} worth a look"));
                    }
                    let caret = if st.show_problems { icon::CARET_DOWN } else { icon::CARET_UP };
                    let b = egui::Button::new(egui::RichText::new(format!("{glyph}  {}  {caret}", parts.join(", "))).color(c)).frame(false);
                    if ui.add(b).on_hover_text("Show or hide the list of problems").clicked() {
                        st.show_problems = !st.show_problems;
                    }
                }
                ui.separator();
                ui.add(egui::Label::new(theme::muted(&editor.status)).truncate());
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
    egui::Window::new("How to use Yellowhammer")
        .open(&mut open)
        .default_width(560.0)
        .default_height(560.0)
        .show(ctx, |ui| {
            if ui.button(theme::labelled(icon::LIGHTBULB, "Show the getting-started tips again")).clicked() {
                st.show_tips = true;
            }
            egui::ScrollArea::vertical().show(ui, |ui| {
                let groups: [(&str, &[(&str, &str)]); 6] = [
                    (
                        "Looking around",
                        &[
                            ("Right-drag", "Turn the view about what's under the cursor"),
                            ("Middle-drag", "Slide the view"),
                            ("Mouse wheel", "Zoom toward the cursor"),
                            ("Right mouse + W A S D", "Fly through the map (Space up, Ctrl down, Shift faster)"),
                            ("V / T / F", "Whole map / from above / fit the selection"),
                            ("C, then [ and ]", "Cutaway: hide everything above a height, and move that height"),
                        ],
                    ),
                    (
                        "Placing and selecting",
                        &[
                            ("Drag from the left", "Place a piece where you let go (double-click: in the middle of the view)"),
                            ("Click", "Select (click again for what's behind it)"),
                            ("Shift+click, or drag a box", "Select several"),
                            ("Alt+click", "Select one piece inside a group"),
                            ("Ctrl+A / Esc", "Select everything / nothing"),
                        ],
                    ),
                    (
                        "Moving and shaping",
                        &[
                            ("Drag", "Move along the ground (everything selected moves)"),
                            ("White squares", "Resize: the opposite side stays put (Shift keeps proportions)"),
                            ("Top square / arrow", "Change the height / lift or lower"),
                            ("Round handle, or Q and E", "Turn (Shift+Q/E: quarter turns)"),
                            ("Arrow keys", "Nudge one grid step (Shift: four). PageUp/PageDown: up and down"),
                            ("D", "Drop onto whatever is below"),
                            ("G", "Grid snapping on or off"),
                        ],
                    ),
                    (
                        "Holes, groups and copies",
                        &[
                            ("H / S", "Turn a shape into a hole (it cuts what it touches) / back into a solid"),
                            ("Ctrl+G / Ctrl+Shift+G", "Group / ungroup"),
                            ("Ctrl+D", "Duplicate"),
                            ("Ctrl+C / Ctrl+X / Ctrl+V", "Copy / cut / paste under the cursor"),
                            ("Delete", "Remove"),
                        ],
                    ),
                    (
                        "Painting",
                        &[
                            ("Drag a texture onto a shape", "Paint every side"),
                            ("Shift as you drop", "Paint only the side under the cursor"),
                            ("Drag a texture onto a cut-out", "Line the opening it cuts"),
                        ],
                    ),
                    (
                        "The map",
                        &[
                            ("Ctrl+S", "Save"),
                            ("Ctrl+Z / Ctrl+Y", "Undo / redo"),
                            ("F9", "Compile & Play"),
                        ],
                    ),
                ];
                for (title, rows) in groups {
                    theme::section(ui, title);
                    egui::Grid::new(title).num_columns(2).spacing([16.0, 5.0]).min_col_width(190.0).show(ui, |ui| {
                        for (k, v) in rows {
                            ui.label(theme::strong(*k));
                            ui.add(egui::Label::new(*v).wrap());
                            ui.end_row();
                        }
                    });
                    ui.add_space(6.0);
                }
            });
        });
    st.show_help = open;
}
