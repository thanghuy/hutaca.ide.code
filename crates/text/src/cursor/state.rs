//! Positions, selections and the state of one cursor (`core/selection.ts`, `cursorCommon.ts`).

use crate::{PieceTree, Position};

/// A range of the text from `start` to `end`, `start <= end`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TextRange {
    pub start: Position,
    pub end: Position,
}

impl TextRange {
    pub fn new(a: Position, b: Position) -> Self {
        if a <= b { Self { start: a, end: b } } else { Self { start: b, end: a } }
    }

    pub fn empty(at: Position) -> Self {
        Self { start: at, end: at }
    }

    pub fn is_empty(&self) -> bool {
        self.start == self.end
    }

    pub fn contains(&self, p: Position) -> bool {
        self.start <= p && p <= self.end
    }

    /// The smallest range that holds both.
    pub fn plus(&self, other: &TextRange) -> TextRange {
        TextRange { start: self.start.min(other.start), end: self.end.max(other.end) }
    }
}

/// A selection: the text from `anchor`, where it started, to `active`, where the cursor is. Empty when they are
/// equal: then it is just the cursor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Selection {
    pub anchor: Position,
    pub active: Position,
}

impl Selection {
    pub fn new(anchor: Position, active: Position) -> Self {
        Self { anchor, active }
    }

    pub fn caret(at: Position) -> Self {
        Self { anchor: at, active: at }
    }

    pub fn start(&self) -> Position {
        self.anchor.min(self.active)
    }

    pub fn end(&self) -> Position {
        self.anchor.max(self.active)
    }

    pub fn range(&self) -> TextRange {
        TextRange::new(self.anchor, self.active)
    }

    pub fn is_empty(&self) -> bool {
        self.anchor == self.active
    }

    /// The anchor is at the start (VS Code's `SelectionDirection.LTR`).
    pub fn is_forward(&self) -> bool {
        self.anchor <= self.active
    }
}

/// How a selection was started: by a click, a double click (whole words) or a triple click (whole lines).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SelectionStartKind {
    #[default]
    Simple,
    Word,
    Line,
}

/// One cursor (VS Code's `SingleCursorState`). The selection runs from `selection_start` to `position`; the start
/// is a range when a word or line was selected first, and then the selection always covers it.
///
/// `leftover` is the visible column the cursor would be at had the line been long enough: moving down from
/// column 30 through a short line comes back to column 30. It can be negative when the line put the cursor past
/// the column it wanted (after a tab).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CursorState {
    pub selection_start: TextRange,
    pub selection_start_kind: SelectionStartKind,
    pub selection_start_leftover: isize,
    pub position: Position,
    pub leftover: isize,
}

impl CursorState {
    pub fn new(
        selection_start: TextRange,
        selection_start_kind: SelectionStartKind,
        selection_start_leftover: isize,
        position: Position,
        leftover: isize,
    ) -> Self {
        Self { selection_start, selection_start_kind, selection_start_leftover, position, leftover }
    }

    /// A cursor with this selection and nothing else remembered (`CursorState.fromModelSelection`).
    pub fn from_selection(s: Selection) -> Self {
        Self::new(TextRange::empty(s.anchor), SelectionStartKind::Simple, 0, s.active, 0)
    }

    pub fn selection(&self) -> Selection {
        let start = self.selection_start;
        if start.is_empty() || self.position > start.start {
            Selection::new(start.start, self.position)
        } else {
            Selection::new(start.end, self.position)
        }
    }

    pub fn has_selection(&self) -> bool {
        !self.selection().is_empty() || !self.selection_start.is_empty()
    }

    /// Moves the cursor; in selection mode the start stays and the selection grows or shrinks.
    pub fn move_to(&self, select: bool, to: Position, leftover: isize) -> Self {
        if select {
            Self { position: to, leftover, ..*self }
        } else {
            Self::new(TextRange::empty(to), SelectionStartKind::Simple, leftover, to, leftover)
        }
    }
}

/// The lines of the text, as the cursor reads them.
pub(crate) struct Lines<'a>(pub &'a PieceTree);

impl Lines<'_> {
    pub fn count(&self) -> usize {
        self.0.line_count()
    }

    pub fn get(&self, line: usize) -> String {
        self.0.line(line)
    }

    /// The length of a line in bytes: its last column.
    pub fn max_column(&self, line: usize) -> usize {
        self.0.line_range(line).len()
    }

    pub fn last(&self) -> Position {
        let line = self.count() - 1;
        Position::new(line, self.max_column(line))
    }

    /// The position in the text nearest to `p` (`TextModel.validatePosition`): past the last line is the end of
    /// the text, a column past the end of its line is the end of the line, one inside a character its start.
    pub fn validate(&self, p: Position) -> Position {
        if p.line >= self.count() {
            return self.last();
        }
        let line = p.line;
        let text = self.get(line);
        let mut column = p.column.min(text.len());
        while !text.is_char_boundary(column) {
            column -= 1;
        }
        Position::new(line, column)
    }

    pub fn validate_range(&self, r: TextRange) -> TextRange {
        TextRange::new(self.validate(r.start), self.validate(r.end))
    }
}
