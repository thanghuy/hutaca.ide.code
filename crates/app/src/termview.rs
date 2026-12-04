//! The terminal panel: draws a `hutaca_term` screen cell by cell and sends it
//! the keyboard, the clipboard and the mouse wheel.

use egui::text::LayoutJob;
use egui::{Color32, CornerRadius, Event, EventFilter, FontId, Pos2, Rect, Sense, Stroke, TextFormat, Ui, pos2, vec2};
use hutaca_term::keys::{Key as TKey, Mods, key_bytes};
use hutaca_term::{Color, CursorStyle, Screen};

use crate::app::TermTab;
use crate::theme;

/// What the view asks the app to do.
#[derive(Default)]
pub struct TermOutput {
    pub focused: bool,
    pub restart: bool,
}

const PAD: f32 = 4.0;

fn color(c: Color, default: Color32) -> Color32 {
    match c {
        Color::Default => default,
        Color::Idx(i) => theme::ansi_color(i),
        Color::Rgb(r, g, b) => Color32::from_rgb(r, g, b),
    }
}

/// An egui key to a terminal key, if the terminal takes it.
fn term_key(key: egui::Key) -> Option<TKey> {
    use egui::Key as K;
    Some(match key {
        K::Enter => TKey::Enter,
        K::Backspace => TKey::Backspace,
        K::Tab => TKey::Tab,
        K::Escape => TKey::Escape,
        K::ArrowUp => TKey::Up,
        K::ArrowDown => TKey::Down,
        K::ArrowLeft => TKey::Left,
        K::ArrowRight => TKey::Right,
        K::Home => TKey::Home,
        K::End => TKey::End,
        K::PageUp => TKey::PageUp,
        K::PageDown => TKey::PageDown,
        K::Insert => TKey::Insert,
        K::Delete => TKey::Delete,
        K::F1 => TKey::F(1),
        K::F2 => TKey::F(2),
        K::F3 => TKey::F(3),
        K::F4 => TKey::F(4),
        K::F5 => TKey::F(5),
        K::F6 => TKey::F(6),
        K::F7 => TKey::F(7),
        K::F8 => TKey::F(8),
        K::F9 => TKey::F(9),
        K::F10 => TKey::F(10),
        K::F11 => TKey::F(11),
        K::F12 => TKey::F(12),
        K::Space => TKey::Char(' '),
        K::OpenBracket => TKey::Char('['),
        K::CloseBracket => TKey::Char(']'),
        K::Backslash => TKey::Char('\\'),
        K::Minus => TKey::Char('-'),
        K::Slash => TKey::Char('/'),
        k => {
            let name = k.name();
            let mut chars = name.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) if c.is_ascii_alphanumeric() => TKey::Char(c.to_ascii_lowercase()),
                _ => return None,
            }
        }
    })
}

/// The cell under `p`, clamped to the screen.
fn cell_at(origin: Pos2, p: Pos2, cw: f32, rh: f32, rows: u16, cols: u16) -> (u16, u16) {
    let r = ((p.y - origin.y) / rh).floor().clamp(0.0, rows.saturating_sub(1) as f32) as u16;
    let c = ((p.x - origin.x) / cw).floor().clamp(0.0, cols.saturating_sub(1) as f32) as u16;
    (r, c)
}

/// The word around (row, col), for a double click.
fn word_at(screen: &Screen, row: u16, col: u16, cols: u16) -> ((u16, u16), (u16, u16)) {
    let is_word = |c: u16| {
        screen
            .cell(row, c)
            .map(|cell| {
                let s = cell.contents();
                !s.is_empty() && s.chars().all(|ch| ch.is_alphanumeric() || "-_./~:@%+=".contains(ch))
            })
            .unwrap_or(false)
    };
    if !is_word(col) {
        return ((row, col), (row, col));
    }
    let mut a = col;
    while a > 0 && is_word(a - 1) {
        a -= 1;
    }
    let mut b = col;
    while b + 1 < cols && is_word(b + 1) {
        b += 1;
    }
    ((row, a), (row, b))
}

fn selected(sel: Option<((u16, u16), (u16, u16))>, r: u16, c: u16) -> bool {
    let Some((a, b)) = sel else { return false };
    let (s, e) = if a <= b { (a, b) } else { (b, a) };
    (r, c) >= s && (r, c) <= e
}

pub fn show(ui: &mut Ui, tab: &mut TermTab, request_focus: bool) -> TermOutput {
    let font = theme::term_font();
    let (cw, rh) = ui.fonts_mut(|f| (f.glyph_width(&font, 'M'), f.row_height(&font).ceil() + 1.0));
    let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
    let id = resp.id;
    let inner = rect.shrink(PAD);
    let cols = ((inner.width() / cw).floor() as u16).max(10);
    let rows = ((inner.height() / rh).floor() as u16).max(2);
    if tab.term.size() != (rows, cols) {
        tab.term.resize(rows, cols);
        tab.selection = None;
    }
    let origin = inner.min;
    let mac = cfg!(target_os = "macos");

    if request_focus || resp.clicked() || resp.drag_started() || resp.secondary_clicked() {
        resp.request_focus();
    }
    let focused = resp.has_focus();
    let mut out = TermOutput { focused, restart: false };
    let alive = tab.term.is_alive();

    // ----- Keyboard and clipboard -------------------------------------------
    if focused {
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                id,
                EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true },
            )
        });
        let (events, frame_mods) = ui.input(|i| (i.events.clone(), i.modifiers));
        let (app_cursor, alt_screen) = tab.term.screen(|s| (s.application_cursor(), s.alternate_screen()));
        let mut typed = false;
        let send = |bytes: &[u8], typed: &mut bool| {
            let _ = tab.term.write(bytes);
            *typed = true;
        };
        for e in events {
            match e {
                Event::Text(t) => {
                    // Alt+key arrives as both a key and its text; the key is sent.
                    if !(frame_mods.alt && !mac) {
                        send(t.as_bytes(), &mut typed);
                    }
                }
                Event::Copy => {
                    let text = tab.selection.map(|(a, b)| tab.term.screen(|s| hutaca_term::selection_text(s, a, b)));
                    match text {
                        Some(t) if !t.is_empty() => {
                            ui.ctx().copy_text(t);
                            tab.selection = None;
                        }
                        // Ctrl+C without a selection interrupts, as in any terminal.
                        _ if !mac => send(&[0x03], &mut typed),
                        _ => {}
                    }
                }
                Event::Cut if !mac => send(&[0x18], &mut typed),
                Event::Paste(text) => {
                    let _ = tab.term.paste(&text);
                    tab.selection = None;
                }
                Event::Key { key, pressed: true, modifiers, .. } => {
                    if !alive {
                        if key == egui::Key::Enter {
                            out.restart = true;
                        }
                        continue;
                    }
                    // Ctrl+Shift+C / V copy and paste (Cmd+C / V on a Mac come as events).
                    if modifiers.ctrl && modifiers.shift && key == egui::Key::C {
                        if let Some((a, b)) = tab.selection {
                            let t = tab.term.screen(|s| hutaca_term::selection_text(s, a, b));
                            ui.ctx().copy_text(t);
                        }
                        continue;
                    }
                    if modifiers.ctrl && modifiers.shift && key == egui::Key::V {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                        continue;
                    }
                    // Shift+PageUp / PageDown page through the scrollback.
                    if modifiers.shift && !alt_screen && matches!(key, egui::Key::PageUp | egui::Key::PageDown) {
                        let page = rows as i32 - 1;
                        tab.term.scroll(if key == egui::Key::PageUp { page } else { -page });
                        continue;
                    }
                    if mac && modifiers.mac_cmd {
                        // Cmd+K clears, like Terminal.app; other Cmd keys are the app's.
                        if key == egui::Key::K {
                            tab.term.clear();
                        }
                        continue;
                    }
                    let Some(k) = term_key(key) else { continue };
                    let alt = modifiers.alt && !mac;
                    // Plain characters arrive as text.
                    if matches!(k, TKey::Char(_)) && !modifiers.ctrl && !alt {
                        continue;
                    }
                    let mods = Mods { ctrl: modifiers.ctrl, alt, shift: modifiers.shift };
                    if let Some(bytes) = key_bytes(k, mods, app_cursor) {
                        send(&bytes, &mut typed);
                    }
                }
                _ => {}
            }
        }
        if typed {
            tab.term.scroll_to_bottom();
            tab.selection = None;
        }
    }

    // ----- Mouse -------------------------------------------------------------
    if resp.hovered() {
        let dy = ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta.y));
        if dy != 0.0 {
            tab.scroll_rem += dy / rh;
            let lines = tab.scroll_rem.trunc() as i32;
            tab.scroll_rem -= lines as f32;
            if lines != 0 {
                if tab.term.screen(|s| s.alternate_screen()) {
                    // Full-screen programs (less, vim) get arrow keys instead.
                    let app_cursor = tab.term.screen(|s| s.application_cursor());
                    let k = if lines > 0 { TKey::Up } else { TKey::Down };
                    let bytes = key_bytes(k, Mods::NONE, app_cursor).unwrap_or_default();
                    for _ in 0..lines.unsigned_abs().min(10) {
                        let _ = tab.term.write(&bytes);
                    }
                } else {
                    tab.term.scroll(lines);
                }
            }
        }
    }
    if let Some(p) = resp.interact_pointer_pos() {
        let cell = cell_at(origin, p, cw, rh, rows, cols);
        if resp.double_clicked() {
            tab.selection = Some(tab.term.screen(|s| word_at(s, cell.0, cell.1, cols)));
        } else if resp.drag_started() {
            tab.selection = Some((cell, cell));
        } else if resp.dragged()
            && let Some((a, _)) = tab.selection
        {
            tab.selection = Some((a, cell));
        } else if resp.clicked() {
            tab.selection = None;
        }
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
    }
    resp.context_menu(|ui| {
        crate::widgets::menu_items(ui);
        ui.set_min_width(150.0);
        let has_sel = tab.selection.is_some_and(|(a, b)| a != b);
        let copy_label = if mac { "Copy  ⌘C" } else { "Copy  Ctrl+Shift+C" };
        if ui.add_enabled(has_sel, egui::Button::new(copy_label)).clicked() {
            if let Some((a, b)) = tab.selection {
                let t = tab.term.screen(|s| hutaca_term::selection_text(s, a, b));
                ui.ctx().copy_text(t);
            }
            ui.close();
        }
        let paste_label = if mac { "Paste  ⌘V" } else { "Paste  Ctrl+Shift+V" };
        if ui.button(paste_label).clicked() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestPaste);
            ui.close();
        }
        ui.separator();
        if ui.button("Clear").clicked() {
            tab.term.clear();
            ui.close();
        }
    });

    // ----- Drawing -----------------------------------------------------------
    let painter = ui.painter_at(rect);
    let sel = tab.selection.filter(|(a, b)| a != b);
    let sel_fill = theme::SELECTION;
    tab.term.screen(|s| {
        let (cur_r, cur_c) = s.cursor_position();
        let show_cursor = !s.hide_cursor() && s.scrollback() == 0 && alive;
        for r in 0..rows {
            let y = origin.y + r as f32 * rh;
            // Runs of cells that share a style, drawn as one piece of text.
            let mut run = String::new();
            let mut run_start = 0u16;
            let mut run_fmt: Option<TextFormat> = None;
            let flush = |run: &mut String, start: u16, fmt: &Option<TextFormat>| {
                if let Some(f) = fmt
                    && !run.trim_end().is_empty()
                {
                    let mut job = LayoutJob::single_section(std::mem::take(run), f.clone());
                    job.wrap.max_rows = 1;
                    let galley = painter.layout_job(job);
                    painter.galley(pos2(origin.x + start as f32 * cw, y + 1.0), galley, Color32::WHITE);
                }
                run.clear();
            };
            let mut c = 0u16;
            while c < cols {
                let Some(cell) = s.cell(r, c) else { break };
                if cell.is_wide_continuation() {
                    c += 1;
                    continue;
                }
                let mut fg_c = cell.fgcolor();
                if cell.bold()
                    && let Color::Idx(i @ 0..=7) = fg_c
                {
                    fg_c = Color::Idx(i + 8);
                }
                let mut fg = color(fg_c, theme::TEXT);
                let mut bg = match cell.bgcolor() {
                    Color::Default => None,
                    b => Some(color(b, theme::BG_EDITOR)),
                };
                if cell.inverse() {
                    let old_fg = fg;
                    fg = bg.unwrap_or(theme::BG_EDITOR);
                    bg = Some(old_fg);
                }
                if cell.dim() {
                    fg = fg.gamma_multiply(0.6);
                }
                let at_cursor = show_cursor && focused && r == cur_r && c == cur_c && block_cursor(s.cursor_style());
                if at_cursor {
                    fg = theme::BG_EDITOR;
                }
                let width = if cell.is_wide() { 2 } else { 1 };
                let cell_rect = Rect::from_min_size(pos2(origin.x + c as f32 * cw, y), vec2(cw * width as f32, rh));
                if let Some(bg) = bg {
                    painter.rect_filled(cell_rect, 0.0, bg);
                }
                if selected(sel, r, c) {
                    painter.rect_filled(cell_rect, 0.0, sel_fill);
                }
                if at_cursor {
                    painter.rect_filled(cell_rect, CornerRadius::same(1), theme::TEXT);
                }
                let fmt = TextFormat {
                    font_id: FontId::new(font.size, font.family.clone()),
                    color: fg,
                    italics: cell.italic(),
                    underline: if cell.underline() { Stroke::new(1.0, fg) } else { Stroke::NONE },
                    ..Default::default()
                };
                let text = if cell.has_contents() { cell.contents() } else { " " };
                // Wide characters are placed on their own so the grid stays aligned.
                if width == 2 || run_fmt.as_ref() != Some(&fmt) {
                    flush(&mut run, run_start, &run_fmt);
                    run_start = c;
                    run_fmt = Some(fmt);
                }
                run.push_str(text);
                if width == 2 {
                    flush(&mut run, run_start, &run_fmt);
                    run_fmt = None;
                }
                c += width;
            }
            flush(&mut run, run_start, &run_fmt);
        }
        if show_cursor {
            let p = pos2(origin.x + cur_c as f32 * cw, origin.y + cur_r as f32 * rh);
            let cell = Rect::from_min_size(p, vec2(cw, rh));
            match (focused, s.cursor_style()) {
                (true, CursorStyle::BlinkVerticalBar | CursorStyle::SteadyVerticalBar) => {
                    painter.rect_filled(Rect::from_min_size(p, vec2(2.0, rh)), 0.0, theme::TEXT);
                }
                (true, CursorStyle::BlinkUnderline | CursorStyle::SteadyUnderline) => {
                    painter.rect_filled(
                        Rect::from_min_size(pos2(p.x, p.y + rh - 2.0), vec2(cw, 2.0)),
                        0.0,
                        theme::TEXT,
                    );
                }
                (true, _) => {}
                (false, _) => {
                    painter.rect_stroke(
                        cell.shrink(0.5),
                        1.0,
                        Stroke::new(1.0, theme::TEXT_WEAK),
                        egui::StrokeKind::Inside,
                    );
                }
            }
        }
        if s.scrollback() > 0 {
            let label = format!("↑ {} lines", s.scrollback());
            let galley = painter.layout_no_wrap(label, FontId::proportional(theme::FS_SMALL), theme::TEXT);
            let r = Rect::from_min_size(
                pos2(rect.right() - galley.size().x - 22.0, rect.top() + 6.0),
                galley.size() + vec2(14.0, 6.0),
            );
            painter.rect_filled(r, theme::radius::SMALL, theme::BG_CARD);
            painter.galley(r.min + vec2(7.0, 3.0), galley, theme::TEXT);
        }
    });

    if !alive {
        let code = tab.term.exit_code().map(|c| format!(" with code {c}")).unwrap_or_default();
        let msg = format!("Process exited{code}. Press Enter to restart.");
        let galley = painter.layout_no_wrap(msg, FontId::proportional(theme::FS_UI), theme::TEXT);
        let size = galley.size() + vec2(24.0, 12.0);
        let r = Rect::from_min_size(pos2(rect.center().x - size.x / 2.0, rect.bottom() - size.y - 10.0), size);
        painter.rect(
            r,
            theme::radius::BASE,
            theme::BG_CARD,
            Stroke::new(1.0, theme::BORDER_STRONG),
            egui::StrokeKind::Inside,
        );
        painter.galley(r.min + vec2(12.0, 6.0), galley, theme::TEXT);
    }
    out.focused = resp.has_focus();
    out
}

fn block_cursor(style: CursorStyle) -> bool {
    matches!(style, CursorStyle::Default | CursorStyle::BlinkBlock | CursorStyle::SteadyBlock)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_map_to_terminal_keys() {
        assert_eq!(term_key(egui::Key::A), Some(TKey::Char('a')));
        assert_eq!(term_key(egui::Key::Num5), Some(TKey::Char('5')));
        assert_eq!(term_key(egui::Key::ArrowUp), Some(TKey::Up));
        assert_eq!(term_key(egui::Key::F12), Some(TKey::F(12)));
        assert_eq!(term_key(egui::Key::OpenBracket), Some(TKey::Char('[')));
    }

    #[test]
    fn cells_and_selection() {
        let o = pos2(10.0, 20.0);
        assert_eq!(cell_at(o, pos2(10.0, 20.0), 8.0, 18.0, 24, 80), (0, 0));
        assert_eq!(cell_at(o, pos2(35.0, 57.0), 8.0, 18.0, 24, 80), (2, 3));
        assert_eq!(cell_at(o, pos2(9000.0, 9000.0), 8.0, 18.0, 24, 80), (23, 79));
        let sel = Some(((2, 70), (1, 5)));
        assert!(selected(sel, 1, 79));
        assert!(selected(sel, 2, 0));
        assert!(!selected(sel, 2, 71));
        assert!(!selected(sel, 1, 4));
    }

    #[test]
    fn colors_follow_the_palette() {
        assert_eq!(color(Color::Default, theme::TEXT), theme::TEXT);
        assert_eq!(color(Color::Idx(1), theme::TEXT), theme::ANSI[1]);
        assert_eq!(color(Color::Idx(16), theme::TEXT), Color32::from_rgb(0, 0, 0));
        assert_eq!(color(Color::Idx(231), theme::TEXT), Color32::from_rgb(255, 255, 255));
        assert_eq!(color(Color::Rgb(1, 2, 3), theme::TEXT), Color32::from_rgb(1, 2, 3));
    }
}
