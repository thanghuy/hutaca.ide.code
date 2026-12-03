//! Colors, fonts and widget styles: one dark theme, close to the mock-up.

use egui::{Color32, CornerRadius, FontFamily, FontId, Margin, Stroke, TextStyle, Theme, Visuals};
use hutaca_core::TokenKind;

pub const BG_TITLE: Color32 = Color32::from_rgb(0x16, 0x17, 0x1b);
pub const BG_ACTIVITY: Color32 = Color32::from_rgb(0x18, 0x19, 0x1e);
pub const BG_PANEL: Color32 = Color32::from_rgb(0x1c, 0x1e, 0x24);
pub const BG_EDITOR: Color32 = Color32::from_rgb(0x1a, 0x1c, 0x21);
pub const BG_CARD: Color32 = Color32::from_rgb(0x23, 0x26, 0x2d);
pub const BG_CARD_HOVER: Color32 = Color32::from_rgb(0x29, 0x2c, 0x34);
pub const BG_INPUT: Color32 = Color32::from_rgb(0x14, 0x15, 0x19);
pub const BORDER: Color32 = Color32::from_rgb(0x2c, 0x2f, 0x37);
pub const TEXT: Color32 = Color32::from_rgb(0xd7, 0xda, 0xe0);
pub const TEXT_WEAK: Color32 = Color32::from_rgb(0x8a, 0x90, 0x9b);
pub const TEXT_FAINT: Color32 = Color32::from_rgb(0x5c, 0x62, 0x6d);
pub const ACCENT: Color32 = Color32::from_rgb(0xf0, 0x74, 0x2b);
pub const GREEN: Color32 = Color32::from_rgb(0x3f, 0xc1, 0x5c);
pub const RED: Color32 = Color32::from_rgb(0xe5, 0x53, 0x4b);
pub const YELLOW: Color32 = Color32::from_rgb(0xe2, 0xb3, 0x40);
pub const BLUE: Color32 = Color32::from_rgb(0x61, 0xaf, 0xef);
pub const PURPLE: Color32 = Color32::from_rgb(0xa9, 0x7b, 0xe0);
pub const DEBUG_LINE: Color32 = Color32::from_rgba_premultiplied(0x4a, 0x3d, 0x10, 0xb0);
pub const CURRENT_LINE: Color32 = Color32::from_rgba_premultiplied(0x22, 0x24, 0x2b, 0xff);

pub const CODE_SIZE: f32 = 14.5;

/// Inter SemiBold, for titles and names.
pub fn bold() -> FontFamily {
    FontFamily::Name("bold".into())
}

pub fn strong(text: impl Into<String>, size: f32) -> egui::RichText {
    egui::RichText::new(text).family(bold()).size(size)
}

/// Inter and JetBrains Mono, embedded: both cover Vietnamese, unlike
/// egui's default fonts.
fn fonts() -> egui::FontDefinitions {
    use std::sync::Arc;
    let mut fonts = egui::FontDefinitions::default();
    let data = [
        ("inter", &include_bytes!("../assets/fonts/Inter-Regular.otf")[..]),
        ("inter-semibold", &include_bytes!("../assets/fonts/Inter-SemiBold.otf")[..]),
        ("jetbrains-mono", &include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf")[..]),
    ];
    for (name, bytes) in data {
        fonts.font_data.insert(name.into(), Arc::new(egui::FontData::from_static(bytes)));
    }
    let fallbacks: Vec<String> = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "inter".into());
    fonts.families.entry(FontFamily::Monospace).or_default().insert(0, "jetbrains-mono".into());
    let mut bold = vec!["inter-semibold".to_string(), "inter".to_string()];
    bold.extend(fallbacks);
    fonts.families.insert(bold_family_key(), bold);
    fonts
}

fn bold_family_key() -> FontFamily {
    bold()
}

pub fn code_font() -> FontId {
    FontId::new(CODE_SIZE, FontFamily::Monospace)
}

pub fn token_color(kind: TokenKind) -> Color32 {
    match kind {
        TokenKind::Keyword => Color32::from_rgb(0xe8, 0xa0, 0x3c),
        TokenKind::Type | TokenKind::Function => BLUE,
        TokenKind::String => Color32::from_rgb(0x98, 0xc3, 0x79),
        TokenKind::Number => Color32::from_rgb(0xd1, 0x9a, 0x66),
        TokenKind::Comment => Color32::from_rgb(0x6b, 0x72, 0x80),
        TokenKind::Attribute => Color32::from_rgb(0xc6, 0x78, 0xdd),
        TokenKind::Tag => Color32::from_rgb(0xe0, 0x6c, 0x75),
        TokenKind::Punct => Color32::from_rgb(0xc8, 0xcc, 0xd4),
        TokenKind::Ident | TokenKind::Text | TokenKind::Whitespace => TEXT,
    }
}

pub fn apply(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    ctx.set_theme(Theme::Dark);
    let mut visuals = Visuals::dark();
    visuals.panel_fill = BG_PANEL;
    visuals.window_fill = BG_CARD;
    visuals.extreme_bg_color = BG_INPUT;
    visuals.faint_bg_color = BG_CARD;
    visuals.window_stroke = Stroke::new(1.0, BORDER);
    visuals.window_corner_radius = CornerRadius::same(10);
    visuals.menu_corner_radius = CornerRadius::same(8);
    visuals.hyperlink_color = BLUE;
    visuals.selection.bg_fill = Color32::from_rgb(0x2f, 0x4a, 0x6e);
    visuals.selection.stroke = Stroke::new(1.0, TEXT);
    visuals.override_text_color = None;
    let w = &mut visuals.widgets;
    w.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    w.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    w.inactive.bg_fill = BG_CARD;
    w.inactive.weak_bg_fill = BG_CARD;
    w.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    w.hovered.bg_fill = BG_CARD_HOVER;
    w.hovered.weak_bg_fill = BG_CARD_HOVER;
    w.hovered.bg_stroke = Stroke::new(1.0, BORDER);
    w.active.bg_fill = BG_CARD_HOVER;
    w.active.weak_bg_fill = BG_CARD_HOVER;
    for wv in [&mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open, &mut w.noninteractive] {
        wv.corner_radius = CornerRadius::same(6);
    }
    ctx.set_visuals_of(Theme::Dark, visuals);
    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Small, FontId::new(11.5, FontFamily::Proportional)),
            (TextStyle::Body, FontId::new(14.0, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(14.0, FontFamily::Proportional)),
            (TextStyle::Heading, FontId::new(17.0, FontFamily::Proportional)),
            (TextStyle::Monospace, FontId::new(13.0, FontFamily::Monospace)),
        ]
        .into();
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = egui::vec2(8.0, 4.0);
        style.spacing.menu_margin = Margin::same(6);
        style.spacing.scroll.bar_width = 8.0;
        style.spacing.scroll.floating = true;
        style.interaction.tooltip_delay = 0.35;
    });
}
