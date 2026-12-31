//! Dual Dark / Light Geist theme and semantic palette tokens powered by `atlify-gpui`.

pub use atlify_gpui::{
    AtlifyPalette as PostPalette, MAX_UI_SCALE, MIN_UI_SCALE, MONO_FONT_FAMILY, ThemePreference,
    apply_mode, apply_scale, clamp_scale,
};

pub fn install(dark: bool, cx: &mut gpui_kit::App) {
    atlify_gpui::install_theme(dark, cx);
}
