//! Components: the few building blocks every view is made of. Each one
//! takes its colors, sizes, spaces and radii from [`theme`] and its glyphs
//! from [`icons`], so a view never sets a number of its own.
//!
//! The catalogue with every state is in `docs/DESIGN_SYSTEM.md` and, live,
//! in `hutaca --design-system`.

use egui::{
    Color32, CornerRadius, FontId, Frame, Label, Margin, Rect, Response, RichText, Sense, Stroke, Ui, UiBuilder, pos2,
    vec2,
};
use hutaca_core::Language;

use crate::icons::{self, Icon};
use crate::theme::{self, icon_size, radius, size, space};

// ----- Text -------------------------------------------------------------------------

/// A section caption inside a side panel, with the space above it.
pub fn section(ui: &mut Ui, text: &str) {
    ui.add_space(space::LG);
    ui.label(theme::caps(text));
    ui.add_space(space::XXS);
}

/// A faint, wrapping line of help text.
pub fn hint(ui: &mut Ui, text: &str) {
    ui.add(Label::new(RichText::new(text).color(theme::TEXT_FAINT).size(theme::FS_SMALL)).wrap());
}

pub fn mono(text: impl Into<String>, color: Color32) -> RichText {
    RichText::new(text).monospace().color(color)
}

/// A panel's title: upper case, semibold, tracked.
pub fn panel_title(text: &str) -> RichText {
    RichText::new(text.to_uppercase())
        .size(theme::FS_CAPS)
        .color(theme::TEXT_WEAK)
        .family(theme::bold())
        .extra_letter_spacing(theme::CAPS_TRACKING + 0.1)
}

// ----- Buttons ----------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    /// The one main action of a dialog or screen: accent fill.
    Primary,
    /// Other actions: raised fill and a border.
    Secondary,
    /// Low-emphasis actions in toolbars and lists: no fill until hovered.
    Ghost,
    /// Destructive actions: red text, red fill when hovered.
    Danger,
}

/// A text button, optionally with a leading icon. Height `CONTROL_MD`
/// (`CONTROL_LG` with `large`), radius `MD`, horizontal padding `LG`.
pub fn button(ui: &mut Ui, text: &str, icon: Option<Icon>, variant: Variant, large: bool) -> Response {
    let height = if large { size::CONTROL_LG } else { size::CONTROL_MD };
    let font = FontId::new(if large { theme::FS_LARGE } else { theme::FS_UI }, theme::bold());
    // Laid out uncolored: the state decides the color when it is painted.
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, Color32::PLACEHOLDER);
    let icon_w = if icon.is_some() { icon_size::MD + space::SM } else { 0.0 };
    let width = (galley.size().x + icon_w + 2.0 * space::LG).max(if large { 96.0 } else { 72.0 });
    let (rect, r) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    if !ui.is_rect_visible(rect) {
        return r;
    }
    let enabled = ui.is_enabled();
    let (hover, down) = (enabled && r.hovered(), enabled && r.is_pointer_button_down_on());
    let (fill, stroke, fg) = match variant {
        Variant::Primary => {
            let fill = if down {
                theme::ACCENT_PRESSED
            } else if hover {
                theme::ACCENT_HOVER
            } else {
                theme::ACCENT
            };
            (fill, Stroke::NONE, theme::ON_ACCENT)
        }
        Variant::Secondary => {
            let fill = if down {
                theme::BG_ACTIVE
            } else if hover {
                theme::BG_CARD_HOVER
            } else {
                theme::BG_CARD
            };
            (fill, Stroke::new(1.0, if hover { theme::BORDER_STRONG } else { theme::BORDER }), theme::TEXT)
        }
        Variant::Ghost => {
            let fill = if down {
                theme::BG_ACTIVE
            } else if hover {
                theme::BG_HOVER
            } else {
                Color32::TRANSPARENT
            };
            (fill, Stroke::NONE, theme::TEXT)
        }
        Variant::Danger => {
            let fill = if hover { theme::DANGER } else { Color32::TRANSPARENT };
            (fill, Stroke::new(1.0, theme::DANGER), if hover { theme::ON_ACCENT } else { theme::DANGER })
        }
    };
    let (fill, fg) = if enabled { (fill, fg) } else { (theme::BG_CARD, theme::TEXT_DISABLED) };
    let painter = ui.painter();
    painter.rect(rect, radius::BASE, fill, stroke, egui::StrokeKind::Inside);
    if r.has_focus() {
        painter.rect_stroke(
            rect.expand(radius::RING_GAP),
            radius::RING,
            Stroke::new(1.0, theme::ACCENT),
            egui::StrokeKind::Inside,
        );
    }
    let content_w = icon_w + galley.size().x;
    let mut x = rect.center().x - content_w / 2.0;
    if let Some(icon) = icon {
        icons::paint_sized(painter, icon, pos2(x + icon_size::MD / 2.0, rect.center().y), icon_size::MD, fg);
        x += icon_w;
    }
    painter.galley(pos2(x, rect.center().y - galley.size().y / 2.0), galley, fg);
    if enabled { r.on_hover_cursor(egui::CursorIcon::PointingHand) } else { r }
}

/// A borderless button that opens a menu: an optional icon, a label, a faint
/// detail and a chevron. Pair it with `egui::Popup::menu`.
pub fn dropdown(
    ui: &mut Ui,
    icon: Option<Icon>,
    label: &str,
    detail: Option<&str>,
    icon_color: Color32,
    min_w: f32,
) -> Response {
    let painter = ui.painter().clone();
    let main = painter.layout_no_wrap(label.to_string(), FontId::proportional(theme::FS_UI), theme::TEXT);
    let detail =
        detail.map(|d| painter.layout_no_wrap(d.to_string(), FontId::proportional(theme::FS_SMALL), theme::TEXT_FAINT));
    let icon_w = if icon.is_some() { icon_size::MD + space::SM } else { 0.0 };
    let detail_w = detail.as_ref().map_or(0.0, |g| g.size().x + space::SM);
    let chevron_w = icon_size::MD + space::SM;
    let w = (space::MD + icon_w + main.size().x + detail_w + chevron_w + space::XS).max(min_w);
    let (rect, r) = ui.allocate_exact_size(vec2(w, size::CONTROL_MD + 2.0), Sense::click());
    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&r));
    if r.hovered() || open {
        painter.rect_filled(rect, radius::BASE, if open { theme::BG_ACTIVE } else { theme::BG_HOVER });
    }
    let mut x = rect.left() + space::MD;
    if let Some(icon) = icon {
        let px = if icon == Icon::CircleFilled { icon_size::SM } else { icon_size::MD };
        icons::paint_sized(&painter, icon, pos2(x + icon_size::MD / 2.0, rect.center().y), px, icon_color);
        x += icon_w;
    }
    let main_w = main.size().x;
    painter.galley(pos2(x, rect.center().y - main.size().y / 2.0), main, theme::TEXT);
    x += main_w + space::SM;
    if let Some(d) = detail {
        painter.galley(pos2(x, rect.center().y - d.size().y / 2.0 + 0.5), d, theme::TEXT_FAINT);
    }
    icons::paint_sized(
        &painter,
        Icon::ChevronDown,
        pos2(rect.right() - space::XS - icon_size::MD / 2.0 - space::XXS, rect.center().y),
        icon_size::MD,
        theme::TEXT_WEAK,
    );
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Spacing for the items of a menu or context menu. egui pads menu buttons
/// by 2px; items get the row padding instead, so text sits `WRAP` (the
/// menu's `WRAP_GAP` plus the item's `space::MD`) from the menu's edge,
/// and each hover fill is a `BASE` shape inside the `WRAP` frame.
pub fn menu_items(ui: &mut Ui) {
    ui.spacing_mut().button_padding = vec2(space::MD, space::XS);
}

/// A group caption inside a menu, aligned with the items' text.
pub fn menu_caption(ui: &mut Ui, text: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(space::MD);
        ui.label(theme::caps(text));
    });
}

/// A group of icon buttons on a raised strip: the run and debug toolbars.
pub fn toolbar<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::new()
        .fill(theme::BG_PANEL)
        .corner_radius(radius::WRAP)
        .stroke(Stroke::new(1.0, theme::BORDER))
        .inner_margin(Margin::same(radius::WRAP_GAP as i8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = space::XXS;
                add(ui)
            })
            .inner
        })
        .inner
}

/// A thin vertical rule between groups in a toolbar.
pub fn toolbar_divider(ui: &mut Ui) {
    let (sep, _) = ui.allocate_exact_size(vec2(space::MD + 1.0, size::CONTROL_SM - 2.0), Sense::hover());
    ui.painter().vline(sep.center().x, sep.y_range(), Stroke::new(1.0, theme::BORDER));
}

// ----- Lists ------------------------------------------------------------------------

/// A full-width list row: hover and selected backgrounds, radius `BASE`.
pub fn list_row(
    ui: &mut Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    selected: bool,
    add: impl FnOnce(&mut Ui),
) -> Response {
    ui.scope_builder(UiBuilder::new().id_salt(id).sense(Sense::click()), |ui| {
        let hovered = ui.response().hovered();
        let fill = if selected {
            theme::BG_ACTIVE
        } else if hovered {
            theme::BG_HOVER
        } else {
            Color32::TRANSPARENT
        };
        Frame::new().fill(fill).corner_radius(radius::BASE).inner_margin(theme::margin(space::SM, 3.0)).show(
            ui,
            |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = space::SM;
                    add(ui)
                });
            },
        );
    })
    .response
}

/// The accent bar on the left of the selected item (activity bar, lists, toasts).
pub fn selection_bar(ui: &Ui, rect: Rect) {
    ui.painter().rect_filled(rect, CornerRadius::same(radius::FULL), theme::ACCENT);
}

// ----- Indicators -------------------------------------------------------------------

/// A status dot: running (green), breakpoint (red), missing tool (yellow).
pub fn status_dot(ui: &mut Ui, color: Color32) {
    let (r, _) = ui.allocate_exact_size(vec2(space::MD, icon_size::MD), Sense::hover());
    ui.painter().circle_filled(r.center(), 3.5, color);
}

/// A pill with a count: the number of problems on the Problems tab.
pub fn count_badge(ui: &mut Ui, text: &str, color: Color32) {
    let font = FontId::new(10.5, theme::bold());
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, theme::ON_ACCENT);
    let size = vec2((galley.size().x + 10.0).max(icon_size::MD + 1.0), icon_size::MD);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, radius::FULL, color);
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, theme::ON_ACCENT);
}

/// A key cap, for shortcuts: `Ctrl` `F12`.
pub fn kbd(ui: &mut Ui, key: &str) {
    let galley =
        ui.painter().layout_no_wrap(key.to_string(), FontId::new(11.5, egui::FontFamily::Monospace), theme::TEXT);
    let size = vec2(galley.size().x + space::LG, 20.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect(
        rect,
        radius::SMALL,
        theme::BG_CARD,
        Stroke::new(1.0, theme::BORDER_STRONG),
        egui::StrokeKind::Inside,
    );
    ui.painter().hline(rect.x_range().shrink(2.0), rect.bottom() - 1.0, Stroke::new(1.0, theme::BORDER_STRONG));
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, theme::TEXT);
}

/// A shortcut, `Ctrl+Shift+F` as three key caps.
pub fn shortcut(ui: &mut Ui, keys: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = space::XS;
        for part in keys.split('+') {
            kbd(ui, part);
        }
    });
}

// ----- Files ------------------------------------------------------------------------

/// The color of a language's badge: C# purple, web blue, data yellow.
pub fn lang_color(lang: Language) -> Color32 {
    use Language::*;
    match lang {
        CSharp | Razor => theme::LANG_CSHARP,
        TypeScript | Tsx | JavaScript | Jsx | Html | Css | Scss => theme::LANG_WEB,
        Json | Xml | Yaml | Toml | Sql => theme::LANG_DATA,
        Markdown | Plain => theme::LANG_OTHER,
    }
}

/// Paints a file's icon in a 16-point square: the language's monogram
/// (`C#`, `TS`, `{}`) in its color, or the plain `file` glyph.
pub fn paint_file_icon(painter: &egui::Painter, lang: Language, center: egui::Pos2) {
    match lang {
        Language::Plain => icons::paint_sized(painter, Icon::File, center, icon_size::MD, theme::LANG_OTHER),
        Language::Markdown => icons::paint_sized(painter, Icon::Markdown, center, icon_size::MD, theme::LANG_OTHER),
        Language::Yaml | Language::Toml => {
            icons::paint_sized(painter, Icon::ListFlat, center, icon_size::MD, lang_color(lang))
        }
        _ => {
            let galley =
                painter.layout_no_wrap(lang.badge().to_string(), FontId::new(10.5, theme::bold()), lang_color(lang));
            painter.galley(center - galley.size() / 2.0, galley, lang_color(lang));
        }
    }
}

/// [`paint_file_icon`] in a row of widgets.
pub fn file_icon(ui: &mut Ui, lang: Language) {
    let (rect, _) = ui.allocate_exact_size(vec2(icon_size::MD + space::XS, icon_size::MD), Sense::hover());
    paint_file_icon(ui.painter(), lang, rect.center());
}

/// What a run configuration starts: a backend, a web app, several at once.
pub fn config_icon(kind: hutaca_core::ConfigKind) -> Icon {
    use hutaca_core::ConfigKind::*;
    match kind {
        DotNet | Node => Icon::Server,
        Angular | React | Vue => Icon::Globe,
        Compound => Icon::RunAll,
        Custom => Icon::Terminal,
    }
}

/// A folder's icon: closed or open.
pub fn folder_icon(ui: &mut Ui, open: bool) {
    let icon = if open { Icon::FolderOpened } else { Icon::Folder };
    icons::inline(ui, icon, theme::TEXT_WEAK, icon_size::MD);
}

// ----- Chrome -----------------------------------------------------------------------

/// A status bar item: an optional icon and a short text, clickable.
pub fn status_item(ui: &mut Ui, icon: Option<Icon>, text: &str, fg: Color32, tooltip: &str) -> Response {
    let font = FontId::proportional(theme::FS_SMALL);
    let galley = (!text.is_empty()).then(|| ui.painter().layout_no_wrap(text.to_string(), font, fg));
    let icon_w = if icon.is_some() { icon_size::SM } else { 0.0 };
    let gap = if icon.is_some() && galley.is_some() { space::XS } else { 0.0 };
    let text_w = galley.as_ref().map_or(0.0, |g| g.size().x);
    let (rect, r) =
        ui.allocate_exact_size(vec2(icon_w + gap + text_w + 2.0 * space::SM, size::STATUS_BAR - 4.0), Sense::click());
    if r.hovered() {
        ui.painter().rect_filled(rect, radius::SMALL, Color32::from_white_alpha(14));
    }
    let mut x = rect.left() + space::SM;
    if let Some(icon) = icon {
        icons::paint_sized(ui.painter(), icon, pos2(x + icon_w / 2.0, rect.center().y), icon_size::SM, fg);
        x += icon_w + gap;
    }
    if let Some(g) = galley {
        ui.painter().galley(pos2(x, rect.center().y - g.size().y / 2.0), g, fg);
    }
    let r = r.on_hover_cursor(egui::CursorIcon::PointingHand);
    if tooltip.is_empty() { r } else { r.on_hover_text(tooltip) }
}

/// A tab in a panel header: upper-case label, optional count, and the
/// accent underline when selected. One widget as tall as the header, so the
/// whole tab is the click target.
pub fn panel_tab(ui: &mut Ui, label: &str, selected: bool, count: Option<(String, Color32)>) -> Response {
    let color = if selected { theme::TEXT } else { theme::TEXT_FAINT };
    let mut job = egui::text::LayoutJob::default();
    job.append(
        &label.to_uppercase(),
        0.0,
        egui::TextFormat {
            font_id: FontId::proportional(theme::FS_CAPS),
            // Colored when painted: hover changes it.
            color: Color32::PLACEHOLDER,
            extra_letter_spacing: theme::CAPS_TRACKING,
            ..Default::default()
        },
    );
    let galley = ui.painter().layout_job(job);
    let badge =
        count.map(|(n, c)| (ui.painter().layout_no_wrap(n, FontId::new(10.5, theme::bold()), theme::ON_ACCENT), c));
    let badge_w = badge.as_ref().map_or(0.0, |(g, _)| (g.size().x + 10.0).max(icon_size::MD + 1.0));
    let width = galley.size().x + if badge.is_some() { space::SM + badge_w } else { 0.0 };
    let height = ui.available_height().max(size::CONTROL_MD);
    let (rect, r) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    let painter = ui.painter();
    let text_color = if r.hovered() && !selected { theme::TEXT_WEAK } else { color };
    let text_w = galley.size().x;
    painter.galley(pos2(rect.left(), rect.center().y - galley.size().y / 2.0), galley, text_color);
    if let Some((g, c)) = badge {
        let b = Rect::from_min_size(
            pos2(rect.left() + text_w + space::SM, rect.center().y - icon_size::MD / 2.0),
            vec2(badge_w, icon_size::MD),
        );
        painter.rect_filled(b, radius::FULL, c);
        painter.galley(b.center() - g.size() / 2.0, g, theme::ON_ACCENT);
    }
    if selected {
        painter.hline(rect.x_range(), rect.bottom() - 1.0, Stroke::new(2.0, theme::ACCENT));
    }
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A raised floating surface: menus, toasts, overlays.
pub fn floating_frame() -> Frame {
    Frame::new()
        .fill(theme::BG_CARD)
        .stroke(Stroke::new(1.0, theme::BORDER_STRONG))
        .corner_radius(radius::BASE)
        .shadow(theme::elevation::POPUP)
}

/// A card: run configurations. Selected cards get the accent border.
pub fn card_frame(selected: bool, hovered: bool) -> Frame {
    let fill = match (selected, hovered) {
        (true, _) => theme::ACCENT_SUBTLE,
        (false, true) => theme::BG_CARD_HOVER,
        (false, false) => theme::BG_CARD,
    };
    Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, if selected { theme::ACCENT } else { theme::BORDER }))
        .corner_radius(radius::BASE)
        .inner_margin(Margin { left: space::LG as i8, right: space::SM as i8, top: 8, bottom: 8 })
}

/// An empty state: a large faint icon, a line of text, and room below for
/// an action. Centred in what is left of the panel.
pub fn empty_state(ui: &mut Ui, icon: Icon, text: &str, add: impl FnOnce(&mut Ui)) {
    ui.vertical_centered(|ui| {
        ui.add_space(space::LG);
        icons::inline(ui, icon, theme::TEXT_DISABLED, icon_size::XL);
        ui.add_space(space::SM);
        ui.label(RichText::new(text).color(theme::TEXT_FAINT));
        ui.add_space(space::SM);
        add(ui);
    });
}
