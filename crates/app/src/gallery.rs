//! `hutaca --design-system`: the design system, live. Every token, icon and
//! component, drawn by the same code the IDE uses, so this page cannot drift
//! from the app. Use it to review a change, and to take the screenshots in
//! `docs/`.

use egui::{Color32, FontId, Frame, Label, Margin, RichText, ScrollArea, Sense, Stroke, Ui, vec2};
use hutaca_core::{ConfigKind, Language};

use crate::icons::{self, Icon};
use crate::theme::{self, icon_size, palette, radius, size, space};
use crate::widgets::{self, Variant};

pub struct Gallery {
    case: bool,
    query: String,
    width: f32,
}

impl Gallery {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::apply(&cc.egui_ctx);
        Self { case: true, query: String::new(), width: 1200.0 }
    }
}

impl eframe::App for Gallery {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default()
            .frame(Frame::new().fill(theme::BG_PANEL).inner_margin(Margin::same(space::XXL as i8)))
            .show(ui, |ui| {
                ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| self.page(ui));
            });
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        theme::BG_PANEL.to_normalized_gamma_f32()
    }
}

fn heading(ui: &mut Ui, title: &str, note: &str) {
    ui.add_space(space::XXL);
    ui.label(theme::strong(title, theme::FS_TITLE + 3.0).color(theme::TEXT));
    if !note.is_empty() {
        ui.label(RichText::new(note).color(theme::TEXT_FAINT).size(theme::FS_SMALL));
    }
    ui.add_space(space::MD);
}

fn caption(ui: &mut Ui, text: &str) {
    ui.add_space(space::LG);
    ui.label(theme::caps(text));
    ui.add_space(space::XS);
}

fn hex(c: Color32) -> String {
    if c.a() == 255 {
        format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
    } else {
        let [r, g, b, a] = c.to_srgba_unmultiplied();
        format!("#{r:02x}{g:02x}{b:02x} · {:.0}%", a as f32 / 2.55)
    }
}

/// Lays out `items` in cells `cell` points wide, in rows that fit `width`. (A wrapping
/// layout can't: it doesn't know a frame's size before drawing it.)
fn cells<T>(ui: &mut Ui, id: &str, width: f32, cell: f32, items: &[T], mut add: impl FnMut(&mut Ui, &T)) {
    let gap = space::MD;
    let per_row = (((width + gap) / (cell + gap)).floor() as usize).max(1);
    egui::Grid::new(id).spacing(vec2(gap, gap)).show(ui, |ui| {
        for (n, item) in items.iter().enumerate() {
            if n > 0 && n % per_row == 0 {
                ui.end_row();
            }
            add(ui, item);
        }
    });
}

fn swatches(ui: &mut Ui, width: f32, items: &[(&str, Color32)]) {
    cells(ui, items[0].0, width, 150.0, items, |ui, (name, color)| {
        Frame::new()
            .fill(theme::BG_EDITOR)
            .stroke(Stroke::new(1.0, theme::BORDER))
            .corner_radius(radius::BASE)
            .inner_margin(Margin::same(space::MD as i8))
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_width(132.0);
                    ui.spacing_mut().item_spacing.y = space::XXS;
                    let (r, _) = ui.allocate_exact_size(vec2(132.0, 36.0), Sense::hover());
                    ui.painter().rect(
                        r,
                        radius::SMALL,
                        *color,
                        Stroke::new(1.0, theme::BORDER_STRONG),
                        egui::StrokeKind::Inside,
                    );
                    ui.add_space(space::XS);
                    ui.label(RichText::new(*name).color(theme::TEXT).size(theme::FS_SMALL));
                    ui.label(widgets::mono(hex(*color), theme::TEXT_FAINT).size(11.0));
                });
            });
    });
}

impl Gallery {
    fn page(&mut self, ui: &mut Ui) {
        // Grids wrap at the visible width: the scroll area only scrolls vertically.
        self.width = ui.available_width();
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
            ui.painter().rect_filled(rect, radius::BASE, theme::ACCENT);
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "Hc",
                FontId::new(16.0, theme::bold()),
                Color32::WHITE,
            );
            ui.vertical(|ui| {
                ui.label(theme::strong("Hutaca Design System", theme::FS_DISPLAY).color(theme::TEXT));
                ui.label(
                    RichText::new("Tokens · Icons (Codicons) · Components — docs/DESIGN_SYSTEM.md")
                        .color(theme::TEXT_WEAK),
                );
            });
        });

        self.colors(ui);
        self.type_scale(ui);
        self.scales(ui);
        self.icons(ui);
        self.components(ui);
        ui.add_space(space::XXXL);
    }

    fn colors(&mut self, ui: &mut Ui) {
        heading(ui, "Color", "Semantic tokens; UI code never uses the palette directly.");
        caption(ui, "Surfaces");
        swatches(
            ui,
            self.width,
            &[
                ("BG_INPUT", theme::BG_INPUT),
                ("BG_TITLE", theme::BG_TITLE),
                ("BG_PANEL", theme::BG_PANEL),
                ("BG_EDITOR", theme::BG_EDITOR),
                ("BG_CARD", theme::BG_CARD),
                ("BG_HOVER", theme::BG_HOVER),
                ("BG_CARD_HOVER", theme::BG_CARD_HOVER),
                ("BG_ACTIVE", theme::BG_ACTIVE),
                ("BORDER", theme::BORDER),
                ("BORDER_STRONG", theme::BORDER_STRONG),
            ],
        );
        caption(ui, "Text");
        swatches(
            ui,
            self.width,
            &[
                ("TEXT", theme::TEXT),
                ("TEXT_WEAK", theme::TEXT_WEAK),
                ("TEXT_FAINT", theme::TEXT_FAINT),
                ("TEXT_DISABLED", theme::TEXT_DISABLED),
                ("ON_ACCENT", theme::ON_ACCENT),
            ],
        );
        caption(ui, "Accent");
        swatches(
            ui,
            self.width,
            &[
                ("ACCENT", theme::ACCENT),
                ("ACCENT_HOVER", theme::ACCENT_HOVER),
                ("ACCENT_PRESSED", theme::ACCENT_PRESSED),
                ("ACCENT_SUBTLE", theme::ACCENT_SUBTLE),
                ("SELECTION", theme::SELECTION),
            ],
        );
        caption(ui, "Status and actions");
        swatches(
            ui,
            self.width,
            &[
                ("SUCCESS · RUN", theme::SUCCESS),
                ("DANGER · STOP", theme::DANGER),
                ("WARNING", theme::WARNING),
                ("INFO · STEP", theme::INFO),
                ("DANGER_TEXT", theme::DANGER_TEXT),
            ],
        );
        caption(ui, "Languages");
        swatches(
            ui,
            self.width,
            &[
                ("LANG_CSHARP", theme::LANG_CSHARP),
                ("LANG_WEB", theme::LANG_WEB),
                ("LANG_DATA", theme::LANG_DATA),
                ("LANG_OTHER", theme::LANG_OTHER),
            ],
        );
        caption(ui, "Syntax");
        swatches(
            ui,
            self.width,
            &[
                ("keyword", theme::syntax::KEYWORD),
                ("type · function", theme::syntax::TYPE),
                ("string", theme::syntax::STRING),
                ("number", theme::syntax::NUMBER),
                ("comment", theme::syntax::COMMENT),
                ("attribute", theme::syntax::ATTRIBUTE),
                ("tag", theme::syntax::TAG),
                ("punctuation", theme::syntax::PUNCT),
            ],
        );
        caption(ui, "Neutral palette (gray 0–13)");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let grays = [
                palette::GRAY_0,
                palette::GRAY_1,
                palette::GRAY_2,
                palette::GRAY_3,
                palette::GRAY_4,
                palette::GRAY_5,
                palette::GRAY_6,
                palette::GRAY_7,
                palette::GRAY_8,
                palette::GRAY_9,
                palette::GRAY_10,
                palette::GRAY_11,
                palette::GRAY_12,
                palette::GRAY_13,
            ];
            for (i, g) in grays.into_iter().enumerate() {
                let (r, _) = ui.allocate_exact_size(vec2(56.0, 40.0), Sense::hover());
                ui.painter().rect_filled(r, 0.0, g);
                let fg = if i < 10 { theme::TEXT } else { theme::BG_TITLE };
                ui.painter().text(
                    r.center(),
                    egui::Align2::CENTER_CENTER,
                    i.to_string(),
                    FontId::proportional(11.0),
                    fg,
                );
            }
        });
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for c in [
                palette::ORANGE_400,
                palette::ORANGE_500,
                palette::ORANGE_600,
                palette::GREEN_500,
                palette::RED_300,
                palette::RED_500,
                palette::YELLOW_500,
                palette::BLUE_500,
                palette::PURPLE_500,
                palette::CYAN_500,
            ] {
                let (r, _) = ui.allocate_exact_size(vec2(56.0, 24.0), Sense::hover());
                ui.painter().rect_filled(r, 0.0, c);
            }
        });
    }

    fn type_scale(&mut self, ui: &mut Ui) {
        heading(ui, "Typography", "Inter for the interface, JetBrains Mono for code. Both cover Vietnamese.");
        let rows: [(&str, RichText); 9] = [
            ("FS_DISPLAY 26 · semibold", theme::strong("Hutaca IDE", theme::FS_DISPLAY)),
            ("FS_TITLE 15 · semibold", theme::strong("Lưu thay đổi của OrdersController.cs?", theme::FS_TITLE)),
            ("FS_LARGE 14 · semibold", theme::strong("Hàm gọi GetOrders", theme::FS_LARGE)),
            ("FS_UI 13", RichText::new("Chạy cấu hình đang chọn — Run the selected configuration").size(theme::FS_UI)),
            (
                "FS_SMALL 12",
                RichText::new("backend › OneApi › Controllers").size(theme::FS_SMALL).color(theme::TEXT_WEAK),
            ),
            ("FS_CAPS 11 · caps", theme::caps("Breakpoints · Công cụ")),
            (
                "CODE 14 · mono",
                RichText::new("public async Task<IActionResult> GetOrders() => Ok();").font(theme::code_font()),
            ),
            ("MONO_UI 12.5 · mono", widgets::mono("dotnet watch run --project backend/OneApi", theme::TEXT_WEAK)),
            ("TERM 13.5 · mono", RichText::new("root@vm:~/onetech# git log --oneline -4").font(theme::term_font())),
        ];
        egui::Grid::new("type").num_columns(2).spacing(vec2(space::XXL, space::MD)).show(ui, |ui| {
            for (name, sample) in rows {
                ui.label(widgets::mono(name, theme::TEXT_FAINT).size(11.5));
                ui.label(sample.color(theme::TEXT));
                ui.end_row();
            }
        });
    }

    fn scales(&mut self, ui: &mut Ui) {
        heading(
            ui,
            "Spacing · radius · elevation",
            "A 4-point grid; one 8px radius, 6 under 24px, outer frames 8 + gap.",
        );
        caption(ui, "Spacing");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::XL;
            for (name, v) in [
                ("XXS", space::XXS),
                ("XS", space::XS),
                ("SM", space::SM),
                ("MD", space::MD),
                ("LG", space::LG),
                ("XL", space::XL),
                ("XXL", space::XXL),
                ("XXXL", space::XXXL),
            ] {
                ui.vertical(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
                    ui.painter().rect_filled(
                        egui::Rect::from_min_size(r.left_bottom() - vec2(0.0, v), vec2(v, v)),
                        0.0,
                        theme::ACCENT,
                    );
                    ui.label(RichText::new(format!("{name} {v}")).size(11.0).color(theme::TEXT_WEAK));
                });
            }
        });
        caption(ui, "Radius");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::XL;
            // Each radius on the shape it is for, so the curves can be compared.
            let swatch = |ui: &mut Ui, rect: egui::Rect, r: u8| {
                ui.painter().rect(
                    rect,
                    r,
                    theme::BG_CARD,
                    Stroke::new(1.0, theme::BORDER_STRONG),
                    egui::StrokeKind::Inside,
                );
            };
            let label = |ui: &mut Ui, text: String| {
                ui.label(RichText::new(text).size(11.0).color(theme::TEXT_WEAK));
            };
            ui.vertical(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(72.0, 40.0), Sense::hover());
                swatch(ui, egui::Rect::from_center_size(r.center(), vec2(40.0, 20.0)), radius::SMALL);
                label(ui, format!("SMALL {} · < 24px", radius::SMALL));
            });
            ui.vertical(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(72.0, 40.0), Sense::hover());
                swatch(ui, egui::Rect::from_center_size(r.center(), vec2(64.0, size::CONTROL_MD)), radius::BASE);
                label(ui, format!("BASE {}", radius::BASE));
            });
            ui.vertical(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(72.0, 40.0), Sense::hover());
                let inner = egui::Rect::from_center_size(r.center(), vec2(60.0, size::CONTROL_MD));
                swatch(ui, inner, radius::BASE);
                ui.painter().rect_stroke(
                    inner.expand(radius::RING_GAP),
                    radius::RING,
                    Stroke::new(1.0, theme::ACCENT),
                    egui::StrokeKind::Inside,
                );
                label(ui, format!("RING {} · focus", radius::RING));
            });
            ui.vertical(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(96.0, 40.0), Sense::hover());
                let outer =
                    egui::Rect::from_center_size(r.center(), vec2(92.0, size::CONTROL_MD + 2.0 * radius::WRAP_GAP));
                swatch(ui, outer, radius::WRAP);
                let gap = radius::WRAP_GAP;
                for x in [0.0, 1.0, 2.0] {
                    let b = egui::Rect::from_min_size(
                        outer.min + vec2(gap + x * (size::CONTROL_MD + space::XXS), gap),
                        vec2(size::CONTROL_MD, size::CONTROL_MD),
                    );
                    ui.painter().rect_filled(b, radius::BASE, theme::BG_HOVER);
                }
                label(ui, format!("WRAP {} · 8 + {gap}", radius::WRAP));
            });
            ui.vertical(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(56.0, 40.0), Sense::hover());
                swatch(ui, egui::Rect::from_center_size(r.center(), vec2(36.0, icon_size::MD)), radius::FULL);
                label(ui, "FULL · pill".into());
            });
        });
        caption(ui, "Elevation");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::XXL;
            for (name, shadow) in [("POPUP", theme::elevation::POPUP), ("DIALOG", theme::elevation::DIALOG)] {
                Frame::new()
                    .fill(theme::BG_CARD)
                    .stroke(Stroke::new(1.0, theme::BORDER_STRONG))
                    .corner_radius(radius::BASE)
                    .shadow(shadow)
                    .inner_margin(Margin::same(space::XL as i8))
                    .show(ui, |ui| {
                        ui.set_width(160.0);
                        ui.label(RichText::new(name).color(theme::TEXT));
                    });
            }
        });
        caption(ui, "Controls (height)");
        ui.horizontal(|ui| {
            for (name, h) in [
                ("XS", size::CONTROL_XS),
                ("SM", size::CONTROL_SM),
                ("MD", size::CONTROL_MD),
                ("LG", size::CONTROL_LG),
                ("XL", size::CONTROL_XL),
            ] {
                ui.vertical(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(56.0, 40.0), Sense::hover());
                    let b = egui::Rect::from_min_size(r.left_bottom() - vec2(0.0, h), vec2(h, h));
                    ui.painter().rect_stroke(
                        b,
                        radius::fit(h),
                        Stroke::new(1.0, theme::ACCENT),
                        egui::StrokeKind::Inside,
                    );
                    ui.label(RichText::new(format!("{name} {h}")).size(11.0).color(theme::TEXT_WEAK));
                });
            }
        });
    }

    fn icons(&mut self, ui: &mut Ui) {
        heading(
            ui,
            "Icons",
            "Codicons (VS Code's icon font, CC BY 4.0), 16-point grid. Use by meaning: Icon::Run, never a codepoint.",
        );
        caption(ui, "Sizes: SM 14 · MD 16 (native) · LG 20 · XL 24");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::XL;
            for px in [icon_size::SM, icon_size::MD, icon_size::LG, icon_size::XL] {
                for icon in [Icon::Files, Icon::Search, Icon::RunDebug, Icon::SourceControl] {
                    icons::inline(ui, icon, theme::TEXT, px);
                }
                ui.add_space(space::MD);
            }
        });
        caption(ui, "Color: idle · hover · disabled · action");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::LG;
            icons::inline(ui, Icon::Refresh, theme::TEXT_WEAK, icon_size::MD);
            icons::inline(ui, Icon::Refresh, theme::TEXT, icon_size::MD);
            icons::inline(ui, Icon::Refresh, theme::TEXT_DISABLED, icon_size::MD);
            ui.add_space(space::MD);
            icons::inline(ui, Icon::Run, theme::ACTION_RUN, icon_size::MD);
            icons::inline(ui, Icon::Debug, theme::ACTION_DEBUG, icon_size::MD);
            icons::inline(ui, Icon::Stop, theme::ACTION_STOP, icon_size::MD);
            icons::inline(ui, Icon::StepOver, theme::ACTION_STEP, icon_size::MD);
            icons::inline(ui, Icon::Error, theme::DANGER, icon_size::MD);
            icons::inline(ui, Icon::Warning, theme::WARNING, icon_size::MD);
            icons::inline(ui, Icon::Info, theme::INFO, icon_size::MD);
            icons::inline(ui, Icon::Pass, theme::SUCCESS, icon_size::MD);
        });
        for (group, list) in Icon::GROUPS {
            caption(ui, group);
            cells(ui, group, self.width, 236.0, list, |ui, &icon| {
                let (rect, r) = ui.allocate_exact_size(vec2(236.0, 32.0), Sense::hover());
                if r.hovered() {
                    ui.painter().rect_filled(rect, radius::BASE, theme::BG_HOVER);
                }
                icons::paint_sized(
                    ui.painter(),
                    icon,
                    egui::pos2(rect.left() + space::LG + 8.0, rect.center().y),
                    icon_size::MD,
                    theme::TEXT,
                );
                ui.painter().text(
                    egui::pos2(rect.left() + 40.0, rect.center().y - 6.0),
                    egui::Align2::LEFT_CENTER,
                    format!("{icon:?}"),
                    FontId::proportional(theme::FS_SMALL),
                    theme::TEXT,
                );
                ui.painter().text(
                    egui::pos2(rect.left() + 40.0, rect.center().y + 7.0),
                    egui::Align2::LEFT_CENTER,
                    icon.name(),
                    FontId::monospace(10.5),
                    theme::TEXT_FAINT,
                );
                r.on_hover_text(format!(
                    "Icon::{icon:?} · codicon {} · U+{:04X}",
                    icon.name(),
                    icon.codepoint() as u32
                ));
            });
        }
        caption(ui, "File icons (language monogram, family color)");
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(space::LG, space::XS);
            for (lang, name) in [
                (Language::CSharp, "Program.cs"),
                (Language::Razor, "Index.cshtml"),
                (Language::TypeScript, "app.ts"),
                (Language::JavaScript, "main.js"),
                (Language::Html, "index.html"),
                (Language::Css, "site.css"),
                (Language::Json, "package.json"),
                (Language::Yaml, "ci.yml"),
                (Language::Sql, "orders.sql"),
                (Language::Markdown, "README.md"),
                (Language::Plain, "LICENSE"),
            ] {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = space::XS;
                    widgets::file_icon(ui, lang);
                    ui.label(RichText::new(name).color(theme::TEXT_WEAK));
                });
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = space::XS;
                widgets::folder_icon(ui, false);
                ui.label(RichText::new("src").color(theme::TEXT_WEAK));
                widgets::folder_icon(ui, true);
                ui.label(RichText::new("Controllers").color(theme::TEXT_WEAK));
            });
        });
    }

    fn components(&mut self, ui: &mut Ui) {
        heading(ui, "Components", "crates/app/src/widgets.rs; states shown left to right.");

        caption(ui, "Button: primary · secondary · ghost · danger · disabled · large");
        ui.horizontal(|ui| {
            widgets::button(ui, "Lưu", None, Variant::Primary, false);
            widgets::button(ui, "Huỷ", None, Variant::Secondary, false);
            widgets::button(ui, "Tải lại", Some(Icon::Refresh), Variant::Ghost, false);
            widgets::button(ui, "Không lưu", None, Variant::Danger, false);
            ui.add_enabled_ui(false, |ui| widgets::button(ui, "Disabled", None, Variant::Primary, false));
            widgets::button(ui, "Mở thư mục…", Some(Icon::Folder), Variant::Primary, true);
        });

        caption(ui, "Icon button: sizes XS 18 · SM 22 · MD 26 · XL 36, disabled");
        ui.horizontal(|ui| {
            icons::button(ui, Icon::Close, theme::TEXT_WEAK, size::CONTROL_XS, "Close");
            icons::button(ui, Icon::Refresh, theme::TEXT_WEAK, size::CONTROL_SM, "Reload");
            icons::button(ui, Icon::Run, theme::ACTION_RUN, size::CONTROL_MD, "Run");
            icons::button(ui, Icon::RunDebug, theme::TEXT, size::CONTROL_XL, "Run & Debug");
            icons::button_enabled(ui, false, Icon::StepOver, theme::ACTION_STEP, size::CONTROL_MD, "Step over");
            let case = self.case;
            let r = icons::button(
                ui,
                Icon::CaseSensitive,
                if case { theme::ACCENT } else { theme::TEXT_WEAK },
                size::CONTROL_MD,
                "Toggle",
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
                self.case = !case;
            }
        });

        caption(ui, "Toolbar + dropdown (the run pill) and the debug toolbar");
        ui.horizontal(|ui| {
            widgets::toolbar(ui, |ui| {
                widgets::dropdown(
                    ui,
                    Some(widgets::config_icon(ConfigKind::DotNet)),
                    "OneApi",
                    Some(".NET"),
                    theme::TEXT_WEAK,
                    170.0,
                );
                widgets::toolbar_divider(ui);
                icons::button(ui, Icon::Run, theme::ACTION_RUN, size::CONTROL_MD, "Run");
                icons::button(ui, Icon::Debug, theme::ACTION_DEBUG, size::CONTROL_MD, "Debug");
                icons::button_enabled(ui, false, Icon::Stop, theme::ACTION_STOP, size::CONTROL_MD, "Stop");
            });
            widgets::toolbar(ui, |ui| {
                for icon in [Icon::Continue, Icon::StepOver, Icon::StepInto, Icon::StepOut] {
                    icons::button(ui, icon, theme::ACTION_STEP, size::CONTROL_MD, "");
                }
                icons::button(ui, Icon::Restart, theme::ACTION_RUN, size::CONTROL_MD, "");
                icons::button(ui, Icon::Stop, theme::ACTION_STOP, size::CONTROL_MD, "");
            });
        });

        caption(ui, "Field");
        ui.add(egui::TextEdit::singleline(&mut self.query).hint_text("Tìm trong các file").desired_width(320.0));

        ui.columns(2, |cols| {
            let ui = &mut cols[0];
            caption(ui, "List rows: idle · selected; section, hint");
            widgets::list_row(ui, "g-row-1", false, |ui| {
                icons::inline(ui, Icon::Breakpoint, theme::DANGER, icon_size::SM);
                ui.label("OrdersController.cs");
                ui.label(RichText::new("18").color(theme::TEXT_FAINT).size(theme::FS_SMALL));
            });
            widgets::list_row(ui, "g-row-2", true, |ui| {
                icons::inline(ui, Icon::StackFrame, theme::WARNING, icon_size::SM);
                ui.label(widgets::mono("GetOrders", theme::TEXT));
            });
            widgets::list_row(ui, "g-row-3", false, |ui| {
                icons::inline(ui, Icon::Warning, theme::WARNING, icon_size::SM);
                ui.label("netcoredbg");
                ui.label(RichText::new(".NET debug").color(theme::TEXT_FAINT).size(theme::FS_SMALL));
            });
            widgets::section(ui, "Breakpoints");
            widgets::hint(ui, "Click bên trái số dòng, hoặc bấm F9.");

            let ui = &mut cols[1];
            caption(ui, "Card: idle · selected");
            for (selected, name, kind, cmd) in
                [(false, "web-admin", "Angular", "ng serve --port 4200"), (true, "OneApi", ".NET", "dotnet watch run")]
            {
                widgets::card_frame(selected, false).show(ui, |ui| {
                    ui.set_width(280.0);
                    ui.horizontal(|ui| {
                        ui.add(Label::new(theme::strong(name, theme::FS_UI + 0.5).color(theme::TEXT)));
                        ui.label(RichText::new(kind).size(theme::FS_SMALL).color(theme::TEXT_FAINT));
                    });
                    ui.label(widgets::mono(cmd, theme::TEXT_WEAK).size(theme::FS_SMALL));
                });
                ui.add_space(space::SM);
            }
        });

        caption(ui, "Indicators: status dot · count badge · key caps");
        ui.horizontal(|ui| {
            widgets::status_dot(ui, theme::SUCCESS);
            widgets::status_dot(ui, theme::DANGER);
            widgets::status_dot(ui, theme::WARNING);
            ui.add_space(space::MD);
            widgets::count_badge(ui, "3", theme::DANGER);
            widgets::count_badge(ui, "12", theme::WARNING);
            ui.add_space(space::MD);
            widgets::shortcut(ui, "Ctrl+Shift+F");
            widgets::shortcut(ui, "F12");
        });

        caption(ui, "Panel tabs");
        ui.horizontal(|ui| {
            ui.set_height(size::HEADER);
            ui.spacing_mut().item_spacing.x = space::XL + 2.0;
            widgets::panel_tab(ui, "Output", false, None);
            widgets::panel_tab(ui, "Terminal", true, None);
            widgets::panel_tab(ui, "Problems", false, Some(("2".into(), theme::DANGER)));
        });

        caption(ui, "Status bar: idle · debugging");
        for (bg, fg) in [(theme::BG_STATUS, theme::TEXT_WEAK), (theme::ACCENT, theme::ON_ACCENT)] {
            Frame::new().fill(bg).inner_margin(theme::margin(space::XS, 0.0)).show(ui, |ui| {
                ui.set_height(size::STATUS_BAR);
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    widgets::status_item(ui, Some(Icon::GitBranch), "main*", fg, "");
                    widgets::status_item(ui, Some(Icon::Error), "0", fg, "");
                    widgets::status_item(ui, Some(Icon::Warning), "2", fg, "");
                    widgets::status_item(ui, Some(Icon::Run), "OneApi", fg, "");
                    widgets::status_item(ui, None, "Dòng 18, Cột 1", fg, "");
                    widgets::status_item(ui, Some(Icon::Check), "csharp-ls", fg, "");
                });
            });
            ui.add_space(space::XS);
        }

        ui.columns(2, |cols| {
            let ui = &mut cols[0];
            caption(ui, "Empty state");
            Frame::new().fill(theme::BG_EDITOR).corner_radius(radius::BASE).inner_margin(Margin::same(12)).show(
                ui,
                |ui| {
                    ui.set_width(ui.available_width());
                    widgets::empty_state(ui, Icon::Terminal, "Chưa mở terminal nào.", |ui| {
                        widgets::button(ui, "Terminal mới", Some(Icon::Add), Variant::Secondary, false);
                    });
                },
            );
            let ui = &mut cols[1];
            caption(ui, "Floating surface (toast, menu)");
            widgets::floating_frame().inner_margin(Margin { left: 12, right: 14, top: 10, bottom: 10 }).show(
                ui,
                |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = space::MD;
                        icons::inline(ui, Icon::Info, theme::ACCENT, icon_size::MD);
                        ui.label(RichText::new("Đã lưu OrdersController.cs").color(theme::TEXT));
                    });
                },
            );
        });
    }
}
