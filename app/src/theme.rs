//! The look of the interface: colours, type, spacing and a few shared
//! widgets. Everything that draws UI takes its values from here.
//!
//! Dark and dense, like other 3D tools, with the Yellowhammer yellow kept for
//! the one main action on screen and for what's selected. Text colours meet
//! WCAG AA contrast (4.5:1) against the panels they sit on.

use bevy_egui::egui::{self, Color32, CornerRadius, FontFamily, FontId, Margin, RichText, Stroke, TextStyle};

pub use egui_phosphor::regular as icon;

/// Colour tokens.
pub mod color {
    use super::Color32;
    pub const PANEL: Color32 = Color32::from_rgb(0x22, 0x25, 0x2B);
    /// Cards, menus and windows: one step up from the panel.
    pub const RAISED: Color32 = Color32::from_rgb(0x2B, 0x2F, 0x37);
    /// Text fields and wells: one step down.
    pub const SUNKEN: Color32 = Color32::from_rgb(0x17, 0x19, 0x1D);
    pub const BORDER: Color32 = Color32::from_rgb(0x3C, 0x41, 0x4C);
    pub const HOVER: Color32 = Color32::from_rgb(0x38, 0x3D, 0x48);
    /// Body text (13.5:1 on PANEL).
    pub const TEXT: Color32 = Color32::from_rgb(0xE8, 0xEA, 0xED);
    /// Secondary text (6.4:1 on PANEL).
    pub const MUTED: Color32 = Color32::from_rgb(0xA6, 0xAD, 0xBA);
    /// The brand yellow: the primary action and the selection.
    pub const ACCENT: Color32 = Color32::from_rgb(0xF4, 0xB6, 0x3F);
    pub const ON_ACCENT: Color32 = Color32::from_rgb(0x2B, 0x2A, 0x2E);
    pub const OK: Color32 = Color32::from_rgb(0x74, 0xD0, 0x84);
    pub const WARN: Color32 = Color32::from_rgb(0xF2, 0xC1, 0x4E);
    pub const DANGER: Color32 = Color32::from_rgb(0xF6, 0x93, 0x88);
    /// Holes and cut-outs.
    pub const HOLE: Color32 = Color32::from_rgb(0x6C, 0xC4, 0xFF);
    pub const RED_TEAM: Color32 = Color32::from_rgb(0xE0, 0x62, 0x58);
    pub const BLU_TEAM: Color32 = Color32::from_rgb(0x5B, 0x9B, 0xE3);
}

/// Spacing scale (pixels).
pub mod space {
    pub const XS: f32 = 4.0;
    pub const S: f32 = 8.0;
    pub const M: f32 = 12.0;
}

pub const RADIUS: u8 = 6;

fn semibold() -> FontFamily {
    FontFamily::Name("semibold".into())
}

/// Fonts and style. Call once.
pub fn install(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "inter".into(),
        egui::FontData::from_static(include_bytes!("../../assets/fonts/Inter-Regular.otf")).into(),
    );
    fonts.font_data.insert(
        "inter-semibold".into(),
        egui::FontData::from_static(include_bytes!("../../assets/fonts/Inter-SemiBold.otf")).into(),
    );
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    // Text first, then icons. (The bundled Inter is a subset without its
    // private-use glyphs, which sit on the same code points as the icons;
    // and the icon font must not come first, because it blanks out letters.)
    let mut regular: Vec<String> = vec!["inter".into(), "phosphor".into()];
    regular.extend(
        fonts
            .families
            .get(&FontFamily::Proportional)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter(|f| f != "phosphor" && f != "inter"),
    );
    let mut strong: Vec<String> = vec!["inter-semibold".into()];
    strong.extend(regular.iter().filter(|f| *f != "inter").cloned());
    fonts.families.insert(FontFamily::Proportional, regular);
    fonts.families.insert(semibold(), strong);
    ctx.set_fonts(fonts);

    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Small, FontId::new(12.0, FontFamily::Proportional)),
            (TextStyle::Body, FontId::new(14.0, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(14.0, FontFamily::Proportional)),
            (TextStyle::Heading, FontId::new(15.0, semibold())),
            (TextStyle::Monospace, FontId::new(13.0, FontFamily::Monospace)),
        ]
        .into();
        let s = &mut style.spacing;
        s.item_spacing = egui::vec2(space::S, 6.0);
        s.button_padding = egui::vec2(10.0, 5.0);
        s.interact_size = egui::vec2(32.0, 28.0);
        s.window_margin = Margin::same(space::M as i8);
        s.menu_margin = Margin::same(space::S as i8);
        s.indent = 14.0;
        s.slider_width = 140.0;
        s.combo_width = 120.0;
        s.scroll.bar_width = 8.0;
        s.tooltip_width = 320.0;

        let v = &mut style.visuals;
        *v = egui::Visuals::dark();
        v.override_text_color = Some(color::TEXT);
        v.panel_fill = color::PANEL;
        v.window_fill = color::RAISED;
        v.extreme_bg_color = color::SUNKEN;
        v.faint_bg_color = color::RAISED;
        v.code_bg_color = color::SUNKEN;
        v.window_stroke = Stroke::new(1.0_f32, color::BORDER);
        v.window_corner_radius = CornerRadius::same(10);
        v.menu_corner_radius = CornerRadius::same(8);
        v.hyperlink_color = color::ACCENT;
        v.warn_fg_color = color::WARN;
        v.error_fg_color = color::DANGER;
        v.selection.bg_fill = Color32::from_rgb(0x6B, 0x52, 0x1E);
        v.selection.stroke = Stroke::new(1.0_f32, color::ACCENT);
        v.striped = false;
        v.slider_trailing_fill = true;
        let r = CornerRadius::same(RADIUS);
        let w = &mut v.widgets;
        w.noninteractive.bg_fill = color::PANEL;
        w.noninteractive.bg_stroke = Stroke::new(1.0_f32, color::BORDER);
        w.noninteractive.fg_stroke = Stroke::new(1.0_f32, color::TEXT);
        w.noninteractive.corner_radius = r;
        w.inactive.bg_fill = color::RAISED;
        w.inactive.weak_bg_fill = color::RAISED;
        // (a little stronger than panel borders, so empty checkboxes and fields show)
        w.inactive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(0x5A, 0x61, 0x70));
        w.inactive.fg_stroke = Stroke::new(1.0_f32, color::TEXT);
        w.inactive.corner_radius = r;
        w.hovered.bg_fill = color::HOVER;
        w.hovered.weak_bg_fill = color::HOVER;
        w.hovered.bg_stroke = Stroke::new(1.0_f32, color::MUTED);
        w.hovered.fg_stroke = Stroke::new(1.5_f32, Color32::WHITE);
        w.hovered.corner_radius = r;
        w.hovered.expansion = 0.0;
        w.active.bg_fill = color::BORDER;
        w.active.weak_bg_fill = color::BORDER;
        w.active.bg_stroke = Stroke::new(1.0_f32, color::ACCENT);
        w.active.fg_stroke = Stroke::new(1.5_f32, Color32::WHITE);
        w.active.corner_radius = r;
        w.active.expansion = 0.0;
        w.open.bg_fill = color::HOVER;
        w.open.weak_bg_fill = color::HOVER;
        w.open.bg_stroke = Stroke::new(1.0_f32, color::MUTED);
        w.open.corner_radius = r;
        // keyboard focus is always visible
        v.selection.stroke = Stroke::new(1.5_f32, color::ACCENT);
    });
}

/// Text in the semibold face.
pub fn strong(text: impl Into<String>) -> RichText {
    RichText::new(text).family(semibold()).color(color::TEXT)
}

pub fn muted(text: impl Into<String>) -> RichText {
    RichText::new(text).color(color::MUTED)
}

/// Small heading above a group of controls.
pub fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(space::XS);
    ui.label(RichText::new(title.to_uppercase()).family(semibold()).size(11.5).color(color::MUTED).extra_letter_spacing(0.6));
}

/// The one main action on screen.
pub fn primary_button(text: impl Into<String>) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text).family(semibold()).color(color::ON_ACCENT))
        .fill(color::ACCENT)
        .stroke(Stroke::NONE)
}

/// A button showing only an icon. The tooltip names it (and its shortcut),
/// since an icon alone isn't a label.
pub fn icon_button(ui: &mut egui::Ui, glyph: &str, tooltip: &str) -> egui::Response {
    ui.add(egui::Button::new(RichText::new(glyph).size(17.0)).min_size(egui::vec2(30.0, 28.0)))
        .on_hover_text(tooltip)
}

/// Icon plus label.
pub fn labelled(glyph: &str, text: &str) -> String {
    format!("{glyph}  {text}")
}

/// A small coloured tag.
pub fn chip(ui: &mut egui::Ui, text: &str, fg: Color32) {
    egui::Frame::new()
        .fill(fg.gamma_multiply(0.16))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(12.0).color(fg));
        });
}

/// Frame for things floating over the 3D view.
pub fn overlay_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(Color32::from_rgba_unmultiplied(0x22, 0x25, 0x2B, 236))
        .stroke(Stroke::new(1.0_f32, color::BORDER))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(6))
}

/// A material's name without its folder: "brick/brickwall001" -> "brickwall001".
pub fn short_material(path: &str) -> String {
    if path.is_empty() {
        return "Same as what it cuts".into();
    }
    path.rsplit('/').next().unwrap_or(path).replace('_', " ")
}

/// Relative luminance contrast between two colours (WCAG).
#[cfg(test)]
fn contrast(a: Color32, b: Color32) -> f32 {
    let lum = |c: Color32| {
        let f = |v: u8| {
            let v = v as f32 / 255.0;
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * f(c.r()) + 0.7152 * f(c.g()) + 0.0722 * f(c.b())
    };
    let (la, lb) = (lum(a), lum(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_colours_meet_aa_contrast() {
        for bg in [color::PANEL, color::RAISED, color::SUNKEN, color::HOVER] {
            assert!(contrast(color::TEXT, bg) >= 4.5, "text on {bg:?}");
            assert!(contrast(color::MUTED, bg) >= 4.5, "muted on {bg:?}");
            for c in [color::OK, color::WARN, color::DANGER, color::HOLE, color::ACCENT] {
                assert!(contrast(c, bg) >= 4.5, "{c:?} on {bg:?}");
            }
        }
        assert!(contrast(color::ON_ACCENT, color::ACCENT) >= 4.5);
        assert_eq!(short_material("brick/brickwall001"), "brickwall001");
    }
}
