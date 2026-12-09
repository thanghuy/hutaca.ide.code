//! The icon set: [Codicons], the icon font of VS Code, embedded in the binary
//! (CC BY 4.0, see `assets/icons/LICENSE.md`).
//!
//! Why a font: one 150 KB file covers every icon an IDE needs, the glyphs
//! are drawn by the same designers on one 16-pixel grid with one stroke
//! width, and people already know them from VS Code. The glyphs are tinted
//! like text, so each icon takes any token color.
//!
//! Rules (see `docs/DESIGN_SYSTEM.md`):
//! - Use [`Icon`] by meaning, never a raw codepoint; add a variant to get a
//!   new glyph, with its codicon name, so the catalogue stays complete.
//! - Sizes come from [`theme::icon_size`]: 16 is the native grid and the
//!   default; 14 inside rows, 24 in the activity bar.
//! - Colors come from semantic tokens: `TEXT_WEAK` idle, `TEXT` hovered or
//!   selected, `TEXT_DISABLED` disabled; actions and statuses keep their own
//!   color (`ACTION_RUN`, `DANGER`, …).
//!
//! [Codicons]: https://github.com/microsoft/vscode-codicons

use egui::emath::GuiRounding;
use egui::{Color32, FontId, Rect, Response, Sense, Ui, Vec2};

use crate::theme::{self, icon_size, radius};

/// codicon.ttf, @vscode/codicons 0.0.46-24.
pub const FONT: &[u8] = include_bytes!("../assets/icons/codicon.ttf");

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    // Workbench
    /// Explorer view. Codicon `files`.
    Files,
    /// Search view, search fields. Codicon `search`.
    Search,
    /// Run and Debug view. Codicon `debug-alt`.
    RunDebug,
    /// Git view. Codicon `source-control`.
    SourceControl,
    /// Settings, edit configuration. Codicon `settings-gear`.
    Settings,
    /// Terminal. Codicon `terminal`.
    Terminal,
    /// Output tab. Codicon `output`.
    Output,
    /// Problems tab (same glyph as Warning). Codicon `warning`.
    Problems,
    /// Toggle the side bar. Codicon `layout-sidebar-left`.
    LayoutSidebar,
    /// Toggle the bottom panel. Codicon `layout-panel`.
    LayoutPanel,
    // Run & debug
    /// Run a configuration (green). Codicon `run`.
    Run,
    /// Several configurations at once (compound). Codicon `run-all`.
    RunAll,
    /// Start debugging (accent). Codicon `debug-alt-small`.
    Debug,
    /// Stop (red). Codicon `debug-stop`.
    Stop,
    /// Pause the debuggee. Codicon `debug-pause`.
    Pause,
    /// Continue (F5). Codicon `debug-continue`.
    Continue,
    /// Step over (F10). Codicon `debug-step-over`.
    StepOver,
    /// Step into (F11). Codicon `debug-step-into`.
    StepInto,
    /// Step out (Shift+F11). Codicon `debug-step-out`.
    StepOut,
    /// Restart. Codicon `debug-restart`.
    Restart,
    /// Breakpoint (red). Codicon `debug-breakpoint`.
    Breakpoint,
    /// Breakpoint the debugger has not bound. Codicon `debug-breakpoint-unverified`.
    BreakpointUnverified,
    /// Paused line, call stack frame. Codicon `debug-stackframe`.
    StackFrame,
    /// Selected call stack frame. Codicon `debug-stackframe-active`.
    StackFrameActive,
    /// Debug console. Codicon `debug-console`.
    DebugConsole,
    /// The Debug view of the run panel. Codicon `bug`.
    Bug,
    /// Test Explorer. Codicon `beaker`.
    Beaker,
    // Actions
    /// New terminal, add. Codicon `add`.
    Add,
    /// Close a tab, dismiss. Codicon `close`.
    Close,
    /// Kill, delete. Codicon `trash`.
    Trash,
    /// Clear output. Codicon `clear-all`.
    ClearAll,
    /// Reload. Codicon `refresh`.
    Refresh,
    /// Edit. Codicon `edit`.
    Edit,
    /// Save. Codicon `save`.
    Save,
    /// Copy. Codicon `copy`.
    Copy,
    /// New file. Codicon `new-file`.
    NewFile,
    /// New folder. Codicon `new-folder`.
    NewFolder,
    /// Collapse all. Codicon `collapse-all`.
    CollapseAll,
    /// Open in browser. Codicon `link-external`.
    LinkExternal,
    /// More actions. Codicon `ellipsis`.
    More,
    /// Match case. Codicon `case-sensitive`.
    CaseSensitive,
    /// Match whole word. Codicon `whole-word`.
    WholeWord,
    /// Regular expression. Codicon `regex`.
    Regex,
    /// Filter. Codicon `filter`.
    Filter,
    // Navigation
    /// Open folder, menu, next. Codicon `chevron-down`.
    ChevronDown,
    /// Previous. Codicon `chevron-up`.
    ChevronUp,
    /// Closed folder, breadcrumb. Codicon `chevron-right`.
    ChevronRight,
    /// Back. Codicon `chevron-left`.
    ChevronLeft,
    /// Commits ahead. Codicon `arrow-up`.
    ArrowUp,
    /// Commits behind. Codicon `arrow-down`.
    ArrowDown,
    /// Quick open. Codicon `go-to-file`.
    GoToFile,
    /// Show callers (Ctrl+F12). Codicon `call-incoming`.
    CallIncoming,
    /// Go to definition / references. Codicon `references`.
    References,
    // Status
    /// Errors (red). Codicon `error`.
    Error,
    /// Warnings (yellow). Codicon `warning`.
    Warning,
    /// Information (blue). Codicon `info`.
    Info,
    /// Passed, installed (green). Codicon `pass`.
    Pass,
    /// Done, selected. Codicon `check`.
    Check,
    /// Running, unsaved (dot). Codicon `circle-filled`.
    CircleFilled,
    /// Not available. Codicon `circle-outline`.
    CircleOutline,
    /// Working (spin it). Codicon `loading`.
    Loading,
    /// Syncing. Codicon `sync`.
    Sync,
    /// Current branch. Codicon `git-branch`.
    GitBranch,
    /// Hint. Codicon `lightbulb`.
    Lightbulb,
    // Files & symbols
    /// Closed folder. Codicon `folder`.
    Folder,
    /// Open folder. Codicon `folder-opened`.
    FolderOpened,
    /// Any file. Codicon `file`.
    File,
    /// Source file. Codicon `file-code`.
    FileCode,
    /// JSON, config. Codicon `json`.
    Json,
    /// YAML, TOML: lines of settings. Codicon `list-flat`.
    ListFlat,
    /// Markdown. Codicon `markdown`.
    Markdown,
    /// Image. Codicon `file-media`.
    FileMedia,
    /// SQL. Codicon `database`.
    Database,
    /// Web project, URL. Codicon `globe`.
    Globe,
    /// Backend project. Codicon `server-process`.
    Server,
    /// Method, function. Codicon `symbol-method`.
    SymbolMethod,
    /// Class. Codicon `symbol-class`.
    SymbolClass,
    /// Variable. Codicon `symbol-variable`.
    SymbolVariable,
    /// Namespace, object. Codicon `symbol-namespace`.
    SymbolNamespace,
}

impl Icon {
    /// Every icon, grouped as in the design system's catalogue.
    pub const GROUPS: &[(&str, &[Icon])] = &[
        (
            "Workbench",
            &[
                Icon::Files,
                Icon::Search,
                Icon::RunDebug,
                Icon::SourceControl,
                Icon::Settings,
                Icon::Terminal,
                Icon::Output,
                Icon::Problems,
                Icon::LayoutSidebar,
                Icon::LayoutPanel,
            ],
        ),
        (
            "Run & debug",
            &[
                Icon::Run,
                Icon::RunAll,
                Icon::Debug,
                Icon::Stop,
                Icon::Pause,
                Icon::Continue,
                Icon::StepOver,
                Icon::StepInto,
                Icon::StepOut,
                Icon::Restart,
                Icon::Breakpoint,
                Icon::BreakpointUnverified,
                Icon::StackFrame,
                Icon::StackFrameActive,
                Icon::DebugConsole,
                Icon::Bug,
                Icon::Beaker,
            ],
        ),
        (
            "Actions",
            &[
                Icon::Add,
                Icon::Close,
                Icon::Trash,
                Icon::ClearAll,
                Icon::Refresh,
                Icon::Edit,
                Icon::Save,
                Icon::Copy,
                Icon::NewFile,
                Icon::NewFolder,
                Icon::CollapseAll,
                Icon::LinkExternal,
                Icon::More,
                Icon::CaseSensitive,
                Icon::WholeWord,
                Icon::Regex,
                Icon::Filter,
            ],
        ),
        (
            "Navigation",
            &[
                Icon::ChevronDown,
                Icon::ChevronUp,
                Icon::ChevronRight,
                Icon::ChevronLeft,
                Icon::ArrowUp,
                Icon::ArrowDown,
                Icon::GoToFile,
                Icon::CallIncoming,
                Icon::References,
            ],
        ),
        (
            "Status",
            &[
                Icon::Error,
                Icon::Warning,
                Icon::Info,
                Icon::Pass,
                Icon::Check,
                Icon::CircleFilled,
                Icon::CircleOutline,
                Icon::Loading,
                Icon::Sync,
                Icon::GitBranch,
                Icon::Lightbulb,
            ],
        ),
        (
            "Files & symbols",
            &[
                Icon::Folder,
                Icon::FolderOpened,
                Icon::File,
                Icon::FileCode,
                Icon::Json,
                Icon::ListFlat,
                Icon::Markdown,
                Icon::FileMedia,
                Icon::Database,
                Icon::Globe,
                Icon::Server,
                Icon::SymbolMethod,
                Icon::SymbolClass,
                Icon::SymbolVariable,
                Icon::SymbolNamespace,
            ],
        ),
    ];

    /// The glyph in codicon.ttf.
    pub const fn codepoint(self) -> char {
        match self {
            Icon::Files => '\u{EAF0}',
            Icon::Search => '\u{EA6D}',
            Icon::RunDebug => '\u{EB91}',
            Icon::SourceControl => '\u{EA68}',
            Icon::Settings => '\u{EB51}',
            Icon::Terminal => '\u{EA85}',
            Icon::Output => '\u{EB9D}',
            Icon::Problems => '\u{EA6C}',
            Icon::LayoutSidebar => '\u{EBF3}',
            Icon::LayoutPanel => '\u{EBF2}',
            Icon::Run => '\u{EB2C}',
            Icon::RunAll => '\u{EB9E}',
            Icon::Debug => '\u{EBA8}',
            Icon::Stop => '\u{EAD7}',
            Icon::Pause => '\u{EAD1}',
            Icon::Continue => '\u{EACF}',
            Icon::StepOver => '\u{EAD6}',
            Icon::StepInto => '\u{EAD4}',
            Icon::StepOut => '\u{EAD5}',
            Icon::Restart => '\u{EAD2}',
            Icon::Breakpoint => '\u{EA71}',
            Icon::BreakpointUnverified => '\u{EABC}',
            Icon::StackFrame => '\u{EB8B}',
            Icon::StackFrameActive => '\u{EB89}',
            Icon::DebugConsole => '\u{EB9B}',
            Icon::Bug => '\u{EAAF}',
            Icon::Beaker => '\u{EA79}',
            Icon::Add => '\u{EA60}',
            Icon::Close => '\u{EA76}',
            Icon::Trash => '\u{EA81}',
            Icon::ClearAll => '\u{EABF}',
            Icon::Refresh => '\u{EB37}',
            Icon::Edit => '\u{EA73}',
            Icon::Save => '\u{EB4B}',
            Icon::Copy => '\u{EBCC}',
            Icon::NewFile => '\u{EA7F}',
            Icon::NewFolder => '\u{EA80}',
            Icon::CollapseAll => '\u{EAC5}',
            Icon::LinkExternal => '\u{EB14}',
            Icon::More => '\u{EA7C}',
            Icon::CaseSensitive => '\u{EAB1}',
            Icon::WholeWord => '\u{EB7E}',
            Icon::Regex => '\u{EB38}',
            Icon::Filter => '\u{EAF1}',
            Icon::ChevronDown => '\u{EAB4}',
            Icon::ChevronUp => '\u{EAB7}',
            Icon::ChevronRight => '\u{EAB6}',
            Icon::ChevronLeft => '\u{EAB5}',
            Icon::ArrowUp => '\u{EAA1}',
            Icon::ArrowDown => '\u{EA9A}',
            Icon::GoToFile => '\u{EA94}',
            Icon::CallIncoming => '\u{EB92}',
            Icon::References => '\u{EB36}',
            Icon::Error => '\u{EA87}',
            Icon::Warning => '\u{EA6C}',
            Icon::Info => '\u{EA74}',
            Icon::Pass => '\u{EBA4}',
            Icon::Check => '\u{EAB2}',
            Icon::CircleFilled => '\u{EA71}',
            Icon::CircleOutline => '\u{EABC}',
            Icon::Loading => '\u{EB19}',
            Icon::Sync => '\u{EA77}',
            Icon::GitBranch => '\u{EC6F}',
            Icon::Lightbulb => '\u{EA61}',
            Icon::Folder => '\u{EA83}',
            Icon::FolderOpened => '\u{EAF7}',
            Icon::File => '\u{EA7B}',
            Icon::FileCode => '\u{EAE9}',
            Icon::Json => '\u{EB0F}',
            Icon::ListFlat => '\u{EB84}',
            Icon::Markdown => '\u{EB1D}',
            Icon::FileMedia => '\u{EAEA}',
            Icon::Database => '\u{EACE}',
            Icon::Globe => '\u{EB01}',
            Icon::Server => '\u{EBA2}',
            Icon::SymbolMethod => '\u{EA8C}',
            Icon::SymbolClass => '\u{EB5B}',
            Icon::SymbolVariable => '\u{EA88}',
            Icon::SymbolNamespace => '\u{EA8B}',
        }
    }

    /// The Codicons name, as in VS Code (`$(name)`) and the codicon cheat sheet.
    pub const fn name(self) -> &'static str {
        match self {
            Icon::Files => "files",
            Icon::Search => "search",
            Icon::RunDebug => "debug-alt",
            Icon::SourceControl => "source-control",
            Icon::Settings => "settings-gear",
            Icon::Terminal => "terminal",
            Icon::Output => "output",
            Icon::Problems => "warning",
            Icon::LayoutSidebar => "layout-sidebar-left",
            Icon::LayoutPanel => "layout-panel",
            Icon::Run => "run",
            Icon::RunAll => "run-all",
            Icon::Debug => "debug-alt-small",
            Icon::Stop => "debug-stop",
            Icon::Pause => "debug-pause",
            Icon::Continue => "debug-continue",
            Icon::StepOver => "debug-step-over",
            Icon::StepInto => "debug-step-into",
            Icon::StepOut => "debug-step-out",
            Icon::Restart => "debug-restart",
            Icon::Breakpoint => "debug-breakpoint",
            Icon::BreakpointUnverified => "debug-breakpoint-unverified",
            Icon::StackFrame => "debug-stackframe",
            Icon::StackFrameActive => "debug-stackframe-active",
            Icon::DebugConsole => "debug-console",
            Icon::Bug => "bug",
            Icon::Beaker => "beaker",
            Icon::Add => "add",
            Icon::Close => "close",
            Icon::Trash => "trash",
            Icon::ClearAll => "clear-all",
            Icon::Refresh => "refresh",
            Icon::Edit => "edit",
            Icon::Save => "save",
            Icon::Copy => "copy",
            Icon::NewFile => "new-file",
            Icon::NewFolder => "new-folder",
            Icon::CollapseAll => "collapse-all",
            Icon::LinkExternal => "link-external",
            Icon::More => "ellipsis",
            Icon::CaseSensitive => "case-sensitive",
            Icon::WholeWord => "whole-word",
            Icon::Regex => "regex",
            Icon::Filter => "filter",
            Icon::ChevronDown => "chevron-down",
            Icon::ChevronUp => "chevron-up",
            Icon::ChevronRight => "chevron-right",
            Icon::ChevronLeft => "chevron-left",
            Icon::ArrowUp => "arrow-up",
            Icon::ArrowDown => "arrow-down",
            Icon::GoToFile => "go-to-file",
            Icon::CallIncoming => "call-incoming",
            Icon::References => "references",
            Icon::Error => "error",
            Icon::Warning => "warning",
            Icon::Info => "info",
            Icon::Pass => "pass",
            Icon::Check => "check",
            Icon::CircleFilled => "circle-filled",
            Icon::CircleOutline => "circle-outline",
            Icon::Loading => "loading",
            Icon::Sync => "sync",
            Icon::GitBranch => "git-branch",
            Icon::Lightbulb => "lightbulb",
            Icon::Folder => "folder",
            Icon::FolderOpened => "folder-opened",
            Icon::File => "file",
            Icon::FileCode => "file-code",
            Icon::Json => "json",
            Icon::ListFlat => "list-flat",
            Icon::Markdown => "markdown",
            Icon::FileMedia => "file-media",
            Icon::Database => "database",
            Icon::Globe => "globe",
            Icon::Server => "server-process",
            Icon::SymbolMethod => "symbol-method",
            Icon::SymbolClass => "symbol-class",
            Icon::SymbolVariable => "symbol-variable",
            Icon::SymbolNamespace => "symbol-namespace",
        }
    }
}

/// Draws `icon` centred in `rect`, as large as the smaller side (rounded to
/// whole points), on whole physical pixels so it stays sharp.
pub fn paint(painter: &egui::Painter, icon: Icon, rect: Rect, color: Color32) {
    let px = rect.width().min(rect.height()).round().max(8.0);
    paint_sized(painter, icon, rect.center(), px, color);
}

/// Draws `icon` at `px` points, centred on `center`.
pub fn paint_sized(painter: &egui::Painter, icon: Icon, center: egui::Pos2, px: f32, color: Color32) {
    let font = FontId::new(px, theme::icon_family());
    let galley = painter.layout_no_wrap(icon.codepoint().to_string(), font, color);
    let pos = (center - galley.size() / 2.0).round_to_pixels(painter.pixels_per_point());
    painter.galley(pos, galley, color);
}

/// A square, borderless icon button: transparent until hovered, then
/// `BG_HOVER`, `BG_ACTIVE` while pressed; `TEXT_DISABLED` when disabled.
/// The glyph size follows the button size ([`icon_size::for_button`]).
pub fn button(ui: &mut Ui, icon: Icon, color: Color32, size: f32, tooltip: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    if ui.is_rect_visible(rect) {
        let enabled = ui.is_enabled();
        if enabled && response.hovered() {
            let fill = if response.is_pointer_button_down_on() { theme::BG_ACTIVE } else { theme::BG_HOVER };
            ui.painter().rect_filled(rect, radius::fit(size), fill);
        }
        if response.has_focus() {
            ui.painter().rect_stroke(
                rect,
                radius::fit(size),
                egui::Stroke::new(1.0, theme::ACCENT),
                egui::StrokeKind::Inside,
            );
        }
        let color = if enabled { color } else { theme::TEXT_DISABLED };
        paint_sized(ui.painter(), icon, rect.center(), icon_size::for_button(size), color);
    }
    let response = if ui.is_enabled() { response.on_hover_cursor(egui::CursorIcon::PointingHand) } else { response };
    if tooltip.is_empty() { response } else { response.on_hover_text(tooltip) }
}

/// An icon in a row of widgets, not clickable: a `size` square.
pub fn inline(ui: &mut Ui, icon: Icon, color: Color32, size: f32) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    paint(ui.painter(), icon, rect, color);
    response
}

/// [`button`], greyed out and inert when `enabled` is false.
pub fn button_enabled(ui: &mut Ui, enabled: bool, icon: Icon, color: Color32, size: f32, tooltip: &str) -> Response {
    ui.add_enabled_ui(enabled, |ui| button(ui, icon, color, size, tooltip)).inner
}

#[cfg(test)]
mod tests {
    use super::*;
    use skrifa::MetadataProvider;

    fn all() -> impl Iterator<Item = Icon> {
        Icon::GROUPS.iter().flat_map(|(_, icons)| icons.iter().copied())
    }

    /// Every icon has a glyph in the embedded font: a wrong codepoint would
    /// draw nothing (or a box) and nobody would notice until it shipped.
    #[test]
    fn every_icon_is_in_the_font() {
        let font = skrifa::FontRef::new(FONT).expect("codicon.ttf parses");
        let charmap = font.charmap();
        for icon in all() {
            assert!(charmap.map(icon.codepoint()).is_some(), "{icon:?} ({}) is not in codicon.ttf", icon.name());
        }
    }

    /// The catalogue lists each icon once, and the font is the one the
    /// licence file names.
    #[test]
    fn catalogue_is_complete_and_unique() {
        let mut seen = std::collections::HashSet::new();
        for icon in all() {
            assert!(seen.insert(icon), "{icon:?} listed twice");
        }
        assert_eq!(seen.len(), 79);
        let license = include_str!("../assets/icons/LICENSE.md");
        assert!(license.contains("0.0.46-24"));
    }

    /// The glyphs fill a square em with the baseline at the bottom, which is
    /// what centring a one-glyph galley in `paint` relies on.
    #[test]
    fn glyphs_sit_in_a_square_em() {
        let font = skrifa::FontRef::new(FONT).unwrap();
        let metrics = font.metrics(skrifa::instance::Size::unscaled(), skrifa::instance::LocationRef::default());
        assert_eq!(metrics.ascent, metrics.units_per_em as f32);
        assert_eq!(metrics.descent, 0.0);
    }
}
