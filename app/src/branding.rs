//! The Yellowhammer icon and logo, baked into the binary.

use bevy::prelude::*;
use bevy::winit::WinitWindows;
use bevy_egui::egui;

pub const ICON_PNG: &[u8] = include_bytes!("../../assets/brand/png/icon-256.png");
pub const LOGO_PNG: &[u8] = include_bytes!("../../assets/brand/png/logo-dark.png");

/// Sets the window/taskbar icon once the native window exists.
pub fn set_window_icon(
    mut done: Local<bool>,
    windows: Option<NonSend<WinitWindows>>,
    primary: Query<Entity, With<bevy::window::PrimaryWindow>>,
) {
    if *done {
        return;
    }
    let (Some(windows), Ok(entity)) = (windows, primary.single()) else { return };
    let Some(window) = windows.get_window(entity) else { return };
    *done = true;
    let Ok(img) = image::load_from_memory(ICON_PNG) else { return };
    let rgba = img.into_rgba8();
    let (w, h) = rgba.dimensions();
    if let Ok(icon) = winit::window::Icon::from_rgba(rgba.into_raw(), w, h) {
        window.set_window_icon(Some(icon));
    }
}

/// The logo as an egui texture (loaded once).
pub fn logo_texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let id = egui::Id::new("yellowhammer_logo");
    if let Some(t) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return Some(t);
    }
    let img = image::load_from_memory(LOGO_PNG).ok()?.into_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    let tex = ctx.load_texture("yellowhammer_logo", egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw()), egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    Some(tex)
}
