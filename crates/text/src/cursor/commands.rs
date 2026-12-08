//! Editing commands: each one makes the edits of one cursor and then says where that cursor goes
//! (`editorCommon.ICommand` and its implementations in `commands/`, `cursor/cursorTypeEditOperations.ts`).

use crate::{PieceTree, Position};

use super::columns::{next_render_tab_stop, prev_render_tab_stop, visible_column};
use super::language::is_js_space;
use super::moves::first_non_whitespace;
use super::state::{Lines, Selection, TextRange};
use super::tracker::{Stickiness, TrackedSelection, delta};

/// One edit a command asks for (`IIdentifiedSingleEditOperation`): which command (`major`) and its place among
/// that command's edits (`minor`).
#[derive(Clone, Debug)]
pub(crate) struct EditOp {
    pub major: usize,
    pub minor: usize,
    pub range: TextRange,
    pub text: String,
    pub force_move_markers: bool,
    pub auto_whitespace: bool,
}

/// Collects the edits of one command (`IEditOperationBuilder`).
pub(crate) struct Builder<'a> {
    pub lines: &'a Lines<'a>,
    major: usize,
    auto_whitespace: bool,
    pub ops: &'a mut Vec<EditOp>,
    pub tracked: &'a mut Vec<TrackedSelection>,
    minor: usize,
}

impl<'a> Builder<'a> {
    pub fn new(
        lines: &'a Lines<'a>,
        major: usize,
        auto_whitespace: bool,
        ops: &'a mut Vec<EditOp>,
        tracked: &'a mut Vec<TrackedSelection>,
    ) -> Self {
        Self { lines, major, auto_whitespace, ops, tracked, minor: 0 }
    }

    /// An edit; one that replaces nothing with nothing is dropped. VS Code's tracked edits are the same.
    pub fn edit(&mut self, range: TextRange, text: &str, force_move_markers: bool) {
        if range.is_empty() && text.is_empty() {
            return;
        }
        self.ops.push(EditOp {
            major: self.major,
            minor: self.minor,
            range,
            text: text.into(),
            force_move_markers,
            auto_whitespace: self.auto_whitespace,
        });
        self.minor += 1;
    }

    /// Follows a selection through the edits (`trackSelection`). An empty one sticks to the text before it
    /// when `previous` says so, or, without a say, when it is at the end of its line.
    pub fn track(&mut self, s: Selection, previous: Option<bool>) -> usize {
        let stickiness = if !s.is_empty() {
            Stickiness::NeverGrowsWhenTypingAtEdges
        } else {
            let previous = previous.unwrap_or_else(|| s.start().column == self.lines.max_column(s.start().line));
            if previous { Stickiness::GrowsOnlyWhenTypingBefore } else { Stickiness::GrowsOnlyWhenTypingAfter }
        };
        self.tracked.push(TrackedSelection::new(self.lines.0, s, stickiness));
        self.tracked.len() - 1
    }
}

/// What a command reads back after the edits (`ICursorStateComputerData`): the ranges its edits inserted, in
/// the order of the edits, and the selections it tracked.
pub(crate) struct Done<'a> {
    pub tree: &'a PieceTree,
    pub inverse: Vec<TextRange>,
    pub tracked: &'a [TrackedSelection],
}

impl Done<'_> {
    fn tracked(&self, id: usize) -> Selection {
        self.tracked[id].selection(self.tree)
    }
}

/// Where a replacing command puts the cursor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum After {
    /// After the inserted text (`ReplaceCommand`).
    End,
    /// Before it (`ReplaceCommandWithoutChangingPosition`).
    Start,
    /// Lines and columns away from its end (`ReplaceCommandWithOffsetCursorState`).
    Offset(isize, isize),
}

/// The cursor commands.
#[derive(Clone, Debug)]
pub(crate) enum Command {
    Replace {
        range: TextRange,
        text: String,
        auto_whitespace: bool,
        after: After,
    },
    /// Replaces a range and keeps a selection where it was (`ReplaceCommandThatPreservesSelection`).
    PreservingSelection {
        range: TextRange,
        text: String,
        selection: Selection,
        force_move_markers: bool,
        id: usize,
    },
    Shift(Shift),
    /// Puts `open` before the selection and `close` after it (`SurroundSelectionCommand`).
    Surround {
        selection: Selection,
        open: String,
        close: String,
        /// With nothing to put after the selection, a tracked caret where it would have gone.
        end_id: usize,
    },
    /// Types the opening character of a pair and closes it (`TypeWithAutoClosingCommand`); afterwards the
    /// ranges of the closing character and of the whole pair.
    AutoClose {
        selection: Selection,
        open: String,
        close: String,
        insert_open: bool,
        ranges: Option<(TextRange, TextRange)>,
    },
    /// Re-indents the line and types a pair (`TypeWithIndentationAndAutoClosingCommand`): `indent_text`
    /// replaces `indent_range`, then `open` and `close` go at the selection.
    IndentAndAutoClose {
        indent_range: TextRange,
        indent_text: String,
        selection: Selection,
        open: String,
        close: String,
        ranges: Option<(TextRange, TextRange)>,
    },
}

impl Command {
    pub fn replace(range: TextRange, text: impl Into<String>) -> Self {
        Self::Replace { range, text: text.into(), auto_whitespace: false, after: After::End }
    }

    /// `typeCommand`: Enter and indentation, whose white space may be removed again.
    pub fn typing(range: TextRange, text: impl Into<String>, keep_position: bool) -> Self {
        let after = if keep_position { After::Start } else { After::End };
        Self::Replace { range, text: text.into(), auto_whitespace: true, after }
    }

    pub fn inserts_auto_whitespace(&self) -> bool {
        matches!(self, Self::Replace { auto_whitespace: true, .. })
    }

    /// `getEditOperations`.
    pub fn edits(&mut self, b: &mut Builder) {
        match self {
            Self::Replace { range, text, .. } => b.edit(*range, text, false),
            Self::PreservingSelection { range, text, selection, force_move_markers, id } => {
                b.edit(*range, text, *force_move_markers);
                *id = b.track(*selection, None);
            }
            Self::Shift(shift) => shift.edits(b),
            Self::Surround { selection, open, close, end_id } => {
                b.edit(TextRange::empty(selection.start()), open, false);
                if close.is_empty() {
                    // VS Code makes an edit that inserts nothing there, to read where it went.
                    *end_id = b.track(Selection::caret(selection.end()), Some(false));
                } else {
                    b.edit(TextRange::empty(selection.end()), close, false);
                }
            }
            Self::AutoClose { selection, open, close, insert_open, .. } => {
                let text = if *insert_open { format!("{open}{close}") } else { close.clone() };
                b.edit(selection.range(), &text, false);
            }
            Self::IndentAndAutoClose { indent_range, indent_text, selection, open, close, .. } => {
                b.edit(*indent_range, indent_text, false);
                b.edit(selection.range(), &format!("{open}{close}"), false);
            }
        }
    }

    /// `computeCursorState`, called only when the command's edits were made.
    pub fn cursor(&mut self, done: &Done) -> Selection {
        match self {
            Self::Replace { after, .. } => {
                let r = done.inverse[0];
                match *after {
                    After::End => Selection::caret(r.end),
                    After::Start => Selection::caret(r.start),
                    After::Offset(lines, columns) => Selection::caret(delta(r.end, lines, columns)),
                }
            }
            Self::PreservingSelection { id, .. } => done.tracked(*id),
            Self::Shift(shift) => shift.cursor(done),
            Self::Surround { close, end_id, .. } => {
                let first = done.inverse[0];
                if close.is_empty() {
                    return Selection::new(first.end, done.tracked(*end_id).active);
                }
                let second = done.inverse[1];
                let end = Position::new(second.end.line, second.end.column.saturating_sub(close.len()));
                Selection::new(first.end, end)
            }
            Self::AutoClose { open, close, ranges, .. } => {
                let r = done.inverse[0];
                let close_range =
                    TextRange { start: Position::new(r.start.line, r.end.column - close.len()), end: r.end };
                let enclosing = TextRange {
                    start: Position::new(r.start.line, r.end.column.saturating_sub(open.len() + close.len())),
                    end: r.end,
                };
                *ranges = Some((close_range, enclosing));
                Selection::caret(delta(r.end, 0, -(close.len() as isize)))
            }
            Self::IndentAndAutoClose { open, close, ranges, .. } => {
                let (first, second) = (done.inverse[0], done.inverse[1]);
                // `plusRange`: from the first start to the last end.
                let start = first.start.min(second.start);
                let end = first.end.max(second.end);
                let close_range =
                    TextRange { start: Position::new(start.line, end.column.saturating_sub(close.len())), end };
                let enclosing = TextRange {
                    start: Position::new(start.line, end.column.saturating_sub(open.len() + close.len())),
                    end,
                };
                *ranges = Some((close_range, enclosing));
                Selection::caret(delta(first.end, 0, open.len() as isize))
            }
        }
    }
}

/// The indentation options of the shift commands.
#[derive(Clone, Copy, Debug)]
pub(crate) struct IndentOptions {
    pub tab_size: usize,
    pub indent_size: usize,
    pub insert_spaces: bool,
    pub use_tab_stops: bool,
}

impl IndentOptions {
    /// Indentation rewritten with the editor's tab settings, the rest of `s` kept (`normalizeIndentation`).
    pub fn normalize(&self, s: &str) -> String {
        let end = first_non_whitespace(s).unwrap_or(s.len());
        let mut spaces = 0;
        for c in s[..end].chars() {
            spaces = if c == '\t' { next_render_tab_stop(spaces, self.indent_size) } else { spaces + 1 };
        }
        let mut out = String::new();
        if !self.insert_spaces {
            out.push_str(&"\t".repeat(spaces / self.indent_size));
            spaces %= self.indent_size;
        }
        out.push_str(&" ".repeat(spaces));
        out.push_str(&s[end..]);
        out
    }

    /// One indentation step more than `line[..column]` reaches (`ShiftCommand.shiftIndent`).
    pub fn shift_indent(&self, line: &str, column: usize) -> String {
        let visible = visible_column(line, column, self.tab_size);
        if self.insert_spaces {
            let stop = next_render_tab_stop(visible, self.indent_size);
            " ".repeat(self.indent_size).repeat(stop / self.indent_size)
        } else {
            "\t".repeat(next_render_tab_stop(visible, self.tab_size) / self.tab_size)
        }
    }

    /// One step less (`ShiftCommand.unshiftIndent`).
    pub fn unshift_indent(&self, line: &str, column: usize) -> String {
        let visible = visible_column(line, column, self.tab_size);
        if self.insert_spaces {
            let stop = prev_render_tab_stop(visible, self.indent_size);
            " ".repeat(self.indent_size).repeat(stop / self.indent_size)
        } else {
            "\t".repeat(prev_render_tab_stop(visible, self.tab_size) / self.tab_size)
        }
    }
}

/// Indent or outdent the lines of a selection (`ShiftCommand`).
#[derive(Clone, Debug)]
pub(crate) struct Shift {
    pub selection: Selection,
    pub unshift: bool,
    pub options: IndentOptions,
    /// For each line of the selection, what Enter at the end of the line above appends and removes, when the
    /// line is not indented to a multiple of the indentation size (`getEnterAction`).
    pub enter_actions: Vec<Option<(String, usize)>>,
    selection_id: usize,
    use_last_edit_range: bool,
    start_column_stays_put: bool,
}

impl Shift {
    pub fn new(selection: Selection, unshift: bool, options: IndentOptions) -> Self {
        Self {
            selection,
            unshift,
            options,
            enter_actions: Vec::new(),
            selection_id: 0,
            use_last_edit_range: false,
            start_column_stays_put: false,
        }
    }

    fn edits(&mut self, b: &mut Builder) {
        let s = self.selection;
        let start_line = s.start().line;
        let mut end_line = s.end().line;
        if s.end().column == 0 && start_line != end_line {
            end_line -= 1;
        }
        let o = self.options;
        let indent_empty_lines = start_line == end_line;
        if o.use_tab_stops {
            if s.is_empty() && b.lines.get(start_line).chars().all(is_js_space) {
                self.use_last_edit_range = true;
            }
            // How far the line above was out of line with the indentation size.
            let mut extra = 0;
            for line_no in start_line..=end_line {
                let previous_extra = extra;
                extra = 0;
                let line = b.lines.get(line_no);
                let indent_end = first_non_whitespace(&line);
                if self.unshift && (line.is_empty() || indent_end == Some(0)) {
                    continue;
                }
                if !indent_empty_lines && !self.unshift && line.is_empty() {
                    continue;
                }
                let mut indent_end = indent_end.unwrap_or(line.len());
                if line_no > 0
                    && !visible_column(&line, indent_end, o.tab_size).is_multiple_of(o.indent_size)
                    && let Some(Some((append, remove))) = self.enter_actions.get(line_no - start_line)
                {
                    // Spaces an Enter rule added (` * ` in a comment) are not part of the indentation.
                    extra = previous_extra;
                    for c in append.chars() {
                        if extra >= o.indent_size || c != ' ' {
                            break;
                        }
                        extra += 1;
                    }
                    extra = extra.saturating_sub(*remove);
                    for _ in 0..extra {
                        if indent_end == 0 || line.as_bytes()[indent_end - 1] != b' ' {
                            break;
                        }
                        indent_end -= 1;
                    }
                }
                if self.unshift && indent_end == 0 {
                    continue;
                }
                let desired =
                    if self.unshift { o.unshift_indent(&line, indent_end) } else { o.shift_indent(&line, indent_end) };
                let range = TextRange { start: Position::new(line_no, 0), end: Position::new(line_no, indent_end) };
                b.edit(range, &desired, false);
                if line_no == start_line && !s.is_empty() {
                    self.start_column_stays_put = s.start().column <= indent_end;
                }
            }
        } else {
            if !self.unshift && s.is_empty() && b.lines.max_column(start_line) == 0 {
                self.use_last_edit_range = true;
            }
            let one_indent = if o.insert_spaces { " ".repeat(o.indent_size) } else { "\t".into() };
            for line_no in start_line..=end_line {
                let line = b.lines.get(line_no);
                let indent_end = first_non_whitespace(&line);
                if self.unshift && (line.is_empty() || indent_end == Some(0)) {
                    continue;
                }
                if !indent_empty_lines && !self.unshift && line.is_empty() {
                    continue;
                }
                let mut indent_end = indent_end.unwrap_or(line.len());
                if self.unshift && indent_end == 0 {
                    continue;
                }
                if self.unshift {
                    indent_end = indent_end.min(o.indent_size);
                    if let Some(tab) = line[..indent_end].find('\t') {
                        indent_end = tab + 1;
                    }
                    let range = TextRange { start: Position::new(line_no, 0), end: Position::new(line_no, indent_end) };
                    b.edit(range, "", false);
                } else {
                    b.edit(TextRange::empty(Position::new(line_no, 0)), &one_indent, false);
                    if line_no == start_line && !s.is_empty() {
                        self.start_column_stays_put = s.start().column == 0;
                    }
                }
            }
        }
        self.selection_id = b.track(s, None);
    }

    fn cursor(&self, done: &Done) -> Selection {
        if self.use_last_edit_range {
            return Selection::caret(done.inverse[0].end);
        }
        let result = done.tracked(self.selection_id);
        if self.start_column_stays_put {
            let initial = self.selection.start().column;
            if result.start().column <= initial {
                return result;
            }
            let start = Position::new(result.start().line, initial);
            return if result.is_forward() {
                Selection::new(start, result.end())
            } else {
                Selection::new(result.end(), start)
            };
        }
        result
    }
}
