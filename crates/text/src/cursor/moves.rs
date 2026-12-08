//! Moving one cursor (`cursor/cursorMoveOperations.ts`). There is no word wrap or folding here: VS Code's view
//! positions are its model positions.

use super::chars::{next_grapheme_len, prev_grapheme_len};
use super::columns::{column_from_visible, visible_column};
use super::state::{CursorState, Lines, SelectionStartKind, TextRange};
use crate::Position;

/// One grapheme to the left, or the end of the line above.
pub fn left_position(lines: &Lines, p: Position) -> Position {
    if p.column > 0 {
        let line = lines.get(p.line);
        Position::new(p.line, p.column - prev_grapheme_len(&line, p.column))
    } else if p.line > 0 {
        Position::new(p.line - 1, lines.max_column(p.line - 1))
    } else {
        p
    }
}

/// One grapheme to the right, or the start of the line below.
pub fn right_position(lines: &Lines, p: Position) -> Position {
    let line = lines.get(p.line);
    if p.column < line.len() {
        Position::new(p.line, p.column + next_grapheme_len(&line, p.column))
    } else if p.line + 1 < lines.count() {
        Position::new(p.line + 1, 0)
    } else {
        p
    }
}

/// Left arrow: a selection collapses to its start, otherwise the cursor steps back one grapheme.
pub fn move_left(lines: &Lines, cursor: &CursorState, select: bool) -> CursorState {
    let to = if cursor.has_selection() && !select {
        cursor.selection().start()
    } else {
        left_position(lines, cursor.position)
    };
    cursor.move_to(select, to, 0)
}

pub fn move_right(lines: &Lines, cursor: &CursorState, select: bool) -> CursorState {
    let to = if cursor.has_selection() && !select {
        cursor.selection().end()
    } else {
        right_position(lines, cursor.position)
    };
    cursor.move_to(select, to, 0)
}

/// Where a cursor at `from` lands on line `to_line` (which may be past either end of the text), and the visible
/// columns it still wants (`MoveOperations.vertical`). On the first or last line, moving further goes to the
/// start or end of it if `to_edge` is set.
fn vertical(
    lines: &Lines,
    tab_size: usize,
    from: Position,
    leftover: isize,
    to_line: isize,
    to_edge: bool,
) -> (Position, isize) {
    let line = lines.get(from.line);
    let wanted = visible_column(&line, from.column, tab_size) as isize + leftover;
    let count = lines.count();
    let at_first = from == Position::new(0, 0);
    let at_last = from.line == count - 1 && from.column == line.len();
    let at_edge = if to_line < from.line as isize { at_first } else { at_last };

    let to = if to_line < 0 {
        let column = if to_edge { 0 } else { from.column.min(lines.max_column(0)) };
        Position::new(0, column)
    } else if to_line >= count as isize {
        let last = count - 1;
        let max = lines.max_column(last);
        Position::new(last, if to_edge { max } else { from.column.min(max) })
    } else {
        let to_line = to_line as usize;
        let text = lines.get(to_line);
        Position::new(to_line, column_from_visible(&text, wanted.max(0) as usize, tab_size).min(text.len()))
    };
    let leftover = if at_edge { 0 } else { wanted - visible_column(&lines.get(to.line), to.column, tab_size) as isize };
    (to, leftover)
}

pub fn move_down(lines: &Lines, tab_size: usize, cursor: &CursorState, select: bool) -> CursorState {
    let from = if cursor.has_selection() && !select { cursor.selection().end() } else { cursor.position };
    let (to, leftover) = vertical(lines, tab_size, from, cursor.leftover, from.line as isize + 1, true);
    cursor.move_to(select, to, leftover)
}

pub fn move_up(lines: &Lines, tab_size: usize, cursor: &CursorState, select: bool) -> CursorState {
    let from = if cursor.has_selection() && !select { cursor.selection().start() } else { cursor.position };
    let (to, leftover) = vertical(lines, tab_size, from, cursor.leftover, from.line as isize - 1, true);
    cursor.move_to(select, to, leftover)
}

/// The cursor and its selection one line down, for "add cursor below" (`MoveOperations.translateDown`).
pub fn translate(lines: &Lines, tab_size: usize, cursor: &CursorState, down: bool) -> CursorState {
    let s = cursor.selection();
    let step = |p: Position| if down { p.line as isize + 1 } else { p.line as isize - 1 };
    let (anchor, anchor_leftover) =
        vertical(lines, tab_size, s.anchor, cursor.selection_start_leftover, step(s.anchor), false);
    let (active, leftover) = vertical(lines, tab_size, s.active, cursor.leftover, step(s.active), false);
    CursorState::new(TextRange::empty(anchor), SelectionStartKind::Simple, anchor_leftover, active, leftover)
}

/// The first character that is not a space or a tab, if any (`getLineFirstNonWhitespaceColumn`).
pub fn first_non_whitespace(line: &str) -> Option<usize> {
    line.find(|c| c != ' ' && c != '\t')
}

/// Home: the first non-blank character, or the start of the line if already there.
pub fn move_to_line_start(lines: &Lines, cursor: &CursorState, select: bool) -> CursorState {
    let line = cursor.position.line;
    let first = first_non_whitespace(&lines.get(line)).unwrap_or(0);
    let column = if cursor.position.column == first { 0 } else { first };
    cursor.move_to(select, Position::new(line, column), 0)
}

/// End. With `sticky`, the cursor stays at line ends when it then moves up and down.
pub fn move_to_line_end(lines: &Lines, cursor: &CursorState, select: bool, sticky: bool) -> CursorState {
    let line = cursor.position.line;
    let max = lines.max_column(line);
    let leftover = if sticky { (1 << 30) - 1 - max as isize } else { 0 };
    cursor.move_to(select, Position::new(line, max), leftover)
}

pub fn move_to_text_start(cursor: &CursorState, select: bool) -> CursorState {
    cursor.move_to(select, Position::new(0, 0), 0)
}

pub fn move_to_text_end(lines: &Lines, cursor: &CursorState, select: bool) -> CursorState {
    cursor.move_to(select, lines.last(), 0)
}
