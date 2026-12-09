#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")] // no console window behind the editor on Windows
//! Yellowhammer editor: a guided, drag-and-drop map maker for Team Fortress 2.

mod assets;
mod branding;
mod geometry;
mod handles;
mod import;
mod overlay;
mod picking;
mod preview;
mod scene;
mod state;
mod theme;
mod ui;
mod viewport;

use bevy::prelude::*;
use bevy_egui::{EguiPlugin, EguiPrimaryContextPass};

fn main() {
    let library = state::Library::load();
    let service = assets::AssetService::new(&library);
    App::new()
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Yellowhammer - TF2 map maker".into(),
                // app id / WM_CLASS, so docks match the window to yellowhammer.desktop
                name: Some("yellowhammer".into()),
                resolution: (1600.0_f32, 900.0_f32).into(),
                ..default()
            }),
            ..default()
        }))
        .add_plugins(EguiPlugin::default())
        // the UI gets its own full-window camera (see viewport::setup_camera)
        .insert_resource(bevy_egui::EguiGlobalSettings {
            auto_create_primary_context: false,
            ..default()
        })
        .insert_resource(ClearColor(Color::srgb(0.102, 0.110, 0.129)))
        .insert_resource(state::Editor::new())
        .insert_resource(library)
        .insert_resource(service)
        .init_gizmo_group::<viewport::XRay>()
        .init_resource::<ui::ThumbTextures>()
        .init_resource::<scene::AssetCaches>()
        .init_resource::<state::UiState>()
        .init_resource::<state::CompileJob>()
        .init_resource::<scene::SceneIndex>()
        .init_resource::<preview::CameraPreview>()
        .add_systems(Startup, (scene::setup_scene, viewport::setup_camera, open_from_args))
        .add_systems(EguiPrimaryContextPass, ui::ui_system)
        .add_systems(
            Update,
            (
                viewport::camera_controls,
                handles::update_handles,
                viewport::pointer_interaction,
                viewport::keyboard_shortcuts,
                import::handle_file_drops,
                state::poll_compile,
                assets::refresh_service,
                scene::upload_assets,
                scene::sync_scene,
                preview::update_preview,
                viewport::draw_overlays,
                branding::set_window_icon,
            )
                .chain(),
        )
        .run();
}

/// `yellowhammer path/to/map.yhmap` opens that project straight away.
fn open_from_args(mut editor: ResMut<state::Editor>, mut ui: ResMut<state::UiState>) {
    if let Some(arg) = std::env::args().nth(1) {
        match editor.open(std::path::PathBuf::from(&arg)) {
            Ok(()) => ui.angled_view_request = true,
            Err(e) => editor.status = format!("Couldn't open {arg}: {e}"),
        }
    }
}
