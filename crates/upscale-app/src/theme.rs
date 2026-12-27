use egui::{
    Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, Style, TextStyle,
    Visuals,
};
use std::sync::Arc;

// Pure neutral Studio Graphite ramp — quiet chrome so video & timeline carry the color.
pub const BG_SIDEBAR: Color32 = Color32::from_rgb(13, 13, 15);
pub const BG_PAGE: Color32 = Color32::from_rgb(18, 18, 21);
pub const BG_CARD: Color32 = Color32::from_rgb(24, 24, 28);
pub const BG_RAISED: Color32 = Color32::from_rgb(33, 33, 38);
pub const BG_HOVER: Color32 = Color32::from_rgb(42, 42, 49);

pub const HAIRLINE: Color32 = Color32::from_rgba_premultiplied(18, 18, 18, 18);
pub const HAIRLINE_STRONG: Color32 = Color32::from_rgba_premultiplied(33, 33, 33, 33);

pub const ACCENT_CRIMSON: Color32 = Color32::from_rgb(229, 72, 77);
pub const ACCENT_CRIMSON_HOVER: Color32 = Color32::from_rgb(236, 93, 98);
pub const ACCENT_CRIMSON_SOFT: Color32 = Color32::from_rgba_premultiplied(32, 10, 11, 32);
pub const ACCENT_CRIMSON_BORDER: Color32 = Color32::from_rgba_premultiplied(125, 39, 42, 125);

pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(237, 237, 239);
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(158, 158, 168);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(110, 110, 120);

pub const SIGNAL_REC: Color32 = ACCENT_CRIMSON;
pub const SEMANTIC_POS: Color32 = Color32::from_rgb(48, 209, 132);
pub const SEMANTIC_POS_SOFT: Color32 = Color32::from_rgba_premultiplied(6, 26, 16, 30);
pub const PIN_GOLD: Color32 = Color32::from_rgb(235, 179, 64);
pub const PIN_GOLD_SOFT: Color32 = Color32::from_rgba_premultiplied(28, 21, 8, 30);
pub const PIN_CYAN: Color32 = Color32::from_rgb(64, 180, 235);

pub const RADIUS_TAG: u8 = 6;
pub const RADIUS_CONTROL: u8 = 8;
pub const RADIUS_CARD: u8 = 12;

pub fn semibold_family() -> FontFamily {
    FontFamily::Name(Arc::from("semibold"))
}

pub fn font_semibold(size: f32) -> FontId {
    FontId::new(size, semibold_family())
}

fn load_first_font(paths: &[&str]) -> Option<FontData> {
    for path in paths {
        if let Ok(bytes) = std::fs::read(path) {
            return Some(FontData::from_owned(bytes));
        }
    }
    None
}

pub fn install_theme(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();

    let has_segoe = if let Some(mut data) = load_first_font(&[
        r"C:\Windows\Fonts\SegUIVar.ttf",
        r"C:\Windows\Fonts\segoeui.ttf",
    ]) {
        data.tweak.scale = 1.04;
        fonts.font_data.insert("segoe_ui".to_owned(), Arc::new(data));
        true
    } else {
        false
    };

    let has_segoe_sb = if let Some(mut data) = load_first_font(&[r"C:\Windows\Fonts\seguisb.ttf"]) {
        data.tweak.scale = 1.04;
        fonts.font_data.insert("segoe_sb".to_owned(), Arc::new(data));
        true
    } else {
        false
    };

    let has_segoe_sym = if let Some(data) = load_first_font(&[r"C:\Windows\Fonts\seguisym.ttf"]) {
        fonts.font_data.insert("segoe_sym".to_owned(), Arc::new(data));
        true
    } else {
        false
    };

    let has_mono = if let Some(mut data) = load_first_font(&[
        r"C:\Windows\Fonts\CascadiaMono.ttf",
        r"C:\Windows\Fonts\CascadiaCode.ttf",
        r"C:\Windows\Fonts\consola.ttf",
    ]) {
        data.tweak.scale = 1.02;
        fonts.font_data.insert("app_mono".to_owned(), Arc::new(data));
        true
    } else {
        false
    };

    let prop_defaults = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let mut prop_chain = Vec::new();
    if has_segoe {
        prop_chain.push("segoe_ui".to_owned());
    }
    if has_segoe_sym {
        prop_chain.push("segoe_sym".to_owned());
    }
    prop_chain.extend(prop_defaults.clone());
    fonts.families.insert(FontFamily::Proportional, prop_chain.clone());

    let mut sb_chain = Vec::new();
    if has_segoe_sb {
        sb_chain.push("segoe_sb".to_owned());
    }
    sb_chain.extend(prop_chain);
    fonts.families.insert(semibold_family(), sb_chain);

    let mono_defaults = fonts
        .families
        .get(&FontFamily::Monospace)
        .cloned()
        .unwrap_or_default();
    let mut mono_chain = Vec::new();
    if has_mono {
        mono_chain.push("app_mono".to_owned());
    }
    if has_segoe {
        mono_chain.push("segoe_ui".to_owned());
    }
    if has_segoe_sym {
        mono_chain.push("segoe_sym".to_owned());
    }
    mono_chain.extend(mono_defaults);
    fonts.families.insert(FontFamily::Monospace, mono_chain);

    ctx.set_fonts(fonts);
    ctx.options_mut(|opts| {
        opts.tessellation_options.feathering = true;
        opts.tessellation_options.feathering_size_in_pixels = 1.0;
    });

    let mut style = Style::default();
    let mut visuals = Visuals::dark();

    visuals.panel_fill = BG_PAGE;
    visuals.window_fill = BG_CARD;
    visuals.extreme_bg_color = BG_SIDEBAR;
    visuals.faint_bg_color = BG_RAISED;
    visuals.window_stroke = Stroke::new(1.0, HAIRLINE_STRONG);
    visuals.window_corner_radius = CornerRadius::same(RADIUS_CARD);

    visuals.widgets.noninteractive.bg_fill = BG_CARD;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, HAIRLINE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(RADIUS_CONTROL);

    visuals.widgets.inactive.bg_fill = BG_RAISED;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, HAIRLINE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(RADIUS_CONTROL);

    visuals.widgets.hovered.bg_fill = BG_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, HAIRLINE_STRONG);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(RADIUS_CONTROL);

    visuals.widgets.active.bg_fill = Color32::from_rgb(48, 48, 56);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT_CRIMSON_BORDER);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.active.corner_radius = CornerRadius::same(RADIUS_CONTROL);

    visuals.selection.bg_fill = ACCENT_CRIMSON_SOFT;
    visuals.selection.stroke = Stroke::new(1.0, ACCENT_CRIMSON_BORDER);

    style.visuals = visuals;
    style.text_styles = [
        (TextStyle::Small, FontId::new(12.0, FontFamily::Proportional)),
        (TextStyle::Body, FontId::new(14.0, FontFamily::Proportional)),
        (TextStyle::Button, FontId::new(13.0, FontFamily::Proportional)),
        (TextStyle::Heading, FontId::new(20.0, semibold_family())),
        (TextStyle::Monospace, FontId::new(13.0, FontFamily::Monospace)),
    ]
    .into();
    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(12.0, 6.0);
    style.spacing.interact_size.y = 32.0;
    ctx.set_theme(egui::Theme::Dark);
    ctx.set_style_of(egui::Theme::Dark, style);
}

pub fn friendly_encoder_name(id: &str) -> &str {
    match id {
        "obs_nvenc_h264_tex" | "jim_nvenc" | "ffmpeg_nvenc" => "NVENC H.264",
        "obs_nvenc_hevc_tex" | "jim_hevc_nvenc" | "ffmpeg_hevc_nvenc" => "NVENC HEVC",
        "obs_nvenc_av1_tex" | "jim_av1_nvenc" => "NVENC AV1",
        "obs_qsv11_v2" | "obs_qsv11" => "Intel QSV",
        "obs_x264" => "CPU x264",
        other => other,
    }
}

pub fn map_accent_color(map_name: &str) -> Color32 {
    match map_name.to_ascii_lowercase().as_str() {
        "ascent" => Color32::from_rgb(96, 165, 250),
        "bind" => Color32::from_rgb(245, 158, 11),
        "haven" => Color32::from_rgb(239, 68, 68),
        "split" => Color32::from_rgb(56, 189, 248),
        "icebox" => Color32::from_rgb(125, 211, 252),
        "breeze" => Color32::from_rgb(45, 212, 191),
        "fracture" => Color32::from_rgb(251, 146, 60),
        "pearl" => Color32::from_rgb(59, 130, 246),
        "lotus" => Color32::from_rgb(52, 211, 153),
        "sunset" => Color32::from_rgb(244, 114, 182),
        "abyss" => Color32::from_rgb(129, 140, 248),
        "corrode" => Color32::from_rgb(163, 230, 53),
        "summit" | "plummet" => Color32::from_rgb(110, 231, 183),
        _ => TEXT_MUTED,
    }
}
