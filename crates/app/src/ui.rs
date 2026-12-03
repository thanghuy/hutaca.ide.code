//! Drawing. Reads the state, queues [`Action`]s; nothing here changes the
//! state directly except text being typed.

use std::path::Path;
use std::time::Duration;

use egui::{
    Align, Align2, Color32, CornerRadius, Frame, Id, Key, KeyboardShortcut, Label, Layout, Margin, Modifiers, Panel,
    RichText, ScrollArea, Sense, Stroke, TextEdit, Ui, UiBuilder, vec2,
};
use hutaca_core::lang::Family;
use hutaca_core::workspace::{TreeNode, breadcrumb};
use hutaca_core::{ConfigKind, Severity};

use crate::app::{Action, Activity, BottomTab, HutacaApp, Lang, ListKind, VarNode};
use crate::editor::{self, EditorAction, EditorState};
use crate::icons::{self, Icon};
use crate::theme;

fn section(ui: &mut Ui, text: &str) {
    ui.add_space(6.0);
    ui.label(RichText::new(text.to_uppercase()).size(11.5).color(theme::TEXT_WEAK).extra_letter_spacing(0.8));
    ui.add_space(2.0);
}

fn mono(text: impl Into<String>, color: Color32) -> RichText {
    RichText::new(text).monospace().color(color)
}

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
        self.poll();
        self.shortcuts(&ctx);
        self.titlebar(ui);
        self.activity_bar(ui);
        self.sidebar(ui);
        self.bottom_panel(ui);
        self.central(ui);
        self.popups(&ctx);
        self.toast_view(&ctx);
        self.apply_actions();
    }

    // ----- Keyboard -----------------------------------------------------------

    fn shortcuts(&mut self, ctx: &egui::Context) {
        let popup_open = self.list.is_some() || self.quick_open.is_some() || self.confirm_close.is_some();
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
            if i.consume_shortcut(&shortcut(Modifiers::COMMAND, Key::S)) {
                a.push(Action::SaveActive);
            }
            if i.consume_shortcut(&shortcut(Modifiers::COMMAND, Key::P)) {
                a.push(Action::QuickOpen);
            }
            if i.consume_shortcut(&shortcut(Modifiers::COMMAND, Key::W))
                && let Some(t) = self.active
            {
                a.push(Action::CloseTab(t));
            }
            if i.consume_shortcut(&shortcut(Modifiers::COMMAND | Modifiers::SHIFT, Key::F)) {
                self.activity = Activity::Search;
                self.sidebar_open = true;
                self.focus_search = true;
            }
            // After Ctrl+Shift+F: a shortcut without Shift also matches with it.
            if i.consume_shortcut(&shortcut(Modifiers::COMMAND, Key::F)) {
                a.push(Action::Find);
            }
            if i.consume_shortcut(&shortcut(Modifiers::SHIFT, Key::F3)) {
                a.push(Action::FindPrevious);
            }
            if i.consume_key(Modifiers::NONE, Key::F3) {
                a.push(if self.find.open { Action::FindNext } else { Action::Find });
            }
            if i.consume_shortcut(&shortcut(Modifiers::COMMAND, Key::O)) {
                a.push(Action::OpenFolderDialog);
            }
            if i.consume_shortcut(&shortcut(Modifiers::CTRL, Key::Backtick)) {
                a.push(Action::ShowBottom(BottomTab::Terminal));
            }
            if popup_open && i.consume_key(Modifiers::NONE, Key::Escape) {
                self.list = None;
                self.quick_open = None;
                self.confirm_close = None;
            } else if self.find.open && i.consume_key(Modifiers::NONE, Key::Escape) {
                a.push(Action::CloseFind);
            }
        });
        self.actions.extend(a);
    }

    // ----- Title bar -----------------------------------------------------------

    fn titlebar(&mut self, ui: &mut Ui) {
        let mut a = Vec::new();
        Panel::top("titlebar")
            .exact_size(54.0)
            .frame(
                Frame::new()
                    .fill(theme::BG_TITLE)
                    .inner_margin(Margin::symmetric(14, 8))
                    .stroke(Stroke::new(1.0, theme::BORDER)),
            )
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    // Logo
                    let (rect, _) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
                    ui.painter().rect_filled(rect, 8.0, theme::ACCENT);
                    ui.painter().text(
                        rect.center(),
                        Align2::CENTER_CENTER,
                        "Hc",
                        egui::FontId::proportional(14.0),
                        Color32::WHITE,
                    );
                    ui.add_space(4.0);
                    ui.label(theme::strong("Hutaca", 17.0).color(theme::TEXT));
                    ui.add_space(18.0);

                    // Workspace menu
                    let ws = format!("{}     ", self.workspace_name());
                    let ws_menu = ui.menu_button(RichText::new(ws).color(theme::TEXT_WEAK).size(15.0), |ui| {
                        if ui.button(self.l("Open folder…  (Ctrl+O)", "Mở thư mục…  (Ctrl+O)")).clicked() {
                            a.push(Action::OpenFolderDialog);
                            ui.close();
                        }
                        // Typed path: works where no folder dialog does (Linux without a desktop portal).
                        let hint = self.l("or type a folder path, Enter", "hoặc gõ đường dẫn thư mục, Enter");
                        let r =
                            ui.add(TextEdit::singleline(&mut self.folder_input).hint_text(hint).desired_width(280.0));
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
                        if ui.selectable_label(self.lang == Lang::Vi, "Tiếng Việt").clicked() {
                            a.push(Action::SetLang(Lang::Vi));
                            ui.close();
                        }
                        if ui.selectable_label(self.lang == Lang::En, "English").clicked() {
                            a.push(Action::SetLang(Lang::En));
                            ui.close();
                        }
                    });
                    let r = ws_menu.response.rect;
                    icons::paint(
                        ui.painter(),
                        Icon::Chevron,
                        egui::Rect::from_center_size(egui::pos2(r.right() - 14.0, r.center().y), vec2(14.0, 14.0)),
                        theme::TEXT_WEAK,
                    );
                    ui.add_space(26.0);
                    self.run_pill(ui, &mut a);
                    if self.debug.is_some() {
                        ui.add_space(8.0);
                        self.debug_toolbar(ui, &mut a);
                    }
                });
            });
        self.actions.extend(a);
    }

    fn run_pill(&self, ui: &mut Ui, a: &mut Vec<Action>) {
        Frame::new()
            .fill(theme::BG_CARD)
            .corner_radius(10)
            .stroke(Stroke::new(1.0, theme::BORDER))
            .inner_margin(Margin { left: 12, right: 6, top: 3, bottom: 3 })
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    icons::inline(ui, Icon::Caret, theme::TEXT_WEAK, 20.0);
                    let label = match self.configs.get(self.selected_config) {
                        Some(c) => format!("{} · {}          ", c.name, c.kind.label()),
                        None => self.l("No configuration          ", "Chưa có cấu hình          ").to_string(),
                    };
                    let menu = ui.menu_button(RichText::new(label).size(15.0).color(theme::TEXT), |ui| {
                        for (i, c) in self.configs.iter().enumerate() {
                            let text = format!("{} · {}", c.name, c.kind.label());
                            if ui.selectable_label(i == self.selected_config, text).clicked() {
                                a.push(Action::SelectConfig(i));
                                ui.close();
                            }
                        }
                        if self.configs.is_empty() {
                            ui.label(self.l("No projects found", "Không tìm thấy project"));
                        }
                    });
                    let r = menu.response.rect;
                    icons::paint(
                        ui.painter(),
                        Icon::Chevron,
                        egui::Rect::from_center_size(egui::pos2(r.right() - 16.0, r.center().y), vec2(16.0, 16.0)),
                        theme::TEXT_WEAK,
                    );
                    menu.response
                        .on_hover_text(self.l("Choose what Run and Debug start", "Chọn cấu hình để Run/Debug"));
                    ui.add_space(8.0);
                    let has = !self.configs.is_empty();
                    let running =
                        self.configs.get(self.selected_config).is_some_and(|c| self.is_config_running(&c.name));
                    if icons::button_enabled(
                        ui,
                        has,
                        Icon::Run,
                        theme::GREEN,
                        30.0,
                        self.l("Run (Ctrl+F5)", "Chạy (Ctrl+F5)"),
                    )
                    .clicked()
                    {
                        a.push(Action::Run(self.selected_config));
                    }
                    if icons::button_enabled(
                        ui,
                        has,
                        Icon::Debug,
                        theme::ACCENT,
                        30.0,
                        self.l("Debug (F5)", "Debug (F5)"),
                    )
                    .clicked()
                    {
                        a.push(Action::Debug(self.selected_config));
                    }
                    let any = running || !self.procs.is_empty() || self.debug.is_some();
                    if icons::button_enabled(
                        ui,
                        any,
                        Icon::Stop,
                        theme::RED,
                        30.0,
                        self.l("Stop all (Shift+F5)", "Dừng tất cả (Shift+F5)"),
                    )
                    .clicked()
                    {
                        a.push(Action::StopAll);
                    }
                });
            });
    }

    fn debug_toolbar(&self, ui: &mut Ui, a: &mut Vec<Action>) {
        let Some(d) = &self.debug else { return };
        let paused = d.stopped.is_some();
        Frame::new()
            .fill(theme::BG_CARD)
            .corner_radius(10)
            .stroke(Stroke::new(1.0, theme::BORDER))
            .inner_margin(Margin::symmetric(6, 3))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    if d.starting {
                        ui.add(egui::Spinner::new().size(16.0));
                        ui.label(RichText::new(self.l("starting…", "đang khởi động…")).color(theme::TEXT_WEAK));
                        return;
                    }
                    if paused {
                        if icons::button(
                            ui,
                            Icon::Continue,
                            theme::BLUE,
                            28.0,
                            self.l("Continue (F5)", "Tiếp tục (F5)"),
                        )
                        .clicked()
                        {
                            a.push(Action::Continue);
                        }
                    } else if icons::button(ui, Icon::Stop, theme::BLUE, 28.0, self.l("Pause", "Tạm dừng")).clicked()
                    {
                        a.push(Action::Pause);
                    }
                    if icons::button_enabled(
                        ui,
                        paused,
                        Icon::StepOver,
                        theme::BLUE,
                        28.0,
                        self.l("Step over (F10)", "Bước qua (F10)"),
                    )
                    .clicked()
                    {
                        a.push(Action::StepOver);
                    }
                    if icons::button_enabled(
                        ui,
                        paused,
                        Icon::StepInto,
                        theme::BLUE,
                        28.0,
                        self.l("Step into (F11)", "Bước vào (F11)"),
                    )
                    .clicked()
                    {
                        a.push(Action::StepInto);
                    }
                    if icons::button_enabled(
                        ui,
                        paused,
                        Icon::StepOut,
                        theme::BLUE,
                        28.0,
                        self.l("Step out (Shift+F11)", "Bước ra (Shift+F11)"),
                    )
                    .clicked()
                    {
                        a.push(Action::StepOut);
                    }
                    if let Some(s) = &d.stopped {
                        ui.label(RichText::new(&s.reason).color(theme::YELLOW).size(13.0));
                    }
                });
            });
    }

    // ----- Activity bar and side bar -------------------------------------------

    fn activity_bar(&mut self, ui: &mut Ui) {
        Panel::left("activity")
            .exact_size(54.0)
            .resizable(false)
            .frame(Frame::new().fill(theme::BG_ACTIVITY).inner_margin(Margin::symmetric(9, 12)))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                let items = [
                    (Activity::Explorer, Icon::Files, self.l("Explorer", "Thư mục")),
                    (Activity::Search, Icon::Search, self.l("Search (Ctrl+Shift+F)", "Tìm kiếm (Ctrl+Shift+F)")),
                    (Activity::Run, Icon::RunPanel, self.l("Run & Debug", "Chạy & Debug")),
                    (Activity::Git, Icon::Git, "Git"),
                ];
                let mut chosen = None;
                for (act, icon, tip) in items {
                    let selected = self.activity == act && self.sidebar_open;
                    let color = if selected { theme::TEXT } else { theme::TEXT_WEAK };
                    let r = icons::button(ui, icon, color, 36.0, tip);
                    if selected {
                        let bar = egui::Rect::from_min_size(
                            egui::pos2(r.rect.left() - 9.0, r.rect.top() + 4.0),
                            vec2(3.0, r.rect.height() - 8.0),
                        );
                        ui.painter().rect_filled(bar, 1.5, theme::ACCENT);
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
            .default_size((width * 0.28).clamp(220.0, 320.0))
            .min_size(200.0)
            .max_size((width * 0.5).max(220.0))
            .resizable(true)
            .frame(
                Frame::new()
                    .fill(theme::BG_PANEL)
                    .inner_margin(Margin::symmetric(14, 12))
                    .stroke(Stroke::new(1.0, theme::BORDER)),
            )
            .show(ui, |ui| {
                ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match self.activity {
                    Activity::Run => self.run_view(ui, &mut a),
                    Activity::Explorer => self.explorer_view(ui, &mut a),
                    Activity::Search => self.search_view(ui, &mut a),
                    Activity::Git => self.git_view(ui, &mut a),
                });
            });
        self.actions.extend(a);
    }

    fn run_view(&self, ui: &mut Ui, a: &mut Vec<Action>) {
        ui.label(
            RichText::new(self.l("RUN & DEBUG", "RUN & DEBUG"))
                .size(13.0)
                .color(theme::TEXT_WEAK)
                .extra_letter_spacing(1.0),
        );
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            section(ui, self.l("Configurations", "Cấu hình"));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icons::button(
                    ui,
                    Icon::Gear,
                    theme::TEXT_WEAK,
                    24.0,
                    self.l("Edit .hutaca/launch.toml", "Sửa .hutaca/launch.toml"),
                )
                .clicked()
                {
                    a.push(Action::EditLaunchFile);
                }
                if icons::button(ui, Icon::Refresh, theme::TEXT_WEAK, 24.0, self.l("Detect again", "Quét lại"))
                    .clicked()
                {
                    a.push(Action::Reload);
                }
            });
        });
        if let Some(e) = &self.config_error {
            ui.label(RichText::new(e).color(theme::RED));
        }
        if self.root.is_none() {
            if ui.button(self.l("Open folder…", "Mở thư mục…")).clicked() {
                a.push(Action::OpenFolderDialog);
            }
        } else if self.configs.is_empty() {
            ui.label(mono(
                self.l("No .csproj or package.json found", "Không thấy .csproj hoặc package.json"),
                theme::TEXT_WEAK,
            ));
        }
        for (i, c) in self.configs.iter().enumerate() {
            self.config_card(ui, i, c, a);
            ui.add_space(6.0);
        }

        section(ui, self.l("Breakpoints", "Breakpoints"));
        if self.breakpoints.is_empty() {
            ui.label(mono(self.l("Click the editor's left margin to set", "Click lề trái editor để đặt"), theme::TEXT));
        }
        for (path, lines) in &self.breakpoints {
            for &line in lines {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(10.0, 16.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 4.5, theme::RED);
                    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    if ui
                        .add(Label::new(mono(format!("{name}:{}", line + 1), theme::TEXT)).sense(Sense::click()))
                        .on_hover_text(rel(self, path))
                        .clicked()
                    {
                        a.push(Action::OpenFile(path.clone(), Some((line, 0))));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icons::button(ui, Icon::Close, theme::TEXT_WEAK, 18.0, "").clicked() {
                            a.push(Action::RemoveBreakpoint(path.clone(), line));
                        }
                    });
                });
            }
        }

        section(ui, self.l("Debugger", "Debugger"));
        let tool =
            |ui: &mut Ui, text: &str, found: Option<&hutaca_dap::AdapterSpec>| {
                ui.horizontal(|ui| {
                    let color = if found.is_some() { theme::TEXT } else { theme::TEXT_WEAK };
                    let r = ui.label(mono(text, color));
                    match found {
                        Some(s) => r.on_hover_text(s.program.display().to_string()),
                        None => r.on_hover_text(self.l(
                            "Not installed: run scripts/install-debuggers",
                            "Chưa cài: chạy scripts/install-debuggers",
                        )),
                    };
                    if found.is_none() {
                        ui.label(RichText::new(self.l("missing", "chưa cài")).color(theme::YELLOW).size(11.0));
                    }
                });
            };
        tool(ui, ".NET → netcoredbg (DAP)", self.netcoredbg.as_ref());
        tool(ui, "Angular/React → js-debug (DAP)", self.js_debug.as_ref());
        for (family, label) in [(Family::CSharp, "C#"), (Family::Web, "TS/JS")] {
            if let Some((text, ok)) = self.lsp_label(family) {
                ui.label(mono(format!("{label} → {text}"), if ok { theme::TEXT } else { theme::TEXT_WEAK }));
            }
        }

        if let Some(d) = &self.debug
            && d.stopped.is_some()
        {
            section(ui, self.l("Call stack", "Call stack"));
            for (i, f) in d.frames.iter().enumerate() {
                let file = f
                    .path
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .map(|n| format!("  {}:{}", n.to_string_lossy(), f.line + 1))
                    .unwrap_or_default();
                let text = RichText::new(format!("{}{file}", f.name)).monospace().color(if f.path.is_some() {
                    theme::TEXT
                } else {
                    theme::TEXT_FAINT
                });
                if ui.selectable_label(i == d.selected_frame, text).clicked() {
                    a.push(Action::SelectFrame(i));
                }
            }
            section(ui, self.l("Variables", "Biến"));
            vars_tree(ui, &d.scopes, &mut Vec::new(), a);
        }
    }

    fn config_card(&self, ui: &mut Ui, i: usize, c: &hutaca_core::RunConfig, a: &mut Vec<Action>) {
        let selected = i == self.selected_config;
        let running = self.is_config_running(&c.name)
            || (c.kind == ConfigKind::Compound && c.members.iter().any(|m| self.is_config_running(m)));
        let resp = ui
            .scope_builder(UiBuilder::new().id_salt(("card", i)).sense(Sense::click()), |ui| {
                let hovered = ui.ui_contains_pointer();
                Frame::new()
                    .fill(if hovered { theme::BG_CARD_HOVER } else { theme::BG_CARD })
                    .stroke(Stroke::new(
                        if selected { 1.5 } else { 1.0 },
                        if selected { theme::ACCENT } else { theme::BORDER },
                    ))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin { left: 14, right: 8, top: 10, bottom: 10 })
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            let text_width = (ui.available_width() - 76.0).max(60.0);
                            ui.vertical(|ui| {
                                ui.set_max_width(text_width);
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 0.0;
                                    ui.label(theme::strong(&c.name, 15.5).color(theme::TEXT));
                                    ui.label(
                                        RichText::new(format!(" · {}", c.kind.label()))
                                            .size(13.0)
                                            .color(theme::TEXT_WEAK),
                                    );
                                    if running {
                                        ui.add_space(6.0);
                                        let (r, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                                        ui.painter().circle_filled(r.center(), 3.5, theme::GREEN);
                                    }
                                });
                                ui.add(Label::new(mono(c.summary(), theme::TEXT_WEAK)).truncate());
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if icons::button(ui, Icon::Debug, theme::ACCENT, 30.0, self.l("Debug", "Debug"))
                                    .clicked()
                                {
                                    a.push(Action::Debug(i));
                                }
                                if running {
                                    if icons::button(ui, Icon::Stop, theme::RED, 30.0, self.l("Stop", "Dừng")).clicked()
                                    {
                                        a.push(Action::StopConfig(i));
                                    }
                                } else if icons::button(ui, Icon::Run, theme::GREEN, 30.0, self.l("Run", "Chạy"))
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
        section(ui, &self.workspace_name());
        let Some(tree) = &self.tree else {
            if ui.button(self.l("Open folder…", "Mở thư mục…")).clicked() {
                a.push(Action::OpenFolderDialog);
            }
            return;
        };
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
        section(ui, self.l("Search", "Tìm kiếm"));
        let hint = self.l("Find in files", "Tìm trong các file");
        let case_tip = self.l("Match case", "Phân biệt hoa thường");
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
                RichText::new(format!("{} {} «{q}»", self.search.hits.len(), self.l("results for", "kết quả cho")))
                    .color(theme::TEXT_WEAK)
                    .size(12.0),
            );
        }
        let mut last: Option<&Path> = None;
        for hit in &self.search.hits {
            if last != Some(&hit.path) {
                ui.add_space(4.0);
                ui.label(RichText::new(rel(self, &hit.path)).color(theme::BLUE).size(12.5));
                last = Some(&hit.path);
            }
            let text = mono(format!("{:>4}  {}", hit.line + 1, hit.text), theme::TEXT);
            if ui.add(Label::new(text).truncate().sense(Sense::click())).clicked() {
                a.push(Action::OpenFile(hit.path.clone(), Some((hit.line, hit.column))));
            }
        }
    }

    fn git_view(&self, ui: &mut Ui, a: &mut Vec<Action>) {
        section(ui, "Git");
        let Some(g) = &self.git else {
            ui.label(mono(self.l("Not a git repository", "Không phải git repository"), theme::TEXT_WEAK));
            return;
        };
        ui.label(theme::strong(&g.branch, 14.0));
        if g.ahead + g.behind > 0 {
            ui.label(RichText::new(format!("↑{} ↓{}", g.ahead, g.behind)).color(theme::TEXT_WEAK));
        }
        section(ui, self.l("Changes", "Thay đổi"));
        if g.changes.is_empty() {
            ui.label(mono(self.l("No changes", "Không có thay đổi"), theme::TEXT_WEAK));
        }
        for (status, path) in &g.changes {
            ui.horizontal(|ui| {
                let color = match status.as_str() {
                    "M" | "MM" | "AM" => theme::YELLOW,
                    "A" | "??" => theme::GREEN,
                    "D" => theme::RED,
                    _ => theme::TEXT_WEAK,
                };
                ui.label(mono(format!("{status:>2}"), color));
                if ui.add(Label::new(mono(path, theme::TEXT)).truncate().sense(Sense::click())).clicked()
                    && let Some(root) = &self.root
                {
                    a.push(Action::OpenFile(root.join(path), None));
                }
            });
        }
    }

    // ----- Bottom panel ---------------------------------------------------------

    fn bottom_panel(&mut self, ui: &mut Ui) {
        let mut a = Vec::new();
        let problems = self.all_problems().len();
        let height = ui.available_height();
        Panel::bottom("bottom")
            .resizable(true)
            .default_size((height * 0.28).clamp(110.0, 240.0))
            .min_size(80.0)
            .max_size((height * 0.7).max(120.0))
            .frame(
                Frame::new()
                    .fill(theme::BG_EDITOR)
                    .inner_margin(Margin::symmetric(14, 8))
                    .stroke(Stroke::new(1.0, theme::BORDER)),
            )
            .show(ui, |ui| {
                // Keep the panel's size; with little output it would shrink to fit.
                ui.set_min_height(ui.available_height());
                ui.horizontal(|ui| {
                    for (tab, label) in [
                        (BottomTab::Output, self.l("Output", "Output").to_string()),
                        (BottomTab::Terminal, self.l("Terminal", "Terminal").to_string()),
                        (
                            BottomTab::Problems,
                            if problems > 0 { format!("Problems ({problems})") } else { "Problems".into() },
                        ),
                    ] {
                        let selected = self.bottom_tab == tab;
                        let text = RichText::new(label).size(14.0).color(if selected {
                            theme::TEXT
                        } else {
                            theme::TEXT_WEAK
                        });
                        let r = ui.add(egui::Button::selectable(selected, text).corner_radius(8));
                        if r.clicked() {
                            a.push(Action::ShowBottom(tab));
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if self.bottom_tab != BottomTab::Problems
                            && icons::button(ui, Icon::Clear, theme::TEXT_WEAK, 22.0, self.l("Clear", "Xoá")).clicked()
                        {
                            a.push(Action::ClearOutput);
                        }
                        if self.bottom_tab == BottomTab::Terminal
                            && self.terminal.running.is_some()
                            && icons::button(ui, Icon::Stop, theme::RED, 22.0, self.l("Stop command", "Dừng lệnh"))
                                .clicked()
                        {
                            a.push(Action::StopTerminal);
                        }
                    });
                });
                ui.add_space(4.0);
                match self.bottom_tab {
                    BottomTab::Output => self.output_view(ui),
                    BottomTab::Terminal => self.terminal_view(ui, &mut a),
                    BottomTab::Problems => self.problems_view(ui, &mut a),
                }
            });
        self.actions.extend(a);
    }

    fn output_view(&self, ui: &mut Ui) {
        if self.output.is_empty() {
            ui.label(mono(
                self.l(
                    "Press ▶ Run or Debug (F5) to run the selected configuration.",
                    "Bấm ▶ Run hoặc Debug (F5) để chạy cấu hình đang chọn.",
                ),
                theme::TEXT_WEAK,
            ));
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
        let row_h = ui.text_style_height(&egui::TextStyle::Monospace);
        let input_h = 30.0;
        let lines_h = (ui.available_height() - input_h).max(row_h);
        ScrollArea::both()
            .id_salt("terminal")
            .max_height(lines_h)
            .auto_shrink([false, true])
            .stick_to_bottom(true)
            .show_rows(ui, row_h, self.terminal.lines.len(), |ui, range| {
                for line in self.terminal.lines.range(range) {
                    ui.add(
                        Label::new(mono(
                            &line.text,
                            if line.err { Color32::from_rgb(0xf0, 0x8a, 0x84) } else { theme::TEXT },
                        ))
                        .extend(),
                    );
                }
            });
        let hint = self.l("command, e.g. dotnet test", "lệnh, ví dụ dotnet test");
        ui.horizontal(|ui| {
            ui.label(mono("›", theme::ACCENT));
            let id = Id::unique("terminal-input");
            let r = ui.add(
                TextEdit::singleline(&mut self.terminal.input)
                    .id(id)
                    .font(egui::TextStyle::Monospace)
                    .hint_text(hint)
                    .desired_width(f32::INFINITY),
            );
            if std::mem::take(&mut self.focus_terminal) {
                r.request_focus();
            }
            if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                a.push(Action::RunTerminal(std::mem::take(&mut self.terminal.input)));
                r.request_focus();
            }
            if r.has_focus()
                && ui.input(|i| i.key_pressed(Key::ArrowUp))
                && let Some(last) = self.terminal.history.last()
            {
                self.terminal.input = last.clone();
            }
        });
    }

    fn problems_view(&self, ui: &mut Ui, a: &mut Vec<Action>) {
        let problems = self.all_problems();
        if problems.is_empty() {
            ui.label(mono(self.l("No problems.", "Không có lỗi."), theme::TEXT_WEAK));
            return;
        }
        ScrollArea::vertical().id_salt("problems").auto_shrink([false, false]).show(ui, |ui| {
            for p in problems {
                let color = match p.severity {
                    Severity::Error => theme::RED,
                    Severity::Warning => theme::YELLOW,
                    Severity::Info => theme::BLUE,
                };
                let r = ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(12.0, 16.0), Sense::hover());
                    ui.painter().circle_filled(rect.center(), 4.0, color);
                    ui.label(RichText::new(&p.message).color(theme::TEXT));
                    ui.label(
                        RichText::new(format!("{} {}:{}:{}", p.code, rel(self, &p.path), p.line + 1, p.column + 1))
                            .color(theme::TEXT_WEAK)
                            .size(12.0),
                    );
                });
                if ui
                    .interact(
                        r.response.rect,
                        Id::unique(("problem", &p.path, p.line, p.column, &p.code)),
                        Sense::click(),
                    )
                    .clicked()
                {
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
                    let crumbs = breadcrumb(&root, &self.docs[i].path).join("  ›  ");
                    Frame::new().inner_margin(Margin { left: 28, right: 12, top: 6, bottom: 8 }).show(ui, |ui| {
                        ui.label(RichText::new(crumbs).color(theme::TEXT_WEAK).size(13.5));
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
                ui.label(RichText::new(count).color(theme::TEXT_WEAK).size(12.5));
                if ui
                    .add(egui::Button::selectable(self.find.case_sensitive, RichText::new("Aa").size(12.5)))
                    .on_hover_text(&tips.0)
                    .clicked()
                {
                    self.find.case_sensitive = !self.find.case_sensitive;
                }
                let any = !self.find.matches.is_empty();
                if icons::button_enabled(ui, any, Icon::ChevronUp, theme::TEXT_WEAK, 22.0, &tips.1).clicked() {
                    a.push(Action::FindPrevious);
                }
                if icons::button_enabled(ui, any, Icon::Chevron, theme::TEXT_WEAK, 22.0, &tips.2).clicked() {
                    a.push(Action::FindNext);
                }
                if icons::button(ui, Icon::Close, theme::TEXT_WEAK, 22.0, &tips.3).clicked() {
                    a.push(Action::CloseFind);
                }
            });
        });
    }

    fn tabs(&self, ui: &mut Ui, a: &mut Vec<Action>) {
        Frame::new().fill(theme::BG_PANEL).show(ui, |ui| {
            ScrollArea::horizontal().id_salt("tabs").show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    for (i, d) in self.docs.iter().enumerate() {
                        let active = self.active == Some(i);
                        let resp = ui
                            .scope_builder(UiBuilder::new().id_salt(("tab", i)).sense(Sense::click()), |ui| {
                                Frame::new()
                                    .fill(if active { theme::BG_EDITOR } else { theme::BG_PANEL })
                                    .inner_margin(Margin { left: 16, right: 10, top: 10, bottom: 10 })
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 8.0;
                                            let badge_color = match d.lang.family() {
                                                Family::CSharp => theme::PURPLE,
                                                Family::Web => theme::BLUE,
                                                Family::Other => theme::TEXT_WEAK,
                                            };
                                            ui.label(theme::strong(d.lang.badge(), 12.0).color(badge_color));
                                            ui.label(RichText::new(d.file_name()).size(14.5).color(if active {
                                                theme::TEXT
                                            } else {
                                                theme::TEXT_WEAK
                                            }));
                                            let icon = if d.is_dirty() { Icon::Dot } else { Icon::Close };
                                            if icons::button(ui, icon, theme::TEXT_WEAK, 18.0, "").clicked() {
                                                a.push(Action::CloseTab(i));
                                            }
                                        });
                                    })
                                    .response
                            })
                            .inner;
                        if active {
                            let r = resp.rect;
                            ui.painter().rect_filled(
                                egui::Rect::from_min_size(r.left_top(), vec2(r.width(), 2.0)),
                                0.0,
                                theme::ACCENT,
                            );
                        }
                        let tab_resp = ui.interact(resp.rect, Id::unique(("tab-click", i)), Sense::click());
                        if tab_resp.clicked() {
                            a.push(Action::ActivateTab(i));
                        }
                        if tab_resp.middle_clicked() {
                            a.push(Action::CloseTab(i));
                        }
                        tab_resp.on_hover_text(rel(self, &d.path));
                    }
                });
            });
        });
    }

    fn welcome(&self, ui: &mut Ui, a: &mut Vec<Action>) {
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() * 0.22);
            ui.label(theme::strong("Hutaca IDE", 30.0).color(theme::TEXT));
            ui.label(
                RichText::new(self.l("Light, fast: open, run, debug.", "Nhẹ, nhanh: mở, chạy, debug."))
                    .color(theme::TEXT_WEAK),
            );
            ui.add_space(20.0);
            if self.root.is_none()
                && ui.button(RichText::new(self.l("Open folder…", "Mở thư mục…")).size(15.0)).clicked()
            {
                a.push(Action::OpenFolderDialog);
            }
            ui.add_space(16.0);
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
                egui::Grid::new("keys").num_columns(2).spacing(vec2(24.0, 6.0)).show(ui, |ui| {
                    for (k, t) in keys {
                        ui.label(mono(k, theme::ACCENT));
                        ui.label(RichText::new(t).color(theme::TEXT_WEAK));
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
            ui.label(theme::strong(title, 15.0));
            ui.add_space(6.0);
            for name in &dirty {
                ui.label(mono(name, theme::TEXT_WEAK));
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.button(save).clicked() {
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
        egui::Window::new(theme::strong(title, 15.0))
            .id(Id::unique("symbol-list"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(560.0)
            .anchor(Align2::RIGHT_TOP, vec2(-28.0, 120.0))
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
                    ui.label(RichText::new(e).color(theme::RED));
                }
                let via = match list.via {
                    "LSP" => "language server",
                    _ => match self.lang {
                        Lang::Vi => "tìm theo text (không có language server)",
                        Lang::En => "text search (no language server)",
                    },
                };
                ui.label(RichText::new(format!("{} · {via}", list.items.len())).color(theme::TEXT_WEAK).size(12.0));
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
                                Frame::new()
                                    .fill(if selected { theme::BG_CARD_HOVER } else { Color32::TRANSPARENT })
                                    .corner_radius(6)
                                    .inner_margin(Margin::symmetric(8, 5))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.horizontal(|ui| {
                                            let caller = if site.caller.is_empty() {
                                                "—".to_string()
                                            } else {
                                                site.caller.clone()
                                            };
                                            ui.label(theme::strong(caller, 14.0).color(theme::BLUE));
                                            let file = root
                                                .as_deref()
                                                .map(|r| hutaca_core::workspace::display_path(r, &site.path))
                                                .unwrap_or_else(|| site.path.display().to_string());
                                            ui.label(
                                                RichText::new(format!("{file}:{}", site.line + 1))
                                                    .color(theme::TEXT_WEAK)
                                                    .size(12.0),
                                            );
                                        });
                                        ui.add(Label::new(mono(&site.text, theme::TEXT)).truncate());
                                    });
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
                    .font(egui::TextStyle::Body),
            );
            r.request_focus();
            if r.changed() {
                q.selected = 0;
            }
            ui.add_space(4.0);
            ScrollArea::vertical().max_height(400.0).show(ui, |ui| {
                for (i, m) in matches.iter().enumerate() {
                    let (dir, name) = m.rsplit_once('/').map_or(("", m.as_str()), |(d, n)| (d, n));
                    let text = egui::text::LayoutJob::default();
                    let _ = text;
                    let resp =
                        ui.selectable_label(i == q.selected, RichText::new(format!("{name}    {dir}")).monospace());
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
            ui.label(theme::strong(title, 15.0));
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.button(save).clicked() {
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

    fn toast_view(&mut self, ctx: &egui::Context) {
        let Some((text, at)) = &self.status else { return };
        let left = Duration::from_millis(3500).saturating_sub(at.elapsed());
        if left.is_zero() {
            self.status = None;
            return;
        }
        egui::Area::new(Id::unique("toast")).anchor(Align2::RIGHT_BOTTOM, vec2(-24.0, -24.0)).interactable(false).show(
            ctx,
            |ui| {
                Frame::new()
                    .fill(theme::BG_CARD)
                    .stroke(Stroke::new(1.0, theme::BORDER))
                    .corner_radius(8)
                    .inner_margin(Margin::symmetric(14, 10))
                    .show(ui, |ui| {
                        ui.label(RichText::new(text.as_str()).color(theme::TEXT));
                    });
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
    let indent = depth as f32 * 14.0;
    if node.is_dir {
        let open = expanded.contains(&node.path);
        let r = ui.horizontal(|ui| {
            ui.add_space(indent);
            icons::inline(ui, if open { Icon::Chevron } else { Icon::ChevronRight }, theme::TEXT_WEAK, 14.0);
            ui.add(Label::new(RichText::new(&node.name).color(theme::TEXT)).sense(Sense::click()).truncate())
        });
        if r.inner.clicked() {
            toggled.push(node.path.clone());
        }
        if open {
            for c in &node.children {
                tree_node(ui, c, depth + 1, expanded, toggled, active, a);
            }
        }
    } else {
        ui.horizontal(|ui| {
            ui.add_space(indent + 14.0);
            let is_active = active == Some(node.path.as_path());
            let text = RichText::new(&node.name).color(if is_active { theme::ACCENT } else { theme::TEXT_WEAK });
            if ui.add(Label::new(text).sense(Sense::click()).truncate()).clicked() {
                a.push(Action::OpenFile(node.path.clone(), None));
            }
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
                ui.label(mono(&n.var.name, theme::BLUE));
                ui.label(mono("=", theme::TEXT_WEAK));
                ui.add(Label::new(mono(&n.var.value, theme::TEXT)).truncate()).on_hover_text(&n.var.type_name);
            });
        }
        path.pop();
    }
}
