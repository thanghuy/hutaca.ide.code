//! Ranges that follow the text as it is edited (VS Code's tracked ranges: decorations kept in an interval
//! tree, `model/intervalTree.ts`). Commands use them to find their selection again after their edits, and the
//! editor uses them for the closing characters it typed itself.

use crate::edit::ContentChange;
use crate::{PieceTree, Position};

use super::state::{Selection, TextRange};

/// What a range does when text is typed at one of its ends (`TrackedRangeStickiness`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stickiness {
    AlwaysGrowsWhenTypingAtEdges,
    NeverGrowsWhenTypingAtEdges,
    GrowsOnlyWhenTypingBefore,
    GrowsOnlyWhenTypingAfter,
}

/// A range of the text, as byte offsets, that moves with edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tracked {
    pub start: usize,
    pub end: usize,
    pub stickiness: Stickiness,
}

/// How a marker at the offset an edit is checked against moves (`MarkerMoveSemantics`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Move {
    /// As the marker's stickiness says.
    Defined,
    /// `ForceMove`.
    Forward,
    /// `ForceStay`.
    Stay,
}

/// Where a marker sits relative to an edit, in UTF-16 code units from the edit's start (VS Code's offsets are
/// UTF-16): before it, inside the replaced text, or after it.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Rel {
    Before,
    At(usize),
    After,
}

/// The marker stays before `check` (`adjustMarkerBeforeColumn`).
fn stays_before(marker: Rel, stick_to_previous: bool, check: usize, semantics: Move) -> bool {
    match marker.cmp(&Rel::At(check)) {
        std::cmp::Ordering::Less => true,
        std::cmp::Ordering::Greater => false,
        std::cmp::Ordering::Equal => match semantics {
            Move::Forward => false,
            Move::Stay => true,
            Move::Defined => stick_to_previous,
        },
    }
}

fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// The byte offset of `units` UTF-16 code units into `s`, rounded down to a character.
fn byte_of_units(s: &str, units: usize) -> usize {
    let mut n = 0;
    for (i, c) in s.char_indices() {
        if n + c.len_utf16() > units {
            return i;
        }
        n += c.len_utf16();
    }
    s.len()
}

impl Tracked {
    pub fn new(start: usize, end: usize, stickiness: Stickiness) -> Self {
        Self { start, end, stickiness }
    }

    pub fn from_range(tree: &PieceTree, range: TextRange, stickiness: Stickiness) -> Self {
        Self::new(tree.offset_at(range.start), tree.offset_at(range.end), stickiness)
    }

    pub fn range(&self, tree: &PieceTree) -> TextRange {
        TextRange { start: tree.position_at(self.start), end: tree.position_at(self.end) }
    }

    /// Follows one step of an edit (`nodeAcceptEdit`).
    pub fn accept(&mut self, change: &ContentChange) {
        let (start, end) = (change.range.start, change.range.end);
        let deleting = utf16_len(&change.old_text);
        let inserting = utf16_len(&change.text);
        let common = deleting.min(inserting);
        let force = change.force_move_markers;
        let rel = |marker: usize| {
            if marker < start {
                Rel::Before
            } else if marker > end {
                Rel::After
            } else {
                Rel::At(utf16_len(&change.old_text[..marker - start]))
            }
        };
        use Stickiness::*;
        let start_sticks = matches!(self.stickiness, AlwaysGrowsWhenTypingAtEdges | GrowsOnlyWhenTypingBefore);
        let end_sticks = matches!(self.stickiness, NeverGrowsWhenTypingAtEdges | GrowsOnlyWhenTypingBefore);
        let markers = [(self.start, start_sticks), (self.end, end_sticks)];
        let mut out = [0usize; 2];
        for (k, &(marker, sticks)) in markers.iter().enumerate() {
            let r = rel(marker);
            // Staying at UTF-16 offset `u` from the start means the same offset into the new text.
            let stay = |r: Rel| match r {
                Rel::Before => marker,
                Rel::At(u) => start + byte_of_units(&change.text, u),
                Rel::After => unreachable!("a marker after the edit never stays"),
            };
            let first = if force {
                Move::Forward
            } else if deleting > 0 {
                Move::Stay
            } else {
                Move::Defined
            };
            let at_common = if deleting > inserting { Move::Stay } else { Move::Defined };
            out[k] = if stays_before(r, sticks, 0, first)
                || (common > 0 && !force && stays_before(r, sticks, common, at_common))
            {
                stay(r)
            } else if stays_before(r, sticks, deleting, if force { Move::Forward } else { Move::Defined }) {
                start + change.text.len()
            } else {
                marker + change.text.len() - change.old_text.len()
            };
        }
        self.start = out[0];
        self.end = out[1].max(out[0]);
    }

    pub fn accept_all(&mut self, changes: &[ContentChange]) {
        for change in changes {
            self.accept(change);
        }
    }
}

/// A selection kept as a tracked range, with its direction (what `trackSelection` and the cursors' own markers
/// keep).
#[derive(Clone, Copy, Debug)]
pub struct TrackedSelection {
    pub range: Tracked,
    pub forward: bool,
}

impl TrackedSelection {
    pub fn new(tree: &PieceTree, s: Selection, stickiness: Stickiness) -> Self {
        Self { range: Tracked::from_range(tree, s.range(), stickiness), forward: s.is_forward() }
    }

    pub fn selection(&self, tree: &PieceTree) -> Selection {
        let r = self.range.range(tree);
        if self.forward { Selection::new(r.start, r.end) } else { Selection::new(r.end, r.start) }
    }
}

/// The closing characters the editor typed itself, and the pairs they close (`AutoClosedAction`). Typing the
/// closing character over one of them steps over it; Backspace between the pair deletes both.
#[derive(Clone, Debug)]
pub struct AutoClosed {
    pub characters: Vec<Tracked>,
    pub enclosing: Vec<Tracked>,
}

impl AutoClosed {
    pub fn new(tree: &PieceTree, characters: &[TextRange], enclosing: &[TextRange]) -> Self {
        let track = |r: &TextRange| Tracked::from_range(tree, *r, Stickiness::NeverGrowsWhenTypingAtEdges);
        Self { characters: characters.iter().map(track).collect(), enclosing: enclosing.iter().map(track).collect() }
    }

    pub fn accept_all(&mut self, changes: &[ContentChange]) {
        for t in self.characters.iter_mut().chain(self.enclosing.iter_mut()) {
            t.accept_all(changes);
        }
    }

    /// Still in use: every cursor inside its own pair, on one line (`AutoClosedAction.isValid`).
    pub fn is_valid(&self, tree: &PieceTree, selections: &[Selection]) -> bool {
        let mut enclosing: Vec<TextRange> = Vec::with_capacity(self.enclosing.len());
        for t in &self.enclosing {
            let r = t.range(tree);
            if r.start.line != r.end.line {
                return false;
            }
            enclosing.push(r);
        }
        enclosing.sort_by_key(|r| (r.start, r.end));
        let mut selections: Vec<TextRange> = selections.iter().map(Selection::range).collect();
        selections.sort_by_key(|r| (r.start, r.end));
        selections.iter().enumerate().all(|(i, s)| {
            // `strictContainsRange`.
            enclosing.get(i).is_some_and(|e| e.start < s.start && s.end < e.end)
        })
    }
}

/// A position moved by whole lines and columns (`Position.delta`), kept at least at the start of the text.
pub fn delta(p: Position, lines: isize, columns: isize) -> Position {
    Position::new(p.line.saturating_add_signed(lines), p.column.saturating_add_signed(columns))
}
