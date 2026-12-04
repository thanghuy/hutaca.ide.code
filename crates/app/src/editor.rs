//! An open file and the code editor that shows it: syntax colors, line
//! numbers, breakpoints in the left gutter, the debugger's current line and
//! squiggles under problems.

use std::collections::BTreeSet;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};

use egui::text::{CCursor, CCursorRange, LayoutJob, LayoutSection, TextFormat};
use egui::{
    Align, Id, Margin, Rect, ScrollArea, Sense, Shape, Stroke, StrokeKind, TextBuffer, TextEdit, Ui, pos2, vec2,
};
use hutaca_core::edit::{self, Command, Selection};
use hutaca_core::highlight::tokenize;
use hutaca_core::{Language, Problem, Severity, TokenKind};

use crate::theme;

/// Files larger than this open read-only as plain text, to stay smooth.
pub const HIGHLIGHT_LIMIT: usize = 2 * 1024 * 1024;

pub struct Document {
    pub path: PathBuf,
    pub text: String,
    pub lang: Language,
    pub revision: u64,
    pub saved_revision: u64,
    pub lsp_revision: u64,
    pub last_edit: Option<Instant>,
    /// (line, column in chars) of the cursor.
    pub cursor: (usize, usize),
    /// The selection in chars (anchor, cursor), as egui last reported it.
    selection: Selection,
    /// A jump waiting for the next frame: (line, column).
    pub goto: Option<(usize, usize)>,
    /// With `goto`: select up to this char index, and leave the focus where it is (the find bar).
    pub goto_select: Option<usize>,
    /// Frames left to keep asking for the keyboard after a jump: a dialog
    /// that just closed (Go to line, New file) can still hold it for a frame.
    focus_frames: u8,
    /// A line command from outside the editor (the command palette), run next frame.
    pub pending_command: Option<Command>,
    /// One level of indentation in this file (`"\t"` or spaces), for Tab and Enter.
    pub indent: String,
    /// The file on disk changed (or went away) while this tab had unsaved edits.
    pub conflict: Option<Conflict>,
    /// The file as last read or written, to notice changes made outside (an AI agent, git).
    disk: Option<DiskStamp>,
    /// The text as of the last edit seen, so an edit can tell which lines moved.
    shadow: String,
    cache: Cache,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Conflict {
    /// Changed on disk; the tab has edits of its own.
    Changed,
    /// Deleted on disk; saving writes it again.
    Deleted,
}

/// What [`Document::check_disk`] found.
#[derive(Debug, PartialEq, Eq)]
pub enum DiskChange {
    /// The file now holds this text.
    Changed(String),
    Deleted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DiskStamp {
    modified: Option<SystemTime>,
    len: u64,
    hash: u64,
}

impl DiskStamp {
    fn of(path: &Path, text: &str) -> Option<Self> {
        let meta = std::fs::metadata(path).ok()?;
        Some(Self { modified: meta.modified().ok(), len: meta.len(), hash: hash_text(text) })
    }
}

#[derive(Default)]
struct Cache {
    hash: u64,
    job: Option<LayoutJob>,
    lines_revision: Option<u64>,
    /// Char index where each line starts.
    line_starts: Vec<usize>,
}

impl Document {
    pub fn new(path: PathBuf, text: String) -> Self {
        let lang = Language::from_path(&path);
        let disk = DiskStamp::of(&path, &text);
        Self {
            indent: edit::detect_indent(&text),
            conflict: None,
            disk,
            path,
            shadow: text.clone(),
            text,
            lang,
            revision: 0,
            saved_revision: 0,
            lsp_revision: 0,
            last_edit: None,
            cursor: (0, 0),
            selection: Selection::default(),
            goto: None,
            goto_select: None,
            focus_frames: 0,
            pending_command: None,
            cache: Cache::default(),
        }
    }

    pub fn open(path: &Path) -> Result<Self, String> {
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        if bytes.len() > 20 * 1024 * 1024 {
            return Err("file is larger than 20 MB".into());
        }
        if bytes.iter().take(8000).any(|&b| b == 0) {
            return Err("binary file".into());
        }
        let text = String::from_utf8(bytes).map_err(|_| "not UTF-8 text".to_string())?;
        Ok(Self::new(path.to_path_buf(), text))
    }

    pub fn is_dirty(&self) -> bool {
        self.revision != self.saved_revision
    }

    pub fn save(&mut self) -> std::io::Result<()> {
        // Write next to the file, then rename: a crash never leaves half a file.
        let tmp = self
            .path
            .with_extension(format!("{}.hutaca-tmp", self.path.extension().and_then(|e| e.to_str()).unwrap_or("")));
        std::fs::write(&tmp, &self.text)?;
        if let Ok(meta) = std::fs::metadata(&self.path) {
            let _ = std::fs::set_permissions(&tmp, meta.permissions());
        }
        std::fs::rename(&tmp, &self.path).inspect_err(|_| {
            let _ = std::fs::remove_file(&tmp);
        })?;
        self.saved_revision = self.revision;
        self.disk = DiskStamp::of(&self.path, &self.text);
        self.conflict = None;
        Ok(())
    }

    /// The file was renamed or moved: the same text under a new name (maybe a new language).
    pub fn set_path(&mut self, path: PathBuf) {
        self.lang = Language::from_path(&path);
        self.path = path;
        self.cache = Cache::default();
    }

    /// Replaces the whole text as one edit (replace all, reload); returns the old text.
    pub fn set_text(&mut self, text: String) -> String {
        self.shadow = text.clone();
        self.revision += 1;
        self.last_edit = Some(Instant::now());
        std::mem::replace(&mut self.text, text)
    }

    /// Takes the file's text from disk, dropping any edits; returns the old text.
    pub fn reload(&mut self, text: String) -> String {
        let old = self.set_text(text);
        self.saved_revision = self.revision;
        self.disk = DiskStamp::of(&self.path, &self.text);
        self.indent = edit::detect_indent(&self.text);
        self.conflict = None;
        old
    }

    /// Looks at the file on disk: a cheap `stat`, then the content only when
    /// the size or time moved. Reports each change once.
    pub fn check_disk(&mut self) -> Option<DiskChange> {
        let Ok(meta) = std::fs::metadata(&self.path) else {
            if self.conflict == Some(Conflict::Deleted) {
                return None;
            }
            self.disk = None;
            return Some(DiskChange::Deleted);
        };
        let (modified, len) = (meta.modified().ok(), meta.len());
        if let Some(d) = &self.disk
            && d.modified == modified
            && d.len == len
        {
            return None;
        }
        let bytes = std::fs::read(&self.path).ok()?;
        let text = String::from_utf8(bytes).ok()?;
        let hash = hash_text(&text);
        let was = self.disk.replace(DiskStamp { modified, len, hash });
        if was.is_some_and(|d| d.hash == hash) {
            return None; // touched, not changed
        }
        if was.is_none() && self.conflict != Some(Conflict::Deleted) {
            return None; // never stamped (a new, unsaved file)
        }
        // The disk now holds exactly the tab's text (back after a delete, or
        // the same edit made outside): nothing to reload, nothing unsaved.
        if hash == hash_text(&self.text) {
            self.conflict = None;
            self.saved_revision = self.revision;
            return None;
        }
        Some(DiskChange::Changed(text))
    }

    pub fn file_name(&self) -> String {
        self.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }

    pub fn line_count(&mut self) -> usize {
        self.line_starts().len()
    }

    fn line_starts(&mut self) -> &[usize] {
        if self.cache.lines_revision != Some(self.revision) {
            let mut starts = vec![0];
            for (i, c) in self.text.chars().enumerate() {
                if c == '\n' {
                    starts.push(i + 1);
                }
            }
            self.cache.line_starts = starts;
            self.cache.lines_revision = Some(self.revision);
        }
        &self.cache.line_starts
    }

    pub fn char_index(&mut self, line: usize, column: usize) -> usize {
        let starts = self.line_starts();
        let line = line.min(starts.len() - 1);
        let start = starts[line];
        let end = starts.get(line + 1).map_or(usize::MAX, |n| n - 1);
        (start + column).min(end)
    }

    pub fn position_of(&mut self, char_index: usize) -> (usize, usize) {
        let starts = self.line_starts();
        let line = match starts.binary_search(&char_index) {
            Ok(l) => l,
            Err(n) => n - 1,
        };
        (line, char_index - starts[line])
    }

    /// The text of a 0-based line.
    pub fn line_text(&self, line: usize) -> &str {
        self.text.lines().nth(line).unwrap_or("")
    }

    /// Byte offset of the cursor.
    pub fn cursor_offset(&self) -> usize {
        let index = hutaca_core::LineIndex::new(&self.text);
        index.offset(&self.text, self.cursor.0, self.cursor.1)
    }
}

fn hash_text(text: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

fn layout_job(text: &str, lang: Language) -> LayoutJob {
    let font = theme::code_font();
    let mut job = LayoutJob { text: text.to_owned(), ..Default::default() };
    job.wrap.max_width = f32::INFINITY;
    let tokens = if text.len() > HIGHLIGHT_LIMIT { Vec::new() } else { tokenize(text, lang) };
    let mut push = |range: std::ops::Range<usize>, kind: TokenKind| {
        let color = theme::token_color(kind);
        let italics = kind == TokenKind::Comment;
        // Merge with the previous section when it looks the same.
        if let Some(last) = job.sections.last_mut()
            && last.byte_range.end.0 == range.start
            && last.format.color == color
            && last.format.italics == italics
        {
            last.byte_range.end = egui::text::ByteIndex(range.end);
            return;
        }
        job.sections.push(LayoutSection {
            leading_space: 0.0,
            wrap_indent: 0.0,
            byte_range: egui::text::ByteIndex(range.start)..egui::text::ByteIndex(range.end),
            format: TextFormat { font_id: font.clone(), color, italics, ..Default::default() },
        });
    };
    if tokens.is_empty() {
        push(0..text.len(), TokenKind::Text);
    }
    for t in tokens {
        // Whitespace takes the previous color so sections merge.
        let kind = if t.kind == TokenKind::Whitespace { TokenKind::Ident } else { t.kind };
        push(t.start..t.end, kind);
    }
    job
}

pub struct EditorState<'a> {
    pub breakpoints: Option<&'a BTreeSet<usize>>,
    pub debug_line: Option<usize>,
    pub problems: &'a [&'a Problem],
    /// Find-in-file matches (char ranges, sorted) and the current one.
    pub matches: &'a [std::ops::Range<usize>],
    pub current_match: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditorAction {
    ShowCallers,
    GoToDefinition,
}

#[derive(Default)]
pub struct EditorOutput {
    pub toggled_breakpoint: Option<usize>,
    pub changed: bool,
    /// The text before this frame's edit.
    pub previous_text: Option<String>,
    pub action: Option<EditorAction>,
}

/// The editor's own keys, in the order they were pressed, taken out of the
/// input so the TextEdit doesn't also handle them.
fn take_commands(i: &mut egui::InputState) -> Vec<Command> {
    let mut out = Vec::new();
    i.events.retain(|e| match e {
        egui::Event::Key { key, pressed: true, modifiers, .. } => match command_for(*key, *modifiers) {
            Some(c) => {
                out.push(c);
                false
            }
            None => true,
        },
        _ => true,
    });
    out
}

fn command_for(key: egui::Key, modifiers: egui::Modifiers) -> Option<Command> {
    use egui::{Key, Modifiers as M};
    // A pattern without Shift or Alt matches with them too: those go first.
    let keys = [
        (M::ALT | M::SHIFT, Key::ArrowUp, Command::DuplicateUp),
        (M::ALT | M::SHIFT, Key::ArrowDown, Command::DuplicateDown),
        (M::ALT, Key::ArrowUp, Command::MoveUp),
        (M::ALT, Key::ArrowDown, Command::MoveDown),
        (M::COMMAND | M::SHIFT, Key::K, Command::DeleteLines),
        (M::COMMAND, Key::Slash, Command::ToggleComment),
        (M::COMMAND | M::SHIFT, Key::Enter, Command::InsertLineAbove),
        (M::COMMAND, Key::Enter, Command::InsertLineBelow),
        (M::COMMAND, Key::L, Command::SelectLine),
        (M::COMMAND, Key::CloseBracket, Command::IndentLines),
        (M::COMMAND, Key::OpenBracket, Command::Outdent),
        (M::SHIFT, Key::Tab, Command::Outdent),
        (M::NONE, Key::Tab, Command::Indent),
        (M::NONE, Key::Enter, Command::Newline),
    ];
    keys.into_iter().find(|(m, k, _)| *k == key && modifiers.matches_logically(*m)).map(|(_, _, c)| c)
}

pub fn editor_id(path: &Path) -> Id {
    Id::unique(("hutaca-editor", path))
}

pub fn show(ui: &mut Ui, doc: &mut Document, state: &EditorState<'_>, labels: (&str, &str)) -> EditorOutput {
    let mut out = EditorOutput::default();
    let font = theme::code_font();
    let (row_h, char_w) = ui.ctx().fonts_mut(|f| (f.row_height(&font), f.glyph_width(&font, '0')));
    let lines = doc.line_count();
    let digits = lines.to_string().len().max(3) as f32;
    let gutter_w = 22.0 + digits * char_w + 18.0;
    let id = editor_id(&doc.path);

    // A pending jump: place the cursor before the editor runs.
    let goto = doc.goto.take();
    if let Some((line, col)) = goto {
        let index = doc.char_index(line, col);
        let mut st = TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
        let range = match doc.goto_select.take() {
            Some(end) => CCursorRange::two(CCursor::new(index), CCursor::new(end)),
            None => {
                doc.focus_frames = 3;
                CCursorRange::one(CCursor::new(index))
            }
        };
        st.cursor.set_char_range(Some(range));
        st.store(ui.ctx(), id);
    }
    if doc.focus_frames > 0 {
        doc.focus_frames -= 1;
        if ui.memory(|m| m.has_focus(id)) {
            doc.focus_frames = 0;
        } else {
            ui.ctx().memory_mut(|m| m.request_focus(id));
        }
    }

    // Line commands (Tab over a selection, Enter keeping the indentation,
    // Ctrl+/, Alt+↑/↓…): taken from the input before the TextEdit sees it.
    let mut commanded = false;
    let mut commands = if ui.memory(|m| m.has_focus(id)) { ui.input_mut(take_commands) } else { Vec::new() };
    if let Some(command) = doc.pending_command.take() {
        commands.push(command);
        doc.focus_frames = 3;
        ui.ctx().memory_mut(|m| m.request_focus(id));
    }
    if !commands.is_empty() {
        let mut st = TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
        let mut selection =
            st.cursor.char_range().map_or(doc.selection, |r| Selection::new(r.secondary.index.0, r.primary.index.0));
        for command in commands {
            let options = edit::Options { indent: &doc.indent, comment: doc.lang.comment() };
            if let Some(e) = edit::apply(command, &doc.text, selection, options) {
                doc.text = e.text;
                selection = e.selection;
                commanded = true;
            }
        }
        if commanded {
            let (a, c) = (CCursor::new(selection.anchor), CCursor::new(selection.cursor));
            st.cursor.set_char_range(Some(CCursorRange::two(a, c)));
            st.store(ui.ctx(), id);
        }
    }

    let cursor_line = doc.cursor.0;
    let scroll = ScrollArea::both().id_salt(("editor-scroll", &doc.path)).auto_shrink([false, false]).show(ui, |ui| {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            let height = lines as f32 * row_h + 200.0;
            ui.allocate_exact_size(vec2(gutter_w, height), Sense::hover());
            let background = ui.painter().add(Shape::Noop);

            let Document { text, lang, cache, .. } = doc;
            let lang = *lang;
            let mut layouter = |ui: &Ui, buf: &dyn TextBuffer, _wrap: f32| {
                let s = buf.as_str();
                let h = hash_text(s);
                if cache.hash != h || cache.job.is_none() {
                    cache.job = Some(layout_job(s, lang));
                    cache.hash = h;
                }
                let job = cache.job.clone().unwrap_or_default();
                ui.ctx().fonts_mut(|f| f.layout_job(job))
            };
            let edit = TextEdit::multiline(text)
                .id(id)
                .font(font.clone())
                .code_editor()
                .frame(egui::Frame::NONE)
                .margin(Margin::ZERO)
                .desired_width(f32::INFINITY)
                .desired_rows(lines)
                .lock_focus(true)
                .layouter(&mut layouter)
                .show(ui);
            (background, edit)
        })
        .inner
    });
    let (background, edit) = scroll.inner;
    let response = edit.response.response.clone();
    let galley = edit.galley.clone();
    let origin = edit.galley_pos;
    let painter = ui.painter_at(scroll.inner_rect);

    if response.changed() || commanded {
        doc.revision += 1;
        doc.last_edit = Some(Instant::now());
        out.changed = true;
        out.previous_text = Some(std::mem::replace(&mut doc.shadow, doc.text.clone()));
    }
    if let Some(range) = edit.cursor_range {
        doc.cursor = doc.position_of(range.primary.index.0);
        doc.selection = Selection::new(range.secondary.index.0, range.primary.index.0);
    }

    let row_y = |line: usize| origin.y + galley.rows.get(line).map_or(line as f32 * row_h, |r| r.pos.y);
    let full_width =
        |y: f32| Rect::from_min_max(pos2(scroll.inner_rect.left(), y), pos2(scroll.inner_rect.right(), y + row_h));

    let clip = scroll.inner_rect;
    // From the galley's own rows: its line spacing isn't exactly `row_h`, and
    // the difference adds up far down a file.
    let line_at = |y: f32| {
        let y = y - origin.y;
        match galley.rows.len() {
            0 => (y / row_h).floor().max(0.0) as usize,
            n => {
                let i = galley.rows.partition_point(|r| r.pos.y <= y).saturating_sub(1);
                // Below the last line: no line.
                if i == n - 1 && y >= galley.rows[i].pos.y + row_h { n } else { i }
            }
        }
    };
    let first = line_at(clip.top());
    let last = (line_at(clip.bottom()) + 2).min(lines);

    // Background: the debugger's line, else the cursor's line, then find matches.
    let mut bg = Vec::new();
    if response.has_focus() || state.debug_line.is_none() {
        bg.push(Shape::rect_filled(full_width(row_y(cursor_line)), 0.0, theme::CURRENT_LINE));
    }
    if let Some(line) = state.debug_line {
        bg.push(Shape::rect_filled(full_width(row_y(line)), 0.0, theme::DEBUG_LINE));
    }
    if !state.matches.is_empty() {
        let (from, to) = (doc.char_index(first, 0), doc.char_index(last, 0));
        let start = state.matches.partition_point(|m| m.end < from);
        for (k, m) in state.matches.iter().enumerate().skip(start).take_while(|(_, m)| m.start <= to) {
            let a = galley.pos_from_cursor(CCursor::new(m.start));
            let b = galley.pos_from_cursor(CCursor::new(m.end));
            let rect = Rect::from_min_max(origin + a.left_top().to_vec2(), origin + vec2(b.left(), a.bottom()));
            if state.current_match == Some(k) {
                bg.push(Shape::rect_filled(rect.expand(1.0), 2.0, theme::ACCENT.gamma_multiply(0.45)));
                bg.push(Shape::rect_stroke(
                    rect.expand(1.0),
                    2.0,
                    Stroke::new(1.0, theme::ACCENT),
                    StrokeKind::Outside,
                ));
            } else {
                bg.push(Shape::rect_filled(rect, 2.0, theme::YELLOW.gamma_multiply(0.22)));
            }
        }
    }
    painter.set(background, Shape::Vec(bg));

    // Gutter: numbers, breakpoints, the debug arrow. It stays put when the
    // code scrolls sideways, and is drawn over the text that scrolls under it.
    let gutter = Rect::from_min_max(clip.left_top(), pos2(clip.left() + gutter_w, clip.bottom()));
    let gutter_resp = ui.interact(gutter, id.with("gutter"), Sense::click());
    let hover_line = gutter_resp.hover_pos().map(|p| line_at(p.y)).filter(|l| *l < lines);
    painter.rect_filled(gutter, 0.0, theme::BG_EDITOR);
    for line in first..last {
        let y = row_y(line);
        let mid = y + row_h / 2.0;
        let number_color = if line == cursor_line { theme::TEXT } else { theme::TEXT_FAINT };
        painter.text(
            pos2(gutter.right() - 14.0, mid),
            egui::Align2::RIGHT_CENTER,
            (line + 1).to_string(),
            font.clone(),
            number_color,
        );
        let dot = pos2(gutter.left() + 11.0, mid);
        if state.breakpoints.is_some_and(|b| b.contains(&line)) {
            painter.circle_filled(dot, 5.0, theme::RED);
        } else if hover_line == Some(line) {
            painter.circle_filled(dot, 5.0, theme::RED.gamma_multiply(0.35));
        }
        if state.debug_line == Some(line) {
            let x = gutter.left() + 4.0;
            painter.add(Shape::convex_polygon(
                vec![
                    pos2(x, mid - 5.0),
                    pos2(x + 9.0, mid - 5.0),
                    pos2(x + 14.0, mid),
                    pos2(x + 9.0, mid + 5.0),
                    pos2(x, mid + 5.0),
                ],
                theme::YELLOW,
                Stroke::new(1.0, theme::BG_EDITOR),
            ));
        }
    }
    if gutter_resp.clicked()
        && let Some(line) = hover_line
    {
        out.toggled_breakpoint = Some(line);
    }
    if gutter_resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    // Squiggles under problems, with the message on hover.
    for (i, p) in state.problems.iter().enumerate() {
        if p.line < first || p.line >= last {
            continue;
        }
        let line_text = doc.line_text(p.line).to_string();
        let word_len =
            line_text.chars().skip(p.column).take_while(|c| hutaca_core::text::is_ident_char(*c)).count().max(1);
        let start = doc.char_index(p.line, p.column);
        let a = galley.pos_from_cursor(CCursor::new(start));
        let b = galley.pos_from_cursor(CCursor::new(start + word_len));
        let y = origin.y + a.bottom() - 1.0;
        let (x0, x1) = (origin.x + a.left(), (origin.x + b.left()).max(origin.x + a.left() + char_w));
        let color = match p.severity {
            Severity::Error => theme::RED,
            Severity::Warning => theme::YELLOW,
            Severity::Info => theme::BLUE,
        };
        let mut pts = Vec::new();
        let mut x = x0;
        let mut up = true;
        while x <= x1 {
            pts.push(pos2(x, if up { y - 1.5 } else { y + 1.0 }));
            x += 2.5;
            up = !up;
        }
        painter.add(Shape::line(pts, Stroke::new(1.0, color)));
        let rect = Rect::from_min_max(pos2(x0, origin.y + a.top()), pos2(x1, y + 2.0));
        ui.interact(rect, id.with(("problem", i)), Sense::hover()).on_hover_text(format!(
            "{}  {}",
            p.message,
            if p.code.is_empty() { String::new() } else { format!("({})", p.code) }
        ));
    }

    // After a jump, bring the line into view.
    if let Some((line, _)) = goto {
        let y = row_y(line);
        ui.scroll_to_rect(Rect::from_min_size(pos2(origin.x, y), vec2(1.0, row_h)), Some(Align::Center));
    }

    response.context_menu(|ui| {
        if ui.button(labels.0).clicked() {
            out.action = Some(EditorAction::ShowCallers);
            ui.close();
        }
        if ui.button(labels.1).clicked() {
            out.action = Some(EditorAction::GoToDefinition);
            ui.close();
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_and_jumps() {
        let mut d = Document::new("a.cs".into(), "ab\nđặt x\n\nlast".into());
        assert_eq!(d.line_count(), 4);
        assert_eq!(d.char_index(1, 4), 7);
        assert_eq!(d.position_of(7), (1, 4));
        assert_eq!(d.char_index(1, 99), 8, "clamped to the line end");
        assert_eq!(d.char_index(99, 0), 10, "clamped to the last line");
        d.cursor = (1, 4);
        assert_eq!(&d.text[d.cursor_offset()..], "x\n\nlast");
        assert_eq!(d.line_text(3), "last");
    }

    /// One frame of the editor in a window-less egui, with these key presses.
    fn frame(ctx: &egui::Context, doc: &mut Document, keys: &[(egui::Key, egui::Modifiers)]) -> EditorOutput {
        let events = keys
            .iter()
            .map(|&(key, modifiers)| egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            })
            .collect();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0))),
            events,
            ..Default::default()
        };
        let state =
            EditorState { breakpoints: None, debug_line: None, problems: &[], matches: &[], current_match: None };
        let mut out = EditorOutput::default();
        ctx.run_ui(input, |ui| out = show(ui, doc, &state, ("", ""))).textures_delta.clear();
        out
    }

    #[test]
    fn editor_keys_run_line_commands() {
        use egui::{Key, Modifiers as M};
        let ctx = egui::Context::default();
        let mut d = Document::new("a.ts".into(), "if (x) {\n    a();\n}\n".into());
        d.goto = Some((0, 8)); // focus the editor, caret after `{`
        frame(&ctx, &mut d, &[]);
        let out = frame(&ctx, &mut d, &[(Key::Enter, M::NONE)]);
        assert_eq!(d.text, "if (x) {\n    \n    a();\n}\n", "Enter indents after a brace");
        assert!(out.changed && out.previous_text.is_some());
        assert_eq!(d.revision, 1);
        frame(&ctx, &mut d, &[(Key::ArrowDown, M::ALT)]);
        assert_eq!(d.text, "if (x) {\n    a();\n    \n}\n", "Alt+Down moves the line");
        frame(&ctx, &mut d, &[(Key::Tab, M::SHIFT)]);
        assert_eq!(d.text, "if (x) {\n    a();\n\n}\n", "Shift+Tab outdents, not Tab");
        frame(&ctx, &mut d, &[(Key::ArrowUp, M::ALT | M::SHIFT)]);
        assert_eq!(d.text, "if (x) {\n    a();\n\n\n}\n", "Alt+Shift+Up duplicates, not moves");
        frame(&ctx, &mut d, &[(Key::ArrowUp, M::ALT), (Key::ArrowUp, M::ALT)]);
        assert_eq!(d.text, "\nif (x) {\n    a();\n\n}\n", "every key of a frame, in order");
        d.goto = Some((2, 0));
        frame(&ctx, &mut d, &[]);
        frame(&ctx, &mut d, &[(Key::Slash, M::COMMAND)]);
        assert_eq!(d.text, "\nif (x) {\n    // a();\n\n}\n");
        assert_eq!(d.revision, 6, "one revision per frame that edited");
        frame(&ctx, &mut d, &[(Key::Enter, M::COMMAND | M::SHIFT)]);
        assert_eq!(d.text, "\nif (x) {\n    \n    // a();\n\n}\n", "Ctrl+Shift+Enter: a line above");
        frame(&ctx, &mut d, &[(Key::CloseBracket, M::COMMAND)]);
        assert_eq!(d.text, "\nif (x) {\n        \n    // a();\n\n}\n", "Ctrl+]");
        frame(&ctx, &mut d, &[(Key::Enter, M::COMMAND)]);
        assert_eq!(d.text, "\nif (x) {\n        \n        \n    // a();\n\n}\n", "Ctrl+Enter: a line below");
        d.pending_command = Some(Command::DeleteLines);
        frame(&ctx, &mut d, &[]);
        assert_eq!(d.text, "\nif (x) {\n        \n    // a();\n\n}\n", "a command from the palette");
    }

    #[test]
    fn layout_job_covers_text_and_merges() {
        let text = "var total = orders.Sum(o => o.Total); // done";
        let job = layout_job(text, Language::CSharp);
        let mut pos = 0;
        for s in &job.sections {
            assert_eq!(s.byte_range.start.0, pos);
            pos = s.byte_range.end.0;
        }
        assert_eq!(pos, text.len());
        assert!(job.sections.len() < tokenize(text, Language::CSharp).len());
        assert!(job.sections.last().unwrap().format.italics);
    }

    #[test]
    fn save_is_atomic_and_marks_clean() {
        let dir = std::env::temp_dir().join(format!("hutaca-doc-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("A.cs");
        std::fs::write(&path, "old").unwrap();
        let mut d = Document::open(&path).unwrap();
        d.text = "new".into();
        d.revision += 1;
        assert!(d.is_dirty());
        d.save().unwrap();
        assert!(!d.is_dirty());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "new");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "no temp file left");
        std::fs::write(dir.join("bin.dat"), [0u8, 1, 2]).unwrap();
        assert!(Document::open(&dir.join("bin.dat")).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
