//! Edits and the record of what they changed, as in VS Code's `core/textChange.ts`.

use std::fmt;
use std::ops::Range;

/// Replace `range` (bytes of the text as it is before the edits) with `text`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub range: Range<usize>,
    pub text: String,
    /// The edit inserts indentation the user did not type (Enter, Tab on a blank line): if the line is left
    /// with only that whitespace, the next edit elsewhere removes it (`isAutoWhitespaceEdit`).
    pub auto_whitespace: bool,
    /// Tracked ranges that end or start exactly at the edit move with it whatever their stickiness
    /// (`forceMoveMarkers`).
    pub force_move_markers: bool,
}

impl Edit {
    pub fn new(range: Range<usize>, text: impl Into<String>) -> Self {
        Self { range, text: text.into(), auto_whitespace: false, force_move_markers: false }
    }

    pub fn with_auto_whitespace(mut self, on: bool) -> Self {
        self.auto_whitespace = on;
        self
    }

    pub fn with_force_move_markers(mut self, on: bool) -> Self {
        self.force_move_markers = on;
        self
    }

    pub fn insert(at: usize, text: impl Into<String>) -> Self {
        Self::new(at..at, text)
    }

    pub fn delete(range: Range<usize>) -> Self {
        Self::new(range, String::new())
    }
}

/// One change, with enough to do it again and to undo it: `old_text` at `old_offset` in the text before became
/// `new_text` at `new_offset` in the text after.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextChange {
    pub old_offset: usize,
    pub old_text: String,
    pub new_offset: usize,
    pub new_text: String,
}

impl TextChange {
    pub fn new(old_offset: usize, old_text: impl Into<String>, new_offset: usize, new_text: impl Into<String>) -> Self {
        Self { old_offset, old_text: old_text.into(), new_offset, new_text: new_text.into() }
    }

    pub fn old_end(&self) -> usize {
        self.old_offset + self.old_text.len()
    }

    pub fn new_end(&self) -> usize {
        self.new_offset + self.new_text.len()
    }

    /// The edit that makes the change, on the text before.
    pub fn redo_edit(&self) -> Edit {
        Edit::new(self.old_offset..self.old_end(), self.new_text.clone())
    }

    /// The edit that takes the change back, on the text after.
    pub fn undo_edit(&self) -> Edit {
        Edit::new(self.new_offset..self.new_end(), self.old_text.clone())
    }
}

/// What one step of applying edits did to the text, for whoever mirrors it (decorations, a language server):
/// `range` of the text as it was right before this step became `text`. Steps go from the end of the text to its
/// start, as VS Code applies them, so the range of each step is also valid in the original text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContentChange {
    pub range: Range<usize>,
    pub text: String,
    /// The text `range` held.
    pub old_text: String,
    pub force_move_markers: bool,
}

/// Why edits were refused. Nothing was changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditError {
    /// The range ends past the end of the text, or starts after it ends.
    OutOfBounds { range: Range<usize>, len: usize },
    /// The offset is inside a UTF-8 character.
    NotCharBoundary(usize),
    /// Two ranges share more than an end point (VS Code: "Overlapping ranges are not allowed!").
    Overlap { first: Range<usize>, second: Range<usize> },
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutOfBounds { range, len } => write!(f, "edit range {range:?} is outside the text (length {len})"),
            Self::NotCharBoundary(at) => write!(f, "offset {at} is inside a character"),
            Self::Overlap { first, second } => write!(f, "edit ranges {first:?} and {second:?} overlap"),
        }
    }
}

impl std::error::Error for EditError {}

/// The changes of two consecutive groups of edits as one group, as VS Code's `compressConsecutiveTextChanges`:
/// `prev` took text A to B, `curr` took B to C; the result takes A to C. Both lists are sorted by offset and do
/// not overlap. An undo step keeps the result, so typing a word leaves one change, not one per letter.
pub fn compress(prev: Vec<TextChange>, curr: Vec<TextChange>) -> Vec<TextChange> {
    if prev.is_empty() {
        return curr;
    }
    Compressor::default().compress(prev, curr)
}

#[derive(Default)]
struct Compressor {
    result: Vec<TextChange>,
    /// What the changes of `prev` taken so far added to the length (they move `curr`'s old offsets).
    prev_delta: isize,
    /// The same for `curr` (it moves `prev`'s new offsets).
    curr_delta: isize,
}

fn delta(c: &TextChange) -> isize {
    c.new_text.len() as isize - c.old_text.len() as isize
}

fn shift(offset: usize, by: isize) -> usize {
    offset.checked_add_signed(by).expect("text changes out of order")
}

impl Compressor {
    fn compress(mut self, prev: Vec<TextChange>, curr: Vec<TextChange>) -> Vec<TextChange> {
        let mut prev_rest = prev.into_iter();
        let mut curr_rest = curr.into_iter();
        let mut p = prev_rest.next();
        let mut c = curr_rest.next();
        loop {
            // `pe` is in text B at pe.new_offset.., `ce` at ce.old_offset..
            let (pe, ce) = match (p.take(), c.take()) {
                (None, None) => break,
                (None, Some(ce)) => {
                    self.accept_curr(ce);
                    c = curr_rest.next();
                    continue;
                }
                (Some(pe), None) => {
                    self.accept_prev(pe);
                    p = prev_rest.next();
                    continue;
                }
                (Some(pe), Some(ce)) => (pe, ce),
            };
            if ce.old_end() <= pe.new_offset {
                self.accept_curr(ce);
                (p, c) = (Some(pe), curr_rest.next());
                continue;
            }
            if pe.new_end() <= ce.old_offset {
                self.accept_prev(pe);
                (p, c) = (prev_rest.next(), Some(ce));
                continue;
            }
            if ce.old_offset < pe.new_offset {
                let at = pe.new_offset - ce.old_offset;
                let (head, tail) = split_curr(ce, at);
                self.accept_curr(head);
                (p, c) = (Some(pe), Some(tail));
                continue;
            }
            if pe.new_offset < ce.old_offset {
                let at = ce.old_offset - pe.new_offset;
                let (head, tail) = split_prev(pe, at);
                self.accept_prev(head);
                (p, c) = (Some(tail), Some(ce));
                continue;
            }
            // Both start at the same place in B: the part they share becomes one change.
            let (mp, mc);
            if ce.old_end() == pe.new_end() {
                (mp, mc) = (pe, ce);
                (p, c) = (prev_rest.next(), curr_rest.next());
            } else if ce.old_end() < pe.new_end() {
                let at = ce.old_text.len();
                let (head, tail) = split_prev(pe, at);
                (mp, mc) = (head, ce);
                (p, c) = (Some(tail), curr_rest.next());
            } else {
                let at = pe.new_text.len();
                let (head, tail) = split_curr(ce, at);
                (mp, mc) = (pe, head);
                (p, c) = (prev_rest.next(), Some(tail));
            }
            self.prev_delta += delta(&mp);
            self.curr_delta += delta(&mc);
            self.result.push(TextChange::new(mp.old_offset, mp.old_text, mc.new_offset, mc.new_text));
        }
        merge(self.result).into_iter().filter(|c| c.old_text != c.new_text).collect()
    }

    fn accept_curr(&mut self, c: TextChange) {
        self.curr_delta += delta(&c);
        self.result.push(TextChange { old_offset: shift(c.old_offset, -self.prev_delta), ..c });
    }

    fn accept_prev(&mut self, p: TextChange) {
        self.prev_delta += delta(&p);
        self.result.push(TextChange { new_offset: shift(p.new_offset, self.curr_delta), ..p });
    }
}

/// `prev` as two changes: the first `at` bytes of its new text, then the rest inserted after its old text.
fn split_prev(mut c: TextChange, at: usize) -> (TextChange, TextChange) {
    let rest = c.new_text.split_off(at);
    let tail = TextChange::new(c.old_end(), String::new(), c.new_offset + at, rest);
    (c, tail)
}

/// `curr` as two changes: the first `at` bytes of its old text replaced by its new text, then the rest deleted.
fn split_curr(mut c: TextChange, at: usize) -> (TextChange, TextChange) {
    let rest = c.old_text.split_off(at);
    let tail = TextChange::new(c.old_offset + at, rest, c.new_end(), String::new());
    (c, tail)
}

/// Changes that touch in the old text, as one.
fn merge(changes: Vec<TextChange>) -> Vec<TextChange> {
    let mut out: Vec<TextChange> = Vec::with_capacity(changes.len());
    for c in changes {
        match out.last_mut() {
            Some(last) if last.old_end() == c.old_offset => {
                last.old_text.push_str(&c.old_text);
                last.new_text.push_str(&c.new_text);
            }
            _ => out.push(c),
        }
    }
    out
}
