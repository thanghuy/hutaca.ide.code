//! An open file and the code editor that shows it: syntax colors, line
//! numbers, breakpoints in the left gutter, the debugger's current line and
//! squiggles under problems.
//!
//! The text lives in a [`hutaca_text::Editor`]: VS Code's piece tree with its
//! cursors, undo stack and editing commands. Keys, mouse and clipboard go
//! through it, so typing, Enter, Tab, brackets, multi-cursor and undo behave as
//! in VS Code. The editor paints only the lines in view; the line commands
//! (move, duplicate, comment) still come from `hutaca_core::edit`.

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Instant, SystemTime};

use egui::text::{CCursor, LayoutJob, LayoutSection, TextFormat};
use egui::{
    Align, Event, Galley, Id, Key, Modifiers, Rect, ScrollArea, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2,
};
use hutaca_core::edit::{self, Command};

use crate::ui::RowStatus;
use hutaca_core::highlight::{Token, tokenize};
use hutaca_core::{Language, Problem, Severity, TokenKind};
use hutaca_text::cursor::{CharClass, CursorConfig, Selection, WordClassifier, WordNavigation};
use hutaca_text::{Edit, Editor, Eol, Position, TextBufferBuilder, TextModel};

use crate::icons::{self, Icon};
use crate::theme::{self, icon_size};

/// Files larger than this open read-only as plain text, to stay smooth.
pub const HIGHLIGHT_LIMIT: usize = 2 * 1024 * 1024;

pub struct Document {
    pub path: PathBuf,
    pub lang: Language,
    pub revision: u64,
    pub saved_revision: u64,
    pub lsp_revision: u64,
    pub last_edit: Option<Instant>,
    /// (line, column in chars) of the primary cursor.
    pub cursor: (usize, usize),
    /// A jump waiting for the next frame: (line, column in chars).
    pub goto: Option<(usize, usize)>,
    /// With `goto`: select up to this char index, and leave the focus where it is (the find bar).
    pub goto_select: Option<usize>,
    /// Frames left to keep asking for the keyboard after a jump: a dialog
    /// that just closed (Go to line, New file) can still hold it for a frame.
    focus_frames: u8,
    /// A line command from outside the editor (the command palette), run next frame.
    pub pending_command: Option<Command>,
    /// One level of indentation in this file (`"\t"` or spaces), for the line commands.
    pub indent: String,
    /// The file on disk changed (or went away) while this tab had unsaved edits.
    pub conflict: Option<Conflict>,
    /// The file as last read or written, to notice changes made outside (an AI agent, git).
    disk: Option<DiskStamp>,
    editor: Editor,
    /// The whole text, made from the piece tree when asked for and kept until the next edit.
    text: OnceCell<String>,
    /// The text before the first edit of this frame, so an edit can tell which lines moved.
    before_edit: Option<String>,
    /// What the editor last put on the clipboard, so pasting it back knows how it was copied.
    copied: Option<Copied>,
    /// Lines that fit in the view, for Page Up and Page Down.
    page_rows: usize,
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

/// A copy made in this editor: the text, each cursor's part, and whether it was whole lines (a copy with
/// nothing selected, which pastes above the cursor's line).
struct Copied {
    text: String,
    per_cursor: Vec<String>,
    whole_lines: bool,
}

/// What is worked out from the text once per version of it.
#[derive(Default)]
struct Cache {
    version: Option<u64>,
    /// Char index where each line starts.
    line_starts: Vec<usize>,
    /// Syntax tokens, byte ranges of the whole text.
    tokens: Vec<Token>,
    /// The longest line, in columns (a tab counts 4).
    widest: usize,
}

/// The piece tree of `text` as it is on disk: line breaks left as they are.
fn model(text: &str) -> TextModel<Vec<Selection>> {
    let mut b = TextBufferBuilder::new();
    b.accept_chunk(text);
    TextModel::from_built(b.finish(false, Eol::Lf))
}

fn cursor_config(indent: &str) -> CursorConfig {
    let mut config = CursorConfig::default();
    if indent == "\t" {
        config.insert_spaces = false;
    } else {
        let n = indent.len().max(1);
        config.tab_size = n;
        config.indent_size = n;
    }
    config
}

/// The byte column of char column `chars` of `line`.
fn byte_col(line: &str, chars: usize) -> usize {
    line.char_indices().nth(chars).map_or(line.len(), |(i, _)| i)
}

/// The char column of byte column `bytes` of `line`.
fn char_col(line: &str, bytes: usize) -> usize {
    let mut b = bytes.min(line.len());
    while !line.is_char_boundary(b) {
        b -= 1;
    }
    line[..b].chars().count()
}

/// Line and byte column of byte `offset` of `text`.
fn position_in(text: &str, offset: usize) -> Position {
    let before = &text[..offset.min(text.len())];
    let line = before.matches('\n').count();
    let start = before.rfind('\n').map_or(0, |i| i + 1);
    Position::new(line, before.len() - start)
}

impl Document {
    pub fn new(path: PathBuf, text: String) -> Self {
        let lang = Language::from_path(&path);
        let disk = DiskStamp::of(&path, &text);
        let indent = edit::detect_indent(&text);
        let mut editor = Editor::new(model(&text), cursor_config(&indent));
        editor.set_language(lang.editor_config());
        Self {
            indent,
            conflict: None,
            disk,
            path,
            lang,
            revision: 0,
            saved_revision: 0,
            lsp_revision: 0,
            last_edit: None,
            cursor: (0, 0),
            goto: None,
            goto_select: None,
            focus_frames: 0,
            pending_command: None,
            editor,
            text: OnceCell::new(),
            before_edit: None,
            copied: None,
            page_rows: 30,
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

    /// The whole text (without a byte order mark).
    pub fn text(&self) -> &str {
        self.text.get_or_init(|| self.editor.text())
    }

    /// The text as the file holds it: with its byte order mark, if it had one.
    fn file_text(&self) -> String {
        if self.editor.model().bom() { format!("\u{feff}{}", self.text()) } else { self.text().to_string() }
    }

    /// The text model and its cursors.
    #[cfg(test)]
    pub fn editor(&self) -> &Editor {
        &self.editor
    }

    pub fn is_dirty(&self) -> bool {
        self.revision != self.saved_revision
    }

    pub fn save(&mut self) -> std::io::Result<()> {
        // Write next to the file, then rename: a crash never leaves half a file.
        let tmp = self
            .path
            .with_extension(format!("{}.hutaca-tmp", self.path.extension().and_then(|e| e.to_str()).unwrap_or("")));
        let text = self.file_text();
        std::fs::write(&tmp, &text)?;
        if let Ok(meta) = std::fs::metadata(&self.path) {
            let _ = std::fs::set_permissions(&tmp, meta.permissions());
        }
        std::fs::rename(&tmp, &self.path).inspect_err(|_| {
            let _ = std::fs::remove_file(&tmp);
        })?;
        self.saved_revision = self.revision;
        self.disk = DiskStamp::of(&self.path, &text);
        self.conflict = None;
        Ok(())
    }

    /// The file was renamed or moved: the same text under a new name (maybe a new language).
    pub fn set_path(&mut self, path: PathBuf) {
        self.lang = Language::from_path(&path);
        self.editor.set_language(self.lang.editor_config());
        self.path = path;
        self.cache = Cache::default();
    }

    /// Runs `f` on the editor; when it changes the text, the text before is kept for this frame's output.
    fn edit<R>(&mut self, f: impl FnOnce(&mut Editor) -> R) -> R {
        let version = self.editor.model().version_id();
        let old = self.before_edit.is_none().then(|| {
            self.text();
            self.text.take().unwrap_or_default()
        });
        let r = f(&mut self.editor);
        if self.editor.model().version_id() != version {
            self.text = OnceCell::new();
            if old.is_some() {
                self.before_edit = old;
            }
        } else if let Some(old) = old {
            let _ = self.text.set(old);
        }
        r
    }

    /// Replaces the whole text as one edit (replace all, format, reload): only what changed is edited, so the
    /// cursors stay with their code and one Ctrl+Z undoes it. Returns the old text.
    pub fn set_text(&mut self, text: String) -> String {
        let old = self.text().to_string();
        if old != text {
            let edits = hutaca_core::follow::text_changes(&old, &text)
                .into_iter()
                .map(|c| Edit::new(c.range, c.text))
                .collect();
            self.edit(|e| e.execute_edits(edits, None)).expect("changes within the text");
            self.before_edit = None;
        }
        self.revision += 1;
        self.last_edit = Some(Instant::now());
        old
    }

    /// Takes the file's text from disk, dropping any edits; returns the old text.
    pub fn reload(&mut self, text: String) -> String {
        let text = text.strip_prefix('\u{feff}').map(str::to_string).unwrap_or(text);
        let old = self.set_text(text);
        self.saved_revision = self.revision;
        self.disk = DiskStamp::of(&self.path, &self.file_text());
        self.indent = edit::detect_indent(self.text());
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
        if hash == hash_text(&self.file_text()) {
            self.conflict = None;
            self.saved_revision = self.revision;
            return None;
        }
        Some(DiskChange::Changed(text))
    }

    pub fn file_name(&self) -> String {
        self.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }

    pub fn line_count(&self) -> usize {
        self.editor.model().tree().line_count()
    }

    /// Brings the per-version cache up to date.
    fn refresh(&mut self) {
        let version = self.editor.model().version_id();
        if self.cache.version == Some(version) {
            return;
        }
        let text = self.text.get_or_init(|| self.editor.text());
        let mut starts = vec![0];
        let mut widest = 0;
        let mut column = 0;
        for (i, c) in text.chars().enumerate() {
            match c {
                '\n' => {
                    starts.push(i + 1);
                    widest = widest.max(column);
                    column = 0;
                }
                '\t' => column += 4,
                _ => column += 1,
            }
        }
        widest = widest.max(column);
        let tokens = if text.len() > HIGHLIGHT_LIMIT { Vec::new() } else { tokenize(text, self.lang) };
        self.cache = Cache { version: Some(version), line_starts: starts, tokens, widest };
    }

    pub fn char_index(&mut self, line: usize, column: usize) -> usize {
        self.refresh();
        let starts = &self.cache.line_starts;
        let line = line.min(starts.len() - 1);
        let start = starts[line];
        let end = starts.get(line + 1).map_or(usize::MAX, |n| n - 1);
        let end = end.min(self.text().chars().count());
        (start + column).min(end)
    }

    pub fn position_of(&mut self, char_index: usize) -> (usize, usize) {
        self.refresh();
        let starts = &self.cache.line_starts;
        let line = match starts.binary_search(&char_index) {
            Ok(l) => l,
            Err(n) => n - 1,
        };
        (line, char_index - starts[line])
    }

    /// The text of a 0-based line, without its line break.
    pub fn line_text(&self, line: usize) -> String {
        let tree = self.editor.model().tree();
        if line < tree.line_count() { tree.line(line) } else { String::new() }
    }

    /// The model position of (line, column in chars), moved into the text.
    fn position(&self, line: usize, column: usize) -> Position {
        let line = line.min(self.line_count() - 1);
        Position::new(line, byte_col(&self.line_text(line), column))
    }

    /// (line, column in chars) of a model position.
    fn char_position(&self, p: Position) -> (usize, usize) {
        (p.line, char_col(&self.line_text(p.line), p.column))
    }

    /// Byte offset of the cursor.
    pub fn cursor_offset(&self) -> usize {
        let p = self.position(self.cursor.0, self.cursor.1);
        self.editor.model().tree().offset_at(p)
    }

    /// The primary selection as char indices of the whole text, for the line commands.
    fn char_selection(&mut self) -> edit::Selection {
        let s = self.editor.primary();
        let (al, ac) = self.char_position(s.anchor);
        let (cl, cc) = self.char_position(s.active);
        edit::Selection::new(self.char_index(al, ac), self.char_index(cl, cc))
    }

    /// A line command (`hutaca_core::edit`) on the primary selection, as one undo step.
    fn run_command(&mut self, command: Command) -> bool {
        if command == Command::SelectLine {
            self.editor.expand_line_selection();
            return false;
        }
        let selection = self.char_selection();
        let text = self.text().to_string();
        let options = edit::Options { indent: &self.indent, comment: self.lang.comment() };
        let Some(e) = edit::apply(command, &text, selection, options) else { return false };
        let at = |index: usize| position_in(&e.text, e.text.char_indices().nth(index).map_or(e.text.len(), |(i, _)| i));
        let end = Selection::new(at(e.selection.anchor), at(e.selection.cursor));
        let edits: Vec<Edit> =
            hutaca_core::follow::text_changes(&text, &e.text).into_iter().map(|c| Edit::new(c.range, c.text)).collect();
        if edits.is_empty() {
            self.editor.set_selections(&[end]);
            return false;
        }
        self.edit(|ed| ed.execute_edits(edits, Some(&[end]))).is_ok()
    }

    /// Copy: the selections, or the lines of the cursors when nothing is selected.
    fn copy(&mut self) -> Option<String> {
        let tree = self.editor.model().tree();
        let eol = self.editor.model().eol().as_str();
        let mut selections = self.editor.selections();
        selections.sort_by_key(|s| s.start());
        let whole_lines = selections.iter().all(Selection::is_empty);
        let per_cursor: Vec<String> = if whole_lines {
            if !self.editor.config().empty_selection_clipboard {
                return None;
            }
            let mut lines: Vec<usize> = selections.iter().map(|s| s.active.line).collect();
            lines.dedup();
            lines.into_iter().map(|l| format!("{}{eol}", tree.line(l))).collect()
        } else {
            selections
                .iter()
                .map(|s| {
                    let r = s.range();
                    tree.slice(tree.offset_at(r.start)..tree.offset_at(r.end))
                })
                .collect()
        };
        let text = if whole_lines { per_cursor.concat() } else { per_cursor.join(eol) };
        self.copied = Some(Copied { text: text.clone(), per_cursor, whole_lines });
        Some(text)
    }

    fn paste(&mut self, text: &str) {
        let (on_new_line, per_cursor) = match &self.copied {
            Some(c) if c.text == text => (c.whole_lines, Some(c.per_cursor.clone())),
            _ => (false, None),
        };
        self.edit(|e| e.paste(text, on_new_line, per_cursor.as_deref()));
    }

    /// One key of the editor's own. Returns whether it was taken.
    fn key(&mut self, key: Key, m: Modifiers) -> bool {
        use Key::*;
        let (shift, cmd, alt) = (m.shift, m.command, m.alt);
        match key {
            ArrowUp | ArrowDown if cmd && alt => self.editor.insert_cursor(key == ArrowDown),
            _ if !m.ctrl || cmd => match command_for(key, m) {
                Some(c) => {
                    self.run_command(c);
                }
                None => return self.editor_key(key, shift, cmd, alt),
            },
            _ => return false,
        }
        true
    }

    fn editor_key(&mut self, key: Key, shift: bool, cmd: bool, alt: bool) -> bool {
        use Key::*;
        let e = &mut self.editor;
        match key {
            ArrowLeft | ArrowRight if alt => return false,
            ArrowLeft if cmd => e.cursor_word(false, WordNavigation::WordStartFast, shift),
            ArrowRight if cmd => e.cursor_word(true, WordNavigation::WordEnd, shift),
            ArrowLeft => e.cursor_left(shift),
            ArrowRight => e.cursor_right(shift),
            ArrowUp if !cmd && !alt => e.cursor_up(shift),
            ArrowDown if !cmd && !alt => e.cursor_down(shift),
            Home if cmd => e.cursor_top(shift),
            End if cmd => e.cursor_bottom(shift),
            Home => e.cursor_home(shift),
            End => e.cursor_end(shift, false),
            PageUp | PageDown => {
                for _ in 0..self.page_rows.max(1) {
                    if key == PageUp {
                        e.cursor_up(shift);
                    } else {
                        e.cursor_down(shift);
                    }
                }
            }
            A if cmd && !shift => e.select_all(),
            L if cmd && !shift => e.expand_line_selection(),
            Escape if e.cursor_states().len() > 1 => e.remove_secondary_cursors(),
            Escape if !e.primary().is_empty() => e.cancel_selection(),
            Z if cmd && shift => self.edit(Editor::redo),
            Z if cmd => self.edit(Editor::undo),
            Y if cmd => self.edit(Editor::redo),
            Backspace if cmd => self.edit(|e| e.delete_word_left(WordNavigation::WordStart, true)),
            Delete if cmd => self.edit(|e| e.delete_word_right(WordNavigation::WordEnd, true)),
            Backspace if !alt => self.edit(Editor::delete_left),
            Delete if !alt => self.edit(Editor::delete_right),
            Enter if !cmd && !alt => self.edit(|e| e.type_text("\n")),
            Tab if !cmd && !alt && shift => self.edit(Editor::outdent),
            Tab if !cmd && !alt => self.edit(Editor::tab),
            _ => return false,
        }
        true
    }

    /// The word (letters, digits, `_`) at `p`, or the run of separators there.
    fn word_at(&self, p: Position) -> (Position, Position) {
        let line = self.line_text(p.line);
        let words = WordClassifier::default();
        let class = |c: char| words.get(c);
        let at = line[p.column.min(line.len())..]
            .chars()
            .next()
            .or_else(|| line[..p.column.min(line.len())].chars().next_back());
        let Some(c) = at else { return (p, p) };
        let kind = class(c);
        let same = |c: char| class(c) == kind || (kind == CharClass::Regular && c == '_');
        let column = p.column.min(line.len());
        let start = line[..column].char_indices().rev().take_while(|&(_, c)| same(c)).last().map_or(column, |(i, _)| i);
        let end = line[column..].char_indices().find(|&(_, c)| !same(c)).map_or(line.len(), |(i, _)| column + i);
        (Position::new(p.line, start), Position::new(p.line, end))
    }
}

fn hash_text(text: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

/// The colored text of one line: `start` is where the line starts in the text the tokens cover.
fn line_job(line: &str, start: usize, tokens: &[Token]) -> LayoutJob {
    let font = theme::code_font();
    let mut job = LayoutJob { text: line.to_owned(), ..Default::default() };
    job.wrap.max_width = f32::INFINITY;
    let mut push = |range: std::ops::Range<usize>, kind: TokenKind| {
        if range.is_empty() {
            return;
        }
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
    let end = start + line.len();
    let mut at = 0;
    let first = tokens.partition_point(|t| t.end <= start);
    for t in tokens[first..].iter().take_while(|t| t.start < end) {
        let (s, e) = (t.start.max(start) - start, t.end.min(end) - start);
        if s > at {
            push(at..s, TokenKind::Text);
        }
        // Whitespace takes the previous color so sections merge.
        let kind = if t.kind == TokenKind::Whitespace { TokenKind::Ident } else { t.kind };
        push(s.max(at)..e, kind);
        at = at.max(e);
    }
    push(at..line.len(), TokenKind::Text);
    if job.sections.is_empty() {
        job.sections.push(LayoutSection {
            leading_space: 0.0,
            wrap_indent: 0.0,
            byte_range: egui::text::ByteIndex(0)..egui::text::ByteIndex(0),
            format: TextFormat { font_id: font, color: theme::TEXT, ..Default::default() },
        });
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
    /// The tests written at these lines, with their last result: a mark in the gutter that runs them.
    pub tests: Option<&'a BTreeMap<usize, RowStatus>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditorAction {
    ShowCallers,
    GoToDefinition,
}

#[derive(Default)]
pub struct EditorOutput {
    pub toggled_breakpoint: Option<usize>,
    /// The test mark at this line was clicked.
    pub run_test: Option<usize>,
    /// The test at this line, under the debugger (the gutter mark's menu).
    pub debug_test: Option<usize>,
    pub changed: bool,
    /// The text before this frame's edit.
    pub previous_text: Option<String>,
    pub action: Option<EditorAction>,
}

/// The line commands: keys that act on whole lines.
fn command_for(key: Key, modifiers: Modifiers) -> Option<Command> {
    use egui::Modifiers as M;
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
        (M::COMMAND, Key::CloseBracket, Command::IndentLines),
        (M::COMMAND, Key::OpenBracket, Command::Outdent),
    ];
    keys.into_iter().find(|(m, k, _)| *k == key && modifiers.matches_logically(*m)).map(|(_, _, c)| c)
}

/// Whether the editor takes this event when it has the keyboard.
fn takes(event: &Event) -> bool {
    match event {
        Event::Key { key, pressed: true, modifiers, .. } => {
            // The keys `Document::key` handles.
            command_for(*key, *modifiers).is_some() || editor_takes(*key, *modifiers)
        }
        Event::Text(t) => !t.is_empty(),
        Event::Paste(_) | Event::Copy | Event::Cut => true,
        Event::Ime(egui::ImeEvent::Commit(t)) => !t.is_empty(),
        _ => false,
    }
}

fn editor_takes(key: Key, m: Modifiers) -> bool {
    use Key::*;
    let (shift, cmd, alt) = (m.shift, m.command, m.alt);
    if m.ctrl && !cmd {
        return false;
    }
    match key {
        ArrowUp | ArrowDown => !alt || cmd,
        ArrowLeft | ArrowRight => !alt,
        Home | End | PageUp | PageDown => true,
        A | L => cmd && !shift,
        Z | Y => cmd,
        Backspace | Delete => !alt,
        Enter => !cmd && !alt,
        Tab => !cmd && !alt,
        _ => false,
    }
}

pub fn editor_id(path: &Path) -> Id {
    Id::unique(("hutaca-editor", path))
}

/// Where the text of the visible lines was laid out this frame.
struct Lines {
    first: usize,
    galleys: Vec<(String, Arc<Galley>)>,
}

impl Lines {
    fn get(&self, line: usize) -> Option<&(String, Arc<Galley>)> {
        line.checked_sub(self.first).and_then(|i| self.galleys.get(i))
    }
}

fn layout(ui: &Ui, doc: &Document, line: usize) -> (String, Arc<Galley>) {
    let text = doc.line_text(line);
    let start = doc.editor.model().tree().line_start(line);
    let job = line_job(&text, start, &doc.cache.tokens);
    let galley = ui.ctx().fonts_mut(|f| f.layout_job(job));
    (text, galley)
}

/// The x of byte column `column` in a laid out line, from the line's left edge.
fn x_of(line: &(String, Arc<Galley>), column: usize) -> f32 {
    line.1.pos_from_cursor(CCursor::new(char_col(&line.0, column))).min.x
}

pub fn show(ui: &mut Ui, doc: &mut Document, state: &EditorState<'_>, labels: (&str, &str)) -> EditorOutput {
    let mut out = EditorOutput::default();
    let font = theme::code_font();
    let (row_h, char_w) = ui.ctx().fonts_mut(|f| (f.row_height(&font), f.glyph_width(&font, '0')));
    let lines = doc.line_count();
    let digits = lines.to_string().len().max(3) as f32;
    // A column for test marks, left of the breakpoints, when the file has tests.
    let marks_w = if state.tests.is_some_and(|t| !t.is_empty()) { 18.0 } else { 0.0 };
    let gutter_w = 22.0 + digits * char_w + 18.0 + marks_w;
    let id = editor_id(&doc.path);
    doc.refresh();

    // A pending jump: place the cursor before anything else.
    let goto = doc.goto.take();
    if let Some((line, col)) = goto {
        let at = doc.position(line, col);
        let selection = match doc.goto_select.take() {
            Some(end) => {
                let (l, c) = doc.position_of(end);
                Selection::new(at, doc.position(l, c))
            }
            None => {
                doc.focus_frames = 3;
                Selection::caret(at)
            }
        };
        doc.editor.set_selections(&[selection]);
    }
    if doc.focus_frames > 0 {
        doc.focus_frames -= 1;
        if ui.memory(|m| m.has_focus(id)) {
            doc.focus_frames = 0;
        } else {
            ui.ctx().memory_mut(|m| m.request_focus(id));
        }
    }

    // The keyboard: taken from the input before anything else sees it, in the order it came.
    let focused = ui.memory(|m| m.has_focus(id));
    let mut events = Vec::new();
    // Escape is the editor's only while there is something to cancel (more cursors, a selection).
    let escape = doc.editor.cursor_states().len() > 1 || !doc.editor.primary().is_empty();
    if focused {
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                id,
                egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape },
            )
        });
        ui.input_mut(|i| {
            i.events.retain(|e| {
                let is_escape = matches!(e, Event::Key { key: Key::Escape, pressed: true, .. });
                if takes(e) || (escape && is_escape) {
                    events.push(e.clone());
                    false
                } else {
                    true
                }
            })
        });
    }
    let before = (doc.editor.model().version_id(), doc.editor.selections());
    if let Some(command) = doc.pending_command.take() {
        doc.run_command(command);
        doc.focus_frames = 3;
        ui.ctx().memory_mut(|m| m.request_focus(id));
    }
    for event in events {
        match event {
            Event::Key { key, modifiers, .. } => {
                doc.key(key, modifiers);
            }
            Event::Text(t) => doc.edit(|e| e.type_text(&t)),
            Event::Ime(egui::ImeEvent::Commit(t)) => doc.edit(|e| e.type_text(&t)),
            Event::Paste(t) => doc.paste(&t),
            Event::Copy => {
                if let Some(t) = doc.copy() {
                    ui.ctx().copy_text(t);
                }
            }
            Event::Cut => {
                if let Some(t) = doc.copy() {
                    ui.ctx().copy_text(t);
                    doc.edit(Editor::cut);
                }
            }
            _ => {}
        }
    }
    let moved = (doc.editor.model().version_id(), doc.editor.selections()) != before;
    doc.refresh();
    let lines = doc.line_count();

    let scroll = ScrollArea::both().id_salt(("editor-scroll", &doc.path)).auto_shrink([false, false]).show_viewport(
        ui,
        |ui, viewport| {
            let origin = ui.min_rect().min;
            let text_x = origin.x + gutter_w;
            let width = gutter_w + doc.cache.widest as f32 * char_w + 200.0;
            let height = lines as f32 * row_h + 200.0;
            let (content, _) = ui.allocate_exact_size(vec2(width.max(viewport.width()), height), Sense::hover());
            let text_rect = Rect::from_min_max(pos2(text_x, content.top()), content.max);
            let response = ui.interact(text_rect, id, Sense::click_and_drag());
            let line_at = |y: f32| (((y - origin.y) / row_h).floor().max(0.0) as usize).min(lines - 1);

            // The mouse: click places the caret, drag selects, Shift extends, Alt adds a cursor, double and
            // triple clicks select a word and a line.
            if response.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
            }
            let pointer = ui.input(|i| (i.pointer.interact_pos(), i.pointer.primary_pressed(), i.modifiers));
            let at_pointer = |doc: &Document, ui: &Ui, p: egui::Pos2| {
                let line = line_at(p.y);
                let laid = layout(ui, doc, line);
                let c = laid.1.cursor_from_pos(vec2(p.x - text_x, row_h / 2.0));
                Position::new(line, byte_col(&laid.0, c.index.0))
            };
            if let (Some(p), true, m) = pointer
                && response.is_pointer_button_down_on()
            {
                ui.memory_mut(|mem| mem.request_focus(id));
                let at = at_pointer(doc, ui, p);
                if m.alt {
                    doc.editor.create_cursor(at);
                } else {
                    doc.editor.move_to(at, m.shift);
                }
            } else if response.dragged()
                && let Some(p) = pointer.0
            {
                let at = at_pointer(doc, ui, p);
                doc.editor.move_to(at, true);
            }
            if response.triple_clicked()
                && let Some(p) = pointer.0
            {
                let at = at_pointer(doc, ui, p);
                doc.editor.move_to(Position::new(at.line, 0), false);
                doc.editor.expand_line_selection();
            } else if response.double_clicked()
                && let Some(p) = pointer.0
            {
                let (start, end) = doc.word_at(at_pointer(doc, ui, p));
                doc.editor.set_selections(&[Selection::new(start, end)]);
            }

            // The lines in view, laid out once.
            // (The viewport is in the content's own coordinates.)
            let last = ((viewport.bottom() / row_h).ceil() as usize + 1).min(lines);
            let first = ((viewport.top() / row_h).floor().max(0.0) as usize).min(last.saturating_sub(1));
            doc.page_rows = ((viewport.height() / row_h) as usize).saturating_sub(1).max(1);
            let laid = Lines { first, galleys: (first..last).map(|l| layout(ui, doc, l)).collect() };
            let row_y = |line: usize| origin.y + line as f32 * row_h;
            let painter = ui.painter_at(ui.clip_rect());

            // The cursor's line, else the debugger's, then find matches.
            let primary = doc.editor.primary().active;
            if response.has_focus() || state.debug_line.is_none() {
                let y = row_y(primary.line);
                painter.rect_filled(
                    Rect::from_min_max(pos2(content.left(), y), pos2(content.right(), y + row_h)),
                    0.0,
                    theme::CURRENT_LINE,
                );
            }
            if let Some(line) = state.debug_line {
                let y = row_y(line);
                painter.rect_filled(
                    Rect::from_min_max(pos2(content.left(), y), pos2(content.right(), y + row_h)),
                    0.0,
                    theme::DEBUG_LINE,
                );
            }
            if !state.matches.is_empty() && last > first {
                let (from, to) = (doc.char_index(first, 0), doc.char_index(last, 0));
                let start = state.matches.partition_point(|m| m.end < from);
                for (k, m) in state.matches.iter().enumerate().skip(start).take_while(|(_, m)| m.start <= to) {
                    let (l, a) = doc.position_of(m.start);
                    let (_, b) = doc.position_of(m.end);
                    let Some(line) = laid.get(l) else { continue };
                    let xa = line.1.pos_from_cursor(CCursor::new(a)).min.x;
                    let xb = line.1.pos_from_cursor(CCursor::new(b.max(a))).min.x;
                    let y = row_y(l);
                    let rect = Rect::from_min_max(pos2(text_x + xa, y), pos2(text_x + xb, y + row_h));
                    if state.current_match == Some(k) {
                        painter.rect_filled(rect.expand(1.0), 2.0, theme::ACCENT.gamma_multiply(0.45));
                        painter.rect_stroke(
                            rect.expand(1.0),
                            2.0,
                            Stroke::new(1.0, theme::ACCENT),
                            StrokeKind::Outside,
                        );
                    } else {
                        painter.rect_filled(rect, 2.0, theme::WARNING.gamma_multiply(0.22));
                    }
                }
            }

            // Selections.
            let selection_color = ui.visuals().selection.bg_fill;
            for s in doc.editor.selections() {
                let r = s.range();
                if r.is_empty() {
                    continue;
                }
                for l in r.start.line.max(first)..=r.end.line.min(last.saturating_sub(1)) {
                    let Some(line) = laid.get(l) else { continue };
                    let x0 = if l == r.start.line { x_of(line, r.start.column) } else { 0.0 };
                    let x1 = if l == r.end.line {
                        x_of(line, r.end.column)
                    } else {
                        x_of(line, line.0.len()) + char_w / 2.0
                    };
                    let y = row_y(l);
                    painter.rect_filled(
                        Rect::from_min_max(pos2(text_x + x0, y), pos2(text_x + x1, y + row_h)),
                        0.0,
                        selection_color,
                    );
                }
            }

            // The text.
            for (i, (_, galley)) in laid.galleys.iter().enumerate() {
                painter.galley(pos2(text_x, row_y(first + i)), galley.clone(), theme::TEXT);
            }

            // Carets.
            let mut caret_rect = None;
            for (i, s) in doc.editor.selections().into_iter().enumerate() {
                let p = s.active;
                let x = match laid.get(p.line) {
                    Some(line) => x_of(line, p.column),
                    None => x_of(&layout(ui, doc, p.line), p.column),
                };
                let rect = Rect::from_min_size(pos2(text_x + x, row_y(p.line)), vec2(2.0, row_h));
                if i == 0 {
                    caret_rect = Some(rect);
                }
                if response.has_focus() && laid.get(p.line).is_some() {
                    painter.rect_filled(rect, 0.0, theme::TEXT);
                }
            }
            if let Some(rect) = caret_rect {
                if moved && response.has_focus() {
                    ui.scroll_to_rect(rect.expand2(vec2(char_w * 4.0, row_h)), None);
                }
                if response.has_focus() {
                    let to_global = ui.ctx().layer_transform_to_global(ui.layer_id()).unwrap_or_default();
                    ui.output_mut(|o| {
                        o.ime = Some(egui::output::IMEOutput {
                            purpose: egui::IMEPurpose::Normal,
                            rect: to_global * text_rect,
                            cursor_rect: to_global * rect,
                            should_interrupt_composition: false,
                        })
                    });
                }
            }

            // Squiggles under problems, with the message on hover.
            for (i, p) in state.problems.iter().enumerate() {
                let Some(line) = laid.get(p.line) else { continue };
                let word_len =
                    line.0.chars().skip(p.column).take_while(|c| hutaca_core::text::is_ident_char(*c)).count().max(1);
                let a = line.1.pos_from_cursor(CCursor::new(p.column)).min.x;
                let b = line.1.pos_from_cursor(CCursor::new(p.column + word_len)).min.x;
                let y = row_y(p.line) + row_h - 1.0;
                let (x0, x1) = (text_x + a, (text_x + b).max(text_x + a + char_w));
                let color = match p.severity {
                    Severity::Error => theme::DANGER,
                    Severity::Warning => theme::WARNING,
                    Severity::Info => theme::INFO,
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
                let rect = Rect::from_min_max(pos2(x0, row_y(p.line)), pos2(x1, y + 2.0));
                ui.interact(rect, id.with(("problem", i)), Sense::hover()).on_hover_text(format!(
                    "{}  {}",
                    p.message,
                    if p.code.is_empty() { String::new() } else { format!("({})", p.code) }
                ));
            }

            // After a jump, bring the line into view.
            if let Some((line, _)) = goto {
                let y = row_y(line.min(lines - 1));
                ui.scroll_to_rect(Rect::from_min_size(pos2(text_x, y), vec2(1.0, row_h)), Some(Align::Center));
            }
            (origin, first, last, response)
        },
    );
    let (origin, first, last, response) = scroll.inner;
    let clip = scroll.inner_rect;
    let painter = ui.painter_at(clip);
    let row_y = |line: usize| origin.y + line as f32 * row_h;
    let primary_line = doc.editor.primary().active.line;

    // Gutter: numbers, breakpoints, the debug arrow. It stays put when the
    // code scrolls sideways, and is drawn over the text that scrolls under it.
    let gutter = Rect::from_min_max(clip.left_top(), pos2(clip.left() + gutter_w, clip.bottom()));
    let gutter_resp = ui.interact(gutter, id.with("gutter"), Sense::click());
    let hover_line =
        gutter_resp.hover_pos().map(|p| ((p.y - origin.y) / row_h).floor().max(0.0) as usize).filter(|l| *l < lines);
    let on_marks = gutter_resp.hover_pos().is_some_and(|p| p.x < gutter.left() + marks_w)
        && hover_line.is_some_and(|l| state.tests.is_some_and(|t| t.contains_key(&l)));
    if state.tests.is_some_and(|t| t.values().any(|s| *s == RowStatus::Running)) {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
    }
    painter.rect_filled(gutter, 0.0, theme::BG_EDITOR);
    for line in first..last {
        let mid = row_y(line) + row_h / 2.0;
        let number_color = if line == primary_line { theme::TEXT } else { theme::TEXT_FAINT };
        painter.text(
            pos2(gutter.right() - 14.0, mid),
            egui::Align2::RIGHT_CENTER,
            (line + 1).to_string(),
            font.clone(),
            number_color,
        );
        // The breakpoint and the paused-line arrow: the debugger's codicons,
        // in the slot left of the numbers.
        let slot = pos2(gutter.left() + marks_w + 11.0, mid);
        if let Some(status) = state.tests.and_then(|t| t.get(&line)) {
            let at = pos2(gutter.left() + 10.0, mid);
            if hover_line == Some(line) && on_marks {
                icons::paint_sized(&painter, Icon::Run, at, icon_size::SM, theme::ACTION_RUN);
            } else {
                crate::ui::paint_status(&painter, at, *status, ui.input(|i| i.time));
            }
        }
        if state.breakpoints.is_some_and(|b| b.contains(&line)) {
            icons::paint_sized(&painter, Icon::Breakpoint, slot, icon_size::MD, theme::DANGER);
        } else if hover_line == Some(line) && !on_marks {
            icons::paint_sized(&painter, Icon::Breakpoint, slot, icon_size::MD, theme::DANGER.gamma_multiply(0.4));
        }
        if state.debug_line == Some(line) {
            icons::paint_sized(&painter, Icon::StackFrame, slot, icon_size::MD, theme::WARNING);
        }
    }
    if gutter_resp.clicked()
        && let Some(line) = hover_line
    {
        if on_marks {
            out.run_test = Some(line);
        } else {
            out.toggled_breakpoint = Some(line);
        }
    }
    // Right-click on a test's mark: run or debug it.
    let menu_line = ui.scope_id().with("test-mark-menu");
    if gutter_resp.secondary_clicked() {
        let line = hover_line.filter(|l| on_marks && state.tests.is_some_and(|t| t.contains_key(l)));
        ui.data_mut(|d| d.insert_temp(menu_line, line));
    }
    if let Some(line) = ui.data(|d| d.get_temp::<Option<usize>>(menu_line)).flatten() {
        gutter_resp.context_menu(|ui| {
            crate::widgets::menu_items(ui);
            if ui.button("Run Test").clicked() {
                out.run_test = Some(line);
            }
            if ui.button("Debug Test").clicked() {
                out.debug_test = Some(line);
            }
        });
    }
    if on_marks {
        gutter_resp.clone().on_hover_text("Run test (right-click to debug)");
    }
    if gutter_resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    // What changed this frame.
    if let Some(previous) = doc.before_edit.take() {
        doc.revision += 1;
        doc.last_edit = Some(Instant::now());
        out.changed = true;
        out.previous_text = Some(previous);
    }
    doc.cursor = doc.char_position(doc.editor.primary().active);

    response.context_menu(|ui| {
        crate::widgets::menu_items(ui);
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
        assert_eq!(&d.text()[d.cursor_offset()..], "x\n\nlast");
        assert_eq!(d.line_text(3), "last");
    }

    /// One frame of the editor in a window-less egui, with these events.
    fn frame_events(ctx: &egui::Context, doc: &mut Document, events: Vec<Event>) -> EditorOutput {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0))),
            events,
            ..Default::default()
        };
        let state = EditorState {
            breakpoints: None,
            debug_line: None,
            problems: &[],
            matches: &[],
            current_match: None,
            tests: None,
        };
        let mut out = EditorOutput::default();
        ctx.run_ui(input, |ui| out = show(ui, doc, &state, ("", ""))).textures_delta.clear();
        out
    }

    /// One frame with these key presses.
    fn frame(ctx: &egui::Context, doc: &mut Document, keys: &[(Key, Modifiers)]) -> EditorOutput {
        let events = keys
            .iter()
            .map(|&(key, modifiers)| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers })
            .collect();
        frame_events(ctx, doc, events)
    }

    #[test]
    fn editor_keys_run_line_commands() {
        use egui::{Key, Modifiers as M};
        let ctx = egui::Context::default();
        let mut d = Document::new("a.ts".into(), "if (x) {\n    a();\n}\n".into());
        d.goto = Some((0, 8)); // focus the editor, caret after `{`
        frame(&ctx, &mut d, &[]);
        let out = frame(&ctx, &mut d, &[(Key::Enter, M::NONE)]);
        assert_eq!(d.text(), "if (x) {\n    \n    a();\n}\n", "Enter indents after a brace");
        assert!(out.changed && out.previous_text.is_some());
        assert_eq!(d.revision, 1);
        frame(&ctx, &mut d, &[(Key::ArrowDown, M::ALT)]);
        assert_eq!(d.text(), "if (x) {\n    a();\n    \n}\n", "Alt+Down moves the line");
        frame(&ctx, &mut d, &[(Key::Tab, M::SHIFT)]);
        assert_eq!(d.text(), "if (x) {\n    a();\n\n}\n", "Shift+Tab outdents, not Tab");
        frame(&ctx, &mut d, &[(Key::ArrowUp, M::ALT | M::SHIFT)]);
        assert_eq!(d.text(), "if (x) {\n    a();\n\n\n}\n", "Alt+Shift+Up duplicates, not moves");
        frame(&ctx, &mut d, &[(Key::ArrowUp, M::ALT), (Key::ArrowUp, M::ALT)]);
        assert_eq!(d.text(), "\nif (x) {\n    a();\n\n}\n", "every key of a frame, in order");
        d.goto = Some((2, 0));
        frame(&ctx, &mut d, &[]);
        frame(&ctx, &mut d, &[(Key::Slash, M::COMMAND)]);
        assert_eq!(d.text(), "\nif (x) {\n    // a();\n\n}\n");
        assert_eq!(d.revision, 6, "one revision per frame that edited");
        frame(&ctx, &mut d, &[(Key::Enter, M::COMMAND | M::SHIFT)]);
        assert_eq!(d.text(), "\nif (x) {\n    \n    // a();\n\n}\n", "Ctrl+Shift+Enter: a line above");
        frame(&ctx, &mut d, &[(Key::CloseBracket, M::COMMAND)]);
        assert_eq!(d.text(), "\nif (x) {\n        \n    // a();\n\n}\n", "Ctrl+]");
        frame(&ctx, &mut d, &[(Key::Enter, M::COMMAND)]);
        assert_eq!(d.text(), "\nif (x) {\n        \n        \n    // a();\n\n}\n", "Ctrl+Enter: a line below");
        d.pending_command = Some(Command::DeleteLines);
        frame(&ctx, &mut d, &[]);
        assert_eq!(d.text(), "\nif (x) {\n        \n    // a();\n\n}\n", "a command from the palette");
    }

    #[test]
    fn typing_goes_through_vscode_editing() {
        use egui::{Key, Modifiers as M};
        let ctx = egui::Context::default();
        let mut d = Document::new("a.ts".into(), "x\n".into());
        d.goto = Some((0, 1));
        frame(&ctx, &mut d, &[]);
        frame_events(&ctx, &mut d, vec![Event::Text(" = f(".into())]);
        assert_eq!(d.text(), "x = f()\n", "brackets close as in VS Code");
        frame_events(&ctx, &mut d, vec![Event::Text("1)".into())]);
        assert_eq!(d.text(), "x = f(1)\n", "typing the closing bracket steps over it");
        assert_eq!(d.cursor, (0, 8));
        let mut undone = Vec::new();
        while d.text() != "x\n" && undone.len() < 5 {
            frame(&ctx, &mut d, &[(Key::Z, M::COMMAND)]);
            undone.push(d.text().to_string());
        }
        assert_eq!(undone, ["x = f\n", "x =\n", "x\n"], "undo, step by step as VS Code");
        frame(&ctx, &mut d, &[(Key::Y, M::COMMAND)]);
        frame(&ctx, &mut d, &[(Key::Y, M::COMMAND)]);
        assert_eq!(d.text(), "x = f\n", "redo");
        // Two cursors type at once.
        d.goto = Some((0, 0));
        frame(&ctx, &mut d, &[]);
        frame(&ctx, &mut d, &[(Key::ArrowDown, M::COMMAND | M::ALT)]);
        frame_events(&ctx, &mut d, vec![Event::Text("#".into())]);
        assert_eq!(d.text(), "#x = f\n#", "Ctrl+Alt+Down adds a cursor below");
        frame(&ctx, &mut d, &[(Key::Escape, M::NONE)]);
        assert_eq!(d.editor().cursor_states().len(), 1);
    }

    #[test]
    fn copy_cut_and_paste_lines() {
        use egui::{Key, Modifiers as M};
        let ctx = egui::Context::default();
        let mut d = Document::new("a.cs".into(), "one\ntwo\n".into());
        d.goto = Some((1, 1));
        frame(&ctx, &mut d, &[]);
        frame_events(&ctx, &mut d, vec![Event::Copy]);
        frame(&ctx, &mut d, &[(Key::ArrowUp, M::NONE)]);
        frame_events(&ctx, &mut d, vec![Event::Paste("two\n".into())]);
        assert_eq!(d.text(), "two\none\ntwo\n", "a copied line pastes above the cursor's line");
        frame_events(&ctx, &mut d, vec![Event::Cut]);
        assert_eq!(d.text(), "two\ntwo\n", "cut with nothing selected cuts the line");
        frame(&ctx, &mut d, &[(Key::A, M::COMMAND)]);
        frame_events(&ctx, &mut d, vec![Event::Paste("all".into())]);
        assert_eq!(d.text(), "all");
    }

    #[test]
    fn set_text_is_one_undo_step_and_keeps_the_cursor() {
        let ctx = egui::Context::default();
        let mut d = Document::new("a.cs".into(), "a\nb\nc\n".into());
        d.goto = Some((2, 1));
        frame(&ctx, &mut d, &[]);
        let old = d.set_text("// top\na\nb\nc\n".into());
        assert_eq!(old, "a\nb\nc\n");
        frame(&ctx, &mut d, &[]);
        assert_eq!(d.cursor, (3, 1), "the cursor stayed with its code");
        frame(&ctx, &mut d, &[(Key::Z, Modifiers::COMMAND)]);
        assert_eq!(d.text(), "a\nb\nc\n");
    }

    #[test]
    fn line_job_covers_text_and_merges() {
        let text = "var total = orders.Sum(o => o.Total); // done";
        let tokens = tokenize(text, Language::CSharp);
        let job = line_job(text, 0, &tokens);
        let mut pos = 0;
        for s in &job.sections {
            assert_eq!(s.byte_range.start.0, pos);
            pos = s.byte_range.end.0;
        }
        assert_eq!(pos, text.len());
        assert!(job.sections.len() < tokens.len());
        assert!(job.sections.last().unwrap().format.italics);
        // A line in the middle of a text: only its tokens, from its start.
        let all = format!("x\n{text}\ny");
        let job = line_job(text, 2, &tokenize(&all, Language::CSharp));
        assert_eq!(job.sections.last().unwrap().byte_range.end.0, text.len());
    }

    #[test]
    fn save_is_atomic_and_marks_clean() {
        let dir = std::env::temp_dir().join(format!("hutaca-doc-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("A.cs");
        std::fs::write(&path, "\u{feff}old").unwrap();
        let mut d = Document::open(&path).unwrap();
        assert_eq!(d.text(), "old", "the byte order mark is not text");
        d.set_text("new".into());
        assert!(d.is_dirty());
        d.save().unwrap();
        assert!(!d.is_dirty());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "\u{feff}new", "and is written back");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "no temp file left");
        std::fs::write(dir.join("bin.dat"), [0u8, 1, 2]).unwrap();
        assert!(Document::open(&dir.join("bin.dat")).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
