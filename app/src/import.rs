//! Drag files from the desktop onto the window to add them as assets.
//! * PNG/JPG/TGA/BMP images become materials (converted to VTF + VMT)
//! * .vmt/.vtf/.mdl (+ companions) are copied as-is
//!
//! Note: winit only delivers file drops on X11 and Windows today. On a Wayland
//! session run with `WAYLAND_DISPLAY= ` (XWayland) or use "Open folder" in the
//! explorer and copy files there.

use crate::state::{Editor, ExplorerTab, Library, UiState};
use bevy::prelude::*;
use bevy::window::FileDragAndDrop;
use yellowhammer_core::assets;

pub fn handle_file_drops(
    mut events: EventReader<FileDragAndDrop>,
    mut lib: ResMut<Library>,
    mut editor: ResMut<Editor>,
    mut ui: ResMut<UiState>,
) {
    let mut added = Vec::new();
    for ev in events.read() {
        let FileDragAndDrop::DroppedFile { path_buf, .. } = ev else {
            continue;
        };
        let ext = path_buf.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
        let result = if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "tga" | "bmp") {
            match image::open(path_buf) {
                Ok(img) => {
                    let rgba = img.to_rgba8();
                    let name = path_buf.file_stem().and_then(|s| s.to_str()).unwrap_or("texture");
                    assets::import_texture(&lib.custom_dir, name, rgba.width(), rgba.height(), rgba.as_raw()).map_err(|e| e.to_string())
                }
                Err(e) => Err(format!("couldn't read image: {e}")),
            }
        } else {
            assets::import_source_file(&lib.custom_dir, path_buf)
        };
        match result {
            Ok(p) => added.push(p),
            Err(e) => editor.status = e,
        }
    }
    if !added.is_empty() {
        lib.rescan();
        editor.status = format!("Added {}. Find it in the explorer.", added.join(", "));
        let last = added.last().unwrap();
        ui.tab = if last.ends_with(".mdl") {
            ExplorerTab::Props
        } else {
            ExplorerTab::Materials
        };
        ui.filter = last.rsplit('/').next().unwrap_or(last).trim_end_matches(".mdl").to_string();
    }
}
