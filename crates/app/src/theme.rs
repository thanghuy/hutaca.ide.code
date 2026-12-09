//! Design tokens: the single source of every color, size, space, radius,
//! font and shadow in the app, and the egui style built from them.
//!
//! Three layers, as in `docs/DESIGN_SYSTEM.md`:
//!
//! 1. **Palette** ([`palette`]): raw colors with no meaning. Nothing outside
//!    this file uses them.
//! 2. **Semantic tokens** (the constants at the top level: `BG_*`, `TEXT_*`,
//!    `BORDER*`, `ACCENT*`, `SUCCESS`, …): what a color is *for*. UI code
//!    uses only these.
//! 3. **Scales** ([`space`], [`radius`], [`size`], [`icon_size`], the `FS_*`
//!    type scale, [`elevation`]): every number that lays something out.
//!
//! Contrast (WCAG 2.1, checked against `BG_EDITOR`, the lightest large
//! surface): `TEXT` 12:1, `TEXT_WEAK` 5.8:1, `TEXT_FAINT` 4.6:1 (all AA for
//! small text); `TEXT_DISABLED` is decorative only (2.4:1, allowed for
//! disabled controls). Status colors are ≥ 4.5:1 as text.

use egui::{Color32, CornerRadius, FontFamily, FontId, Margin, Stroke, TextStyle, Theme, Visuals};
use hutaca_core::TokenKind;

/// Layer 1: the raw palette. A 13-step neutral ramp (cool grey, from the
/// deepest well to the brightest text) and one hue per status.
pub mod palette {
    use egui::Color32;

    pub const GRAY_0: Color32 = Color32::from_rgb(0x12, 0x13, 0x17);
    pub const GRAY_1: Color32 = Color32::from_rgb(0x14, 0x15, 0x19);
    pub const GRAY_2: Color32 = Color32::from_rgb(0x19, 0x1b, 0x20);
    pub const GRAY_3: Color32 = Color32::from_rgb(0x1c, 0x1e, 0x23);
    pub const GRAY_4: Color32 = Color32::from_rgb(0x22, 0x25, 0x2b);
    pub const GRAY_5: Color32 = Color32::from_rgb(0x26, 0x29, 0x30);
    pub const GRAY_6: Color32 = Color32::from_rgb(0x28, 0x2b, 0x32);
    pub const GRAY_7: Color32 = Color32::from_rgb(0x2a, 0x2d, 0x34);
    pub const GRAY_8: Color32 = Color32::from_rgb(0x2e, 0x32, 0x3a);
    pub const GRAY_9: Color32 = Color32::from_rgb(0x3a, 0x3e, 0x47);
    pub const GRAY_10: Color32 = Color32::from_rgb(0x55, 0x5b, 0x66);
    pub const GRAY_11: Color32 = Color32::from_rgb(0x81, 0x87, 0x93);
    pub const GRAY_12: Color32 = Color32::from_rgb(0x93, 0x99, 0xa5);
    pub const GRAY_13: Color32 = Color32::from_rgb(0xd8, 0xdb, 0xe1);

    pub const ORANGE_400: Color32 = Color32::from_rgb(0xf4, 0x88, 0x48);
    pub const ORANGE_500: Color32 = Color32::from_rgb(0xf0, 0x74, 0x2b);
    pub const ORANGE_600: Color32 = Color32::from_rgb(0xd9, 0x63, 0x1e);
    pub const ORANGE_950: Color32 = Color32::from_rgb(0x1a, 0x10, 0x08);

    pub const GREEN_500: Color32 = Color32::from_rgb(0x3f, 0xc1, 0x5c);
    pub const RED_500: Color32 = Color32::from_rgb(0xee, 0x5d, 0x55);
    pub const RED_300: Color32 = Color32::from_rgb(0xf0, 0x8a, 0x84);
    pub const YELLOW_500: Color32 = Color32::from_rgb(0xe2, 0xb3, 0x40);
    pub const BLUE_500: Color32 = Color32::from_rgb(0x61, 0xaf, 0xef);
    pub const PURPLE_500: Color32 = Color32::from_rgb(0xac, 0x80, 0xe6);
    pub const CYAN_500: Color32 = Color32::from_rgb(0x56, 0xb6, 0xc2);
}

use palette as p;

// ----- Layer 2: semantic colors ---------------------------------------------------

/// Surfaces, from the outermost chrome inwards. Each step is slightly
/// lighter, so depth reads without borders.
pub const BG_TITLE: Color32 = p::GRAY_1;
pub const BG_ACTIVITY: Color32 = p::GRAY_1;
pub const BG_STATUS: Color32 = p::GRAY_1;
pub const BG_PANEL: Color32 = p::GRAY_2;
pub const BG_EDITOR: Color32 = p::GRAY_3;
/// Raised surfaces: cards, menus, dialogs, toasts.
pub const BG_CARD: Color32 = p::GRAY_4;
pub const BG_CARD_HOVER: Color32 = p::GRAY_6;
/// Behind the panels: shows in the gaps between them.
pub const BG_APP: Color32 = BG_TITLE;
/// Half the gap between two panels: each keeps this much of the background
/// on a side that faces another.
pub const HALF_GAP: i8 = (space::SM / 2.0) as i8;
/// The gap above the status bar.
pub const GAP: i8 = space::SM as i8;
/// Rows and icon buttons under the pointer.
pub const BG_HOVER: Color32 = p::GRAY_5;
/// Pressed, or the selected row.
pub const BG_ACTIVE: Color32 = p::GRAY_8;
/// The selected row of the run panel: a warm tint of the accent.
pub const BG_SELECTED: Color32 = Color32::from_rgb(0x3a, 0x2a, 0x22);
/// Text fields: a well, darker than what holds it.
pub const BG_INPUT: Color32 = p::GRAY_0;

pub const BORDER: Color32 = p::GRAY_7;
pub const BORDER_STRONG: Color32 = p::GRAY_9;

/// Primary text: names, code, values.
pub const TEXT: Color32 = p::GRAY_13;
/// Names that stand out a little more than primary text.
pub const TEXT_BRIGHT: Color32 = Color32::from_rgb(0xee, 0xf0, 0xf3);
/// Secondary text: labels, idle icons.
pub const TEXT_WEAK: Color32 = p::GRAY_12;
/// Tertiary text: captions, paths, line numbers, hints.
pub const TEXT_FAINT: Color32 = p::GRAY_11;
/// Disabled controls only; never for text someone needs to read.
pub const TEXT_DISABLED: Color32 = p::GRAY_10;

/// The brand color: selection, focus, the current tab, the primary button.
pub const ACCENT: Color32 = p::ORANGE_500;
pub const ACCENT_HOVER: Color32 = p::ORANGE_400;
pub const ACCENT_PRESSED: Color32 = p::ORANGE_600;
/// Text and icons on an `ACCENT` fill (6.5:1; white would be 2.9:1).
pub const ON_ACCENT: Color32 = p::ORANGE_950;
/// A tint of the accent for a selected card's fill.
pub const ACCENT_SUBTLE: Color32 = Color32::from_rgba_premultiplied(0x13, 0x09, 0x03, 0x14);
/// Text selection, in the editor and the terminal.
pub const SELECTION: Color32 = Color32::from_rgba_premultiplied(0x50, 0x27, 0x0e, 0x55);

/// Status. Each is also the color of its icon (`Icon::Error`, …).
pub const SUCCESS: Color32 = p::GREEN_500;
pub const DANGER: Color32 = p::RED_500;
pub const WARNING: Color32 = p::YELLOW_500;
pub const INFO: Color32 = p::BLUE_500;
/// stderr lines in Output: red, but readable for long runs.
pub const DANGER_TEXT: Color32 = p::RED_300;

/// Actions keep one color each everywhere they appear: Run is green, Debug
/// the accent, Stop red, stepping blue.
pub const ACTION_RUN: Color32 = SUCCESS;
pub const ACTION_DEBUG: Color32 = ACCENT;
pub const ACTION_STOP: Color32 = DANGER;
pub const ACTION_STEP: Color32 = INFO;

/// Language families, for file badges.
pub const LANG_CSHARP: Color32 = p::PURPLE_500;
pub const LANG_WEB: Color32 = p::BLUE_500;
pub const LANG_DATA: Color32 = p::YELLOW_500;
pub const LANG_OTHER: Color32 = TEXT_FAINT;

/// Commands in the run panel, like function names in code.
pub const CODE_YELLOW: Color32 = Color32::from_rgb(0xdc, 0xdc, 0xaa);

/// Editor overlays.
pub const DEBUG_LINE: Color32 = Color32::from_rgba_premultiplied(0x4a, 0x3d, 0x10, 0xb0);
pub const CURRENT_LINE: Color32 = Color32::from_rgba_premultiplied(0x23, 0x26, 0x2c, 0xff);

// ----- Layer 3: scales --------------------------------------------------------------

/// Spacing, on a 4-point grid (2 for hairline gaps).
pub mod space {
    pub const XXS: f32 = 2.0;
    pub const XS: f32 = 4.0;
    pub const SM: f32 = 6.0;
    pub const MD: f32 = 8.0;
    pub const LG: f32 = 12.0;
    pub const XL: f32 = 16.0;
    pub const XXL: f32 = 24.0;
    pub const XXXL: f32 = 32.0;
}

/// Corner radii. One radius, 8px, for everything: buttons, fields, list
/// rows, cards, toasts, dialogs. Three derived values keep the curves one
/// family where 8 alone would look wrong:
///
/// - `SMALL`: shapes under 24px tall. 8 on an 18px key cap is nearly a pill;
///   6 keeps the curve-to-height ratio of 8 on a 26px button.
/// - `RING`: a focus ring drawn 2px outside an 8px shape.
/// - `WRAP`: a frame that hugs 8px children with a `space::XS` gap (the run
///   toolbar, menus). Inner and outer curves then share a centre.
pub mod radius {
    pub const BASE: u8 = 8;
    pub const SMALL: u8 = 6;
    /// The gap a focus ring keeps around its shape.
    pub const RING_GAP: f32 = 2.0;
    pub const RING: u8 = BASE + RING_GAP as u8;
    /// The padding of a frame that wraps 8px children.
    pub const WRAP_GAP: f32 = super::space::XS;
    pub const WRAP: u8 = BASE + WRAP_GAP as u8;
    /// Pills: count badges, the selection bar.
    pub const FULL: u8 = 255;

    /// The radius for a shape of this height: `SMALL` under 24px, else `BASE`.
    pub fn fit(height: f32) -> u8 {
        if height < 24.0 { SMALL } else { BASE }
    }
}

/// Heights and fixed widths of controls and of the window's regions.
pub mod size {
    /// Inline buttons inside rows and tabs (close ×).
    pub const CONTROL_XS: f32 = 18.0;
    /// Toolbar buttons in panel headers.
    pub const CONTROL_SM: f32 = 22.0;
    /// Default buttons, fields, run toolbar buttons.
    pub const CONTROL_MD: f32 = 26.0;
    /// Dialog buttons, the welcome screen's button.
    pub const CONTROL_LG: f32 = 32.0;
    /// Activity bar buttons.
    pub const CONTROL_XL: f32 = 36.0;

    pub const TITLEBAR: f32 = 46.0;
    pub const ACTIVITY_BAR: f32 = 48.0;
    pub const STATUS_BAR: f32 = 24.0;
    /// Every header row: editor tabs, side bar title, bottom panel tabs.
    pub const HEADER: f32 = 36.0;
    /// The indent of one level in a tree.
    pub const TREE_INDENT: f32 = 14.0;
}

/// Icon sizes. Codicons are drawn on a 16-pixel grid, so `MD` is the sharpest
/// and the default; `LG` and `XL` are for the activity bar and empty states.
pub mod icon_size {
    pub const SM: f32 = 14.0;
    pub const MD: f32 = 16.0;
    pub const LG: f32 = 20.0;
    pub const XL: f32 = 24.0;

    /// The icon that fits a square button of `button` points.
    pub fn for_button(button: f32) -> f32 {
        if button <= super::size::CONTROL_XS {
            SM
        } else if button < super::size::CONTROL_XL {
            MD
        } else {
            XL
        }
    }
}

/// Shadows for things above the window: popups and menus (1), dialogs (2).
pub mod elevation {
    use egui::{Color32, Shadow};

    pub const POPUP: Shadow = Shadow { offset: [0, 6], blur: 18, spread: 0, color: Color32::from_black_alpha(110) };
    pub const DIALOG: Shadow = Shadow { offset: [0, 10], blur: 30, spread: 0, color: Color32::from_black_alpha(130) };
}

/// A panel: a rounded card with a thin border, `outer` away from its neighbours.
pub fn card(fill: Color32, outer: Margin) -> egui::Frame {
    egui::Frame::new().fill(fill).corner_radius(radius::BASE).stroke(Stroke::new(1.0, BORDER)).outer_margin(outer)
}

/// Type scale (points). Inter for the interface, JetBrains Mono for code.
pub const FS_CAPS: f32 = 11.0;
pub const FS_SMALL: f32 = 12.0;
pub const FS_UI: f32 = 13.0;
pub const FS_LARGE: f32 = 14.0;
pub const FS_TITLE: f32 = 15.0;
pub const FS_DISPLAY: f32 = 26.0;
pub const FS_MONO_UI: f32 = 12.5;
pub const CODE_SIZE: f32 = 14.0;
pub const TERM_SIZE: f32 = 13.5;
/// Letter spacing of upper-case captions.
pub const CAPS_TRACKING: f32 = 0.7;

/// Margins from the spacing scale.
pub fn margin(x: f32, y: f32) -> Margin {
    Margin::symmetric(x as i8, y as i8)
}

pub fn corner(r: u8) -> CornerRadius {
    CornerRadius::same(r)
}

/// Inter SemiBold, for titles and names.
pub fn bold() -> FontFamily {
    FontFamily::Name("bold".into())
}

/// The icon font (Codicons). Use [`crate::icons`], not this.
pub fn icon_family() -> FontFamily {
    FontFamily::Name("icons".into())
}

pub fn strong(text: impl Into<String>, size: f32) -> egui::RichText {
    egui::RichText::new(text).family(bold()).size(size)
}

/// Inter and JetBrains Mono, embedded: both cover Vietnamese, unlike
/// egui's default fonts. Codicons for icons, in a family of its own.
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
    // Icons are drawn on a pixel grid: no hinting, whole-pixel positions.
    let icons = egui::FontData::from_static(crate::icons::FONT).tweak(egui::FontTweak {
        hinting: Some(false),
        subpixel_binning: Some(false),
        ..Default::default()
    });
    fonts.font_data.insert("codicon".into(), Arc::new(icons));
    fonts.families.insert(icon_family(), vec!["codicon".into()]);

    let fallbacks: Vec<String> = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "inter".into());
    fonts.families.entry(FontFamily::Monospace).or_default().insert(0, "jetbrains-mono".into());
    let mut bold = vec!["inter-semibold".to_string(), "inter".to_string()];
    bold.extend(fallbacks);
    fonts.families.insert(self::bold(), bold);
    fonts
}

pub fn code_font() -> FontId {
    FontId::new(CODE_SIZE, FontFamily::Monospace)
}

pub fn term_font() -> FontId {
    FontId::new(TERM_SIZE, FontFamily::Monospace)
}

/// A section caption: upper case, tracked, faint.
pub fn caps(text: &str) -> egui::RichText {
    egui::RichText::new(text.to_uppercase()).size(FS_CAPS).color(TEXT_FAINT).extra_letter_spacing(CAPS_TRACKING)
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

/// Syntax colors.
pub mod syntax {
    use egui::Color32;

    pub const KEYWORD: Color32 = Color32::from_rgb(0xe8, 0xa0, 0x3c);
    pub const TYPE: Color32 = super::palette::BLUE_500;
    pub const STRING: Color32 = Color32::from_rgb(0x98, 0xc3, 0x79);
    pub const NUMBER: Color32 = Color32::from_rgb(0xd1, 0x9a, 0x66);
    pub const COMMENT: Color32 = Color32::from_rgb(0x6b, 0x72, 0x80);
    pub const ATTRIBUTE: Color32 = Color32::from_rgb(0xc6, 0x78, 0xdd);
    pub const TAG: Color32 = Color32::from_rgb(0xe0, 0x6c, 0x75);
    pub const PUNCT: Color32 = Color32::from_rgb(0xc8, 0xcc, 0xd4);
}

pub fn token_color(kind: TokenKind) -> Color32 {
    match kind {
        TokenKind::Keyword => syntax::KEYWORD,
        TokenKind::Type | TokenKind::Function => syntax::TYPE,
        TokenKind::String => syntax::STRING,
        TokenKind::Number => syntax::NUMBER,
        TokenKind::Comment => syntax::COMMENT,
        TokenKind::Attribute => syntax::ATTRIBUTE,
        TokenKind::Tag => syntax::TAG,
        TokenKind::Punct => syntax::PUNCT,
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
    visuals.window_corner_radius = corner(radius::BASE);
    visuals.menu_corner_radius = corner(radius::WRAP);
    visuals.window_shadow = elevation::DIALOG;
    visuals.popup_shadow = elevation::POPUP;
    visuals.hyperlink_color = INFO;
    visuals.warn_fg_color = WARNING;
    visuals.error_fg_color = DANGER;
    // Every egui Button (dialogs, menus, text buttons) shows the pointing hand.
    visuals.interact_cursor = Some(egui::CursorIcon::PointingHand);
    // Selections and focus in the accent, not egui's blue.
    visuals.selection.bg_fill = SELECTION;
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
        wv.corner_radius = corner(radius::BASE);
        // Buttons don't grow under the pointer.
        wv.expansion = 0.0;
    }
    ctx.set_visuals_of(Theme::Dark, visuals);
    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Small, FontId::new(FS_SMALL, FontFamily::Proportional)),
            (TextStyle::Body, FontId::new(FS_UI, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(FS_UI, FontFamily::Proportional)),
            (TextStyle::Heading, FontId::new(FS_TITLE, FontFamily::Proportional)),
            (TextStyle::Monospace, FontId::new(FS_MONO_UI, FontFamily::Monospace)),
        ]
        .into();
        style.spacing.item_spacing = egui::vec2(space::MD, space::XS);
        style.spacing.button_padding = egui::vec2(10.0, space::XS);
        style.spacing.interact_size = egui::vec2(size::CONTROL_MD - 2.0, size::CONTROL_MD - 2.0);
        style.spacing.menu_margin = Margin::same(radius::WRAP_GAP as i8);
        style.spacing.window_margin = Margin::same(14);
        style.spacing.indent = size::TREE_INDENT;
        style.spacing.scroll = egui::style::ScrollStyle {
            bar_width: space::MD,
            floating_width: space::XS,
            floating_allocated_width: 0.0,
            ..egui::style::ScrollStyle::floating()
        };
        style.interaction.tooltip_delay = 0.35;
        style.animation_time = 0.1;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(c: Color32) -> f64 {
        let ch = |v: u8| {
            let v = v as f64 / 255.0;
            if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * ch(c.r()) + 0.7152 * ch(c.g()) + 0.0722 * ch(c.b())
    }

    fn contrast(a: Color32, b: Color32) -> f64 {
        let (la, lb) = (luminance(a), luminance(b));
        (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
    }

    /// Every text color is readable (WCAG AA, 4.5:1) on every surface text sits on.
    #[test]
    fn text_tokens_meet_wcag_aa() {
        for bg in [BG_TITLE, BG_PANEL, BG_EDITOR] {
            for fg in [TEXT, TEXT_WEAK, TEXT_FAINT, ACCENT, SUCCESS, DANGER, WARNING, INFO, LANG_CSHARP] {
                let c = contrast(fg, bg);
                assert!(c >= 4.5, "{fg:?} on {bg:?}: {c:.2}");
            }
        }
        for fg in [TEXT, TEXT_WEAK] {
            assert!(contrast(fg, BG_CARD) >= 4.5);
        }
        assert!(contrast(ON_ACCENT, ACCENT) >= 4.5);
    }

    #[test]
    fn text_hierarchy_steps_down() {
        let bg = BG_EDITOR;
        assert!(contrast(TEXT, bg) > contrast(TEXT_WEAK, bg));
        assert!(contrast(TEXT_WEAK, bg) > contrast(TEXT_FAINT, bg));
        assert!(contrast(TEXT_FAINT, bg) > contrast(TEXT_DISABLED, bg));
    }

    #[test]
    fn spacing_is_on_the_grid() {
        for s in [space::XS, space::MD, space::LG, space::XL, space::XXL, space::XXXL] {
            assert_eq!(s % 4.0, 0.0, "{s}");
        }
    }

    #[test]
    fn radii_are_one_family() {
        assert_eq!(radius::BASE, 8);
        // A small shape keeps the curve-to-height ratio of BASE on a button.
        let ratio = f32::from(radius::BASE) / size::CONTROL_MD;
        for h in [size::CONTROL_XS, 20.0] {
            assert!((f32::from(radius::SMALL) - ratio * h).abs() <= 1.0, "{h}");
        }
        // Concentric: the outer curve is the inner one plus the gap.
        assert_eq!(f32::from(radius::RING), f32::from(radius::BASE) + radius::RING_GAP);
        assert_eq!(f32::from(radius::WRAP), f32::from(radius::BASE) + radius::WRAP_GAP);
        assert_eq!(radius::WRAP_GAP % 4.0, 0.0);
    }
}
