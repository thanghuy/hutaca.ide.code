//! Drawing. Reads the state, queues [`Action`]s; nothing here changes the
//! state directly except text being typed.

use std::path::Path;
use std::time::Duration;

use egui::{
    Align, Align2, Color32, Frame, Id, Key, KeyboardShortcut, Label, Layout, Margin, Modifiers, Panel, Rect, RichText,
    ScrollArea, Sense, Stroke, TextEdit, Ui, UiBuilder, vec2,
};
use hutaca_core::lang::Family;
use hutaca_core::workspace::{TreeNode, breadcrumb};
use hutaca_core::{ConfigKind, Severity};

use crate::app::{Action, Activity, BottomTab, HutacaApp, Lang, ListKind, VarNode};
use crate::editor::{self, EditorAction, EditorState};
use crate::icons::{self, Icon};
use crate::termview;
use crate::theme::{self, icon_size, radius, size, space};
use crate::widgets::{self, Variant, dropdown, hint, list_row as row, mono, section, status_dot as dot};

fn rel(app: &HutacaApp, path: &Path) -> String {
    app.root
        .as_deref()
        .map(|r| hutaca_core::workspace::display_path(r, path))
        .unwrap_or_else(|| path.display().to_string())
}

/// Below this window width the Run and Debug bar starts folded.
const NARROW_WINDOW: f32 = 1000.0;

impl HutacaApp {
    pub fn draw(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_close && self.docs.iter().any(|d| d.is_dirty())
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.confirm_quit = true;
        }
        self.on_focus_change(ctx.input(|i| i.focused));
        self.poll();
        self.shortcuts(&ctx);
        if !self.layout_fitted {
            // Both side bars leave a narrow window too little editor: start
            // with Run and Debug folded (F5 or its activity icon opens it).
            self.layout_fitted = true;
            if ui.available_width() < NARROW_WINDOW {
                self.run_panel_open = false;
            }
        }
        self.titlebar(ui);
        self.status_bar(ui);
        self.activity_bar(ui);
        self.sidebar(ui);
        self.run_panel(ui);
        self.bottom_panel(ui);
        self.central(ui);
        self.popups(&ctx);
        self.toast_view(&ctx);
        self.apply_actions();
    }

    // ----- Keyboard -----------------------------------------------------------

    fn shortcuts(&mut self, ctx: &egui::Context) {
        let popup_open = self.list.is_some() || self.quick_open.is_some() || self.confirm_close.is_some();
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
            if i.consume_shortcut(&shortcut(Modifiers::CTRL, Key::F12))
                || i.consume_shortcut(&shortcut(Modifiers::COMMAND, Key::F12))
                || i.consume_shortcut(&shortcut(Modifiers::ALT | Modifiers::SHIFT, Key::H))
            {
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
            if app_keys && i.consume_shortcut(&shortcut(Modifiers::COMMAND, Key::S)) {
                a.push(Action::SaveActive);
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
                self.confirm_close = None;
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
            .frame(
                Frame::new()
                    .fill(theme::BG_TITLE)
                    .inner_margin(theme::margin(space::LG, 0.0))
                    .stroke(Stroke::new(1.0, theme::BORDER)),
            )
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = space::MD;
                    // Logo: the brand mark, as on the app icon.
                    let (rect, _) = ui.allocate_exact_size(vec2(icon_size::XL, icon_size::XL), Sense::hover());
                    ui.painter().rect_filled(rect, radius::BASE, theme::ACCENT);
                    ui.painter().text(
                        rect.center(),
                        Align2::CENTER_CENTER,
                        "Hc",
                        egui::FontId::new(11.5, theme::bold()),
                        Color32::WHITE,
                    );
                    ui.label(theme::strong("Hutaca", theme::FS_LARGE).color(theme::TEXT));
                    ui.add_space(space::MD);

                    // Workspace menu
                    let ws = dropdown(ui, Some(Icon::Folder), &self.workspace_name(), None, theme::TEXT_WEAK, 0.0);
                    let ws = ws.on_hover_text(self.l("Folder, language, settings", "Thư mục, ngôn ngữ, cài đặt"));
                    egui::Popup::menu(&ws).width(300.0).show(|ui| {
                        widgets::menu_items(ui);
                        if ui.button(self.l("Open folder…  (Ctrl+O)", "Mở thư mục…  (Ctrl+O)")).clicked() {
                            a.push(Action::OpenFolderDialog);
                            ui.close();
                        }
                        // Typed path: works where no folder dialog does (Linux without a desktop portal).
                        let hint = self.l("or type a folder path, Enter", "hoặc gõ đường dẫn thư mục, Enter");
                        let r = ui.add(
                            TextEdit::singleline(&mut self.folder_input)
                                .hint_text(hint)
                                .desired_width(f32::INFINITY)
                                .margin(theme::margin(space::MD, 5.0)),
                        );
                        if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                            a.push(Action::OpenFolder(std::mem::take(&mut self.folder_input).into()));
                            ui.close();
                        }
                        ui.separator();
                        if ui.button(self.l("Reload files and tools", "Tải lại file và công cụ")).clicked() {
                            a.push(Action::Reload);
                            ui.close();
                        }
                        if ui.button(self.l("Edit run configurations", "Sửa cấu hình chạy")).clicked() {
                            a.push(Action::EditLaunchFile);
                            ui.close();
                        }
                        ui.separator();
                        widgets::menu_caption(ui, self.l("Language", "Ngôn ngữ"));
                        if ui.selectable_label(self.lang == Lang::Vi, "Tiếng Việt").clicked() {
                            a.push(Action::SetLang(Lang::Vi));
                            ui.close();
                        }
                        if ui.selectable_label(self.lang == Lang::En, "English").clicked() {
                            a.push(Action::SetLang(Lang::En));
                            ui.close();
                        }
                    });
                    ui.add_space(space::SM);
                    self.run_pill(ui, &mut a);
                    if self.debug.is_some() {
                        self.debug_toolbar(ui, &mut a);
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
                None => (self.l("No configuration", "Chưa có cấu hình").to_string(), None),
            };
            let running = selected.is_some_and(|c| self.is_config_running(&c.name));
            // A green dot while it runs, else what it starts.
            let (icon, icon_color) = match selected {
                Some(_) if running => (Some(Icon::CircleFilled), theme::ACTION_RUN),
                Some(c) => (Some(widgets::config_icon(c.kind)), theme::TEXT_WEAK),
                None => (None, theme::TEXT_WEAK),
            };
            let menu = dropdown(ui, icon, &name, kind.as_deref(), icon_color, 170.0)
                .on_hover_text(self.l("Choose what Run and Debug start", "Chọn cấu hình để Run/Debug"));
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
                        8.0,
                        egui::TextFormat::simple(egui::FontId::proportional(theme::FS_SMALL), theme::TEXT_FAINT),
                    );
                    if ui.selectable_label(i == self.selected_config, job).clicked() {
                        a.push(Action::SelectConfig(i));
                        ui.close();
                    }
                }
                if self.configs.is_empty() {
                    ui.label(
                        RichText::new(self.l("No projects found", "Không tìm thấy project")).color(theme::TEXT_WEAK),
                    );
                }
            });
            widgets::toolbar_divider(ui);
            let has = !self.configs.is_empty();
            let b = size::CONTROL_MD;
            if icons::button_enabled(
                ui,
                has,
                Icon::Run,
                theme::ACTION_RUN,
                b,
                self.l("Run (Ctrl+F5)", "Chạy (Ctrl+F5)"),
            )
            .clicked()
            {
                a.push(Action::Run(self.selected_config));
            }
            if icons::button_enabled(ui, has, Icon::Debug, theme::ACTION_DEBUG, b, "Debug (F5)").clicked() {
                a.push(Action::Debug(self.selected_config));
            }
            let any = running || !self.procs.is_empty() || self.debug.is_some();
            let tip = self.l("Stop all (Shift+F5)", "Dừng tất cả (Shift+F5)");
            if icons::button_enabled(ui, any, Icon::Stop, theme::ACTION_STOP, b, tip).clicked() {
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
                ui.label(RichText::new(self.l("starting…", "đang khởi động…")).color(theme::TEXT_WEAK));
                ui.add_space(space::XS);
                return;
            }
            if paused {
                if icons::button(ui, Icon::Continue, theme::ACTION_STEP, b, self.l("Continue (F5)", "Tiếp tục (F5)"))
                    .clicked()
                {
                    a.push(Action::Continue);
                }
            } else if icons::button(ui, Icon::Pause, theme::ACTION_STEP, b, self.l("Pause", "Tạm dừng")).clicked() {
                a.push(Action::Pause);
            }
            let steps = [
                (Icon::StepOver, self.l("Step over (F10)", "Bước qua (F10)"), Action::StepOver),
                (Icon::StepInto, self.l("Step into (F11)", "Bước vào (F11)"), Action::StepInto),
                (Icon::StepOut, self.l("Step out (Shift+F11)", "Bước ra (Shift+F11)"), Action::StepOut),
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

    /// The two activity bars: the source views on the left, Run and Debug on
    /// the right. Clicking the active icon again hides its side bar.
    fn activity_bar(&mut self, ui: &mut Ui) {
        let frame = Frame::new().fill(theme::BG_ACTIVITY).inner_margin(theme::margin(space::SM, space::MD));
        Panel::left("activity").exact_size(size::ACTIVITY_BAR).resizable(false).frame(frame).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = space::XS;
            let items = [
                (Activity::Explorer, Icon::Files, self.l("Explorer", "Thư mục")),
                (Activity::Search, Icon::Search, self.l("Search (Ctrl+Shift+F)", "Tìm kiếm (Ctrl+Shift+F)")),
                (Activity::Git, Icon::SourceControl, "Git"),
            ];
            let mut chosen = None;
            for (act, icon, tip) in items {
                if activity_button(ui, icon, self.activity == act && self.sidebar_open, Side::Left, tip).clicked() {
                    chosen = Some(act);
                }
            }
            if let Some(c) = chosen {
                self.sidebar_open = !(self.sidebar_open && self.activity == c);
                self.activity = c;
            }
        });
        Panel::right("activity-right").exact_size(size::ACTIVITY_BAR).resizable(false).frame(frame).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = space::XS;
            let tip = self.l("Run & Debug", "Chạy & Debug");
            if activity_button(ui, Icon::RunDebug, self.run_panel_open, Side::Right, tip).clicked() {
                self.run_panel_open = !self.run_panel_open;
            }
        });
    }

    /// A side bar's title row, with its actions on the right.
    fn side_header(&self, ui: &mut Ui, title: &str, settings: bool, reload: bool, a: &mut Vec<Action>) {
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), size::HEADER),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.add_space(space::XS);
                ui.label(widgets::panel_title(title));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = space::XXS;
                    let tip = self.l("Edit .hutaca/launch.toml", "Sửa .hutaca/launch.toml");
                    if settings && icons::button(ui, Icon::Settings, theme::TEXT_WEAK, size::CONTROL_SM, tip).clicked()
                    {
                        a.push(Action::EditLaunchFile);
                    }
                    let tip = self.l("Reload", "Tải lại");
                    if reload && icons::button(ui, Icon::Refresh, theme::TEXT_WEAK, size::CONTROL_SM, tip).clicked() {
                        a.push(Action::Reload);
                    }
                });
            },
        );
    }

    fn side_frame() -> Frame {
        Frame::new()
            .fill(theme::BG_PANEL)
            .inner_margin(Margin { left: 10, right: 10, top: 0, bottom: space::MD as i8 })
            .stroke(Stroke::new(1.0, theme::BORDER))
    }

    /// The left side bar: Explorer, Search or Git.
    fn sidebar(&mut self, ui: &mut Ui) {
        if !self.sidebar_open {
            return;
        }
        let mut a = Vec::new();
        let width = ui.available_width();
        Panel::left("sidebar")
            .default_size((width * 0.2).clamp(180.0, 300.0))
            .min_size(180.0)
            .max_size((width * 0.4).max(200.0))
            .resizable(true)
            .frame(Self::side_frame())
            .show(ui, |ui| {
                let title = match self.activity {
                    Activity::Explorer => self.l("Explorer", "Thư mục"),
                    Activity::Search => self.l("Search", "Tìm kiếm"),
                    Activity::Git => "Git",
                };
                self.side_header(ui, title, false, self.activity != Activity::Search, &mut a);
                ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match self.activity {
                    Activity::Explorer => self.explorer_view(ui, &mut a),
                    Activity::Search => self.search_view(ui, &mut a),
                    Activity::Git => self.git_view(ui, &mut a),
                });
            });
        self.actions.extend(a);
    }

    /// The right side bar: run configurations, call stack, variables,
    /// breakpoints, tools.
    fn run_panel(&mut self, ui: &mut Ui) {
        if !self.run_panel_open {
            return;
        }
        let mut a = Vec::new();
        let width = ui.available_width();
        Panel::right("run-panel")
            .default_size((width * 0.24).clamp(220.0, 340.0))
            .min_size(200.0)
            .max_size((width * 0.45).max(240.0))
            .resizable(true)
            .frame(Self::side_frame())
            .show(ui, |ui| {
                self.side_header(ui, self.l("Run and Debug", "Chạy và Debug"), true, true, &mut a);
                ScrollArea::vertical().id_salt("run-panel").auto_shrink([false, false]).show(ui, |ui| {
                    self.run_view(ui, &mut a);
                });
            });
        self.actions.extend(a);
    }

    fn run_view(&self, ui: &mut Ui, a: &mut Vec<Action>) {
        ui.label(theme::caps(self.l("Configurations", "Cấu hình")));
        ui.add_space(space::XS);
        if let Some(e) = &self.config_error {
            ui.horizontal(|ui| {
                icons::inline(ui, Icon::Error, theme::DANGER, icon_size::SM);
                ui.add(Label::new(RichText::new(e).color(theme::DANGER).size(theme::FS_SMALL)).wrap());
            });
        }
        if self.root.is_none() {
            hint(ui, self.l("Open a folder to find its projects.", "Mở một thư mục để tìm các project."));
            ui.add_space(space::SM);
            let open = self.l("Open folder…", "Mở thư mục…");
            if widgets::button(ui, open, Some(Icon::Folder), Variant::Secondary, false).clicked() {
                a.push(Action::OpenFolderDialog);
            }
        } else if self.configs.is_empty() {
            hint(ui, self.l("No .csproj or package.json found.", "Không thấy .csproj hoặc package.json."));
        }
        ui.spacing_mut().item_spacing.y = space::SM;
        for (i, c) in self.configs.iter().enumerate() {
            self.config_card(ui, i, c, a);
        }
        ui.spacing_mut().item_spacing.y = space::XXS;

        if let Some(d) = &self.debug
            && d.stopped.is_some()
        {
            section(ui, self.l("Call stack", "Call stack"));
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
                        icons::inline(ui, Icon::StackFrame, theme::WARNING, icon_size::SM);
                    } else {
                        ui.add_space(icon_size::SM);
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
            section(ui, self.l("Variables", "Biến"));
            vars_tree(ui, &d.scopes, &mut Vec::new(), a);
        }

        section(ui, self.l("Breakpoints", "Breakpoints"));
        if self.breakpoints.is_empty() {
            hint(ui, self.l("Click left of a line number, or press F9.", "Click bên trái số dòng, hoặc bấm F9."));
        }
        for (path, lines) in &self.breakpoints {
            for &line in lines {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let mut remove = false;
                let r = row(ui, ("bp", path, line), false, |ui| {
                    icons::inline(ui, Icon::Breakpoint, theme::DANGER, icon_size::SM);
                    ui.add(Label::new(RichText::new(&name).color(theme::TEXT)).selectable(false));
                    ui.add(
                        Label::new(
                            RichText::new(format!("{}", line + 1)).color(theme::TEXT_FAINT).size(theme::FS_SMALL),
                        )
                        .selectable(false),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icons::button(ui, Icon::Close, theme::TEXT_FAINT, size::CONTROL_XS, self.l("Remove", "Xoá"))
                            .clicked()
                        {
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

        section(ui, self.l("Tools", "Công cụ"));
        let tool = |ui: &mut Ui, name: &str, what: &str, ok: bool, tip: String| {
            row(ui, ("tool", name), false, |ui| {
                let (icon, color) = if ok { (Icon::Pass, theme::SUCCESS) } else { (Icon::Warning, theme::WARNING) };
                icons::inline(ui, icon, color, icon_size::SM);
                ui.add(
                    Label::new(RichText::new(name).color(if ok { theme::TEXT } else { theme::TEXT_WEAK }))
                        .selectable(false),
                );
                // Right to left: "missing" keeps its place, the detail is cut to what is left.
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !ok {
                        ui.label(
                            RichText::new(self.l("missing", "chưa cài")).color(theme::WARNING).size(theme::FS_SMALL),
                        );
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(
                            Label::new(RichText::new(what).color(theme::TEXT_FAINT).size(theme::FS_SMALL))
                                .truncate()
                                .selectable(false),
                        );
                    });
                });
            })
            .on_hover_text(tip);
        };
        let missing = || {
            self.l("Not installed: run scripts/install-debuggers", "Chưa cài: chạy scripts/install-debuggers")
                .to_string()
        };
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
    }

    fn config_card(&self, ui: &mut Ui, i: usize, c: &hutaca_core::RunConfig, a: &mut Vec<Action>) {
        let selected = i == self.selected_config;
        let running = self.is_config_running(&c.name)
            || (c.kind == ConfigKind::Compound && c.members.iter().any(|m| self.is_config_running(m)));
        let resp = ui
            .scope_builder(UiBuilder::new().id_salt(("card", i)).sense(Sense::click()), |ui| {
                let hovered = ui.response().hovered();
                widgets::card_frame(selected, hovered).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let text_width = (ui.available_width() - 60.0).max(60.0);
                        ui.vertical(|ui| {
                            ui.set_max_width(text_width);
                            ui.spacing_mut().item_spacing.y = space::XXS;
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = space::SM;
                                if running {
                                    dot(ui, theme::ACTION_RUN);
                                }
                                ui.add(
                                    Label::new(theme::strong(&c.name, theme::FS_UI + 0.5).color(theme::TEXT))
                                        .truncate()
                                        .selectable(false),
                                );
                                ui.add(
                                    Label::new(
                                        RichText::new(c.kind.label()).size(theme::FS_SMALL).color(theme::TEXT_FAINT),
                                    )
                                    .selectable(false),
                                );
                            });
                            ui.add(
                                Label::new(
                                    RichText::new(c.summary())
                                        .monospace()
                                        .size(theme::FS_SMALL)
                                        .color(theme::TEXT_WEAK),
                                )
                                .truncate()
                                .selectable(false),
                            );
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            let b = size::CONTROL_MD + 2.0;
                            if icons::button(ui, Icon::Debug, theme::ACTION_DEBUG, b, "Debug").clicked() {
                                a.push(Action::Debug(i));
                            }
                            if running {
                                if icons::button(ui, Icon::Stop, theme::ACTION_STOP, b, self.l("Stop", "Dừng"))
                                    .clicked()
                                {
                                    a.push(Action::StopConfig(i));
                                }
                            } else if icons::button(ui, Icon::Run, theme::ACTION_RUN, b, self.l("Run", "Chạy"))
                                .clicked()
                            {
                                a.push(Action::Run(i));
                            }
                        });
                    });
                });
            })
            .response;
        if resp.clicked() {
            a.push(Action::SelectConfig(i));
        }
        if resp.double_clicked() {
            a.push(Action::Run(i));
        }
    }

    fn explorer_view(&mut self, ui: &mut Ui, a: &mut Vec<Action>) {
        ui.label(theme::caps(&self.workspace_name()));
        ui.add_space(space::XXS);
        let Some(tree) = &self.tree else {
            let open = self.l("Open folder…", "Mở thư mục…");
            widgets::empty_state(ui, Icon::Folder, self.l("No folder open.", "Chưa mở thư mục."), |ui| {
                if widgets::button(ui, open, None, Variant::Secondary, false).clicked() {
                    a.push(Action::OpenFolderDialog);
                }
            });
            return;
        };
        ui.spacing_mut().item_spacing.y = 0.0;
        let active = self.active_doc().map(|d| d.path.clone());
        let mut toggled = Vec::new();
        for child in &tree.children {
            tree_node(ui, child, 0, &self.expanded, &mut toggled, active.as_deref(), a);
        }
        for p in toggled {
            if !self.expanded.remove(&p) {
                self.expanded.insert(p);
            }
        }
    }

    fn search_view(&mut self, ui: &mut Ui, a: &mut Vec<Action>) {
        let hint = self.l("Find in files", "Tìm trong các file");
        let case_tip = self.l("Match case", "Phân biệt hoa thường");
        // Right to left: the toggle first, then the field takes what is left,
        // so the row never asks the panel to grow.
        let row = vec2(ui.available_width(), ui.spacing().interact_size.y + 4.0);
        ui.allocate_ui_with_layout(row, Layout::right_to_left(Align::Center), |ui| {
            let case = self.search.case_sensitive;
            let color = if case { theme::ACCENT } else { theme::TEXT_WEAK };
            let r = icons::button(ui, Icon::CaseSensitive, color, size::CONTROL_MD, case_tip);
            if case {
                ui.painter().rect_stroke(
                    r.rect,
                    radius::BASE,
                    Stroke::new(1.0, theme::ACCENT),
                    egui::StrokeKind::Inside,
                );
            }
            if r.clicked() {
                self.search.case_sensitive = !case;
            }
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
                RichText::new(format!("{} {} «{q}»", self.search.hits.len(), self.l("results for", "kết quả cho")))
                    .color(theme::TEXT_WEAK)
                    .size(theme::FS_SMALL),
            );
        }
        let mut last: Option<&Path> = None;
        for hit in &self.search.hits {
            if last != Some(&hit.path) {
                ui.add_space(space::XS);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = space::XS;
                    widgets::file_icon(ui, hutaca_core::Language::from_path(&hit.path));
                    ui.label(RichText::new(rel(self, &hit.path)).color(theme::TEXT).size(theme::FS_SMALL));
                });
                last = Some(&hit.path);
            }
            let text = mono(format!("{:>4}  {}", hit.line + 1, hit.text), theme::TEXT);
            if ui.add(Label::new(text).truncate().sense(Sense::click())).clicked() {
                a.push(Action::OpenFile(hit.path.clone(), Some((hit.line, hit.column))));
            }
        }
    }

    fn git_view(&self, ui: &mut Ui, a: &mut Vec<Action>) {
        let Some(g) = &self.git else {
            widgets::empty_state(
                ui,
                Icon::SourceControl,
                self.l("Not a git repository", "Không phải git repository"),
                |_| {},
            );
            return;
        };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::SM;
            icons::inline(ui, Icon::GitBranch, theme::TEXT_WEAK, icon_size::MD);
            ui.label(theme::strong(&g.branch, theme::FS_LARGE));
            if g.ahead > 0 {
                icons::inline(ui, Icon::ArrowUp, theme::TEXT_WEAK, icon_size::SM);
                ui.label(RichText::new(g.ahead.to_string()).color(theme::TEXT_WEAK));
            }
            if g.behind > 0 {
                icons::inline(ui, Icon::ArrowDown, theme::TEXT_WEAK, icon_size::SM);
                ui.label(RichText::new(g.behind.to_string()).color(theme::TEXT_WEAK));
            }
        });
        section(ui, self.l("Changes", "Thay đổi"));
        if g.changes.is_empty() {
            hint(ui, self.l("No changes", "Không có thay đổi"));
        }
        for (status, path) in &g.changes {
            ui.horizontal(|ui| {
                let color = match status.as_str() {
                    "M" | "MM" | "AM" => theme::WARNING,
                    "A" | "??" => theme::SUCCESS,
                    "D" => theme::DANGER,
                    _ => theme::TEXT_WEAK,
                };
                widgets::file_icon(ui, hutaca_core::Language::from_path(Path::new(path)));
                ui.label(mono(format!("{status:>2}"), color));
                if ui.add(Label::new(mono(path, theme::TEXT)).truncate().sense(Sense::click())).clicked()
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
        // While debugging the bar turns accent, as a mode indicator.
        let (bg, fg) = if debugging { (theme::ACCENT, theme::ON_ACCENT) } else { (theme::BG_STATUS, theme::TEXT_WEAK) };
        Panel::bottom("status")
            .exact_size(size::STATUS_BAR)
            .resizable(false)
            .frame(
                Frame::new()
                    .fill(bg)
                    .inner_margin(theme::margin(space::XS, 0.0))
                    .stroke(Stroke::new(1.0, theme::BORDER)),
            )
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let item = |ui: &mut Ui, icon: Option<Icon>, text: &str, tip: &str| {
                        widgets::status_item(ui, icon, text, fg, tip)
                    };
                    if let Some(g) = &self.git {
                        let mut text = g.branch.clone();
                        if !g.changes.is_empty() {
                            text.push('*');
                        }
                        if item(ui, Some(Icon::GitBranch), &text, "Git").clicked() {
                            self.activity = Activity::Git;
                            self.sidebar_open = true;
                        }
                        if g.ahead > 0 {
                            item(ui, Some(Icon::ArrowUp), &g.ahead.to_string(), "");
                        }
                        if g.behind > 0 {
                            item(ui, Some(Icon::ArrowDown), &g.behind.to_string(), "");
                        }
                    }
                    let problems = self.all_problems();
                    let errors = problems.iter().filter(|p| matches!(p.severity, Severity::Error)).count();
                    let warnings = problems.iter().filter(|p| matches!(p.severity, Severity::Warning)).count();
                    let tip = self.l("Problems", "Lỗi");
                    let e = item(ui, Some(Icon::Error), &errors.to_string(), tip);
                    let w = item(ui, Some(Icon::Warning), &warnings.to_string(), tip);
                    if e.clicked() || w.clicked() {
                        a.push(Action::ShowBottom(BottomTab::Problems));
                    }
                    if let Some(d) = &self.debug {
                        let state = if d.starting {
                            self.l("starting debugger…", "đang khởi động debugger…").to_string()
                        } else if let Some(s) = &d.stopped {
                            format!("{}: {}", self.l("Paused", "Tạm dừng"), s.reason)
                        } else {
                            self.l("Debugging", "Đang debug").to_string()
                        };
                        let icon = if d.stopped.is_some() { Icon::Pause } else { Icon::Debug };
                        item(ui, Some(icon), &state, "");
                    } else {
                        let mut running: Vec<&str> = self.procs.values().map(|p| p.config.as_str()).collect();
                        running.sort_unstable();
                        running.dedup();
                        if !running.is_empty()
                            && item(ui, Some(Icon::Run), &running.join(", "), self.l("Running", "Đang chạy")).clicked()
                        {
                            a.push(Action::ShowBottom(BottomTab::Output));
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        let Some(d) = self.active_doc() else { return };
                        let family = d.lang.family();
                        let lang = d.lang.name();
                        let (line, col) = (d.cursor.0 + 1, d.cursor.1 + 1);
                        if let Some((text, ok)) = self.lsp_label(family) {
                            let icon = if ok { Icon::Check } else { Icon::CircleOutline };
                            item(ui, Some(icon), &text, self.l("Language server", "Language server"));
                        }
                        item(ui, None, lang, "");
                        item(ui, None, "UTF-8", "");
                        let pos = format!("{} {line}, {} {col}", self.l("Ln", "Dòng"), self.l("Col", "Cột"));
                        if item(ui, None, &pos, "").clicked() {
                            a.push(Action::QuickOpen);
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
            .frame(
                Frame::new()
                    .fill(theme::BG_EDITOR)
                    .inner_margin(Margin {
                        left: space::LG as i8,
                        right: space::MD as i8,
                        top: 0,
                        bottom: space::XS as i8,
                    })
                    .stroke(Stroke::new(1.0, theme::BORDER)),
            )
            .show(ui, |ui| {
                // Keep the panel's size; with little output it would shrink to fit.
                ui.set_min_height(ui.available_height());
                let header_h = size::HEADER;
                let (header, _) = ui.allocate_exact_size(vec2(ui.available_width(), header_h), Sense::hover());
                let mut header_ui =
                    ui.new_child(UiBuilder::new().max_rect(header).layout(Layout::left_to_right(Align::Center)));
                self.bottom_header(&mut header_ui, problems, &mut a);
                ui.painter().hline(
                    (header.left() - space::LG)..=(header.right() + space::MD),
                    header.bottom(),
                    Stroke::new(1.0, theme::BORDER),
                );
                ui.add_space(space::XS);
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
        ui.spacing_mut().item_spacing.x = space::XL + 2.0;
        let tabs = [
            (BottomTab::Output, self.l("Output", "Output")),
            (BottomTab::Terminal, self.l("Terminal", "Terminal")),
            (BottomTab::Problems, self.l("Problems", "Problems")),
        ];
        for (tab, label) in tabs {
            let count = (tab == BottomTab::Problems && problems > 0)
                .then(|| (problems.to_string(), if self.has_errors() { theme::DANGER } else { theme::WARNING }));
            if widgets::panel_tab(ui, label, self.bottom_tab == tab, count).clicked() {
                a.push(Action::ShowBottom(tab));
            }
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = space::XXS;
            let b = size::CONTROL_SM;
            match self.bottom_tab {
                BottomTab::Terminal => {
                    if !self.terminals.is_empty()
                        && icons::button(ui, Icon::Trash, theme::TEXT_WEAK, b, self.l("Kill terminal", "Đóng terminal"))
                            .clicked()
                    {
                        a.push(Action::CloseTerminal(self.active_terminal));
                    }
                    if icons::button(ui, Icon::ClearAll, theme::TEXT_WEAK, b, self.l("Clear", "Xoá")).clicked() {
                        a.push(Action::ClearOutput);
                    }
                    if icons::button(ui, Icon::Add, theme::TEXT_WEAK, b, self.l("New terminal", "Terminal mới"))
                        .clicked()
                    {
                        a.push(Action::NewTerminal);
                    }
                    ui.add_space(space::SM);
                    // One chip per shell, newest on the right.
                    for i in (0..self.terminals.len()).rev() {
                        if let Some(act) = self.terminal_chip(ui, i) {
                            a.push(act);
                        }
                    }
                }
                BottomTab::Output => {
                    if icons::button(ui, Icon::ClearAll, theme::TEXT_WEAK, b, self.l("Clear", "Xoá")).clicked() {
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
        let chip = vec2(galley.size().x + 52.0, size::CONTROL_SM + 2.0);
        let (rect, r) = ui.allocate_exact_size(chip, Sense::click());
        let close_rect = Rect::from_center_size(
            egui::pos2(rect.right() - 13.0, rect.center().y),
            vec2(size::CONTROL_XS - 2.0, size::CONTROL_XS - 2.0),
        );
        let pointer = ui.input(|i| i.pointer.hover_pos());
        let over_close = r.hovered() && pointer.is_some_and(|p| close_rect.contains(p));
        let painter = ui.painter();
        if active {
            painter.rect_filled(rect, radius::BASE, theme::BG_ACTIVE);
        } else if r.hovered() {
            painter.rect_filled(rect, radius::BASE, theme::BG_HOVER);
        }
        icons::paint_sized(
            painter,
            Icon::Terminal,
            egui::pos2(rect.left() + 13.0, rect.center().y),
            icon_size::SM,
            if alive { if active { theme::ACCENT } else { theme::TEXT_WEAK } } else { theme::TEXT_DISABLED },
        );
        painter.galley(egui::pos2(rect.left() + 25.0, rect.center().y - galley.size().y / 2.0), galley, theme::TEXT);
        if r.hovered() || active {
            if over_close {
                painter.rect_filled(close_rect, radius::SMALL, theme::BG_CARD_HOVER);
            }
            icons::paint_sized(painter, Icon::Close, close_rect.center(), icon_size::SM, theme::TEXT_WEAK);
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
            ui.add_space(space::XS);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = space::XS;
                ui.label(RichText::new(self.l("Press", "Bấm")).color(theme::TEXT_FAINT));
                icons::inline(ui, Icon::Run, theme::ACTION_RUN, icon_size::MD);
                ui.label(RichText::new(self.l("Run or", "Run hoặc")).color(theme::TEXT_FAINT));
                icons::inline(ui, Icon::Debug, theme::ACTION_DEBUG, icon_size::MD);
                ui.label(
                    RichText::new(
                        self.l(
                            "Debug (F5) to run the selected configuration.",
                            "Debug (F5) để chạy cấu hình đang chọn.",
                        ),
                    )
                    .color(theme::TEXT_FAINT),
                );
            });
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
                    let color = if line.err { theme::DANGER_TEXT } else { theme::TEXT };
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
            let new = self.l("New terminal", "Terminal mới");
            widgets::empty_state(ui, Icon::Terminal, self.l("No terminal open.", "Chưa mở terminal nào."), |ui| {
                if widgets::button(ui, new, Some(Icon::Add), Variant::Secondary, false).clicked() {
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
            ui.add_space(space::XS);
            ui.horizontal(|ui| {
                icons::inline(ui, Icon::Pass, theme::SUCCESS, icon_size::MD);
                ui.label(RichText::new(self.l("No problems.", "Không có lỗi.")).color(theme::TEXT_FAINT));
            });
            return;
        }
        ScrollArea::vertical().id_salt("problems").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (n, p) in problems.into_iter().enumerate() {
                let (icon, color) = match p.severity {
                    Severity::Error => (Icon::Error, theme::DANGER),
                    Severity::Warning => (Icon::Warning, theme::WARNING),
                    Severity::Info => (Icon::Info, theme::INFO),
                };
                let r = row(ui, ("problem", n), false, |ui| {
                    icons::inline(ui, icon, color, icon_size::MD);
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
        egui::CentralPanel::no_frame().show(ui, |ui| {
            Frame::new().fill(theme::BG_EDITOR).show(ui, |ui| {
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
                            ui.spacing_mut().item_spacing.x = space::XXS;
                            let last = crumbs.len().saturating_sub(1);
                            for (n, c) in crumbs.iter().enumerate() {
                                if n > 0 {
                                    icons::inline(ui, Icon::ChevronRight, theme::TEXT_FAINT, icon_size::SM);
                                }
                                if n == last {
                                    widgets::file_icon(ui, self.docs[i].lang);
                                }
                                let color = if n == last { theme::TEXT_WEAK } else { theme::TEXT_FAINT };
                                ui.label(RichText::new(c).color(color).size(theme::FS_SMALL));
                            }
                        });
                    });
                }
                let Some(i) = self.active else { return };
                if self.find.open {
                    self.refresh_find();
                    self.find_bar(ui, &mut a);
                }
                let path = self.docs[i].path.clone();
                let problems: Vec<hutaca_core::Problem> = self.problems_for(&path).into_iter().cloned().collect();
                let problem_refs: Vec<&hutaca_core::Problem> = problems.iter().collect();
                let bps = self.breakpoints.get(&path).cloned();
                let debug_line = self.debug_location().filter(|(p, _)| *p == path).map(|(_, l)| l);
                let labels = (
                    self.l("Show callers   Ctrl+F12", "Hàm nào gọi hàm này   Ctrl+F12").to_string(),
                    self.l("Go to definition   F12", "Đi tới định nghĩa   F12").to_string(),
                );
                let (matches, current_match) =
                    if self.find.open { (&self.find.matches[..], self.find.current) } else { (&[][..], None) };
                let state = EditorState {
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
        let hint = self.l("Find in file", "Tìm trong file").to_string();
        let count = match (self.find.current, self.find.matches.len()) {
            (_, 0) if self.find.query.is_empty() => String::new(),
            (_, 0) => self.l("No results", "Không thấy").to_string(),
            (Some(c), n) if n >= crate::app::FIND_LIMIT => format!("{}/{n}+", c + 1),
            (Some(c), n) => format!("{}/{n}", c + 1),
            (None, n) => n.to_string(),
        };
        let tips = (
            self.l("Match case", "Phân biệt hoa thường").to_string(),
            self.l("Previous   Shift+Enter", "Kết quả trước   Shift+Enter").to_string(),
            self.l("Next   Enter", "Kết quả sau   Enter").to_string(),
            self.l("Close   Esc", "Đóng   Esc").to_string(),
        );
        Frame::new().inner_margin(Margin { left: 28, right: 12, top: 0, bottom: 6 }).show(ui, |ui| {
            ui.horizontal(|ui| {
                let field = ui.add(
                    TextEdit::singleline(&mut self.find.query)
                        .id(Id::unique("hutaca-find-field"))
                        .hint_text(hint)
                        .font(theme::code_font())
                        .desired_width(280.0),
                );
                if std::mem::take(&mut self.find.focus) {
                    field.request_focus();
                }
                // Enter takes the focus from a single-line field; give it back.
                if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    a.push(if ui.input(|i| i.modifiers.shift) { Action::FindPrevious } else { Action::FindNext });
                    field.request_focus();
                }
                ui.label(RichText::new(count).color(theme::TEXT_WEAK).size(theme::FS_SMALL));
                let b = size::CONTROL_SM;
                let case = self.find.case_sensitive;
                let r = icons::button(
                    ui,
                    Icon::CaseSensitive,
                    if case { theme::ACCENT } else { theme::TEXT_WEAK },
                    b,
                    &tips.0,
                );
                if case {
                    ui.painter().rect_stroke(
                        r.rect,
                        radius::BASE,
                        Stroke::new(1.0, theme::ACCENT),
                        egui::StrokeKind::Inside,
                    );
                }
                if r.clicked() {
                    self.find.case_sensitive = !case;
                }
                let any = !self.find.matches.is_empty();
                if icons::button_enabled(ui, any, Icon::ArrowUp, theme::TEXT_WEAK, b, &tips.1).clicked() {
                    a.push(Action::FindPrevious);
                }
                if icons::button_enabled(ui, any, Icon::ArrowDown, theme::TEXT_WEAK, b, &tips.2).clicked() {
                    a.push(Action::FindNext);
                }
                if icons::button(ui, Icon::Close, theme::TEXT_WEAK, b, &tips.3).clicked() {
                    a.push(Action::CloseFind);
                }
            });
        });
    }

    fn tabs(&self, ui: &mut Ui, a: &mut Vec<Action>) {
        let strip = Frame::new().fill(theme::BG_PANEL).show(ui, |ui| {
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
                            let icon_w = icon_size::MD + space::XS;
                            let w = space::LG + icon_w + space::XS + name.size().x + 30.0;
                            let (rect, r) = ui.allocate_exact_size(vec2(w, size::HEADER), Sense::click());
                            let painter = ui.painter();
                            if active {
                                painter.rect_filled(rect, 0.0, theme::BG_EDITOR);
                                painter.hline(rect.x_range(), rect.top() + 1.0, Stroke::new(2.0, theme::ACCENT));
                            } else if r.hovered() {
                                painter.rect_filled(rect, 0.0, theme::BG_HOVER);
                            }
                            painter.vline(rect.right() - 0.5, rect.y_range(), Stroke::new(1.0, theme::BORDER));
                            let mut x = rect.left() + space::LG;
                            widgets::paint_file_icon(painter, d.lang, egui::pos2(x + icon_w / 2.0, rect.center().y));
                            x += icon_w + space::XS;
                            painter.galley(egui::pos2(x, rect.center().y - name.size().y / 2.0), name, theme::TEXT);
                            let close = Rect::from_center_size(
                                egui::pos2(rect.right() - 15.0, rect.center().y),
                                vec2(size::CONTROL_XS, size::CONTROL_XS),
                            );
                            let over_close = r.hover_pos().is_some_and(|p| close.contains(p));
                            if over_close {
                                painter.rect_filled(close, radius::SMALL, theme::BG_CARD_HOVER);
                            }
                            // An unsaved file shows a dot where the close button goes.
                            if d.is_dirty() && !over_close {
                                icons::paint_sized(
                                    painter,
                                    Icon::CircleFilled,
                                    close.center(),
                                    icon_size::SM,
                                    theme::TEXT_WEAK,
                                );
                            } else if active || r.hovered() {
                                icons::paint_sized(
                                    painter,
                                    Icon::Close,
                                    close.center(),
                                    icon_size::SM,
                                    theme::TEXT_WEAK,
                                );
                            }
                            if r.clicked() {
                                a.push(if over_close { Action::CloseTab(i) } else { Action::ActivateTab(i) });
                            }
                            if r.middle_clicked() {
                                a.push(Action::CloseTab(i));
                            }
                            r.on_hover_text(rel(self, &d.path));
                        }
                    });
                });
        });
        let r = strip.response.rect;
        ui.painter().hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, theme::BORDER));
    }

    fn welcome(&self, ui: &mut Ui, a: &mut Vec<Action>) {
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() * 0.22);
            ui.label(theme::strong("Hutaca IDE", theme::FS_DISPLAY).color(theme::TEXT));
            ui.label(
                RichText::new(self.l("Light, fast: open, run, debug.", "Nhẹ, nhanh: mở, chạy, debug."))
                    .color(theme::TEXT_WEAK),
            );
            ui.add_space(space::XL + space::XS);
            if self.root.is_none()
                && widgets::button(
                    ui,
                    self.l("Open folder…", "Mở thư mục…"),
                    Some(Icon::Folder),
                    Variant::Primary,
                    true,
                )
                .clicked()
            {
                a.push(Action::OpenFolderDialog);
            }
            ui.add_space(space::XL);
            let keys = [
                ("Ctrl+P", self.l("Open file", "Mở file")),
                ("F5", self.l("Debug / continue", "Debug / tiếp tục")),
                ("Ctrl+F5", self.l("Run", "Chạy")),
                ("Ctrl+F12", self.l("Who calls this function?", "Hàm nào gọi hàm này?")),
                ("F12", self.l("Go to definition", "Đi tới định nghĩa")),
                ("F9", self.l("Toggle breakpoint", "Bật/tắt breakpoint")),
                ("Ctrl+F", self.l("Find in file", "Tìm trong file")),
                ("Ctrl+Shift+F", self.l("Search in all files", "Tìm trong mọi file")),
            ];
            // A grid isn't centred by vertical_centered; give it a centred column of its own.
            let w = 360.0_f32.min(ui.available_width());
            ui.allocate_ui_with_layout(vec2(w, 0.0), Layout::top_down(Align::Min), |ui| {
                egui::Grid::new("keys").num_columns(2).spacing(vec2(space::XL + space::XS, space::MD)).show(ui, |ui| {
                    for (k, t) in keys {
                        ui.label(RichText::new(t).color(theme::TEXT_WEAK));
                        widgets::shortcut(ui, k);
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
        self.confirm_popup(ctx);
        self.quit_popup(ctx);
    }

    fn quit_popup(&mut self, ctx: &egui::Context) {
        if !self.confirm_quit {
            return;
        }
        let dirty: Vec<String> = self.docs.iter().filter(|d| d.is_dirty()).map(|d| d.file_name()).collect();
        let (title, save, discard, cancel) = match self.lang {
            Lang::Vi => (format!("{} file chưa lưu. Lưu trước khi thoát?", dirty.len()), "Lưu hết", "Không lưu", "Huỷ"),
            Lang::En => {
                (format!("{} unsaved files. Save before quitting?", dirty.len()), "Save all", "Don't save", "Cancel")
            }
        };
        let mut choice = None;
        let modal = egui::Modal::new(Id::unique("confirm-quit")).show(ctx, |ui| {
            ui.label(theme::strong(title, theme::FS_TITLE));
            ui.add_space(6.0);
            for name in &dirty {
                ui.label(mono(name, theme::TEXT_WEAK));
            }
            ui.add_space(space::LG + space::XXS);
            ui.horizontal(|ui| {
                if widgets::button(ui, save, None, Variant::Primary, false).clicked() {
                    choice = Some(0);
                }
                if widgets::button(ui, discard, None, Variant::Danger, false).clicked() {
                    choice = Some(1);
                }
                if widgets::button(ui, cancel, None, Variant::Secondary, false).clicked() {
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
            ListKind::Callers => format!(
                "{} {}",
                match self.lang {
                    Lang::Vi => "Hàm gọi",
                    Lang::En => "Callers of",
                },
                list.symbol
            ),
            ListKind::Definitions => format!(
                "{} {}",
                match self.lang {
                    Lang::Vi => "Định nghĩa",
                    Lang::En => "Definition of",
                },
                list.symbol
            ),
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
        let kind = list.kind;
        egui::Window::new(theme::strong(title, theme::FS_LARGE))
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
                        ui.label(
                            RichText::new(match self.lang {
                                Lang::Vi => "Đang tìm…",
                                Lang::En => "Searching…",
                            })
                            .color(theme::TEXT_WEAK),
                        );
                    });
                    return;
                }
                if let Some(e) = &list.error {
                    ui.horizontal(|ui| {
                        icons::inline(ui, Icon::Error, theme::DANGER, icon_size::MD);
                        ui.label(RichText::new(e).color(theme::DANGER));
                    });
                }
                let via = match list.via {
                    "LSP" => "language server",
                    _ => match self.lang {
                        Lang::Vi => "tìm theo text (không có language server)",
                        Lang::En => "text search (no language server)",
                    },
                };
                ui.label(
                    RichText::new(format!("{} · {via}", list.items.len()))
                        .color(theme::TEXT_FAINT)
                        .size(theme::FS_SMALL),
                );
                if list.items.is_empty() {
                    ui.label(mono(
                        match (self.lang, list.kind) {
                            (Lang::Vi, ListKind::Callers) => "Không thấy chỗ nào gọi.",
                            (Lang::En, ListKind::Callers) => "No callers found.",
                            (Lang::Vi, _) => "Không thấy định nghĩa.",
                            (Lang::En, _) => "No definition found.",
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
                                        ui.spacing_mut().item_spacing.y = space::XXS;
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = space::SM;
                                            let icon = match kind {
                                                ListKind::Callers => Icon::CallIncoming,
                                                ListKind::Definitions => Icon::SymbolMethod,
                                            };
                                            icons::inline(ui, icon, theme::INFO, icon_size::MD);
                                            let caller = if site.caller.is_empty() {
                                                "—".to_string()
                                            } else {
                                                site.caller.clone()
                                            };
                                            ui.add(
                                                Label::new(theme::strong(caller, theme::FS_UI).color(theme::INFO))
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
                                                    .size(theme::FS_MONO_UI)
                                                    .color(theme::TEXT_WEAK),
                                            )
                                            .truncate()
                                            .selectable(false),
                                        );
                                    });
                                if selected {
                                    let r = frame.response.rect;
                                    widgets::selection_bar(
                                        ui,
                                        Rect::from_min_size(
                                            r.left_top() + vec2(0.0, space::SM),
                                            vec2(2.0, r.height() - 2.0 * space::SM),
                                        ),
                                    );
                                }
                            })
                            .response;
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
        let hint = match self.lang {
            Lang::Vi => "Gõ tên file…",
            Lang::En => "Type a file name…",
        };
        let modal = egui::Modal::new(Id::unique("quick-open")).show(ctx, |ui| {
            ui.set_width(620.0);
            let r = ui.add(
                TextEdit::singleline(&mut q.query)
                    .hint_text(hint)
                    .desired_width(f32::INFINITY)
                    .margin(theme::margin(10.0, 7.0))
                    .font(egui::FontId::proportional(theme::FS_LARGE)),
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
                    let resp = row(ui, ("qo", i), i == q.selected, |ui| {
                        widgets::file_icon(ui, lang);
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

    fn confirm_popup(&mut self, ctx: &egui::Context) {
        let Some(i) = self.confirm_close else { return };
        let Some(name) = self.docs.get(i).map(|d| d.file_name()) else {
            self.confirm_close = None;
            return;
        };
        let mut choice = None;
        let (title, save, discard, cancel) = match self.lang {
            Lang::Vi => (format!("Lưu thay đổi của {name}?"), "Lưu", "Không lưu", "Huỷ"),
            Lang::En => (format!("Save changes to {name}?"), "Save", "Don't save", "Cancel"),
        };
        let modal = egui::Modal::new(Id::unique("confirm-close")).show(ctx, |ui| {
            ui.label(theme::strong(title, theme::FS_TITLE));
            ui.add_space(space::LG + space::XXS);
            ui.horizontal(|ui| {
                if widgets::button(ui, save, None, Variant::Primary, false).clicked() {
                    choice = Some(0);
                }
                if widgets::button(ui, discard, None, Variant::Danger, false).clicked() {
                    choice = Some(1);
                }
                if widgets::button(ui, cancel, None, Variant::Secondary, false).clicked() {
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
                widgets::floating_frame().inner_margin(Margin { left: 12, right: 14, top: 10, bottom: 10 }).show(
                    ui,
                    |ui| {
                        ui.set_max_width(420.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = space::MD;
                            icons::inline(ui, Icon::Info, theme::ACCENT, icon_size::MD);
                            ui.add(Label::new(RichText::new(text.as_str()).color(theme::TEXT)).wrap());
                        });
                    },
                );
            },
        );
        ctx.request_repaint_after(left);
    }
}

fn tree_node(
    ui: &mut Ui,
    node: &TreeNode,
    depth: usize,
    expanded: &std::collections::BTreeSet<std::path::PathBuf>,
    toggled: &mut Vec<std::path::PathBuf>,
    active: Option<&Path>,
    a: &mut Vec<Action>,
) {
    let indent = depth as f32 * size::TREE_INDENT;
    if node.is_dir {
        let open = expanded.contains(&node.path);
        let r = row(ui, ("dir", &node.path), false, |ui| {
            ui.spacing_mut().item_spacing.x = space::XS;
            ui.add_space(indent);
            let chevron = if open { Icon::ChevronDown } else { Icon::ChevronRight };
            icons::inline(ui, chevron, theme::TEXT_WEAK, icon_size::MD);
            widgets::folder_icon(ui, open);
            ui.add(Label::new(RichText::new(&node.name).color(theme::TEXT)).truncate().selectable(false));
        });
        if r.clicked() {
            toggled.push(node.path.clone());
        }
        if open {
            for c in &node.children {
                tree_node(ui, c, depth + 1, expanded, toggled, active, a);
            }
        }
    } else {
        let is_active = active == Some(node.path.as_path());
        let r = row(ui, ("file", &node.path), is_active, |ui| {
            ui.spacing_mut().item_spacing.x = space::XS;
            ui.add_space(indent + icon_size::MD + space::XS);
            widgets::file_icon(ui, hutaca_core::Language::from_path(&node.path));
            let color = if is_active { theme::TEXT } else { theme::TEXT_WEAK };
            ui.add(Label::new(RichText::new(&node.name).color(color)).truncate().selectable(false));
        });
        if r.clicked() {
            a.push(Action::OpenFile(node.path.clone(), None));
        }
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
                    ui.add(egui::Spinner::new().size(icon_size::SM));
                }
            });
            if r.body_returned.is_some() && n.children.is_none() && !n.loading {
                a.push(Action::ExpandVariable(path.clone()));
            }
        } else {
            ui.horizontal(|ui| {
                ui.add_space(space::XL + space::XXS);
                ui.label(mono(&n.var.name, theme::INFO));
                ui.label(mono("=", theme::TEXT_WEAK));
                ui.add(Label::new(mono(&n.var.value, theme::TEXT)).truncate()).on_hover_text(&n.var.type_name);
            });
        }
        path.pop();
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Left,
    Right,
}

/// An activity bar icon: brighter when its side bar is open, with the accent
/// bar on the window's edge.
fn activity_button(ui: &mut Ui, icon: Icon, selected: bool, side: Side, tip: &str) -> egui::Response {
    let color = if selected { theme::TEXT } else { theme::TEXT_WEAK };
    let r = icons::button(ui, icon, color, size::CONTROL_XL, tip);
    if selected {
        let x = match side {
            Side::Left => r.rect.left() - space::SM,
            Side::Right => r.rect.right() + space::SM - 2.0,
        };
        let bar =
            Rect::from_min_size(egui::pos2(x, r.rect.top() + space::SM), vec2(2.0, r.rect.height() - 2.0 * space::SM));
        widgets::selection_bar(ui, bar);
    }
    r
}
