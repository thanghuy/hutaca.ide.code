//! Colors, fonts and widget styles: one dark theme, close to the mock-up.

use egui::{Color32, CornerRadius, FontFamily, FontId, Margin, Stroke, TextStyle, Theme, Visuals};
use hutaca_core::TokenKind;

pub const BG_TITLE: Color32 = Color32::from_rgb(0x14, 0x15, 0x19);
/// Behind the panels: shows in the gaps between them.
pub const BG_APP: Color32 = BG_TITLE;
/// Half the gap between two panels: each keeps this much of the background on a side that faces another.
pub const HALF_GAP: i8 = 3;
/// The gap above the status bar.
pub const GAP: i8 = 6;
pub const BG_ACTIVITY: Color32 = Color32::from_rgb(0x14, 0x15, 0x19);
pub const BG_PANEL: Color32 = Color32::from_rgb(0x19, 0x1b, 0x20);
pub const BG_EDITOR: Color32 = Color32::from_rgb(0x1c, 0x1e, 0x23);
pub const BG_CARD: Color32 = Color32::from_rgb(0x22, 0x25, 0x2b);
pub const BG_CARD_HOVER: Color32 = Color32::from_rgb(0x28, 0x2b, 0x32);
/// Rows and icon buttons under the pointer.
pub const BG_HOVER: Color32 = Color32::from_rgb(0x26, 0x29, 0x30);
/// Pressed, or the selected row.
pub const BG_ACTIVE: Color32 = Color32::from_rgb(0x2e, 0x32, 0x3a);
/// The selected row of the run panel: a warm tint of the accent.
pub const BG_SELECTED: Color32 = Color32::from_rgb(0x3a, 0x2a, 0x22);
pub const BG_INPUT: Color32 = Color32::from_rgb(0x12, 0x13, 0x17);
pub const BORDER: Color32 = Color32::from_rgb(0x2a, 0x2d, 0x34);
pub const BORDER_STRONG: Color32 = Color32::from_rgb(0x3a, 0x3e, 0x47);
pub const TEXT: Color32 = Color32::from_rgb(0xd8, 0xdb, 0xe1);
/// Names that stand out a little more than body text.
pub const TEXT_BRIGHT: Color32 = Color32::from_rgb(0xee, 0xf0, 0xf3);
pub const TEXT_WEAK: Color32 = Color32::from_rgb(0x93, 0x99, 0xa5);
pub const TEXT_FAINT: Color32 = Color32::from_rgb(0x62, 0x68, 0x73);
pub const ACCENT: Color32 = Color32::from_rgb(0xf0, 0x74, 0x2b);
pub const GREEN: Color32 = Color32::from_rgb(0x3f, 0xc1, 0x5c);
pub const RED: Color32 = Color32::from_rgb(0xe5, 0x53, 0x4b);
pub const YELLOW: Color32 = Color32::from_rgb(0xe2, 0xb3, 0x40);
pub const BLUE: Color32 = Color32::from_rgb(0x61, 0xaf, 0xef);
/// Commands in the run panel, like function names in code.
pub const CODE_YELLOW: Color32 = Color32::from_rgb(0xdc, 0xdc, 0xaa);
pub const PURPLE: Color32 = Color32::from_rgb(0xa9, 0x7b, 0xe0);
pub const DEBUG_LINE: Color32 = Color32::from_rgba_premultiplied(0x4a, 0x3d, 0x10, 0xb0);
pub const CURRENT_LINE: Color32 = Color32::from_rgba_premultiplied(0x23, 0x26, 0x2c, 0xff);

/// A panel: a rounded card with a thin border, `outer` away from its neighbours.
pub fn card(fill: Color32, outer: Margin) -> egui::Frame {
    egui::Frame::new().fill(fill).corner_radius(8).stroke(Stroke::new(1.0, BORDER)).outer_margin(outer)
}

/// Type scale: body text, secondary text, section captions (upper case), code.
pub const FS_UI: f32 = 13.0;
pub const FS_SMALL: f32 = 12.0;
pub const FS_CAPS: f32 = 11.0;
pub const CODE_SIZE: f32 = 14.0;
pub const TERM_SIZE: f32 = 13.5;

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

pub fn term_font() -> FontId {
    FontId::new(TERM_SIZE, FontFamily::Monospace)
}

/// A section caption: SMALL CAPS-like, spaced, faint.
pub fn caps(text: &str) -> egui::RichText {
    egui::RichText::new(text.to_uppercase()).size(FS_CAPS).color(TEXT_FAINT).extra_letter_spacing(0.7)
}

/// The terminal's 16 colors, matched to the editor's.
pub const ANSI: [Color32; 16] = [
    Color32::from_rgb(0x2a, 0x2e, 0x36),
    Color32::from_rgb(0xe0, 0x6c, 0x75),
    Color32::from_rgb(0x98, 0xc3, 0x79),
    Color32::from_rgb(0xe5, 0xc0, 0x7b),
    Color32::from_rgb(0x61, 0xaf, 0xef),
    Color32::from_rgb(0xc6, 0x78, 0xdd),
    Color32::from_rgb(0x56, 0xb6, 0xc2),
    Color32::from_rgb(0xb8, 0xbe, 0xc8),
    Color32::from_rgb(0x5c, 0x63, 0x70),
    Color32::from_rgb(0xf0, 0x80, 0x88),
    Color32::from_rgb(0xae, 0xd9, 0x8e),
    Color32::from_rgb(0xf2, 0xd0, 0x92),
    Color32::from_rgb(0x82, 0xc1, 0xf5),
    Color32::from_rgb(0xd6, 0x92, 0xe9),
    Color32::from_rgb(0x70, 0xcb, 0xd6),
    Color32::from_rgb(0xec, 0xee, 0xf2),
];

/// xterm's 256-color palette: the 16 above, a 6×6×6 cube, 24 greys.
pub fn ansi_color(i: u8) -> Color32 {
    match i {
        0..=15 => ANSI[i as usize],
        16..=231 => {
            let i = i - 16;
            let level = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
            Color32::from_rgb(level(i / 36), level((i / 6) % 6), level(i % 6))
        }
        _ => {
            let v = 8 + (i - 232) * 10;
            Color32::from_rgb(v, v, v)
        }
    }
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
    visuals.window_stroke = Stroke::new(1.0, BORDER_STRONG);
    visuals.window_corner_radius = CornerRadius::same(10);
    visuals.menu_corner_radius = CornerRadius::same(8);
    visuals.window_shadow =
        egui::Shadow { offset: [0, 10], blur: 30, spread: 0, color: Color32::from_black_alpha(130) };
    visuals.popup_shadow = egui::Shadow { offset: [0, 6], blur: 18, spread: 0, color: Color32::from_black_alpha(110) };
    visuals.hyperlink_color = BLUE;
    // Every egui Button (dialogs, menus, text buttons) shows the pointing hand.
    visuals.interact_cursor = Some(egui::CursorIcon::PointingHand);
    // Selections and focus in the accent, not egui's blue.
    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(0xf0, 0x74, 0x2b, 0x55);
    visuals.selection.stroke = Stroke::new(1.0, ACCENT);
    visuals.text_cursor.stroke = Stroke::new(2.0, TEXT);
    visuals.override_text_color = None;
    visuals.collapsing_header_frame = false;
    let w = &mut visuals.widgets;
    w.noninteractive.bg_fill = BG_PANEL;
    w.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    w.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    w.inactive.bg_fill = BG_INPUT;
    w.inactive.weak_bg_fill = BG_CARD;
    w.inactive.bg_stroke = Stroke::new(1.0, BORDER);
    w.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    w.hovered.bg_fill = BG_HOVER;
    w.hovered.weak_bg_fill = BG_HOVER;
    w.hovered.bg_stroke = Stroke::new(1.0, BORDER_STRONG);
    w.hovered.fg_stroke = Stroke::new(1.0, TEXT);
    w.active.bg_fill = BG_ACTIVE;
    w.active.weak_bg_fill = BG_ACTIVE;
    w.active.bg_stroke = Stroke::new(1.0, BORDER_STRONG);
    w.active.fg_stroke = Stroke::new(1.0, TEXT);
    w.open.bg_fill = BG_HOVER;
    w.open.weak_bg_fill = BG_HOVER;
    w.open.bg_stroke = Stroke::new(1.0, BORDER_STRONG);
    for wv in [&mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open, &mut w.noninteractive] {
        wv.corner_radius = CornerRadius::same(6);
        // Buttons don't grow under the pointer.
        wv.expansion = 0.0;
    }
    ctx.set_visuals_of(Theme::Dark, visuals);
    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Small, FontId::new(FS_SMALL, FontFamily::Proportional)),
            (TextStyle::Body, FontId::new(FS_UI, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(FS_UI, FontFamily::Proportional)),
            (TextStyle::Heading, FontId::new(15.0, FontFamily::Proportional)),
            (TextStyle::Monospace, FontId::new(12.5, FontFamily::Monospace)),
        ]
        .into();
        style.spacing.item_spacing = egui::vec2(8.0, 4.0);
        style.spacing.button_padding = egui::vec2(10.0, 4.0);
        style.spacing.interact_size = egui::vec2(24.0, 24.0);
        style.spacing.menu_margin = Margin::same(6);
        style.spacing.window_margin = Margin::same(14);
        style.spacing.indent = 14.0;
        style.spacing.scroll = egui::style::ScrollStyle {
            bar_width: 8.0,
            floating_width: 4.0,
            floating_allocated_width: 0.0,
            ..egui::style::ScrollStyle::floating()
        };
        style.interaction.tooltip_delay = 0.35;
    });
}
