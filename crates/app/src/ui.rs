//! Drawing. Reads the state, queues [`Action`]s; nothing here changes the
//! state directly except text being typed.

use std::path::{Path, PathBuf};
use std::time::Duration;

use egui::{
    Align, Align2, Color32, Frame, Id, Key, KeyboardShortcut, Label, Layout, Margin, Modifiers, Panel, Rect, RichText,
    ScrollArea, Sense, Stroke, TextEdit, Ui, UiBuilder, vec2,
};
use hutaca_core::config::ConfigSource;
use hutaca_core::lang::Family;
use hutaca_core::workspace::{TreeNode, breadcrumb};
use hutaca_core::{ConfigKind, DebugAdapterKind, Severity};

use crate::app::{Action, Activity, BottomTab, HutacaApp, ListKind, PromptKind, RunView, VarNode};
use crate::editor::{self, Conflict, EditorAction, EditorState};
use crate::icons::{self, Icon};
use crate::termview;
use crate::theme::{self, icon_size, radius, size, space};
use crate::widgets::{self, count_badge as badge, dropdown, hint, kbd, list_row, mono, section, status_dot as dot};

/// The pointing hand over something that does a thing when clicked.
fn hand(r: &egui::Response) {
    if r.hovered() && r.enabled() {
        r.ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
    }
}

/// The main action of a dialog, in the accent.
fn primary_button(text: &str) -> egui::Button<'_> {
    egui::Button::new(RichText::new(text).color(theme::ON_ACCENT))
        .fill(theme::ACCENT)
        .stroke(Stroke::NONE)
        .corner_radius(radius::BASE)
        .min_size(vec2(80.0, size::CONTROL_LG))
}

/// A full-width list row (see [`widgets::list_row`]) with the pointing hand.
fn row(
    ui: &mut Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    selected: bool,
    add: impl FnOnce(&mut Ui),
) -> egui::Response {
    list_row(ui, id, selected, add).on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The short colored tag of a configuration's kind, as in the run panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RowTarget {
    /// A project, file or group: folds under this key.
    Fold(String),
    Test {
        path: PathBuf,
        id: String,
        line: usize,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RowStyle {
    Project,
    File,
    Group,
    Test,
}

/// The state shown before a row: a test's last outcome, or what its tests add up to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RowStatus {
    NotRun,
    Running,
    Passed,
    Failed,
    Skipped,
}

impl RowStatus {
    /// A group: running if one of its tests is, failed if one failed, passed once all ran without failing.
    fn of_group(children: &[RowStatus]) -> RowStatus {
        let any = |s| children.contains(&s);
        if any(RowStatus::Running) {
            RowStatus::Running
        } else if any(RowStatus::Failed) {
            RowStatus::Failed
        } else if children.is_empty() || any(RowStatus::NotRun) {
            RowStatus::NotRun
        } else if any(RowStatus::Passed) {
            RowStatus::Passed
        } else {
            RowStatus::Skipped
        }
    }
}

/// A line of the Test Explorer's tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TestRow {
    pub depth: usize,
    pub label: String,
    /// On the right: a group's test count, a project's runner, a test's time.
    pub meta: String,
    pub style: RowStyle,
    pub target: RowTarget,
    pub folded: bool,
    pub skip: bool,
    pub status: RowStatus,
    /// What its Run button runs.
    pub scope: crate::app::TestScope,
    /// A Karma project's: runs in a browser, so it can't be debugged.
    pub karma: bool,
}

/// The rows of the Test Explorer: each project, then (for JavaScript) each file, then classes or
/// `describe` blocks and their tests. With a filter, only what leads to a matching test, unfolded.
pub(crate) fn test_rows(app: &HutacaApp) -> Vec<TestRow> {
    use crate::app::TestScope;
    use hutaca_core::testing::{ItemKind, Runner, TestFilter, TestItem};
    use hutaca_core::testrun::Outcome;
    let filter = TestFilter::parse(&app.tests.filter);
    let filtering = !filter.is_empty();
    let folded = |key: &str| !filtering && app.tests.collapsed.contains(key);
    let tests = |n: usize| if n == 1 { "1 test".to_string() } else { format!("{n} tests") };

    struct RowContext<'a> {
        filter: &'a TestFilter,
        folded: &'a dyn Fn(&str) -> bool,
        filtering: bool,
        app: &'a HutacaApp,
        karma: bool,
    }

    /// Rows for `list`; the statuses of the tests shown.
    fn items(list: &[TestItem], path: &Path, depth: usize, ctx: &RowContext, out: &mut Vec<TestRow>) -> Vec<RowStatus> {
        let RowContext { filter, folded, filtering, app, karma } = ctx;
        let mut statuses = Vec::new();
        for it in list {
            match it.kind {
                ItemKind::Test => {
                    let outcome = app.tests.outcome(path, &it.id);
                    if !filter.allows(it, path, outcome == Some(Outcome::Failed)) {
                        continue;
                    }
                    let status = if app.tests.is_pending(path, &it.id) {
                        RowStatus::Running
                    } else {
                        match outcome {
                            Some(Outcome::Passed) => RowStatus::Passed,
                            Some(Outcome::Failed) => RowStatus::Failed,
                            Some(Outcome::Skipped) => RowStatus::Skipped,
                            None => RowStatus::NotRun,
                        }
                    };
                    statuses.push(status);
                    let ms = app.tests.results.get(&(path.to_path_buf(), it.id.clone())).and_then(|r| r.duration_ms);
                    let meta = match ms {
                        _ if status == RowStatus::Skipped => "skipped".into(),
                        Some(ms) if status != RowStatus::Running => duration_text(ms),
                        _ if it.skip => "skipped".into(),
                        _ if it.dynamic => "each".into(),
                        _ => String::new(),
                    };
                    out.push(TestRow {
                        depth,
                        label: it.name.clone(),
                        meta,
                        style: RowStyle::Test,
                        target: RowTarget::Test { path: path.to_path_buf(), id: it.id.clone(), line: it.line },
                        folded: false,
                        skip: it.skip,
                        status,
                        scope: TestScope::Node { path: path.to_path_buf(), id: it.id.clone() },
                        karma: *karma,
                    });
                }
                ItemKind::Group => {
                    let key = format!("g:{}:{}:{}", path.display(), it.line, it.id);
                    let mut children = Vec::new();
                    let inner = items(&it.children, path, depth + 1, ctx, &mut children);
                    if inner.is_empty() && *filtering {
                        continue;
                    }
                    let is_folded = folded(&key);
                    out.push(TestRow {
                        depth,
                        label: it.name.clone(),
                        meta: inner.len().to_string(),
                        style: RowStyle::Group,
                        target: RowTarget::Fold(key),
                        folded: is_folded,
                        skip: it.skip,
                        status: RowStatus::of_group(&inner),
                        scope: TestScope::Node { path: path.to_path_buf(), id: it.id.clone() },
                        karma: *karma,
                    });
                    statuses.extend(inner);
                    if !is_folded {
                        out.extend(children);
                    }
                }
            }
        }
        statuses
    }

    let mut out = Vec::new();
    for p in &app.tests.projects {
        if !filter.allows_runner(p.project.runner) {
            continue;
        }
        let karma = p.project.runner == Runner::Karma;
        let ctx = RowContext { filter: &filter, folded: &folded, filtering, app, karma };
        let mut children = Vec::new();
        let mut statuses = Vec::new();
        for f in &p.files {
            if p.project.runner == Runner::Dotnet {
                // C# files show their classes; the file name says little more.
                statuses.extend(items(&f.items, &f.path, 1, &ctx, &mut children));
                continue;
            }
            let key = format!("f:{}", f.path.display());
            let mut rows = Vec::new();
            let inner = items(&f.items, &f.path, 2, &ctx, &mut rows);
            if inner.is_empty() && filtering {
                continue;
            }
            let label = f.path.strip_prefix(&p.project.dir).unwrap_or(&f.path).to_string_lossy().replace('\\', "/");
            children.push(TestRow {
                depth: 1,
                label,
                meta: inner.len().to_string(),
                style: RowStyle::File,
                target: RowTarget::Fold(key.clone()),
                folded: folded(&key),
                skip: false,
                status: RowStatus::of_group(&inner),
                scope: TestScope::Node { path: f.path.clone(), id: String::new() },
                karma,
            });
            statuses.extend(inner);
            if !folded(&key) {
                children.extend(rows);
            }
        }
        if statuses.is_empty() && filtering {
            continue;
        }
        let key = format!("p:{}", p.project.dir.display());
        out.push(TestRow {
            depth: 0,
            label: p.project.name.clone(),
            meta: format!("{} · {}", p.project.runner.label(), tests(statuses.len())),
            style: RowStyle::Project,
            target: RowTarget::Fold(key.clone()),
            folded: folded(&key),
            skip: false,
            status: RowStatus::of_group(&statuses),
            scope: TestScope::Project(p.project.dir.clone()),
            karma,
        });
        if !folded(&key) {
            out.extend(children);
        }
    }
    out
}

/// `12 ms`, `1.4 s`.
pub(crate) fn duration_text(ms: f64) -> String {
    if ms < 1000.0 { format!("{} ms", ms.round() as u64) } else { format!("{:.1} s", ms / 1000.0) }
}

/// The mark before a test row, a gutter line or a count: ✓, ✗, ○, a ring while running, an empty circle
/// before the first run.
pub(crate) fn paint_status(painter: &egui::Painter, center: egui::Pos2, status: RowStatus, time: f64) {
    let r = 5.0;
    match status {
        RowStatus::NotRun => {
            painter.circle_stroke(center, r - 1.0, Stroke::new(1.2, theme::TEXT_WEAK));
        }
        RowStatus::Skipped => {
            painter.circle_stroke(center, r - 1.0, Stroke::new(1.2, theme::TEXT_FAINT));
            painter
                .line_segment([center - vec2(2.5, 0.0), center + vec2(2.5, 0.0)], Stroke::new(1.2, theme::TEXT_FAINT));
        }
        RowStatus::Running => {
            // A quarter arc turning.
            let start = (time * 6.0) as f32;
            let points: Vec<egui::Pos2> = (0..=12)
                .map(|k| {
                    let a = start + k as f32 / 12.0 * std::f32::consts::PI * 1.5;
                    center + vec2(a.cos(), a.sin()) * (r - 1.0)
                })
                .collect();
            painter.add(egui::Shape::line(points, Stroke::new(1.5, theme::WARNING)));
        }
        RowStatus::Passed => {
            let s = Stroke::new(1.8, theme::SUCCESS);
            painter.line_segment([center + vec2(-4.0, 0.0), center + vec2(-1.2, 3.0)], s);
            painter.line_segment([center + vec2(-1.2, 3.0), center + vec2(4.2, -3.5)], s);
        }
        RowStatus::Failed => {
            let s = Stroke::new(1.8, theme::DANGER);
            painter.line_segment([center + vec2(-3.5, -3.5), center + vec2(3.5, 3.5)], s);
            painter.line_segment([center + vec2(-3.5, 3.5), center + vec2(3.5, -3.5)], s);
        }
    }
}

/// A small number on an icon, as the count on VS Code's Ports tab.
fn count_badge(ui: &Ui, center: egui::Pos2, n: usize, fill: Color32) {
    let text = if n > 9 { "9+".to_string() } else { n.to_string() };
    let galley = ui.painter().layout_no_wrap(text, egui::FontId::proportional(9.5), Color32::WHITE);
    let size = vec2((galley.size().x + 7.0).max(15.0), 15.0);
    let r = Rect::from_center_size(center, size);
    ui.painter().rect_filled(r, 7.5, fill);
    ui.painter().galley(r.center() - galley.size() / 2.0, galley, Color32::WHITE);
}

fn kind_badge(c: &hutaca_core::RunConfig) -> (String, Color32) {
    let rgb = |r, g, b| Color32::from_rgb(r, g, b);
    match c.kind {
        ConfigKind::DotNet => (".NET".into(), rgb(0xb4, 0xa0, 0xf5)),
        ConfigKind::Angular => ("NG".into(), rgb(0xf4, 0x7a, 0x8e)),
        ConfigKind::React => ("R".into(), rgb(0x61, 0xda, 0xfb)),
        ConfigKind::Vue => ("V".into(), rgb(0x42, 0xb8, 0x83)),
        ConfigKind::Node => ("JS".into(), rgb(0x8c, 0xc8, 0x4b)),
        ConfigKind::Custom => ("$".into(), theme::TEXT_WEAK),
        ConfigKind::Compound => {
            // Initials of the name: "Full stack" → FS.
            let initials: String =
                c.name.split_whitespace().filter_map(|w| w.chars().next()).take(2).collect::<String>().to_uppercase();
            (if initials.is_empty() { "+".into() } else { initials }, rgb(0xd7, 0xa4, 0xf0))
        }
    }
}

/// A configuration's tag: its letters in a box of the same color.
fn config_badge(ui: &mut Ui, text: &str, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(30.0, 22.0), Sense::hover());
    ui.painter().rect_stroke(rect, 4.0, Stroke::new(1.0, color), egui::StrokeKind::Inside);
    let galley = ui.painter().layout_no_wrap(text.to_string(), egui::FontId::new(10.0, theme::bold()), color);
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, color);
}

/// The second line of a configuration's row: what it is and where.
fn config_sub(c: &hutaca_core::RunConfig) -> String {
    match c.kind {
        ConfigKind::Compound => c.members.join(" + "),
        _ if c.cwd.is_empty() => c.kind.label().to_string(),
        _ => format!("{} · {}", c.kind.label(), c.cwd),
    }
}

/// Below this window width the run panel starts folded.
const NARROW_WINDOW: f32 = 1000.0;

fn rel(app: &HutacaApp, path: &Path) -> String {
    app.root
        .as_deref()
        .map(|r| hutaca_core::workspace::display_path(r, path))
        .unwrap_or_else(|| path.display().to_string())
}

impl HutacaApp {
    pub fn draw(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_close && self.docs.iter().any(|d| d.is_dirty())
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.confirm_quit = true;
        }
        self.on_focus_change(ctx.input(|i| i.focused));
        if !self.docs.is_empty() {
            // Wake up now and then to notice files changed outside (see check_disk).
            ctx.request_repaint_after(crate::app::DISK_CHECK_EVERY);
        }
        if !self.ports.is_empty() {
            // Keep trying the ports of running apps (see check_ports).
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }
        self.poll();
        self.shortcuts(&ctx);
        if !self.layout_fitted {
            // Both side panels leave a narrow window too little editor: start
            // with the run panel folded (its icons on the right open it).
            self.layout_fitted = true;
            if ui.available_width() < NARROW_WINDOW {
                self.run_open = false;
            }
        }
        // The background, seen in the gaps between the panels.
        ui.painter().rect_filled(ui.max_rect(), 0.0, theme::BG_APP);
        self.titlebar(ui);
        self.status_bar(ui);
        self.activity_bar(ui);
        self.run_bar(ui);
        self.run_panel(ui);
        self.sidebar(ui);
        if self.panel_open {
            self.bottom_panel(ui);
        }
        self.central(ui);
        self.popups(&ctx);
        self.toast_view(&ctx);
        self.apply_actions();
    }

    // ----- Keyboard -----------------------------------------------------------

    fn shortcuts(&mut self, ctx: &egui::Context) {
        let popup_open = self.list.is_some()
            || self.quick_open.is_some()
            || self.palette.is_some()
            || self.attach.is_some()
            || self.confirm_close.is_some()
            || self.prompt.is_some()
            || self.confirm_delete.is_some()
            || self.goto_line.is_some();
        // A focused terminal keeps Ctrl+letter keys (Ctrl+W, Ctrl+P, Ctrl+F are
        // the shell's), F3 and Esc. On a Mac the app's shortcuts use Cmd instead.
        let in_term = self.terminal_focused && self.bottom_tab == BottomTab::Terminal;
        let app_keys = !in_term || cfg!(target_os = "macos");
        let mut a = Vec::new();
        ctx.input_mut(|i| {
            if std::env::var_os("HUTACA_TRACE").is_some() {
                for e in &i.events {
                    if let egui::Event::Key { key, pressed, repeat, modifiers, .. } = e {
                        eprintln!("key {key:?} pressed={pressed} repeat={repeat} {modifiers:?}");
                    }
                }
            }
            let shortcut = |m: Modifiers, k: Key| KeyboardShortcut::new(m, k);
            // Alt+letter also arrives as typed text on X11 ("F"), and on a Mac as
            // a symbol ("Ï"): the editor must not get it.
            let drop_typed = |i: &mut egui::InputState| i.events.retain(|e| !matches!(e, egui::Event::Text(_)));
            if i.consume_shortcut(&shortcut(Modifiers::CTRL, Key::F12))
                || i.consume_shortcut(&shortcut(Modifiers::COMMAND, Key::F12))
            {
                a.push(Action::ShowCallers);
            }
            if i.consume_shortcut(&shortcut(Modifiers::ALT | Modifiers::SHIFT, Key::H)) {
                drop_typed(i);
                a.push(Action::ShowCallers);
            }
            if i.consume_key(Modifiers::NONE, Key::F12) {
                a.push(Action::GoToDefinition);
            }
            if i.consume_shortcut(&shortcut(Modifiers::SHIFT, Key::F5)) {
                a.push(Action::StopAll);
            }
            if i.consume_shortcut(&shortcut(Modifiers::CTRL, Key::F5)) {
                a.push(Action::Run(self.selected_config));
            }
            if i.consume_key(Modifiers::NONE, Key::F5) {
                a.push(if self.debug.as_ref().is_some_and(|d| d.stopped.is_some()) {
                    Action::Continue
                } else {
                    Action::Debug(self.selected_config)
                });
            }
            if i.consume_key(Modifiers::NONE, Key::F9)
                && let Some(d) = self.active_doc()
            {
                a.push(Action::ToggleBreakpoint(d.path.clone(), d.cursor.0));
            }
            if i.consume_key(Modifiers::NONE, Key::F10) {
                a.push(Action::StepOver);
            }
            if i.consume_shortcut(&shortcut(Modifiers::SHIFT, Key::F11)) {
                a.push(Action::StepOut);
            }
            if i.consume_key(Modifiers::NONE, Key::F11) {
                a.push(Action::StepInto);
            }
            // Format: Shift+Alt+F (Ctrl+Shift+I on Linux too, as in VS Code).
            if !in_term && i.consume_shortcut(&shortcut(Modifiers::ALT | Modifiers::SHIFT, Key::F)) {
                drop_typed(i);
                a.push(Action::FormatDocument);
            }
            if !in_term
                && cfg!(target_os = "linux")
                && i.consume_shortcut(&shortcut(Modifiers::COMMAND | Modifiers::SHIFT, Key::I))
            {
                a.push(Action::FormatDocument);
            }
            // Before Ctrl+P / Ctrl+G, which also match with Shift held.
            if (app_keys && i.consume_shortcut(&shortcut(Modifiers::COMMAND | Modifiers::SHIFT, Key::P)))
                || i.consume_key(Modifiers::NONE, Key::F1)
            {
                a.push(Action::CommandPalette);
            }
            for (key, activity) in [(Key::E, Activity::Explorer), (Key::G, Activity::Git)] {
                if app_keys && i.consume_shortcut(&shortcut(Modifiers::COMMAND | Modifiers::SHIFT, key)) {
                    a.push(Action::ShowActivity(activity));
                }
            }
            if app_keys && i.consume_shortcut(&shortcut(Modifiers::COMMAND | Modifiers::SHIFT, Key::D)) {
                a.push(Action::ShowRunView(RunView::Run));
            }
            if app_keys && i.consume_shortcut(&shortcut(Modifiers::COMMAND, Key::B)) {
                a.push(Action::ToggleSidebar);
            }
            if app_keys && i.consume_shortcut(&shortcut(Modifiers::COMMAND, Key::J)) {
                a.push(Action::TogglePanel);
            }
            // Tabs: Ctrl+Tab on every platform, as in VS Code; the Shift ones first.
            if app_keys
                && (i.consume_shortcut(&shortcut(Modifiers::CTRL | Modifiers::SHIFT, Key::Tab))
                    || i.consume_shortcut(&shortcut(Modifiers::CTRL, Key::PageUp)))
            {
                a.push(Action::PreviousTab);
            }
            if app_keys
                && (i.consume_shortcut(&shortcut(Modifiers::CTRL, Key::Tab))
                    || i.consume_shortcut(&shortcut(Modifiers::CTRL, Key::PageDown)))
            {
                a.push(Action::NextTab);
            }
            // Before Ctrl+S, which also matches with Alt held.
            if app_keys && i.consume_shortcut(&shortcut(Modifiers::COMMAND | Modifiers::ALT, Key::S)) {
                a.push(Action::SaveAll);
            }
            if app_keys && i.consume_shortcut(&shortcut(Modifiers::COMMAND, Key::S)) {
                a.push(Action::SaveActive);
            }
            if !in_term && self.active.is_some() && i.consume_shortcut(&shortcut(Modifiers::CTRL, Key::G)) {
                a.push(Action::GoToLine);
            }
            if app_keys && i.consume_shortcut(&shortcut(Modifiers::COMMAND, Key::P)) {
                a.push(Action::QuickOpen);
            }
            if app_keys
                && i.consume_shortcut(&shortcut(Modifiers::COMMAND, Key::W))
                && let Some(t) = self.active
            {
                a.push(Action::CloseTab(t));
            }
            if app_keys && i.consume_shortcut(&shortcut(Modifiers::COMMAND | Modifiers::SHIFT, Key::F)) {
                self.activity = Activity::Search;
                self.sidebar_open = true;
                self.focus_search = true;
            }
            // Replace: Ctrl+H (⌘⌥F on a Mac, where ⌘H hides the app), before
            // Ctrl+F, which also matches with Alt held.
            let replace = if cfg!(target_os = "macos") {
                shortcut(Modifiers::COMMAND | Modifiers::ALT, Key::F)
            } else {
                shortcut(Modifiers::CTRL, Key::H)
            };
            if app_keys && i.consume_shortcut(&replace) {
                a.push(Action::FindReplace);
            }
            // After Ctrl+Shift+F: a shortcut without Shift also matches with it.
            if app_keys && i.consume_shortcut(&shortcut(Modifiers::COMMAND, Key::F)) {
                a.push(Action::Find);
            }
            if !in_term && i.consume_shortcut(&shortcut(Modifiers::SHIFT, Key::F3)) {
                a.push(Action::FindPrevious);
            }
            if !in_term && i.consume_key(Modifiers::NONE, Key::F3) {
                a.push(if self.find.open { Action::FindNext } else { Action::Find });
            }
            if app_keys && i.consume_shortcut(&shortcut(Modifiers::COMMAND, Key::O)) {
                a.push(Action::OpenFolderDialog);
            }
            if i.consume_shortcut(&shortcut(Modifiers::CTRL, Key::Backtick)) {
                a.push(Action::ShowBottom(BottomTab::Terminal));
            }
            if popup_open && i.consume_key(Modifiers::NONE, Key::Escape) {
                self.list = None;
                self.quick_open = None;
                self.palette = None;
                self.attach = None;
                self.confirm_close = None;
                self.prompt = None;
                self.confirm_delete = None;
                self.goto_line = None;
            } else if self.find.open && !in_term && i.consume_key(Modifiers::NONE, Key::Escape) {
                a.push(Action::CloseFind);
            }
        });
        self.actions.extend(a);
    }

    // ----- Title bar -----------------------------------------------------------

    fn titlebar(&mut self, ui: &mut Ui) {
        let mut a = Vec::new();
        Panel::top("titlebar")
            .exact_size(size::TITLEBAR)
            .show_separator_line(false)
            .frame(Frame::new().fill(theme::BG_TITLE).inner_margin(theme::margin(space::LG, 0.0)))
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    // Logo
                    let (rect, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
                    ui.painter().rect_filled(rect, radius::SMALL, theme::ACCENT);
                    ui.painter().text(
                        rect.center(),
                        Align2::CENTER_CENTER,
                        "Hc",
                        egui::FontId::new(11.5, theme::bold()),
                        Color32::WHITE,
                    );
                    ui.label(theme::strong("Hutaca", 14.0).color(theme::TEXT));
                    ui.add_space(10.0);

                    // Workspace menu
                    let ws = dropdown(ui, Some(Icon::Folder), &self.workspace_name(), None, theme::TEXT_WEAK, 0.0);
                    let ws = ws.on_hover_text("Folder, language, settings");
                    egui::Popup::menu(&ws).width(300.0).show(|ui| {
                        widgets::menu_items(ui);
                        if ui.button("Open folder…  (Ctrl+O)").clicked() {
                            a.push(Action::OpenFolderDialog);
                            ui.close();
                        }
                        // Typed path: works where no folder dialog does (Linux without a desktop portal).
                        let hint = "or type a folder path, Enter";
                        let r = ui.add(
                            TextEdit::singleline(&mut self.folder_input)
                                .hint_text(hint)
                                .desired_width(f32::INFINITY)
                                .margin(Margin::symmetric(8, 5)),
                        );
                        if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                            a.push(Action::OpenFolder(std::mem::take(&mut self.folder_input).into()));
                            ui.close();
                        }
                        ui.separator();
                        widgets::menu_caption(ui, "Workspace");
                        if ui.button("Reload files and tools").clicked() {
                            a.push(Action::Reload);
                            ui.close();
                        }
                        if ui.button("Edit run configurations").clicked() {
                            a.push(Action::EditLaunchFile);
                            ui.close();
                        }
                    });
                    // Run / Debug (and the debug toolbar) centred in the window, using
                    // last frame's width; never over the logo and workspace menu.
                    let width_id = egui::Id::unique("titlebar_center_width");
                    let width = ui.ctx().data(|d| d.get_temp::<f32>(width_id)).unwrap_or(360.0);
                    let row = ui.max_rect();
                    let left = (row.center().x - width / 2.0).max(ui.cursor().min.x + 6.0);
                    let rect = Rect::from_min_max(egui::pos2(left, row.top()), egui::pos2(row.right(), row.bottom()));
                    let centre = ui.scope_builder(
                        UiBuilder::new().max_rect(rect).layout(egui::Layout::left_to_right(egui::Align::Center)),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            self.run_pill(ui, &mut a);
                            if self.debug.is_some() {
                                self.debug_toolbar(ui, &mut a);
                            }
                        },
                    );
                    let used = centre.response.rect.width();
                    if (used - width).abs() > 0.5 {
                        ui.ctx().data_mut(|d| d.insert_temp(width_id, used));
                        ui.ctx().request_repaint();
                    }
                });
            });
        self.actions.extend(a);
    }

    fn run_pill(&self, ui: &mut Ui, a: &mut Vec<Action>) {
        widgets::toolbar(ui, |ui| {
            let selected = self.configs.get(self.selected_config);
            let (name, kind) = match selected {
                Some(c) => (c.name.clone(), Some(c.kind.label().to_string())),
                None => ("No configuration".to_string(), None),
            };
            let running = selected.is_some_and(|c| self.is_config_running(&c.name));
            // A green dot while it runs, else what it starts.
            let (icon, icon_color) = match selected {
                Some(_) if running => (Some(Icon::CircleFilled), theme::ACTION_RUN),
                Some(c) => (Some(widgets::config_icon(c.kind)), theme::TEXT_WEAK),
                None => (None, theme::TEXT_WEAK),
            };
            let menu = dropdown(ui, icon, &name, kind.as_deref(), icon_color, 170.0)
                .on_hover_text("Choose what Run and Debug start");
            egui::Popup::menu(&menu).width(menu.rect.width().max(220.0)).show(|ui| {
                widgets::menu_items(ui);
                for (i, c) in self.configs.iter().enumerate() {
                    let mut job = egui::text::LayoutJob::default();
                    job.append(
                        &c.name,
                        0.0,
                        egui::TextFormat::simple(egui::FontId::proportional(theme::FS_UI), theme::TEXT),
                    );
                    job.append(
                        c.kind.label(),
                        space::MD,
                        egui::TextFormat::simple(egui::FontId::proportional(theme::FS_SMALL), theme::TEXT_FAINT),
                    );
                    if ui.selectable_label(i == self.selected_config, job).clicked() {
                        a.push(Action::SelectConfig(i));
                        ui.close();
                    }
                }
                if self.configs.is_empty() {
                    ui.label(RichText::new("No projects found").color(theme::TEXT_WEAK));
                }
            });
            widgets::toolbar_divider(ui);
            let has = !self.configs.is_empty();
            let b = size::CONTROL_MD;
            if icons::button_enabled(ui, has, Icon::Run, theme::ACTION_RUN, b, "Run (Ctrl+F5)").clicked() {
                a.push(Action::Run(self.selected_config));
            }
            if icons::button_enabled(ui, has, Icon::Debug, theme::ACTION_DEBUG, b, "Debug (F5)").clicked() {
                a.push(Action::Debug(self.selected_config));
            }
            let any = running || !self.procs.is_empty() || self.debug.is_some();
            if icons::button_enabled(ui, any, Icon::Stop, theme::ACTION_STOP, b, "Stop all (Shift+F5)").clicked() {
                a.push(Action::StopAll);
            }
        });
    }

    fn debug_toolbar(&self, ui: &mut Ui, a: &mut Vec<Action>) {
        let Some(d) = &self.debug else { return };
        let paused = d.stopped.is_some();
        let b = size::CONTROL_MD;
        widgets::toolbar(ui, |ui| {
            if d.starting {
                ui.add_space(space::XS);
                ui.add(egui::Spinner::new().size(icon_size::MD));
                ui.label(RichText::new("starting…").color(theme::TEXT_WEAK));
                ui.add_space(space::XS);
                return;
            }
            if paused {
                if icons::button(ui, Icon::Continue, theme::ACTION_STEP, b, "Continue (F5)").clicked() {
                    a.push(Action::Continue);
                }
            } else if icons::button(ui, Icon::Pause, theme::ACTION_STEP, b, "Pause").clicked() {
                a.push(Action::Pause);
            }
            let steps = [
                (Icon::StepOver, "Step over (F10)", Action::StepOver),
                (Icon::StepInto, "Step into (F11)", Action::StepInto),
                (Icon::StepOut, "Step out (Shift+F11)", Action::StepOut),
            ];
            for (icon, tip, action) in steps {
                if icons::button_enabled(ui, paused, icon, theme::ACTION_STEP, b, tip).clicked() {
                    a.push(action);
                }
            }
            if let Some(s) = &d.stopped {
                ui.add_space(space::XS);
                ui.label(RichText::new(&s.reason).color(theme::WARNING).size(theme::FS_SMALL));
                ui.add_space(space::XS);
            }
        });
    }

    // ----- Activity bar and side bar -------------------------------------------

    fn activity_bar(&mut self, ui: &mut Ui) {
        Panel::left("activity")
            .exact_size(size::ACTIVITY_BAR)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().fill(theme::BG_ACTIVITY).inner_margin(theme::margin(space::SM, space::MD)))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = space::XS;
                let items = [
                    (Activity::Explorer, Icon::Files, "Explorer"),
                    (Activity::Search, Icon::Search, "Search (Ctrl+Shift+F)"),
                    (Activity::Git, Icon::SourceControl, "Git"),
                ];
                let mut chosen = None;
                for (act, icon, tip) in items {
                    let selected = self.activity == act && self.sidebar_open;
                    let color = if selected { theme::TEXT } else { theme::TEXT_WEAK };
                    let r = icons::button(ui, icon, color, size::CONTROL_XL, tip);
                    if selected {
                        let bar = Rect::from_min_size(
                            egui::pos2(r.rect.left() - space::SM, r.rect.top() + space::XS),
                            vec2(2.0, r.rect.height() - space::MD),
                        );
                        widgets::selection_bar(ui, bar);
                    }
                    if r.clicked() {
                        chosen = Some(act);
                    }
                }
                if let Some(c) = chosen {
                    // The active icon again hides the side bar, for a small window.
                    self.sidebar_open = !(self.sidebar_open && self.activity == c);
                    self.activity = c;
                }
            });
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        if !self.sidebar_open {
            return;
        }
        let mut a = Vec::new();
        let width = ui.available_width();
        Panel::left("sidebar")
            .default_size((width * 0.24).clamp(240.0, 320.0))
            .min_size(200.0)
            .max_size((width * 0.5).max(220.0))
            .resizable(true)
            .show_separator_line(false)
            .frame(
                theme::card(theme::BG_PANEL, Margin { left: 0, right: theme::HALF_GAP, top: 0, bottom: theme::GAP })
                    .inner_margin(Margin { left: 10, right: 10, top: 0, bottom: 8 }),
            )
            .show(ui, |ui| {
                // The panel's title row, with its actions on the right.
                let title = match self.activity {
                    Activity::Explorer => "Explorer",
                    Activity::Search => "Search",
                    Activity::Git => "Git",
                };
                ui.allocate_ui_with_layout(
                    vec2(ui.available_width(), size::HEADER),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.add_space(4.0);
                        ui.label(widgets::panel_title(title));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            if matches!(self.activity, Activity::Explorer | Activity::Git)
                                && icons::button(ui, Icon::Refresh, theme::TEXT_WEAK, size::CONTROL_SM, "Reload")
                                    .clicked()
                            {
                                a.push(Action::Reload);
                            }
                            if self.activity == Activity::Explorer
                                && let Some(dir) = self.new_item_folder()
                            {
                                let tips = ("New folder…", "New file…");
                                if icons::button(ui, Icon::NewFolder, theme::TEXT_WEAK, size::CONTROL_SM, tips.0)
                                    .clicked()
                                {
                                    a.push(Action::NewFolder(dir.clone()));
                                }
                                if icons::button(ui, Icon::NewFile, theme::TEXT_WEAK, size::CONTROL_SM, tips.1)
                                    .clicked()
                                {
                                    a.push(Action::NewFile(dir));
                                }
                            }
                        });
                    },
                );
                ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match self.activity {
                    Activity::Explorer => self.explorer_view(ui, &mut a),
                    Activity::Search => self.search_view(ui, &mut a),
                    Activity::Git => self.git_view(ui, &mut a),
                });
            });
        self.actions.extend(a);
    }

    // ----- Run panel (right) ----------------------------------------------------

    /// The icon bar on the right edge: the run panel's views.
    fn run_bar(&mut self, ui: &mut Ui) {
        Panel::right("run-bar")
            .exact_size(size::ACTIVITY_BAR)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().fill(theme::BG_ACTIVITY).inner_margin(theme::margin(space::SM, space::MD)))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = space::XS;
                let items = [
                    (RunView::Run, Icon::RunDebug, "Run (Ctrl+Shift+D)"),
                    (RunView::Debug, Icon::Bug, "Debug"),
                    (RunView::Ports, Icon::Globe, "Ports"),
                    (RunView::Tests, Icon::Beaker, "Test Explorer"),
                ];
                let mut chosen = None;
                for (view, icon, tip) in items {
                    let selected = self.run_view == view && self.run_open;
                    let color = if selected { theme::TEXT } else { theme::TEXT_WEAK };
                    let r = icons::button(ui, icon, color, size::CONTROL_XL, tip);
                    if selected {
                        let bar = Rect::from_min_size(
                            egui::pos2(r.rect.right() + space::SM - 2.0, r.rect.top() + space::XS),
                            vec2(2.0, r.rect.height() - space::MD),
                        );
                        widgets::selection_bar(ui, bar);
                    }
                    if view == RunView::Debug && self.debug.is_some() {
                        ui.painter().circle_filled(r.rect.right_bottom() - vec2(7.0, 7.0), 3.5, theme::ACCENT);
                    }
                    if view == RunView::Ports && !self.ports.is_empty() {
                        count_badge(ui, r.rect.right_bottom() - vec2(8.0, 8.0), self.ports.len(), theme::ACCENT);
                    }
                    let failed = self.tests.counts().1;
                    if view == RunView::Tests && failed > 0 {
                        count_badge(ui, r.rect.right_bottom() - vec2(8.0, 8.0), failed, theme::DANGER);
                    }
                    if r.clicked() {
                        chosen = Some(view);
                    }
                }
                if let Some(v) = chosen {
                    // The active icon again hides the panel.
                    self.run_open = !(self.run_open && self.run_view == v);
                    self.run_view = v;
                }
            });
    }

    fn run_panel(&mut self, ui: &mut Ui) {
        if !self.run_open {
            return;
        }
        let mut a = Vec::new();
        let width = ui.available_width();
        Panel::right("run-panel")
            .default_size((width * 0.22).clamp(290.0, 340.0))
            .min_size(240.0)
            .max_size((width * 0.45).max(260.0))
            .resizable(true)
            .show_separator_line(false)
            .frame(
                theme::card(theme::BG_PANEL, Margin { left: theme::HALF_GAP, right: 0, top: 0, bottom: theme::GAP })
                    .inner_margin(Margin { left: 0, right: 0, top: 0, bottom: 8 }),
            )
            .show(ui, |ui| {
                let title = match self.run_view {
                    RunView::Run => "Run",
                    RunView::Debug => "Debug",
                    RunView::Ports => "Ports",
                    RunView::Tests => "Test Explorer",
                };
                ui.allocate_ui_with_layout(
                    vec2(ui.available_width(), size::HEADER),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.add_space(16.0);
                        ui.label(widgets::panel_title(title));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.add_space(8.0);
                            ui.spacing_mut().item_spacing.x = 2.0;
                            match self.run_view {
                                RunView::Run => {
                                    if icons::button(
                                        ui,
                                        Icon::Settings,
                                        theme::TEXT_WEAK,
                                        size::CONTROL_SM,
                                        "Edit .hutaca/launch.toml",
                                    )
                                    .clicked()
                                    {
                                        a.push(Action::EditLaunchFile);
                                    }
                                    if icons::button(
                                        ui,
                                        Icon::Refresh,
                                        theme::TEXT_WEAK,
                                        size::CONTROL_SM,
                                        "Rescan workspace",
                                    )
                                    .clicked()
                                    {
                                        a.push(Action::Reload);
                                    }
                                }
                                RunView::Debug => {
                                    if self.debug.is_some()
                                        && icons::button(
                                            ui,
                                            Icon::Stop,
                                            theme::DANGER,
                                            size::CONTROL_SM,
                                            "Stop debugging (Shift+F5)",
                                        )
                                        .clicked()
                                    {
                                        a.push(Action::StopAll);
                                    }
                                }
                                RunView::Ports => {}
                                RunView::Tests => {
                                    if icons::button(
                                        ui,
                                        Icon::Refresh,
                                        theme::TEXT_WEAK,
                                        size::CONTROL_SM,
                                        "Look for tests again",
                                    )
                                    .clicked()
                                    {
                                        a.push(Action::Reload);
                                    }
                                }
                            }
                        });
                    },
                );
                ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match self.run_view {
                    RunView::Run => self.run_list(ui, &mut a),
                    RunView::Debug => self.debug_view(ui, &mut a),
                    RunView::Ports => self.ports_view(ui, &mut a),
                    RunView::Tests => self.tests_view(ui, &mut a),
                });
            });
        self.actions.extend(a);
    }

    /// A caption of the run panel, with an open-section chevron.
    fn panel_section(ui: &mut Ui, text: &str) {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            ui.spacing_mut().item_spacing.x = 3.0;
            icons::inline(ui, Icon::ChevronDown, theme::TEXT_WEAK, 13.0);
            ui.label(RichText::new(text.to_uppercase()).size(theme::FS_CAPS).color(theme::TEXT).family(theme::bold()));
        });
        ui.add_space(4.0);
    }

    /// Indented content in the run panel.
    fn padded(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
        Frame::new().inner_margin(Margin { left: 16, right: 12, top: 0, bottom: 0 }).show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        });
    }

    fn run_list(&self, ui: &mut Ui, a: &mut Vec<Action>) {
        ui.spacing_mut().item_spacing.y = 0.0;
        if let Some(e) = &self.config_error {
            Self::padded(ui, |ui| {
                ui.label(RichText::new(e).color(theme::DANGER).size(theme::FS_SMALL));
            });
        }
        if self.root.is_none() {
            Self::padded(ui, |ui| {
                hint(ui, "Open a folder to find its projects.");
                ui.add_space(6.0);
                if ui.button("Open folder…").clicked() {
                    a.push(Action::OpenFolderDialog);
                }
            });
            return;
        }
        Self::panel_section(
            ui,
            match self.config_source {
                ConfigSource::Detected => "Detected in workspace",
                ConfigSource::LaunchFile => "From .hutaca/launch.toml",
            },
        );
        if self.configs.is_empty() {
            Self::padded(ui, |ui| hint(ui, "No .csproj or package.json found."));
            return;
        }
        for (i, c) in self.configs.iter().enumerate() {
            self.config_row(ui, i, c, a);
        }
        if let Some(c) = self.configs.get(self.selected_config) {
            ui.add_space(12.0);
            self.config_details(ui, c, a);
        }
    }

    /// Whether a configuration (or one of a compound's members) is being debugged, runs, or neither.
    fn config_status(&self, i: usize) -> (&'static str, Color32) {
        let c = &self.configs[i];
        let debugging = self.debug.as_ref().is_some_and(|d| d.name == c.name || c.members.contains(&d.name));
        if debugging {
            ("Debugging", theme::ACCENT)
        } else if self.is_config_or_members_running(i) {
            ("Running", theme::SUCCESS)
        } else {
            ("Stopped", theme::TEXT_FAINT)
        }
    }

    fn config_row(&self, ui: &mut Ui, i: usize, c: &hutaca_core::RunConfig, a: &mut Vec<Action>) {
        let selected = i == self.selected_config;
        let (status, status_color) = self.config_status(i);
        let running = status != "Stopped";
        let resp = ui
            .scope_builder(UiBuilder::new().id_salt(("config", i)).sense(Sense::click()), |ui| {
                let hovered = ui.response().hovered();
                let fill = if selected {
                    theme::BG_SELECTED
                } else if hovered {
                    theme::BG_HOVER
                } else {
                    Color32::TRANSPARENT
                };
                let frame = Frame::new()
                    .fill(fill)
                    .inner_margin(Margin { left: 12, right: 8, top: 7, bottom: 7 })
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;
                            let (text, color) = kind_badge(c);
                            config_badge(ui, &text, color);
                            let text_width = (ui.available_width() - 64.0).max(60.0);
                            ui.vertical(|ui| {
                                ui.set_max_width(text_width);
                                ui.spacing_mut().item_spacing.y = 1.0;
                                ui.add(
                                    Label::new(RichText::new(&c.name).color(theme::TEXT_BRIGHT))
                                        .truncate()
                                        .selectable(false),
                                );
                                let mut job = egui::text::LayoutJob::default();
                                let small = |color| egui::TextFormat {
                                    font_id: egui::FontId::proportional(theme::FS_CAPS),
                                    color,
                                    ..Default::default()
                                };
                                job.append("● ", 0.0, small(status_color));
                                job.append(&format!("{status} · {}", config_sub(c)), 0.0, small(theme::TEXT_WEAK));
                                job.wrap.max_rows = 1;
                                job.wrap.break_anywhere = true;
                                ui.add(Label::new(job).truncate().selectable(false));
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 0.0;
                                if running {
                                    if icons::button(ui, Icon::Stop, theme::DANGER, 28.0, &format!("Stop {}", c.name))
                                        .clicked()
                                    {
                                        a.push(Action::StopConfig(i));
                                    }
                                    if status == "Running"
                                        && icons::button(
                                            ui,
                                            Icon::Refresh,
                                            theme::INFO,
                                            28.0,
                                            &format!("Restart {}", c.name),
                                        )
                                        .clicked()
                                    {
                                        a.push(Action::Restart(i));
                                    }
                                } else {
                                    if icons::button(
                                        ui,
                                        Icon::Bug,
                                        theme::TEXT_WEAK,
                                        28.0,
                                        &format!("Debug {}", c.name),
                                    )
                                    .clicked()
                                    {
                                        a.push(Action::Debug(i));
                                    }
                                    if icons::button(ui, Icon::Run, theme::SUCCESS, 28.0, &format!("Run {}", c.name))
                                        .clicked()
                                    {
                                        a.push(Action::Run(i));
                                    }
                                }
                            });
                        });
                    });
                if selected {
                    let r = frame.response.rect;
                    ui.painter().rect_filled(
                        egui::Rect::from_min_size(r.left_top(), vec2(2.0, r.height())),
                        0.0,
                        theme::ACCENT,
                    );
                }
            })
            .response;
        hand(&resp);
        if resp.clicked() {
            a.push(Action::SelectConfig(i));
        }
        if resp.double_clicked() {
            a.push(Action::Run(i));
        }
    }

    /// The selected configuration: what Run starts, where, and what Debug needs.
    fn config_details(&self, ui: &mut Ui, c: &hutaca_core::RunConfig, a: &mut Vec<Action>) {
        let i = self.selected_config;
        Frame::new().outer_margin(Margin { left: 12, right: 12, top: 0, bottom: 16 }).show(ui, |ui| {
            Frame::new()
                .fill(theme::BG_CARD)
                .stroke(Stroke::new(1.0, theme::BORDER))
                .corner_radius(radius::BASE)
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 10.0;
                    ui.horizontal(|ui| {
                        ui.add(Label::new(theme::strong(&c.name, 13.0).color(theme::TEXT_BRIGHT)).selectable(false));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(RichText::new(c.kind.label()).size(theme::FS_CAPS).color(theme::TEXT_WEAK));
                        });
                    });
                    let field = |ui: &mut Ui, label: &str, add: &mut dyn FnMut(&mut Ui)| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.label(RichText::new(label).size(theme::FS_CAPS).color(theme::TEXT_WEAK));
                            add(ui);
                        });
                    };
                    let command = if c.kind == ConfigKind::Compound {
                        c.members
                            .iter()
                            .filter_map(|m| self.configs.iter().find(|x| &x.name == m))
                            .map(|m| m.command.clone())
                            .collect::<Vec<_>>()
                            .join("\n")
                    } else {
                        c.command.clone()
                    };
                    field(ui, "Command", &mut |ui| {
                        ui.add(Label::new(mono(&command, theme::CODE_YELLOW).size(11.5)).wrap());
                    });
                    let folder = if c.kind == ConfigKind::Compound {
                        format!(". ({} processes)", c.members.len())
                    } else if c.cwd.is_empty() {
                        ".".to_string()
                    } else {
                        c.cwd.clone()
                    };
                    field(ui, "Folder", &mut |ui| {
                        ui.add(Label::new(mono(&folder, theme::TEXT).size(11.5)).wrap());
                    });
                    if let Some(url) = c.debug.as_ref().and_then(|d| d.url.as_ref()) {
                        field(ui, "Opens", &mut |ui| {
                            let link = ui
                                .add(
                                    Label::new(RichText::new(url).size(theme::FS_SMALL).color(theme::INFO))
                                        .sense(Sense::click()),
                                )
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .on_hover_text("Open in the browser");
                            if link.clicked() {
                                a.push(Action::OpenUrl(url.clone()));
                            }
                        });
                    }
                    let adapters: Vec<DebugAdapterKind> = if c.kind == ConfigKind::Compound {
                        c.members
                            .iter()
                            .filter_map(|m| self.configs.iter().find(|x| &x.name == m))
                            .filter_map(|m| m.debug.as_ref().map(|d| d.adapter))
                            .collect()
                    } else {
                        c.debug.iter().map(|d| d.adapter).collect()
                    };
                    if !adapters.is_empty() {
                        field(ui, "Debugger", &mut |ui| {
                            let mut seen = Vec::new();
                            for kind in &adapters {
                                if seen.contains(kind) {
                                    continue;
                                }
                                seen.push(*kind);
                                let (name, found) = match kind {
                                    DebugAdapterKind::Netcoredbg => ("netcoredbg (.NET)", self.netcoredbg.is_some()),
                                    DebugAdapterKind::JsDebug => ("js-debug (Chrome / Edge)", self.js_debug.is_some()),
                                };
                                let (mark, color, note) = if found {
                                    ("✓", theme::SUCCESS, "")
                                } else {
                                    ("!", theme::WARNING, ": not installed, run scripts/install-debuggers")
                                };
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    ui.label(RichText::new(mark).color(color).size(theme::FS_SMALL));
                                    ui.label(RichText::new(format!("{name}{note}")).size(theme::FS_SMALL));
                                });
                            }
                        });
                    }
                    ui.columns(2, |cols| {
                        let run = egui::Button::new(RichText::new("▶ Run  Ctrl+F5").color(Color32::WHITE))
                            .wrap_mode(egui::TextWrapMode::Truncate)
                            .fill(theme::ACCENT)
                            .stroke(Stroke::NONE)
                            .min_size(vec2(cols[0].available_width(), 28.0));
                        if cols[0].add(run).clicked() {
                            a.push(Action::Run(i));
                        }
                        let debug = egui::Button::new(RichText::new("Debug  F5").color(theme::TEXT_BRIGHT))
                            .wrap_mode(egui::TextWrapMode::Truncate)
                            .fill(theme::BG_ACTIVE)
                            .stroke(Stroke::new(1.0, theme::BORDER_STRONG))
                            .min_size(vec2(cols[1].available_width(), 28.0));
                        if cols[1].add(debug).clicked() {
                            a.push(Action::Debug(i));
                        }
                    });
                });
        });
    }

    /// The addresses running apps listen on.
    fn ports_view(&self, ui: &mut Ui, a: &mut Vec<Action>) {
        ui.spacing_mut().item_spacing.y = 0.0;
        Self::panel_section(ui, "Forwarded addresses");
        if self.ports.is_empty() {
            Self::padded(ui, |ui| {
                ui.add(
                    Label::new(
                        RichText::new("No app is listening yet. Run one: the addresses it prints show up here.")
                            .size(theme::FS_SMALL)
                            .color(theme::TEXT_WEAK),
                    )
                    .wrap(),
                );
            });
        }
        for p in &self.ports {
            let (rect, row) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::hover());
            if row.hovered() {
                ui.painter().rect_filled(rect.shrink2(vec2(6.0, 1.0)), radius::BASE, theme::BG_HOVER);
            }
            let dot = if p.open { theme::SUCCESS } else { theme::TEXT_WEAK };
            ui.painter().circle_filled(egui::pos2(rect.left() + 22.0, rect.top() + 15.0), 4.0, dot);
            let text_left = rect.left() + 36.0;
            let buttons = Rect::from_min_max(egui::pos2(rect.right() - 70.0, rect.top()), rect.right_bottom());
            let mut ui_row = ui.new_child(
                UiBuilder::new()
                    .max_rect(Rect::from_min_max(
                        egui::pos2(text_left, rect.top() + 5.0),
                        egui::pos2(buttons.left(), rect.bottom()),
                    ))
                    .layout(Layout::top_down(Align::Min)),
            );
            ui_row.spacing_mut().item_spacing.y = 2.0;
            let link = ui_row
                .add(
                    Label::new(mono(&p.url, theme::INFO).size(12.0))
                        .sense(Sense::click())
                        .wrap_mode(egui::TextWrapMode::Truncate),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text("Open in the browser");
            if link.clicked() {
                a.push(Action::OpenUrl(p.url.clone()));
            }
            let state = if p.open { "" } else { " · starting" };
            ui_row.add(
                Label::new(
                    RichText::new(format!("{} · port {}{state}", p.config, p.port))
                        .size(theme::FS_SMALL)
                        .color(theme::TEXT_WEAK),
                )
                .wrap_mode(egui::TextWrapMode::Truncate),
            );
            let mut ui_buttons = ui.new_child(
                UiBuilder::new()
                    .max_rect(buttons.shrink2(vec2(10.0, 0.0)))
                    .layout(Layout::right_to_left(Align::Center)),
            );
            ui_buttons.spacing_mut().item_spacing.x = 2.0;
            if icons::button(&mut ui_buttons, Icon::Copy, theme::TEXT_WEAK, size::CONTROL_SM, "Copy address").clicked()
            {
                ui.ctx().copy_text(p.url.clone());
            }
            if icons::button(
                &mut ui_buttons,
                Icon::LinkExternal,
                theme::TEXT_WEAK,
                size::CONTROL_SM,
                "Open in the browser",
            )
            .clicked()
            {
                a.push(Action::OpenUrl(p.url.clone()));
            }
        }
        ui.add_space(10.0);
        Self::padded(ui, |ui| {
            let mut on = self.settings.run.open_browser;
            let tip = "Saved as run.open_browser in .hutaca/settings.toml";
            let check = ui.checkbox(
                &mut on,
                RichText::new("Open the browser when a web app is ready").size(theme::FS_SMALL).color(theme::TEXT),
            );
            if check.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip).clicked() {
                a.push(Action::ToggleOpenBrowser);
            }
        });
    }

    /// The tests of the workspace's test projects, as a tree that folds, with their last results.
    fn tests_view(&mut self, ui: &mut Ui, a: &mut Vec<Action>) {
        use crate::app::TestScope;
        ui.spacing_mut().item_spacing.y = 0.0;
        let running = self.tests.run.is_some();
        let has_tests = self.tests.projects.iter().any(|p| p.count() > 0);
        let (passed, failed, skipped) = self.tests.counts();
        Self::padded(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.add_space(2.0);
            ui.columns(2, |cols| {
                let w = cols[0].available_width();
                if running {
                    let stop = egui::Button::new(RichText::new("■  Stop").color(Color32::WHITE))
                        .fill(theme::DANGER.gamma_multiply(0.8))
                        .stroke(Stroke::NONE)
                        .min_size(vec2(w, 26.0));
                    if cols[0].add(stop).on_hover_text("Stop the test run").clicked() {
                        a.push(Action::StopTests);
                    }
                } else if cols[0].add_enabled(has_tests, primary_button("▶  Run all").min_size(vec2(w, 26.0))).clicked()
                {
                    a.push(Action::RunTests(TestScope::All));
                }
                let w = cols[1].available_width();
                if cols[1]
                    .add_enabled(failed > 0 && !running, egui::Button::new("Run failed").min_size(vec2(w, 26.0)))
                    .clicked()
                {
                    a.push(Action::RunTests(TestScope::Failed));
                }
            });
            ui.add(
                TextEdit::singleline(&mut self.tests.filter)
                    .hint_text("Filter: name, @failed, @dotnet, @vitest")
                    .desired_width(ui.available_width()),
            );
            let total: usize = self.tests.projects.iter().map(|p| p.count()).sum();
            let plural = |n: usize, one: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") };
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                let small = |t: String, c: Color32| RichText::new(t).size(theme::FS_SMALL).color(c);
                if !self.tests.loaded {
                    ui.label(small("Looking for tests…".into(), theme::TEXT_WEAK));
                } else if passed + failed + skipped > 0 {
                    ui.label(small(format!("✓ {passed}"), theme::SUCCESS)).on_hover_text("Passed");
                    let failed_color = if failed > 0 { theme::DANGER } else { theme::TEXT_WEAK };
                    ui.label(small(format!("✗ {failed}"), failed_color)).on_hover_text("Failed");
                    ui.label(small(format!("○ {skipped}"), theme::TEXT_WEAK)).on_hover_text("Skipped");
                    let time = self
                        .tests
                        .last_duration
                        .filter(|_| !running)
                        .map(|d| format!(", {}", duration_text(d.as_secs_f64() * 1000.0)));
                    ui.label(small(
                        format!("· {}{}", plural(total, "test"), time.unwrap_or_default()),
                        theme::TEXT_WEAK,
                    ));
                } else {
                    let projects = self.tests.projects.len();
                    ui.label(small(
                        format!("{} in {}", plural(total, "test"), plural(projects, "project")),
                        theme::TEXT_WEAK,
                    ));
                }
                if let Some(run) = &self.tests.run {
                    let verb = if run.debug { "Debugging" } else { "Running" };
                    let name = run.label.trim_start_matches("Tests: ");
                    ui.label(small(format!("{verb} {name}…"), theme::WARNING));
                }
            });
            if let Some(e) = &self.tests.error {
                ui.add(Label::new(RichText::new(e).size(theme::FS_SMALL).color(theme::DANGER)).wrap());
            }
        });
        ui.add_space(6.0);
        if self.tests.loaded && self.tests.projects.is_empty() {
            Self::padded(ui, |ui| {
                ui.add(
                    Label::new(
                        RichText::new(
                            "No test projects found. Hutaca looks for a .csproj that references \\
                             Microsoft.NET.Test.Sdk, and a package.json that depends on vitest, jest, or karma \\
                             with jasmine-core.",
                        )
                        .size(theme::FS_SMALL)
                        .color(theme::TEXT_WEAK),
                    )
                    .wrap(),
                );
            });
            return;
        }
        let rows = test_rows(self);
        let selected = self.tests.selected.clone();
        let time = ui.input(|i| i.time);
        for row in &rows {
            let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
            let is_selected = match (&row.target, &selected) {
                (RowTarget::Test { path, id, .. }, Some((sp, sid))) => path == sp && id == sid,
                _ => false,
            };
            hand(&resp);
            let hovered = resp.hovered() || ui.rect_contains_pointer(rect);
            if is_selected {
                ui.painter().rect_filled(rect, 0.0, theme::BG_SELECTED);
            } else if hovered {
                ui.painter().rect_filled(rect, 0.0, theme::BG_HOVER);
            }
            let x = rect.left() + 10.0 + row.depth as f32 * 14.0;
            let mut text_left = x + 18.0;
            if let RowTarget::Fold(_) = &row.target {
                let icon = if row.folded { Icon::ChevronRight } else { Icon::ChevronDown };
                let r = Rect::from_center_size(egui::pos2(x + 6.0, rect.center().y), vec2(13.0, 13.0));
                icons::paint(ui.painter(), icon, r, theme::TEXT_WEAK);
                text_left += 14.0;
                paint_status(ui.painter(), egui::pos2(x + 23.0, rect.center().y), row.status, time);
            } else {
                paint_status(ui.painter(), egui::pos2(x + 7.0, rect.center().y), row.status, time);
            }
            // On hover, a Run button in place of the meta text.
            let run_rect = Rect::from_center_size(egui::pos2(rect.right() - 22.0, rect.center().y), vec2(22.0, 22.0));
            let mut meta_right = rect.right() - 12.0;
            let mut run_clicked = false;
            let mut debug_clicked = false;
            if !running {
                // Always there, so a click lands on it even before the row shows it.
                let run = ui.interact(run_rect, ui.scope_id().with(("run-test", &row.scope)), Sense::click());
                let debug_rect = run_rect.translate(vec2(-22.0, 0.0));
                let can_debug = self.debug.is_none() && !row.karma;
                let debug = ui.interact(
                    debug_rect,
                    ui.scope_id().with(("debug-test", &row.scope)),
                    if can_debug { Sense::click() } else { Sense::hover() },
                );
                if hovered || run.hovered() || debug.hovered() {
                    let color = if run.hovered() { theme::SUCCESS } else { theme::SUCCESS.gamma_multiply(0.8) };
                    icons::paint(ui.painter(), Icon::Run, run_rect.shrink(4.0), color);
                    meta_right = run_rect.left() - 4.0;
                    if can_debug {
                        let color = if debug.hovered() { theme::ACTION_DEBUG } else { theme::TEXT_WEAK };
                        icons::paint(ui.painter(), Icon::Debug, debug_rect.shrink(4.0), color);
                        meta_right = debug_rect.left() - 4.0;
                    }
                }
                run_clicked = run.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Run").clicked();
                if can_debug {
                    debug_clicked =
                        debug.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Debug").clicked();
                }
            }
            let meta_galley = ui.painter().layout_no_wrap(
                row.meta.clone(),
                egui::FontId::proportional(theme::FS_SMALL),
                theme::TEXT_WEAK,
            );
            let meta_x = meta_right - meta_galley.size().x;
            ui.painter().galley(
                egui::pos2(meta_x, rect.center().y - meta_galley.size().y / 2.0),
                meta_galley,
                theme::TEXT_WEAK,
            );
            let color = match row.style {
                RowStyle::Project => theme::TEXT_BRIGHT,
                _ if row.skip => theme::TEXT_WEAK,
                _ => theme::TEXT,
            };
            let font = match row.style {
                RowStyle::Project => egui::FontId::new(theme::FS_UI, theme::bold()),
                _ => egui::FontId::proportional(theme::FS_UI),
            };
            let max = (meta_x - 8.0 - text_left).max(10.0);
            let mut job = egui::text::LayoutJob::simple_singleline(row.label.clone(), font, color);
            job.wrap = egui::text::TextWrapping::truncate_at_width(max);
            let galley = ui.painter().layout_job(job);
            let tip = galley.elided;
            ui.painter().galley(egui::pos2(text_left, rect.center().y - galley.size().y / 2.0), galley, color);
            let resp = if tip { resp.on_hover_text(&row.label) } else { resp };
            if run_clicked {
                if let RowTarget::Test { path, id, .. } = &row.target {
                    a.push(Action::SelectTest { path: path.clone(), id: id.clone(), line: None });
                }
                a.push(Action::RunTests(row.scope.clone()));
            } else if debug_clicked {
                if let RowTarget::Test { path, id, .. } = &row.target {
                    a.push(Action::SelectTest { path: path.clone(), id: id.clone(), line: None });
                }
                a.push(Action::DebugTests(row.scope.clone()));
            } else if resp.clicked() {
                match &row.target {
                    RowTarget::Fold(key) => a.push(Action::ToggleTestRow(key.clone())),
                    RowTarget::Test { path, id, line } => {
                        a.push(Action::SelectTest { path: path.clone(), id: id.clone(), line: Some(*line) })
                    }
                }
            }
        }
        if rows.is_empty() && self.tests.loaded {
            Self::padded(ui, |ui| {
                ui.label(RichText::new("No test matches the filter.").size(theme::FS_SMALL).color(theme::TEXT_WEAK));
            });
        }
        if rows.iter().any(|r| r.status == RowStatus::Running) {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
        }
        // The card goes with its row: a test the filter hides isn't shown.
        if let Some((path, id)) = &selected
            && let Some(row) = rows
                .iter()
                .find(|r| matches!(&r.target, RowTarget::Test { path: p, id: i, .. } if p == path && i == id))
        {
            self.test_details(ui, path, id, row.status, a);
        }
    }

    /// The status of each test written in `path`, by line, for the editor's gutter.
    pub(crate) fn test_marks(&self, path: &Path) -> std::collections::BTreeMap<usize, RowStatus> {
        use hutaca_core::testrun::Outcome;
        let mut out = std::collections::BTreeMap::new();
        let Some(file) = self.tests.projects.iter().flat_map(|p| &p.files).find(|f| f.path == path) else { return out };
        for t in file.items.iter().flat_map(|i| i.tests()) {
            let status = if self.tests.is_pending(path, &t.id) {
                RowStatus::Running
            } else {
                match self.tests.outcome(path, &t.id) {
                    Some(Outcome::Passed) => RowStatus::Passed,
                    Some(Outcome::Failed) => RowStatus::Failed,
                    Some(Outcome::Skipped) => RowStatus::Skipped,
                    None => RowStatus::NotRun,
                }
            };
            out.insert(t.line, status);
        }
        out
    }

    /// The card under the tree for the chosen test: its last result, why it failed and where.
    fn test_details(&self, ui: &mut Ui, path: &Path, id: &str, status: RowStatus, a: &mut Vec<Action>) {
        use crate::app::TestScope;
        let found = self.tests.projects.iter().find_map(|p| {
            let f = p.files.iter().find(|f| f.path == path)?;
            let t = f.items.iter().flat_map(|i| i.tests()).find(|t| t.id == id)?;
            Some((p, t.clone()))
        });
        let Some((project, test)) = found else { return };
        let result = self.tests.results.get(&(path.to_path_buf(), id.to_string()));
        let root = self.root.clone().unwrap_or_default();
        ui.add_space(12.0);
        Frame::new().outer_margin(Margin { left: 12, right: 12, top: 0, bottom: 16 }).show(ui, |ui| {
            Frame::new()
                .fill(theme::BG_CARD)
                .stroke(Stroke::new(1.0, theme::BORDER))
                .corner_radius(radius::BASE)
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 8.0;
                    let link = |ui: &mut Ui, text: String, file: &Path, line: usize, a: &mut Vec<Action>| {
                        let r = ui
                            .add(
                                Label::new(RichText::new(text).size(theme::FS_SMALL).color(theme::INFO))
                                    .sense(Sense::click()),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        if r.clicked() {
                            a.push(Action::OpenFile(file.to_path_buf(), Some((line, 0))));
                        }
                    };
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.add(Label::new(theme::strong(&test.name, 13.0).color(theme::TEXT_BRIGHT)).wrap());
                        let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        let place = format!("{file}:{} · {}", test.line + 1, project.project.runner.label());
                        link(ui, place, path, test.line, a);
                    });
                    let time = result.and_then(|r| r.duration_ms).map(duration_text);
                    let (status_text, color) = match status {
                        RowStatus::Running => ("Running…".to_string(), theme::WARNING),
                        RowStatus::Passed => (
                            format!("✓ Passed{}", time.map(|t| format!(" in {t}")).unwrap_or_default()),
                            theme::SUCCESS,
                        ),
                        RowStatus::Failed => (
                            format!("✗ Failed{}", time.map(|t| format!(" after {t}")).unwrap_or_default()),
                            theme::DANGER,
                        ),
                        RowStatus::Skipped => ("○ Skipped".to_string(), theme::TEXT_WEAK),
                        RowStatus::NotRun if test.skip => ("○ Skipped (not run yet)".to_string(), theme::TEXT_WEAK),
                        RowStatus::NotRun => ("Not run yet".to_string(), theme::TEXT_WEAK),
                    };
                    ui.label(RichText::new(status_text).size(theme::FS_SMALL).color(color));
                    let runs = result.map(|r| r.runs.as_slice()).unwrap_or_default();
                    // A theory or `each`: one line per row of data.
                    if runs.len() > 1 {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            for r in runs {
                                let (mark, c) = match r.outcome {
                                    hutaca_core::testrun::Outcome::Passed => ("✓", theme::SUCCESS),
                                    hutaca_core::testrun::Outcome::Failed => ("✗", theme::DANGER),
                                    hutaca_core::testrun::Outcome::Skipped => ("○", theme::TEXT_WEAK),
                                };
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    ui.label(RichText::new(mark).color(c).size(theme::FS_SMALL));
                                    ui.add(Label::new(mono(&r.name, theme::TEXT).size(11.0)).truncate());
                                });
                            }
                        });
                    }
                    for r in runs.iter().filter(|r| r.message.is_some()) {
                        let failed = r.outcome == hutaca_core::testrun::Outcome::Failed;
                        let message = r.message.clone().unwrap_or_default();
                        let (fill, stroke, text) = if failed {
                            (
                                Color32::from_rgb(0x2d, 0x1b, 0x1b),
                                Color32::from_rgb(0x5c, 0x2b, 0x2b),
                                Color32::from_rgb(0xf2, 0xb8, 0xb0),
                            )
                        } else {
                            (theme::BG_APP, theme::BORDER, theme::TEXT_WEAK)
                        };
                        if runs.len() > 1 {
                            ui.add(Label::new(mono(&r.name, theme::TEXT_WEAK).size(11.0)).truncate());
                        }
                        Frame::new()
                            .fill(fill)
                            .stroke(Stroke::new(1.0, stroke))
                            .corner_radius(radius::BASE)
                            .inner_margin(8)
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.add(Label::new(mono(&message, text).size(11.5)).wrap());
                            });
                        if let Some((file, line)) = &r.location {
                            let shown = hutaca_core::workspace::display_path(&root, file);
                            link(ui, format!("{shown}:{}", line + 1), file, *line, a);
                        }
                    }
                    let running = self.tests.run.is_some();
                    let label = if result.is_some() { "Run again" } else { "Run" };
                    let scope = TestScope::Node { path: path.to_path_buf(), id: id.to_string() };
                    ui.columns(2, |cols| {
                        let w = cols[0].available_width();
                        if cols[0].add_enabled(!running, primary_button(label).min_size(vec2(w, 28.0))).clicked() {
                            a.push(Action::RunTests(scope.clone()));
                        }
                        let w = cols[1].available_width();
                        let debug = egui::Button::new("Debug").min_size(vec2(w, 28.0));
                        let karma = project.project.runner == hutaca_core::testing::Runner::Karma;
                        let can_debug = !running && self.debug.is_none() && !karma;
                        let resp = cols[1].add_enabled(can_debug, debug);
                        let resp = if karma {
                            resp.on_disabled_hover_text("Karma tests run in a browser: debugging isn't supported")
                        } else {
                            resp.on_hover_text("Run under the debugger: stops at breakpoints")
                        };
                        if resp.clicked() {
                            a.push(Action::DebugTests(scope));
                        }
                    });
                });
        });
    }

    fn debug_view(&self, ui: &mut Ui, a: &mut Vec<Action>) {
        ui.spacing_mut().item_spacing.y = 2.0;
        match &self.debug {
            Some(d) if d.stopped.is_some() => {
                Self::panel_section(ui, "Variables");
                Self::padded(ui, |ui| vars_tree(ui, &d.scopes, &mut Vec::new(), a));
                ui.add_space(8.0);
                Self::panel_section(ui, "Call stack");
                Self::padded(ui, |ui| {
                    for (i, f) in d.frames.iter().enumerate() {
                        let file = f
                            .path
                            .as_ref()
                            .and_then(|p| p.file_name())
                            .map(|n| format!("{}:{}", n.to_string_lossy(), f.line + 1))
                            .unwrap_or_default();
                        let color = if f.path.is_some() { theme::TEXT } else { theme::TEXT_FAINT };
                        let r = row(ui, ("frame", i), i == d.selected_frame, |ui| {
                            if i == d.selected_frame {
                                icons::inline(ui, Icon::StackFrameActive, theme::WARNING, 12.0);
                            } else {
                                ui.add_space(12.0);
                            }
                            ui.add(Label::new(mono(&f.name, color)).truncate().selectable(false));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.add(
                                    Label::new(RichText::new(file).size(theme::FS_SMALL).color(theme::TEXT_FAINT))
                                        .selectable(false),
                                );
                            });
                        });
                        if r.clicked() {
                            a.push(Action::SelectFrame(i));
                        }
                    }
                });
            }
            Some(d) => {
                Self::padded(ui, |ui| {
                    ui.add_space(8.0);
                    let what = if d.starting { "Starting" } else { "Running" };
                    hint(ui, &format!("{what} {} under the debugger. Execution stops at breakpoints.", d.name));
                });
            }
            None => {
                Self::padded(ui, |ui| {
                    ui.add_space(12.0);
                    ui.add(
                        Label::new(
                            RichText::new(
                                "No debug session. .NET uses netcoredbg, Angular / React / Vue use js-debug: \
                                 no launch.json needed.",
                            )
                            .color(theme::TEXT_WEAK),
                        )
                        .wrap(),
                    );
                    ui.add_space(10.0);
                    if let Some(c) = self.configs.get(self.selected_config) {
                        let b =
                            egui::Button::new(RichText::new(format!("Debug {}   F5", c.name)).color(Color32::WHITE))
                                .fill(theme::ACCENT)
                                .stroke(Stroke::NONE)
                                .min_size(vec2(ui.available_width(), 28.0));
                        if ui.add(b).clicked() {
                            a.push(Action::Debug(self.selected_config));
                        }
                        ui.add_space(6.0);
                    }
                    let attach = egui::Button::new("Attach to Process…").min_size(vec2(ui.available_width(), 28.0));
                    if ui
                        .add(attach)
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text("Debug a .NET or Node program that is already running")
                        .clicked()
                    {
                        a.push(Action::PickProcess);
                    }
                    ui.add_space(8.0);
                });
            }
        }

        ui.add_space(8.0);
        Self::panel_section(ui, "Breakpoints");
        Self::padded(ui, |ui| {
            if self.breakpoints.is_empty() {
                hint(ui, "Click left of a line number, or press F9.");
            }
            for (path, lines) in &self.breakpoints {
                for &line in lines {
                    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    let mut remove = false;
                    let r = row(ui, ("bp", path, line), false, |ui| {
                        dot(ui, theme::DANGER);
                        ui.add(Label::new(RichText::new(&name).color(theme::TEXT)).selectable(false));
                        ui.add(
                            Label::new(
                                RichText::new(format!("{}", line + 1)).color(theme::TEXT_FAINT).size(theme::FS_SMALL),
                            )
                            .selectable(false),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if icons::button(ui, Icon::Close, theme::TEXT_FAINT, size::CONTROL_XS, "Remove").clicked() {
                                remove = true;
                            }
                        });
                    });
                    if remove {
                        a.push(Action::RemoveBreakpoint(path.clone(), line));
                    } else if r.on_hover_text(rel(self, path)).clicked() {
                        a.push(Action::OpenFile(path.clone(), Some((line, 0))));
                    }
                }
            }
        });

        ui.add_space(8.0);
        Self::panel_section(ui, "Tools");
        Self::padded(ui, |ui| {
            let tool = |ui: &mut Ui, name: &str, what: &str, ok: bool, tip: String| {
                row(ui, ("tool", name), false, |ui| {
                    dot(ui, if ok { theme::SUCCESS } else { theme::WARNING });
                    ui.add(
                        Label::new(RichText::new(name).color(if ok { theme::TEXT } else { theme::TEXT_WEAK }))
                            .selectable(false),
                    );
                    ui.add(
                        Label::new(RichText::new(what).color(theme::TEXT_FAINT).size(theme::FS_SMALL))
                            .selectable(false),
                    );
                    if !ok {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(RichText::new("missing").color(theme::WARNING).size(theme::FS_SMALL));
                        });
                    }
                })
                .on_hover_text(tip);
            };
            let missing = || "Not installed: run scripts/install-debuggers".to_string();
            tool(
                ui,
                "netcoredbg",
                ".NET debug",
                self.netcoredbg.is_some(),
                self.netcoredbg.as_ref().map(|s| s.program.display().to_string()).unwrap_or_else(missing),
            );
            tool(
                ui,
                "js-debug",
                "Angular/React debug",
                self.js_debug.is_some(),
                self.js_debug.as_ref().map(|s| s.program.display().to_string()).unwrap_or_else(missing),
            );
            for (family, label) in [(Family::CSharp, "C# LSP"), (Family::Web, "TS/JS LSP")] {
                if let Some((text, ok)) = self.lsp_label(family) {
                    tool(ui, label, &text, ok, text.clone());
                }
            }
        });
    }

    fn explorer_view(&mut self, ui: &mut Ui, a: &mut Vec<Action>) {
        ui.label(theme::caps(&self.workspace_name()));
        ui.add_space(2.0);
        let Some(tree) = &self.tree else {
            if ui.button("Open folder…").clicked() {
                a.push(Action::OpenFolderDialog);
            }
            return;
        };
        let active = self.active_doc().map(|d| d.path.clone());
        let mut toggled = Vec::new();
        let menu = FileMenu { root: &tree.path };
        for child in &tree.children {
            tree_node(ui, child, 0, &self.expanded, &mut toggled, active.as_deref(), &menu, a);
        }
        // The space under the tree: new file / folder at the top level.
        let rest = vec2(ui.available_width(), ui.available_height().max(48.0));
        let (_, blank) = ui.allocate_exact_size(rest, Sense::click());
        blank.context_menu(|ui| file_menu(ui, &menu, &tree.path, true, a));
        for p in toggled {
            if !self.expanded.remove(&p) {
                self.expanded.insert(p);
            }
        }
    }

    /// Where the Explorer's New file / New folder buttons create: the active
    /// file's folder (the Explorer highlights that file), else the workspace.
    fn new_item_folder(&self) -> Option<std::path::PathBuf> {
        let root = self.root.as_ref()?;
        let dir = self.active_doc().and_then(|d| d.path.parent()).filter(|d| d.starts_with(root));
        Some(dir.unwrap_or(root).to_path_buf())
    }

    fn search_view(&mut self, ui: &mut Ui, a: &mut Vec<Action>) {
        let hint = "Find in files";
        let case_tip = "Match case";
        // Right to left: the toggle first, then the field takes what is left,
        // so the row never asks the panel to grow.
        let row = vec2(ui.available_width(), ui.spacing().interact_size.y + 4.0);
        ui.allocate_ui_with_layout(row, Layout::right_to_left(Align::Center), |ui| {
            ui.toggle_value(&mut self.search.case_sensitive, "Aa").on_hover_text(case_tip);
            let r = ui
                .add(TextEdit::singleline(&mut self.search.query).hint_text(hint).desired_width(ui.available_width()));
            if std::mem::take(&mut self.focus_search) {
                r.request_focus();
            }
            if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                a.push(Action::Search);
                r.request_focus();
            }
        });
        if let Some(q) = &self.search.searched {
            ui.label(
                RichText::new(format!("{} {} «{q}»", self.search.hits.len(), "results for"))
                    .color(theme::TEXT_WEAK)
                    .size(12.0),
            );
        }
        let mut last: Option<&Path> = None;
        for hit in &self.search.hits {
            if last != Some(&hit.path) {
                ui.add_space(4.0);
                ui.label(RichText::new(rel(self, &hit.path)).color(theme::INFO).size(12.5));
                last = Some(&hit.path);
            }
            let text = mono(format!("{:>4}  {}", hit.line + 1, hit.text), theme::TEXT);
            let hit_row = ui.add(Label::new(text).truncate().sense(Sense::click()));
            hand(&hit_row);
            if hit_row.clicked() {
                a.push(Action::OpenFile(hit.path.clone(), Some((hit.line, hit.column))));
            }
        }
    }

    fn git_view(&self, ui: &mut Ui, a: &mut Vec<Action>) {
        let Some(g) = &self.git else {
            ui.label(mono("Not a git repository", theme::TEXT_WEAK));
            return;
        };
        ui.label(theme::strong(&g.branch, 14.0));
        if g.ahead + g.behind > 0 {
            ui.label(RichText::new(format!("↑{} ↓{}", g.ahead, g.behind)).color(theme::TEXT_WEAK));
        }
        section(ui, "Changes");
        if g.changes.is_empty() {
            ui.label(mono("No changes", theme::TEXT_WEAK));
        }
        for (status, path) in &g.changes {
            ui.horizontal(|ui| {
                let color = match status.as_str() {
                    "M" | "MM" | "AM" => theme::WARNING,
                    "A" | "??" => theme::SUCCESS,
                    "D" => theme::DANGER,
                    _ => theme::TEXT_WEAK,
                };
                ui.label(mono(format!("{status:>2}"), color));
                if ui
                    .add(Label::new(mono(path, theme::TEXT)).truncate().sense(Sense::click()))
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                    && let Some(root) = &self.root
                {
                    a.push(Action::OpenFile(root.join(path), None));
                }
            });
        }
    }

    // ----- Status bar -------------------------------------------------------------

    fn status_bar(&mut self, ui: &mut Ui) {
        let mut a = Vec::new();
        let debugging = self.debug.is_some();
        let (bg, fg) = if debugging { (theme::ACCENT, theme::ON_ACCENT) } else { (theme::BG_TITLE, theme::TEXT_WEAK) };
        Panel::bottom("status")
            .exact_size(size::STATUS_BAR)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().fill(bg).inner_margin(theme::margin(space::MD, 0.0)))
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = space::XXS;
                    let icon_item = |ui: &mut Ui, icon: Option<Icon>, text: String, tip: &str| {
                        widgets::status_item(ui, icon, &text, fg, tip)
                    };
                    let item = |ui: &mut Ui, text: String, tip: &str| icon_item(ui, None, text, tip);
                    if let Some(g) = &self.git {
                        let mut text = g.branch.clone();
                        if !g.changes.is_empty() {
                            text.push('*');
                        }
                        if g.ahead + g.behind > 0 {
                            text.push_str(&format!("  ↑{} ↓{}", g.ahead, g.behind));
                        }
                        if icon_item(ui, Some(Icon::GitBranch), text, "Git").clicked() {
                            self.activity = Activity::Git;
                            self.sidebar_open = true;
                        }
                    }
                    let problems = self.all_problems();
                    let errors = problems.iter().filter(|p| matches!(p.severity, Severity::Error)).count();
                    let warnings = problems.iter().filter(|p| matches!(p.severity, Severity::Warning)).count();
                    let e = icon_item(ui, Some(Icon::Error), errors.to_string(), "Problems");
                    let w = icon_item(ui, Some(Icon::Warning), warnings.to_string(), "Problems");
                    if e.clicked() || w.clicked() {
                        a.push(Action::ShowBottom(BottomTab::Problems));
                    }
                    let (passed, failed, _) = self.tests.counts();
                    let tests_text = if self.tests.run.is_some() {
                        Some(format!("Testing…  {passed} passed  {failed} failed"))
                    } else {
                        (passed + failed > 0).then(|| format!("{passed} passed  {failed} failed"))
                    };
                    let tests_icon = if failed > 0 { Icon::Error } else { Icon::Pass };
                    if let Some(text) = tests_text
                        && icon_item(ui, Some(tests_icon), text, "Test Explorer").clicked()
                    {
                        self.run_open = true;
                        self.run_view = RunView::Tests;
                    }
                    if let Some(d) = &self.debug {
                        let state = if d.starting {
                            "starting debugger…".to_string()
                        } else if let Some(s) = &d.stopped {
                            format!("{}: {}", "Paused", s.reason)
                        } else {
                            "Debugging".to_string()
                        };
                        icon_item(ui, Some(Icon::Debug), state, "");
                    } else {
                        let mut running: Vec<&str> = self.procs.values().map(|p| p.config.as_str()).collect();
                        running.sort_unstable();
                        running.dedup();
                        if !running.is_empty()
                            && icon_item(ui, Some(Icon::Run), running.join(", "), "Running").clicked()
                        {
                            a.push(Action::ShowBottom(BottomTab::Output));
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = space::XXS;
                        let Some(d) = self.active_doc() else { return };
                        if let Some(tool) = self.formatting.get(&d.path) {
                            icon_item(ui, Some(Icon::Sync), format!("Formatting with {tool}…"), "");
                        }
                        let family = d.lang.family();
                        let lang = d.lang.name();
                        let (line, col) = (d.cursor.0 + 1, d.cursor.1 + 1);
                        let indent = if d.indent.starts_with('\t') {
                            "Tabs".to_string()
                        } else {
                            format!("{}: {}", "Spaces", d.indent.len())
                        };
                        if let Some((text, ok)) = self.lsp_label(family) {
                            let mark = if ok { Icon::Check } else { Icon::CircleOutline };
                            icon_item(ui, Some(mark), text, "Language server");
                        }
                        let format_tip = match self.settings.format.on_save {
                            true => "Format on save: on. Click to turn off",
                            false => "Format on save: off. Click to turn on",
                        };
                        let format_mark = if self.settings.format.on_save { "{ } ✓" } else { "{ }" };
                        if hutaca_core::format::Kind::of(d.lang).is_some()
                            && self.root.is_some()
                            && item(ui, format_mark.into(), format_tip).clicked()
                        {
                            a.push(Action::ToggleFormatOnSave);
                        }
                        item(ui, lang.to_string(), "");
                        item(ui, "UTF-8".into(), "");
                        item(ui, indent, "Indentation (from the file)");
                        let position = format!("{} {line}, {} {col}", "Ln", "Col");
                        if item(ui, position, "Go to line   Ctrl+G").clicked() {
                            a.push(Action::GoToLine);
                        }
                    });
                });
            });
        self.actions.extend(a);
    }

    // ----- Bottom panel ---------------------------------------------------------

    fn bottom_panel(&mut self, ui: &mut Ui) {
        let mut a = Vec::new();
        let problems = self.all_problems().len();
        let height = ui.available_height();
        Panel::bottom("bottom")
            .resizable(true)
            .default_size((height * 0.32).clamp(140.0, 300.0))
            .min_size(90.0)
            .max_size((height * 0.75).max(120.0))
            .show_separator_line(false)
            .frame(
                theme::card(
                    theme::BG_EDITOR,
                    Margin { left: theme::HALF_GAP, right: theme::HALF_GAP, top: theme::HALF_GAP, bottom: theme::GAP },
                )
                .inner_margin(Margin { left: 12, right: 8, top: 0, bottom: 4 }),
            )
            .show(ui, |ui| {
                // Keep the panel's size; with little output it would shrink to fit.
                ui.set_min_height(ui.available_height());
                let header_h = 34.0;
                let (header, _) = ui.allocate_exact_size(vec2(ui.available_width(), header_h), Sense::hover());
                let mut header_ui =
                    ui.new_child(UiBuilder::new().max_rect(header).layout(Layout::left_to_right(Align::Center)));
                self.bottom_header(&mut header_ui, problems, &mut a);
                ui.painter().hline(
                    (header.left() - 12.0)..=(header.right() + 8.0),
                    header.bottom(),
                    Stroke::new(1.0, theme::BORDER),
                );
                ui.add_space(4.0);
                match self.bottom_tab {
                    BottomTab::Output => self.output_view(ui),
                    BottomTab::Terminal => self.terminal_view(ui, &mut a),
                    BottomTab::Problems => self.problems_view(ui, &mut a),
                }
            });
        self.actions.extend(a);
    }

    /// OUTPUT · TERMINAL · PROBLEMS on the left, the tab's tools on the right.
    fn bottom_header(&mut self, ui: &mut Ui, problems: usize, a: &mut Vec<Action>) {
        ui.spacing_mut().item_spacing.x = 18.0;
        let tabs =
            [(BottomTab::Output, "Output"), (BottomTab::Terminal, "Terminal"), (BottomTab::Problems, "Problems")];
        for (tab, label) in tabs {
            let selected = self.bottom_tab == tab;
            let color = if selected { theme::TEXT } else { theme::TEXT_FAINT };
            let text = RichText::new(label.to_uppercase()).size(theme::FS_CAPS).color(color).extra_letter_spacing(0.7);
            let r = ui
                .horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let r = ui.add(Label::new(text).sense(Sense::click()).selectable(false));
                    if tab == BottomTab::Problems && problems > 0 {
                        badge(
                            ui,
                            &problems.to_string(),
                            if self.has_errors() { theme::DANGER } else { theme::WARNING },
                        );
                    }
                    r
                })
                .response
                .interact(Sense::click());
            if selected {
                let y = ui.max_rect().bottom() - 1.0;
                ui.painter().hline(r.rect.x_range(), y, Stroke::new(2.0, theme::ACCENT));
            }
            if r.clicked() {
                a.push(Action::ShowBottom(tab));
            }
            r.on_hover_cursor(egui::CursorIcon::PointingHand);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            match self.bottom_tab {
                BottomTab::Terminal => {
                    if !self.terminals.is_empty()
                        && icons::button(ui, Icon::Trash, theme::TEXT_WEAK, size::CONTROL_SM, "Kill terminal").clicked()
                    {
                        a.push(Action::CloseTerminal(self.active_terminal));
                    }
                    if icons::button(ui, Icon::ClearAll, theme::TEXT_WEAK, size::CONTROL_SM, "Clear").clicked() {
                        a.push(Action::ClearOutput);
                    }
                    if icons::button(ui, Icon::Add, theme::TEXT_WEAK, size::CONTROL_SM, "New terminal").clicked() {
                        a.push(Action::NewTerminal);
                    }
                    ui.add_space(6.0);
                    // One chip per shell, newest on the right.
                    for i in (0..self.terminals.len()).rev() {
                        if let Some(act) = self.terminal_chip(ui, i) {
                            a.push(act);
                        }
                    }
                }
                BottomTab::Output => {
                    if icons::button(ui, Icon::ClearAll, theme::TEXT_WEAK, size::CONTROL_SM, "Clear").clicked() {
                        a.push(Action::ClearOutput);
                    }
                }
                BottomTab::Problems => {}
            }
        });
    }

    fn terminal_chip(&self, ui: &mut Ui, i: usize) -> Option<Action> {
        let tab = &self.terminals[i];
        let active = i == self.active_terminal;
        let alive = tab.term.is_alive();
        let font = egui::FontId::proportional(theme::FS_SMALL);
        let galley =
            ui.painter().layout_no_wrap(tab.name.clone(), font, if active { theme::TEXT } else { theme::TEXT_WEAK });
        let size = vec2(galley.size().x + 52.0, 24.0);
        let (rect, r) = ui.allocate_exact_size(size, Sense::click());
        hand(&r);
        let close_rect = Rect::from_center_size(egui::pos2(rect.right() - 13.0, rect.center().y), vec2(16.0, 16.0));
        let pointer = ui.input(|i| i.pointer.hover_pos());
        let over_close = r.hovered() && pointer.is_some_and(|p| close_rect.contains(p));
        let painter = ui.painter();
        if active {
            painter.rect_filled(rect, radius::BASE, theme::BG_ACTIVE);
        } else if r.hovered() {
            painter.rect_filled(rect, radius::BASE, theme::BG_HOVER);
        }
        icons::paint(
            painter,
            Icon::Terminal,
            Rect::from_center_size(egui::pos2(rect.left() + 13.0, rect.center().y), vec2(14.0, 14.0)),
            if alive { if active { theme::ACCENT } else { theme::TEXT_WEAK } } else { theme::TEXT_FAINT },
        );
        painter.galley(egui::pos2(rect.left() + 25.0, rect.center().y - galley.size().y / 2.0), galley, theme::TEXT);
        if r.hovered() || active {
            if over_close {
                painter.rect_filled(close_rect, radius::SMALL, theme::BG_CARD_HOVER);
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            icons::paint(painter, Icon::Close, close_rect, theme::TEXT_WEAK);
        }
        if r.clicked() {
            return Some(if over_close { Action::CloseTerminal(i) } else { Action::ActivateTerminal(i) });
        }
        if r.middle_clicked() {
            return Some(Action::CloseTerminal(i));
        }
        None
    }

    fn output_view(&self, ui: &mut Ui) {
        if self.output.is_empty() {
            ui.add_space(4.0);
            ui.label(
                RichText::new("Press ▶ Run or Debug (F5) to run the selected configuration.").color(theme::TEXT_FAINT),
            );
            return;
        }
        // One label per row, exactly one text line high, so show_rows places them right.
        let font = egui::TextStyle::Monospace.resolve(ui.style());
        let row_h = ui.fonts_mut(|f| f.row_height(&font));
        ScrollArea::both().id_salt("output").auto_shrink([false, false]).stick_to_bottom(true).show_rows(
            ui,
            row_h,
            self.output.len(),
            |ui, range| {
                for line in self.output.range(range) {
                    let mut job = egui::text::LayoutJob::default();
                    let fmt = |color| egui::TextFormat::simple(font.clone(), color);
                    if !line.source.is_empty() {
                        job.append(&format!("[{}] ", line.source), 0.0, fmt(theme::TEXT_FAINT));
                    }
                    let color = if line.err { Color32::from_rgb(0xf0, 0x8a, 0x84) } else { theme::TEXT };
                    job.append(&line.text, 0.0, fmt(color));
                    ui.add(Label::new(job).extend());
                }
            },
        );
    }

    fn terminal_view(&mut self, ui: &mut Ui, a: &mut Vec<Action>) {
        let focus = std::mem::take(&mut self.focus_terminal);
        let i = self.active_terminal;
        let Some(tab) = self.terminals.get_mut(i) else {
            self.terminal_focused = false;
            ui.add_space(10.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new("No terminal open.").color(theme::TEXT_WEAK));
                ui.add_space(6.0);
                if ui.button("New terminal").clicked() {
                    a.push(Action::NewTerminal);
                }
            });
            return;
        };
        let out = termview::show(ui, tab, focus);
        self.terminal_focused = out.focused;
        if out.restart {
            a.push(Action::RestartTerminal(i));
        }
    }

    fn problems_view(&self, ui: &mut Ui, a: &mut Vec<Action>) {
        let problems = self.all_problems();
        if problems.is_empty() {
            ui.add_space(4.0);
            ui.label(RichText::new("No problems.").color(theme::TEXT_FAINT));
            return;
        }
        ScrollArea::vertical().id_salt("problems").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (n, p) in problems.into_iter().enumerate() {
                let color = match p.severity {
                    Severity::Error => theme::DANGER,
                    Severity::Warning => theme::WARNING,
                    Severity::Info => theme::INFO,
                };
                let r = row(ui, ("problem", n), false, |ui| {
                    dot(ui, color);
                    ui.add(Label::new(RichText::new(&p.message).color(theme::TEXT)).truncate().selectable(false));
                    let file = p.path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
                    ui.add(
                        Label::new(
                            RichText::new(format!("{file}:{}:{}  {}", p.line + 1, p.column + 1, p.code))
                                .color(theme::TEXT_FAINT)
                                .size(theme::FS_SMALL),
                        )
                        .selectable(false),
                    );
                });
                if r.on_hover_text(rel(self, &p.path)).clicked() {
                    a.push(Action::OpenFile(p.path.clone(), Some((p.line, p.column))));
                }
            }
        });
    }

    // ----- Editor area ---------------------------------------------------------

    fn central(&mut self, ui: &mut Ui) {
        let mut a = Vec::new();
        let below = if self.panel_open { theme::HALF_GAP } else { theme::GAP };
        let outer = Margin { left: theme::HALF_GAP, right: theme::HALF_GAP, top: 0, bottom: below };
        egui::CentralPanel::no_frame().show(ui, |ui| {
            // A margin of 1 keeps the border and the rounded corners clear of the tabs and the code.
            theme::card(theme::BG_EDITOR, outer).inner_margin(1).show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                if self.docs.is_empty() {
                    self.welcome(ui, &mut a);
                    return;
                }
                self.tabs(ui, &mut a);
                if let (Some(i), Some(root)) = (self.active, self.root.clone()) {
                    let crumbs = breadcrumb(&root, &self.docs[i].path);
                    Frame::new().inner_margin(Margin { left: 16, right: 12, top: 5, bottom: 5 }).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            let last = crumbs.len().saturating_sub(1);
                            for (n, c) in crumbs.iter().enumerate() {
                                if n > 0 {
                                    icons::inline(ui, Icon::ChevronRight, theme::TEXT_FAINT, 12.0);
                                }
                                let color = if n == last { theme::TEXT_WEAK } else { theme::TEXT_FAINT };
                                ui.label(RichText::new(c).color(color).size(theme::FS_SMALL));
                            }
                        });
                    });
                }
                let Some(i) = self.active else { return };
                if let Some(conflict) = self.docs[i].conflict {
                    self.conflict_banner(ui, i, conflict, &mut a);
                }
                if self.find.open {
                    self.refresh_find();
                    self.find_bar(ui, &mut a);
                }
                let path = self.docs[i].path.clone();
                let problems: Vec<hutaca_core::Problem> = self.problems_for(&path).into_iter().cloned().collect();
                let problem_refs: Vec<&hutaca_core::Problem> = problems.iter().collect();
                let bps = self.breakpoints.get(&path).cloned();
                let debug_line = self.debug_location().filter(|(p, _)| *p == path).map(|(_, l)| l);
                let labels = ("Show callers   Ctrl+F12".to_string(), "Go to definition   F12".to_string());
                let (matches, current_match) =
                    if self.find.open { (&self.find.matches[..], self.find.current) } else { (&[][..], None) };
                let marks = self.test_marks(&path);
                let state = EditorState {
                    tests: Some(&marks),
                    breakpoints: bps.as_ref(),
                    debug_line,
                    problems: &problem_refs,
                    matches,
                    current_match,
                };
                Frame::new().inner_margin(Margin { left: 6, right: 0, top: 0, bottom: 0 }).show(ui, |ui| {
                    let out = editor::show(ui, &mut self.docs[i], &state, (&labels.0, &labels.1));
                    if let Some(line) = out.toggled_breakpoint {
                        a.push(Action::ToggleBreakpoint(path.clone(), line));
                    }
                    if let Some(line) = out.run_test {
                        a.push(Action::RunTestAt(path.clone(), line));
                    }
                    if let Some(line) = out.debug_test {
                        a.push(Action::DebugTestAt(path.clone(), line));
                    }
                    if let Some(old) = out.previous_text {
                        a.push(Action::Edited(path.clone(), old));
                    }
                    match out.action {
                        Some(EditorAction::ShowCallers) => a.push(Action::ShowCallers),
                        Some(EditorAction::GoToDefinition) => a.push(Action::GoToDefinition),
                        None => {}
                    }
                });
            });
        });
        self.actions.extend(a);
    }

    fn find_bar(&mut self, ui: &mut Ui, a: &mut Vec<Action>) {
        let hint = "Find in file".to_string();
        let count = match (self.find.current, self.find.matches.len()) {
            (_, 0) if self.find.query.is_empty() => String::new(),
            (_, 0) => "No results".to_string(),
            (Some(c), n) if n >= crate::app::FIND_LIMIT => format!("{}/{n}+", c + 1),
            (Some(c), n) => format!("{}/{n}", c + 1),
            (None, n) => n.to_string(),
        };
        let tips = (
            "Match case".to_string(),
            "Previous   Shift+Enter".to_string(),
            "Next   Enter".to_string(),
            "Close   Esc".to_string(),
        );
        let replace_tip = if cfg!(target_os = "macos") { "⌘⌥F" } else { "Ctrl+H" };
        let replace_texts = (
            format!("{}   {replace_tip}", "Toggle replace"),
            "Replace".to_string(),
            "Replace".to_string(),
            "Replace all".to_string(),
            "Replace this match, then go to the next   Enter".to_string(),
        );
        Frame::new().inner_margin(Margin { left: 6, right: 12, top: 0, bottom: 6 }).show(ui, |ui| {
            ui.horizontal(|ui| {
                let toggle = if self.find.replace_open { Icon::ChevronDown } else { Icon::ChevronRight };
                if icons::button(ui, toggle, theme::TEXT_WEAK, size::CONTROL_SM, &replace_texts.0).clicked() {
                    self.find.replace_open = !self.find.replace_open;
                }
                let field = ui.add(
                    TextEdit::singleline(&mut self.find.query)
                        .id(Id::unique("hutaca-find-field"))
                        .hint_text(hint)
                        .font(theme::code_font())
                        .desired_width(280.0),
                );
                if std::mem::take(&mut self.find.focus) {
                    field.request_focus();
                    // The word put in from the cursor is selected: typing replaces it.
                    if let Some(mut st) = TextEdit::load_state(ui.ctx(), field.id) {
                        let end = egui::text::CCursor::new(self.find.query.chars().count());
                        let all = egui::text::CCursorRange::two(egui::text::CCursor::new(0), end);
                        st.cursor.set_char_range(Some(all));
                        st.store(ui.ctx(), field.id);
                    }
                }
                // Enter takes the focus from a single-line field; give it back.
                if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    a.push(if ui.input(|i| i.modifiers.shift) { Action::FindPrevious } else { Action::FindNext });
                    field.request_focus();
                }
                ui.label(RichText::new(count).color(theme::TEXT_WEAK).size(12.5));
                if ui
                    .add(egui::Button::selectable(self.find.case_sensitive, RichText::new("Aa").size(12.5)))
                    .on_hover_text(&tips.0)
                    .clicked()
                {
                    self.find.case_sensitive = !self.find.case_sensitive;
                }
                let any = !self.find.matches.is_empty();
                if icons::button_enabled(ui, any, Icon::ChevronUp, theme::TEXT_WEAK, size::CONTROL_SM, &tips.1)
                    .clicked()
                {
                    a.push(Action::FindPrevious);
                }
                if icons::button_enabled(ui, any, Icon::ChevronDown, theme::TEXT_WEAK, size::CONTROL_SM, &tips.2)
                    .clicked()
                {
                    a.push(Action::FindNext);
                }
                if icons::button(ui, Icon::Close, theme::TEXT_WEAK, size::CONTROL_SM, &tips.3).clicked() {
                    a.push(Action::CloseFind);
                }
            });
            if self.find.replace_open {
                ui.horizontal(|ui| {
                    ui.add_space(22.0 + ui.spacing().item_spacing.x);
                    let field = ui.add(
                        TextEdit::singleline(&mut self.find.replace)
                            .id(Id::unique("hutaca-replace-field"))
                            .hint_text(&replace_texts.1)
                            .font(theme::code_font())
                            .desired_width(280.0),
                    );
                    if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        a.push(Action::ReplaceOne);
                        field.request_focus();
                    }
                    let any = !self.find.matches.is_empty();
                    let small = |t: &str| RichText::new(t).size(12.5);
                    if ui
                        .add_enabled(any, egui::Button::new(small(&replace_texts.2)))
                        .on_hover_text(&replace_texts.4)
                        .clicked()
                    {
                        a.push(Action::ReplaceOne);
                    }
                    if ui.add_enabled(any, egui::Button::new(small(&replace_texts.3))).clicked() {
                        a.push(Action::ReplaceAll);
                    }
                });
            }
        });
    }

    /// Above the editor when its file changed or went away on disk.
    fn conflict_banner(&self, ui: &mut Ui, i: usize, conflict: Conflict, a: &mut Vec<Action>) {
        let (text, buttons): (&str, &[(&str, Action)]) = match conflict {
            Conflict::Changed => (
                "This file changed on disk, and it has unsaved changes here.",
                &[
                    ("Reload (drop mine)", Action::ReloadFromDisk(i)),
                    ("Overwrite (keep mine)", Action::OverwriteDisk(i)),
                ],
            ),
            Conflict::Deleted => {
                ("This file was deleted on disk. Save to write it again.", &[("Close", Action::ForceCloseTab(i))])
            }
        };
        Frame::new()
            .fill(theme::WARNING.gamma_multiply(0.14))
            .stroke(Stroke::new(1.0, theme::WARNING.gamma_multiply(0.5)))
            .inner_margin(Margin { left: 12, right: 12, top: 5, bottom: 5 })
            .outer_margin(Margin { left: 6, right: 6, top: 0, bottom: 6 })
            .corner_radius(radius::BASE)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("⚠").color(theme::WARNING));
                    ui.label(RichText::new(text).color(theme::TEXT).size(12.5));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        for (label, action) in buttons.iter().rev() {
                            if ui.button(RichText::new(*label).size(12.5)).clicked() {
                                a.push(action.clone());
                            }
                        }
                    });
                });
            });
    }

    fn tabs(&self, ui: &mut Ui, a: &mut Vec<Action>) {
        let strip = Frame::new().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ScrollArea::horizontal()
                .id_salt("tabs")
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        for (i, d) in self.docs.iter().enumerate() {
                            let active = self.active == Some(i);
                            let font = egui::FontId::proportional(theme::FS_UI);
                            let name = ui.painter().layout_no_wrap(
                                d.file_name(),
                                font,
                                if active { theme::TEXT } else { theme::TEXT_WEAK },
                            );
                            let badge_color = match d.lang.family() {
                                Family::CSharp => theme::LANG_CSHARP,
                                Family::Web => theme::INFO,
                                Family::Other => theme::TEXT_FAINT,
                            };
                            let badge = ui.painter().layout_no_wrap(
                                d.lang.badge().to_string(),
                                egui::FontId::new(10.5, theme::bold()),
                                badge_color,
                            );
                            let w = 12.0 + badge.size().x + 6.0 + name.size().x + 30.0;
                            let (rect, r) = ui.allocate_exact_size(vec2(w, 36.0), Sense::click());
                            hand(&r);
                            let painter = ui.painter();
                            if active {
                                painter.rect_filled(rect, 0.0, theme::BG_EDITOR);
                                painter.hline(rect.x_range(), rect.top() + 1.0, Stroke::new(2.0, theme::ACCENT));
                            } else if r.hovered() {
                                painter.rect_filled(rect, 0.0, theme::BG_HOVER);
                            }
                            painter.vline(rect.right() - 0.5, rect.y_range(), Stroke::new(1.0, theme::BORDER));
                            let mut x = rect.left() + 12.0;
                            let bw = badge.size().x;
                            painter.galley(egui::pos2(x, rect.center().y - badge.size().y / 2.0), badge, badge_color);
                            x += bw + 6.0;
                            painter.galley(egui::pos2(x, rect.center().y - name.size().y / 2.0), name, theme::TEXT);
                            let close = Rect::from_center_size(
                                egui::pos2(rect.right() - 15.0, rect.center().y),
                                vec2(18.0, 18.0),
                            );
                            let over_close = r.hover_pos().is_some_and(|p| close.contains(p));
                            if over_close {
                                painter.rect_filled(close, radius::SMALL, theme::BG_CARD_HOVER);
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            if d.is_dirty() && !over_close {
                                icons::paint(painter, Icon::CircleFilled, close, theme::TEXT_WEAK);
                            } else if active || r.hovered() {
                                icons::paint(painter, Icon::Close, close, theme::TEXT_WEAK);
                            }
                            if r.clicked() {
                                a.push(if over_close { Action::CloseTab(i) } else { Action::ActivateTab(i) });
                            }
                            if r.middle_clicked() {
                                a.push(Action::CloseTab(i));
                            }
                            r.on_hover_text(rel(self, &d.path)).context_menu(|ui| self.tab_menu(ui, i, &d.path, a));
                        }
                    });
                });
        });
        let r = strip.response.rect;
        ui.painter().hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, theme::BORDER));
    }

    fn tab_menu(&self, ui: &mut Ui, i: usize, path: &Path, a: &mut Vec<Action>) {
        widgets::menu_items(ui);
        let close_key = if cfg!(target_os = "macos") { "⌘W" } else { "Ctrl+W" };
        let items = [
            (format!("{}   {close_key}", "Close"), Action::CloseTab(i)),
            ("Close others".to_string(), Action::CloseOthers(i)),
            ("Close to the right".to_string(), Action::CloseToRight(i)),
            ("Close saved".to_string(), Action::CloseSaved),
        ];
        for (label, action) in items {
            if ui.button(label).clicked() {
                a.push(action);
                ui.close();
            }
        }
        ui.separator();
        copy_path_items(ui, self.root.as_deref(), path);
        if ui.button("Reveal in Explorer").clicked() {
            a.push(Action::Reveal(path.to_path_buf()));
            ui.close();
        }
    }

    fn welcome(&self, ui: &mut Ui, a: &mut Vec<Action>) {
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() * 0.22);
            ui.label(theme::strong("Hutaca IDE", 26.0).color(theme::TEXT));
            ui.label(RichText::new("Light, fast: open, run, debug.").color(theme::TEXT_WEAK));
            ui.add_space(20.0);
            if self.root.is_none()
                && ui
                    .add(
                        egui::Button::new(RichText::new("Open folder…").color(Color32::WHITE))
                            .fill(theme::ACCENT)
                            .min_size(vec2(140.0, 32.0)),
                    )
                    .clicked()
            {
                a.push(Action::OpenFolderDialog);
            }
            ui.add_space(16.0);
            let keys = [
                ("Ctrl+P", "Open file"),
                ("F5", "Debug / continue"),
                ("Ctrl+F5", "Run"),
                ("Ctrl+F12", "Who calls this function?"),
                ("F12", "Go to definition"),
                ("F9", "Toggle breakpoint"),
                ("Ctrl+F", "Find in file"),
                ("Ctrl+Shift+F", "Search in all files"),
            ];
            // A grid isn't centred by vertical_centered; give it a centred column of its own.
            let w = 360.0_f32.min(ui.available_width());
            ui.allocate_ui_with_layout(vec2(w, 0.0), Layout::top_down(Align::Min), |ui| {
                egui::Grid::new("keys").num_columns(2).spacing(vec2(20.0, 8.0)).show(ui, |ui| {
                    for (k, t) in keys {
                        ui.label(RichText::new(t).color(theme::TEXT_WEAK));
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            for part in k.split('+') {
                                kbd(ui, part);
                            }
                        });
                        ui.end_row();
                    }
                });
            });
        });
    }

    // ----- Popups -----------------------------------------------------------------

    fn popups(&mut self, ctx: &egui::Context) {
        self.list_popup(ctx);
        self.quick_open_popup(ctx);
        self.palette_popup(ctx);
        self.attach_popup(ctx);
        self.confirm_popup(ctx);
        self.port_conflict_popup(ctx);
        self.quit_popup(ctx);
        self.prompt_popup(ctx);
        self.delete_popup(ctx);
        self.goto_line_popup(ctx);
    }

    fn quit_popup(&mut self, ctx: &egui::Context) {
        if !self.confirm_quit {
            return;
        }
        let dirty: Vec<String> = self.docs.iter().filter(|d| d.is_dirty()).map(|d| d.file_name()).collect();
        let (title, save, discard, cancel) =
            (format!("{} unsaved files. Save before quitting?", dirty.len()), "Save all", "Don't save", "Cancel");
        let mut choice = None;
        let modal = egui::Modal::new(Id::unique("confirm-quit")).show(ctx, |ui| {
            ui.label(theme::strong(title, 15.0));
            ui.add_space(6.0);
            for name in &dirty {
                ui.label(mono(name, theme::TEXT_WEAK));
            }
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                if ui.add(primary_button(save)).clicked() {
                    choice = Some(0);
                }
                if ui.button(discard).clicked() {
                    choice = Some(1);
                }
                if ui.button(cancel).clicked() {
                    choice = Some(2);
                }
            });
        });
        if modal.should_close() && choice.is_none() {
            choice = Some(2);
        }
        match choice {
            Some(0) => {
                self.confirm_quit = false;
                for i in 0..self.docs.len() {
                    if self.docs[i].is_dirty() {
                        self.active = Some(i);
                        self.save_active();
                    }
                }
                // A file that couldn't be saved keeps the window open (save_active showed why).
                if self.docs.iter().all(|d| !d.is_dirty()) {
                    self.allow_close = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            Some(1) => {
                self.confirm_quit = false;
                self.allow_close = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Some(_) => self.confirm_quit = false,
            None => {}
        }
    }

    fn list_popup(&mut self, ctx: &egui::Context) {
        let Some(list) = &mut self.list else { return };
        let title = match list.kind {
            ListKind::Callers => format!("{} {}", "Callers of", list.symbol),
            ListKind::Definitions => format!("{} {}", "Definition of", list.symbol),
        };
        let mut open = true;
        let mut pick = None;
        // Keyboard: ↑ ↓ Enter
        ctx.input_mut(|i| {
            if !list.items.is_empty() {
                if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                    list.selected = (list.selected + 1).min(list.items.len() - 1);
                }
                if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                    list.selected = list.selected.saturating_sub(1);
                }
                if i.consume_key(Modifiers::NONE, Key::Enter) {
                    pick = Some(list.selected);
                }
            }
        });
        let root = self.root.clone();
        egui::Window::new(theme::strong(title, 14.0))
            .id(Id::unique("symbol-list"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(560.0)
            .anchor(Align2::RIGHT_TOP, vec2(-20.0, 96.0))
            .show(ctx, |ui| {
                if list.loading {
                    ui.horizontal(|ui| {
                        ui.add(egui::Spinner::new());
                        ui.label(RichText::new("Searching…").color(theme::TEXT_WEAK));
                    });
                    return;
                }
                if let Some(e) = &list.error {
                    ui.label(RichText::new(e).color(theme::DANGER));
                }
                let via = match list.via {
                    "LSP" => "language server",
                    _ => "text search (no language server)",
                };
                ui.label(
                    RichText::new(format!("{} · {via}", list.items.len()))
                        .color(theme::TEXT_FAINT)
                        .size(theme::FS_SMALL),
                );
                if list.items.is_empty() {
                    ui.label(mono(
                        match list.kind {
                            ListKind::Callers => "No callers found.",
                            _ => "No definition found.",
                        },
                        theme::TEXT_WEAK,
                    ));
                }
                ui.separator();
                ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                    for (i, site) in list.items.iter().enumerate() {
                        let selected = i == list.selected;
                        let resp = ui
                            .scope_builder(UiBuilder::new().id_salt(("site", i)).sense(Sense::click()), |ui| {
                                let frame = Frame::new()
                                    .fill(if selected { theme::BG_ACTIVE } else { Color32::TRANSPARENT })
                                    .corner_radius(radius::BASE)
                                    .inner_margin(Margin { left: 10, right: 8, top: 5, bottom: 5 })
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.spacing_mut().item_spacing.y = 2.0;
                                        ui.horizontal(|ui| {
                                            let caller = if site.caller.is_empty() {
                                                "—".to_string()
                                            } else {
                                                site.caller.clone()
                                            };
                                            ui.add(
                                                Label::new(theme::strong(caller, 13.0).color(theme::INFO))
                                                    .selectable(false),
                                            );
                                            let file = root
                                                .as_deref()
                                                .map(|r| hutaca_core::workspace::display_path(r, &site.path))
                                                .unwrap_or_else(|| site.path.display().to_string());
                                            ui.add(
                                                Label::new(
                                                    RichText::new(format!("{file}:{}", site.line + 1))
                                                        .color(theme::TEXT_FAINT)
                                                        .size(theme::FS_SMALL),
                                                )
                                                .truncate()
                                                .selectable(false),
                                            );
                                        });
                                        ui.add(
                                            Label::new(
                                                RichText::new(site.text.trim())
                                                    .monospace()
                                                    .size(12.5)
                                                    .color(theme::TEXT_WEAK),
                                            )
                                            .truncate()
                                            .selectable(false),
                                        );
                                    });
                                if selected {
                                    let r = frame.response.rect;
                                    ui.painter().rect_filled(
                                        Rect::from_min_size(
                                            r.left_top() + vec2(0.0, 6.0),
                                            vec2(2.0, r.height() - 12.0),
                                        ),
                                        1.0,
                                        theme::ACCENT,
                                    );
                                }
                            })
                            .response;
                        hand(&resp);
                        if resp.clicked() {
                            pick = Some(i);
                        }
                        if resp.hovered() {
                            list.selected = i;
                        }
                    }
                });
            });
        if let Some(i) = pick
            && let Some(site) = list.items.get(i).cloned()
        {
            self.actions.push(Action::OpenFile(site.path, Some((site.line, site.column))));
            if list.kind == ListKind::Definitions {
                open = false;
            }
        }
        if !open {
            self.list = None;
        }
    }

    fn quick_open_popup(&mut self, ctx: &egui::Context) {
        let Some(q) = &mut self.quick_open else { return };
        let matches: Vec<String> =
            hutaca_core::search::quick_open(&self.rel_files, &q.query, 40).into_iter().cloned().collect();
        let mut pick = None;
        let mut close = false;
        ctx.input_mut(|i| {
            if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                q.selected = (q.selected + 1).min(matches.len().saturating_sub(1));
            }
            if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                q.selected = q.selected.saturating_sub(1);
            }
            if i.consume_key(Modifiers::NONE, Key::Enter) {
                pick = matches.get(q.selected).cloned();
            }
        });
        let hint = "Type a file name…";
        let modal = egui::Modal::new(Id::unique("quick-open")).show(ctx, |ui| {
            ui.set_width(620.0);
            let r = ui.add(
                TextEdit::singleline(&mut q.query)
                    .hint_text(hint)
                    .desired_width(f32::INFINITY)
                    .margin(Margin::symmetric(10, 7))
                    .font(egui::FontId::proportional(14.0)),
            );
            r.request_focus();
            if r.changed() {
                q.selected = 0;
            }
            ui.add_space(4.0);
            ScrollArea::vertical().max_height(400.0).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for (i, m) in matches.iter().enumerate() {
                    let (dir, name) = m.rsplit_once('/').map_or(("", m.as_str()), |(d, n)| (d, n));
                    let lang = hutaca_core::Language::from_path(Path::new(name));
                    let badge_color = match lang.family() {
                        Family::CSharp => theme::LANG_CSHARP,
                        Family::Web => theme::INFO,
                        Family::Other => theme::TEXT_FAINT,
                    };
                    let resp = row(ui, ("qo", i), i == q.selected, |ui| {
                        ui.add_sized(
                            vec2(20.0, 18.0),
                            Label::new(RichText::new(lang.badge()).family(theme::bold()).size(10.5).color(badge_color))
                                .selectable(false),
                        );
                        ui.add(Label::new(RichText::new(name).color(theme::TEXT)).selectable(false));
                        ui.add(
                            Label::new(RichText::new(dir).color(theme::TEXT_FAINT).size(theme::FS_SMALL))
                                .truncate()
                                .selectable(false),
                        );
                    });
                    if resp.clicked() {
                        pick = Some(m.clone());
                    }
                }
            });
        });
        if modal.should_close() {
            close = true;
        }
        if let (Some(p), Some(root)) = (pick, self.root.clone()) {
            self.actions.push(Action::OpenFile(root.join(p), None));
            close = true;
        }
        if close {
            self.quick_open = None;
        }
    }

    /// Ctrl+Shift+P: every command, its shortcut beside it; type to filter.
    fn palette_popup(&mut self, ctx: &egui::Context) {
        let Some(query) = self.palette.as_ref().map(|p| p.query.clone()) else { return };
        let matches = self.palette_matches(&query);
        let Some(p) = &mut self.palette else { return };
        let (mut pick, mut moved) = (None, false);
        ctx.input_mut(|i| {
            if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                p.selected = (p.selected + 1).min(matches.len().saturating_sub(1));
                moved = true;
            }
            if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                p.selected = p.selected.saturating_sub(1);
                moved = true;
            }
            if i.consume_key(Modifiers::NONE, Key::Enter) {
                pick = Some(p.selected);
            }
        });
        let (hint, none) = ("Type a command…", "No matching commands");
        let modal = egui::Modal::new(Id::unique("command-palette")).show(ctx, |ui| {
            ui.set_width(620.0);
            let r = ui.add(
                TextEdit::singleline(&mut p.query)
                    .hint_text(hint)
                    .desired_width(f32::INFINITY)
                    .margin(Margin::symmetric(10, 7))
                    .font(egui::FontId::proportional(14.0)),
            );
            r.request_focus();
            if r.changed() {
                p.selected = 0;
            }
            ui.add_space(4.0);
            if matches.is_empty() {
                ui.label(RichText::new(none).color(theme::TEXT_FAINT));
            }
            ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for (k, c) in matches.iter().enumerate() {
                    let selected = k == p.selected;
                    let resp = row(ui, ("palette", k), selected, |ui| {
                        ui.add(Label::new(RichText::new(&c.label).color(theme::TEXT)).truncate().selectable(false));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.add(
                                Label::new(mono(&c.keys, theme::TEXT_FAINT).size(theme::FS_SMALL)).selectable(false),
                            );
                        });
                    });
                    if selected && moved {
                        resp.scroll_to_me(None);
                    }
                    if resp.clicked() {
                        pick = Some(k);
                    }
                }
            });
        });
        let close = modal.should_close() || pick.is_some();
        if let Some(c) = pick.and_then(|k| matches.into_iter().nth(k)) {
            self.actions.push(c.action);
        }
        if close {
            self.palette = None;
        }
    }

    /// "Attach to Process…": the .NET and Node processes running; type to filter by name, id or command.
    fn attach_popup(&mut self, ctx: &egui::Context) {
        let Some(p) = &mut self.attach else { return };
        let query = p.query.to_lowercase();
        let matches: Vec<hutaca_core::processes::Process> = p
            .processes
            .iter()
            .flatten()
            .filter(|proc| {
                query.is_empty()
                    || proc.pid.to_string().contains(&query)
                    || proc.name.to_lowercase().contains(&query)
                    || proc.command.to_lowercase().contains(&query)
            })
            .cloned()
            .collect();
        let (mut pick, mut moved) = (None, false);
        ctx.input_mut(|i| {
            if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                p.selected = (p.selected + 1).min(matches.len().saturating_sub(1));
                moved = true;
            }
            if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                p.selected = p.selected.saturating_sub(1);
                moved = true;
            }
            if i.consume_key(Modifiers::NONE, Key::Enter) {
                pick = Some(p.selected);
            }
        });
        let loading = p.processes.is_none();
        let modal = egui::Modal::new(Id::unique("attach-to-process")).show(ctx, |ui| {
            ui.set_width(680.0);
            let r = ui.add(
                TextEdit::singleline(&mut p.query)
                    .hint_text("Attach to a .NET or Node process: type a name or process id…")
                    .desired_width(f32::INFINITY)
                    .margin(Margin::symmetric(10, 7))
                    .font(egui::FontId::proportional(14.0)),
            );
            r.request_focus();
            if r.changed() {
                p.selected = 0;
            }
            ui.add_space(4.0);
            if loading {
                ui.label(RichText::new("Looking for processes…").color(theme::TEXT_FAINT));
            } else if matches.is_empty() {
                ui.label(RichText::new("No .NET or Node process found").color(theme::TEXT_FAINT));
            }
            ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for (k, proc) in matches.iter().enumerate() {
                    let selected = k == p.selected;
                    let color = match proc.runtime {
                        hutaca_core::processes::Runtime::DotNet => theme::LANG_CSHARP,
                        hutaca_core::processes::Runtime::Node => theme::SUCCESS,
                    };
                    let resp = row(ui, ("attach", proc.pid), selected, |ui| {
                        ui.add_sized(
                            vec2(38.0, 18.0),
                            Label::new(
                                RichText::new(proc.runtime.label()).family(theme::bold()).size(10.5).color(color),
                            )
                            .selectable(false),
                        );
                        ui.add_sized(
                            vec2(56.0, 18.0),
                            Label::new(mono(proc.pid.to_string(), theme::TEXT_WEAK).size(theme::FS_SMALL))
                                .selectable(false),
                        );
                        ui.add(Label::new(RichText::new(&proc.name).color(theme::TEXT)).selectable(false));
                        ui.add(
                            Label::new(RichText::new(&proc.command).color(theme::TEXT_FAINT).size(theme::FS_SMALL))
                                .truncate()
                                .selectable(false),
                        );
                    });
                    let resp = resp.on_hover_text(&proc.command);
                    if selected && moved {
                        resp.scroll_to_me(None);
                    }
                    if resp.clicked() {
                        pick = Some(k);
                    }
                }
            });
        });
        let close = modal.should_close();
        if let Some(proc) = pick.and_then(|k| matches.into_iter().nth(k)) {
            self.actions.push(Action::AttachTo(proc));
        } else if close {
            self.attach = None;
        }
    }

    /// Asked before a run when a port it wants is taken.
    fn port_conflict_popup(&mut self, ctx: &egui::Context) {
        let Some(conflict) = &self.port_conflict else { return };
        let index = conflict.index;
        let name = self.configs.get(index).map(|c| c.name.clone()).unwrap_or_default();
        let title = match conflict.ports.as_slice() {
            [(p, _)] => format!("Port {p} is already in use"),
            ports => {
                let list: Vec<String> = ports.iter().map(|(p, _)| p.to_string()).collect();
                format!("Ports {} are already in use", list.join(", "))
            }
        };
        let owners: Vec<String> = conflict
            .ports
            .iter()
            .map(|(p, owner)| match owner {
                Some(c) => format!("Port {p} is held by {c}, which is running."),
                None => format!("Port {p} is held by another program."),
            })
            .collect();
        let mut choice = None;
        let modal = egui::Modal::new(Id::unique("port-conflict")).show(ctx, |ui| {
            ui.set_max_width(380.0);
            ui.label(theme::strong(title, 15.0));
            ui.add_space(6.0);
            for line in &owners {
                ui.label(RichText::new(line).color(theme::TEXT_WEAK));
            }
            ui.label(RichText::new(format!("{name} may fail to start.")).color(theme::TEXT_WEAK));
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                if ui.add(primary_button("Run anyway")).clicked() {
                    choice = Some(true);
                }
                if ui.button("Cancel").clicked() {
                    choice = Some(false);
                }
            });
        });
        if modal.should_close() && choice.is_none() {
            choice = Some(false);
        }
        match choice {
            Some(true) => self.actions.push(Action::RunAnyway(index)),
            Some(false) => self.actions.push(Action::CancelRun),
            None => {}
        }
    }

    fn confirm_popup(&mut self, ctx: &egui::Context) {
        let Some(i) = self.confirm_close else { return };
        let Some(name) = self.docs.get(i).map(|d| d.file_name()) else {
            self.confirm_close = None;
            return;
        };
        let mut choice = None;
        let (title, save, discard, cancel) = (format!("Save changes to {name}?"), "Save", "Don't save", "Cancel");
        let modal = egui::Modal::new(Id::unique("confirm-close")).show(ctx, |ui| {
            ui.label(theme::strong(title, 15.0));
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                if ui.add(primary_button(save)).clicked() {
                    choice = Some(0);
                }
                if ui.button(discard).clicked() {
                    choice = Some(1);
                }
                if ui.button(cancel).clicked() {
                    choice = Some(2);
                }
            });
        });
        if modal.should_close() && choice.is_none() {
            choice = Some(2);
        }
        match choice {
            Some(0) => {
                self.confirm_close = None;
                self.active = Some(i);
                self.save_active();
                if !self.docs[i].is_dirty() {
                    self.actions.push(Action::ForceCloseTab(i));
                }
            }
            Some(1) => {
                self.confirm_close = None;
                self.actions.push(Action::ForceCloseTab(i));
            }
            Some(_) => self.confirm_close = None,
            None => {}
        }
    }

    /// The name of a new file or folder, or a new name.
    fn prompt_popup(&mut self, ctx: &egui::Context) {
        let workspace = self.workspace_name();
        let root = self.root.clone();
        let Some(p) = &mut self.prompt else { return };
        let (title, hint) = match p.kind {
            PromptKind::NewFile => ("New file", "name.ts or folder/name.ts"),
            PromptKind::NewFolder => ("New folder", "name or a/b"),
            PromptKind::Rename => ("Rename", ""),
        };
        let place = match root.as_deref().map(|r| hutaca_core::workspace::display_path(r, &p.target)) {
            Some(rel) if !rel.is_empty() => rel,
            _ => workspace,
        };
        let place = match p.kind {
            PromptKind::Rename => place,
            _ => format!("in {place}"),
        };
        let ok = match p.kind {
            PromptKind::Rename => "Rename",
            _ => "Create",
        };
        let (mut submit, mut cancel) = (false, false);
        let modal = egui::Modal::new(Id::unique("name-prompt")).show(ctx, |ui| {
            ui.set_width(440.0);
            ui.label(theme::strong(title, 15.0));
            ui.label(RichText::new(place).color(theme::TEXT_WEAK).size(theme::FS_SMALL));
            ui.add_space(10.0);
            let r = ui.add(
                TextEdit::singleline(&mut p.text)
                    .hint_text(hint)
                    .desired_width(f32::INFINITY)
                    .margin(Margin::symmetric(10, 7))
                    .font(egui::FontId::proportional(14.0)),
            );
            // The only field in the dialog keeps the keyboard (a context menu
            // closing on the first frame would otherwise take it).
            r.request_focus();
            if std::mem::take(&mut p.focus) {
                // Renaming selects the name without its extension, ready to type over.
                let stem = match p.text.rfind('.') {
                    Some(dot) if dot > 0 && p.kind == PromptKind::Rename => p.text[..dot].chars().count(),
                    _ => p.text.chars().count(),
                };
                if let Some(mut st) = TextEdit::load_state(ctx, r.id) {
                    let range =
                        egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(stem));
                    st.cursor.set_char_range(Some(range));
                    st.store(ctx, r.id);
                }
            }
            if r.changed() {
                p.error = None;
            }
            if ui.input(|i| i.key_pressed(Key::Enter)) {
                submit = true;
            }
            if let Some(e) = &p.error {
                ui.add_space(4.0);
                ui.label(RichText::new(e).color(theme::DANGER).size(12.5));
            }
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if ui.add(primary_button(ok)).clicked() {
                    submit = true;
                }
                if ui.button("Cancel").clicked() {
                    cancel = true;
                }
            });
        });
        if modal.should_close() && !submit {
            cancel = true;
        }
        if submit {
            self.actions.push(Action::SubmitPrompt);
        } else if cancel {
            self.prompt = None;
        }
    }

    fn delete_popup(&mut self, ctx: &egui::Context) {
        let Some(path) = self.confirm_delete.clone() else { return };
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let title = if path.is_dir() { "Delete the folder {n} and everything in it?" } else { "Delete {n}?" }
            .replace("{n}", &name);
        let note = "It is deleted for good, not moved to the trash.";
        let (delete, cancel) = ("Delete", "Cancel");
        let mut choice = None;
        let modal = egui::Modal::new(Id::unique("confirm-delete")).show(ctx, |ui| {
            ui.label(theme::strong(title, 15.0));
            ui.add_space(4.0);
            ui.label(RichText::new(note).color(theme::TEXT_WEAK));
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                let danger = egui::Button::new(RichText::new(delete).color(Color32::WHITE)).fill(theme::DANGER);
                if ui.add(danger).clicked() {
                    choice = Some(true);
                }
                if ui.button(cancel).clicked() {
                    choice = Some(false);
                }
            });
        });
        if modal.should_close() && choice.is_none() {
            choice = Some(false);
        }
        match choice {
            Some(true) => self.actions.push(Action::DeleteConfirmed(path)),
            Some(false) => self.confirm_delete = None,
            None => {}
        }
    }

    /// Ctrl+G: `42` or `42:7`.
    fn goto_line_popup(&mut self, ctx: &egui::Context) {
        if self.goto_line.is_none() {
            return;
        }
        let Some(total) = self.active.and_then(|i| self.docs.get_mut(i)).map(|d| d.line_count()) else {
            self.goto_line = None;
            return;
        };
        let hint = "Line, or line:column (1–{n})".replace("{n}", &total.to_string());
        let Some(text) = &mut self.goto_line else { return };
        let mut jump = None;
        let modal = egui::Modal::new(Id::unique("goto-line")).show(ctx, |ui| {
            ui.set_width(360.0);
            let r = ui.add(
                TextEdit::singleline(text)
                    .hint_text(hint)
                    .desired_width(f32::INFINITY)
                    .margin(Margin::symmetric(10, 7))
                    .font(egui::FontId::proportional(14.0)),
            );
            r.request_focus();
            if ui.input(|i| i.key_pressed(Key::Enter)) {
                jump = crate::app::parse_line_col(text);
            }
        });
        if let Some((line, column)) = jump {
            self.actions.push(Action::JumpTo(line, column));
        } else if modal.should_close() {
            self.goto_line = None;
        }
    }

    fn toast_view(&mut self, ctx: &egui::Context) {
        let Some((text, at)) = &self.status else { return };
        let left = Duration::from_millis(3500).saturating_sub(at.elapsed());
        if left.is_zero() {
            self.status = None;
            return;
        }
        egui::Area::new(Id::unique("toast")).anchor(Align2::RIGHT_BOTTOM, vec2(-16.0, -36.0)).interactable(false).show(
            ctx,
            |ui| {
                let frame = Frame::new()
                    .fill(theme::BG_CARD)
                    .stroke(Stroke::new(1.0, theme::BORDER_STRONG))
                    .corner_radius(radius::BASE)
                    .shadow(ui.visuals().popup_shadow)
                    .inner_margin(Margin { left: 16, right: 14, top: 10, bottom: 10 })
                    .show(ui, |ui| {
                        ui.set_max_width(420.0);
                        ui.label(RichText::new(text.as_str()).color(theme::TEXT));
                    });
                let r = frame.response.rect;
                ui.painter().rect_filled(
                    Rect::from_min_size(r.left_top() + vec2(5.0, 9.0), vec2(3.0, r.height() - 18.0)),
                    1.5,
                    theme::ACCENT,
                );
            },
        );
        ctx.request_repaint_after(left);
    }
}

/// What the Explorer's right-click menu needs to know.
struct FileMenu<'a> {
    root: &'a Path,
}

/// Copy path / Copy relative path.
fn copy_path_items(ui: &mut Ui, root: Option<&Path>, path: &Path) {
    if ui.button("Copy path").clicked() {
        ui.ctx().copy_text(path.display().to_string());
        ui.close();
    }
    if let Some(root) = root
        && ui.button("Copy relative path").clicked()
    {
        ui.ctx().copy_text(hutaca_core::workspace::display_path(root, path));
        ui.close();
    }
}

/// The right-click menu of a file or folder in the Explorer (`is_root`: the blank space under the tree).
fn file_menu(ui: &mut Ui, menu: &FileMenu<'_>, path: &Path, is_dir: bool, a: &mut Vec<Action>) {
    widgets::menu_items(ui);
    let dir = if is_dir { path } else { path.parent().unwrap_or(menu.root) };
    let is_root = path == menu.root;
    let mut item = |ui: &mut Ui, label: &str, action: Action| {
        if ui.button(label).clicked() {
            a.push(action);
            ui.close();
        }
    };
    item(ui, "New file…", Action::NewFile(dir.to_path_buf()));
    item(ui, "New folder…", Action::NewFolder(dir.to_path_buf()));
    if !is_root {
        ui.separator();
        item(ui, "Rename…", Action::Rename(path.to_path_buf()));
        item(ui, "Delete…", Action::Delete(path.to_path_buf()));
    }
    ui.separator();
    copy_path_items(ui, Some(menu.root), path);
}

#[allow(clippy::too_many_arguments)]
fn tree_node(
    ui: &mut Ui,
    node: &TreeNode,
    depth: usize,
    expanded: &std::collections::BTreeSet<std::path::PathBuf>,
    toggled: &mut Vec<std::path::PathBuf>,
    active: Option<&Path>,
    menu: &FileMenu<'_>,
    a: &mut Vec<Action>,
) {
    let indent = depth as f32 * 14.0;
    if node.is_dir {
        let open = expanded.contains(&node.path);
        let r = ui.horizontal(|ui| {
            ui.add_space(indent);
            icons::inline(ui, if open { Icon::ChevronDown } else { Icon::ChevronRight }, theme::TEXT_WEAK, 14.0);
            ui.add(Label::new(RichText::new(&node.name).color(theme::TEXT)).sense(Sense::click()).truncate())
                .on_hover_cursor(egui::CursorIcon::PointingHand)
        });
        if r.inner.clicked() {
            toggled.push(node.path.clone());
        }
        r.inner.context_menu(|ui| file_menu(ui, menu, &node.path, true, a));
        if open {
            for c in &node.children {
                tree_node(ui, c, depth + 1, expanded, toggled, active, menu, a);
            }
        }
    } else {
        ui.horizontal(|ui| {
            ui.add_space(indent + 14.0);
            let is_active = active == Some(node.path.as_path());
            let text = RichText::new(&node.name).color(if is_active { theme::ACCENT } else { theme::TEXT_WEAK });
            let r = ui.add(Label::new(text).sense(Sense::click()).truncate());
            hand(&r);
            if r.clicked() {
                a.push(Action::OpenFile(node.path.clone(), None));
            }
            r.context_menu(|ui| file_menu(ui, menu, &node.path, false, a));
        });
    }
}

fn vars_tree(ui: &mut Ui, nodes: &[VarNode], path: &mut Vec<usize>, a: &mut Vec<Action>) {
    for (i, n) in nodes.iter().enumerate() {
        path.push(i);
        if n.var.reference != 0 {
            let label =
                if n.var.value.is_empty() { n.var.name.clone() } else { format!("{} = {}", n.var.name, n.var.value) };
            let id = Id::unique(("var", path.clone()));
            let header = egui::CollapsingHeader::new(mono(label, theme::TEXT))
                .id_salt(id)
                .default_open(path.len() == 1 && i == 0);
            let r = header.show(ui, |ui| {
                if let Some(children) = &n.children {
                    vars_tree(ui, children, path, a);
                } else {
                    ui.add(egui::Spinner::new().size(12.0));
                }
            });
            if r.body_returned.is_some() && n.children.is_none() && !n.loading {
                a.push(Action::ExpandVariable(path.clone()));
            }
        } else {
            ui.horizontal(|ui| {
                ui.add_space(18.0);
                ui.label(mono(&n.var.name, theme::INFO));
                ui.label(mono("=", theme::TEXT_WEAK));
                ui.add(Label::new(mono(&n.var.value, theme::TEXT)).truncate()).on_hover_text(&n.var.type_name);
            });
        }
        path.pop();
    }
}
