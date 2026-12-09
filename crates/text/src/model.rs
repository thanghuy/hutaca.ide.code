//! A text with undo and redo, as VS Code's `TextModel` and its edit stack (`model/textModel.ts`,
//! `model/editStack.ts`).
//!
//! Edits come in groups: all the edits of one command (every cursor of a multi-cursor edit, a format, a
//! rename) are applied together and undone together. Consecutive groups go into the same undo step until
//! [`TextModel::push_stack_element`] closes it, so the editor decides where undo stops: after a word, on a
//! cursor jump, before a paste.

use std::ops::Range;

use crate::PieceTree;
use crate::builder::{BuiltText, Eol, TextBufferBuilder, normalize};
use crate::decorations::{Decoration, DecorationId, DecorationOptions, Decorations};
use crate::edit::{ContentChange, Edit, EditError, TextChange, compress};

/// What [`TextModel::apply_edits`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Applied {
    /// One change per edit, in the order of the edits (VS Code's inverse edit operations: `undo_edit` of each
    /// undoes it). When ranges touch, the order is by place in the text instead, because then it matters.
    pub changes: Vec<TextChange>,
    /// For each of `changes`, the index of the edit it came from.
    pub indices: Vec<usize>,
    /// What changed, from the end of the text to its start. Edits that changed nothing are not here.
    pub content: Vec<ContentChange>,
}

/// What an undo or a redo did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Restored<C> {
    /// The cursor state to restore: the one before the step (undo) or after it (redo).
    pub cursor: Option<C>,
    pub content: Vec<ContentChange>,
    /// The step also changed the line ending, which rewrote every line break.
    pub eol_changed: bool,
}

/// One undo step.
#[derive(Clone, Debug)]
struct Element<C> {
    before_version: u64,
    after_version: u64,
    before_eol: Eol,
    after_eol: Eol,
    before_cursor: Option<C>,
    after_cursor: Option<C>,
    /// The changes of all its groups as one, sorted by offset (see [`compress`]).
    changes: Vec<TextChange>,
    /// Groups of edits may still join it.
    open: bool,
}

/// An edit ready to apply: its place among the edits it came with, for ties.
struct Op {
    range: Range<usize>,
    text: String,
    index: usize,
    auto_whitespace: bool,
    force_move_markers: bool,
}

/// A text, its line ending, versions and undo history. `C` is the editor's cursor state, kept with each undo
/// step so that undo puts the cursors back; the model never looks inside it.
#[derive(Clone, Debug)]
pub struct TextModel<C = ()> {
    tree: PieceTree,
    eol: Eol,
    bom: bool,
    version_id: u64,
    alternative_version_id: u64,
    past: Vec<Element<C>>,
    future: Vec<Element<C>>,
    trim_auto_whitespace: bool,
    /// Lines left holding only indentation the user did not type, from the last edits, last line first.
    auto_whitespace_lines: Option<Vec<usize>>,
    decorations: Decorations,
}

impl<C: Clone> TextModel<C> {
    /// A model of `text` as VS Code opens a file: line breaks made all the same, `\n` if there are none.
    pub fn new(text: &str) -> Self {
        let mut b = TextBufferBuilder::new();
        b.accept_chunk(text);
        Self::from_built(b.finish(true, Eol::Lf))
    }

    pub fn from_built(built: BuiltText) -> Self {
        Self {
            tree: built.tree,
            eol: built.eol,
            bom: built.bom,
            version_id: 1,
            alternative_version_id: 1,
            past: Vec::new(),
            future: Vec::new(),
            trim_auto_whitespace: true,
            auto_whitespace_lines: None,
            decorations: Decorations::new(),
        }
    }

    pub fn tree(&self) -> &PieceTree {
        &self.tree
    }

    pub fn text(&self) -> String {
        self.tree.text()
    }

    pub fn len(&self) -> usize {
        self.tree.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tree.is_empty()
    }

    pub fn eol(&self) -> Eol {
        self.eol
    }

    pub fn bom(&self) -> bool {
        self.bom
    }

    /// Remove indentation the user did not type once they edit elsewhere (`trimAutoWhitespace`, on by default).
    pub fn set_trim_auto_whitespace(&mut self, on: bool) {
        self.trim_auto_whitespace = on;
    }

    /// The lines the last edits left holding only automatic indentation, last line first.
    pub fn auto_whitespace_lines(&self) -> Option<&[usize]> {
        self.auto_whitespace_lines.as_deref()
    }

    /// The edits that remove automatic indentation before `edits` are pushed, and forgets the lines
    /// (`TextModel._pushEditOperations`). `selections` are the cursors' line spans before the edits: when some
    /// cursor has no edit on its lines (a formatter edits elsewhere), nothing is trimmed. A line is not trimmed
    /// when an edit touches it, unless that edit only inserts a line break at its end or start.
    pub fn take_trim_edits(&mut self, edits: &[Edit], selections: Option<&[(usize, usize)]>) -> Vec<Edit> {
        if !self.trim_auto_whitespace {
            return Vec::new();
        }
        let Some(lines) = self.auto_whitespace_lines.take() else { return Vec::new() };
        let spans: Vec<(usize, usize, usize, usize)> = edits
            .iter()
            .map(|e| {
                let (s, t) = (self.tree.position_at(e.range.start), self.tree.position_at(e.range.end));
                (s.line, s.column, t.line, t.column)
            })
            .collect();
        if let Some(selections) = selections {
            let near =
                selections.iter().all(|&(first, last)| spans.iter().any(|&(s, _, e, _)| s <= last && first <= e));
            if !near {
                return Vec::new();
            }
        }
        let mut trims = Vec::new();
        for line in lines {
            let range = self.tree.line_range(line);
            let max = range.len();
            let allow = edits.iter().zip(&spans).all(|(edit, &(s, sc, e, ec))| {
                if line < s || line > e {
                    return true;
                }
                let empty = s == e && sc == ec;
                (line == s && sc == max && empty && edit.text.starts_with('\n'))
                    || (line == s && sc == 0 && empty && edit.text.ends_with('\n'))
            });
            if allow {
                trims.push(Edit::delete(range));
            }
        }
        trims
    }

    /// Goes up by one on every change of the text.
    pub fn version_id(&self) -> u64 {
        self.version_id
    }

    /// As [`version_id`](Self::version_id), but an undo or redo goes back to the number the text had then: equal
    /// numbers mean equal text, so "unsaved changes" is `alternative_version_id() != saved`.
    pub fn alternative_version_id(&self) -> u64 {
        self.alternative_version_id
    }

    fn increase_version(&mut self) {
        self.version_id += 1;
        self.alternative_version_id = self.version_id;
    }

    /// Makes every line break `eol`. Not undoable (see [`push_eol`](Self::push_eol)). Returns whether anything
    /// changed: nothing does if the model already uses `eol`, even when some line breaks differ.
    pub fn set_eol(&mut self, eol: Eol) -> bool {
        if self.eol == eol {
            return false;
        }
        // Decorations keep their lines and columns.
        let old = self.tree.clone();
        self.tree = PieceTree::from(normalize(&self.tree.text(), eol).as_str());
        self.eol = eol;
        // One that an edit left between a `\r` and its `\n` is at the end of that line, as VS Code shows it.
        let tree = &self.tree;
        self.decorations.remap(|offset| tree.offset_at(old.position_at(before_line_break(&old, offset))));
        self.increase_version();
        true
    }

    /// Applies a group of edits at once, without recording an undo step. The ranges are in the text as it is
    /// before the group and must not overlap; they may touch, and inserts at one place go in the order given.
    ///
    /// As in VS Code, inserted line breaks become the model's line ending (unless the text already uses only
    /// it), and in a `\r\n` model a trailing `\r` is dropped from text that replaces up to the end of a line.
    ///
    /// The undo history is left as it is, so it no longer matches the text: use [`push_edits`](Self::push_edits)
    /// for edits that should be undoable.
    pub fn apply_edits(&mut self, edits: Vec<Edit>) -> Result<Applied, EditError> {
        let (ops, touching) = self.prepare(edits, true)?;
        Ok(self.apply_ops(ops, touching))
    }

    /// Applies a group of edits (as [`apply_edits`](Self::apply_edits)) and records it for undo: it joins the
    /// open undo step, or starts one that remembers `before` as the cursor state to go back to. `after` gets
    /// the text after the edits and what they did, and returns the cursor state after the edits, which redo
    /// will restore; it is returned with what the edits did.
    pub fn push_edits(
        &mut self,
        before: Option<C>,
        edits: Vec<Edit>,
        after: impl FnOnce(&PieceTree, &Applied) -> Option<C>,
    ) -> Result<(Option<C>, Applied), EditError> {
        let (ops, touching) = self.prepare(edits, true)?;
        self.open_element(before);
        let applied = self.apply_ops(ops, touching);
        let cursor = after(&self.tree, &applied);
        let mut changes = applied.changes.clone();
        // Stable: changes at one offset keep the order they were made in.
        changes.sort_by_key(|c| c.old_offset);
        let (eol, version) = (self.eol, self.alternative_version_id);
        let element = self.past.last_mut().expect("open element");
        if !changes.is_empty() {
            element.changes = compress(std::mem::take(&mut element.changes), changes);
        }
        element.after_eol = eol;
        element.after_version = version;
        element.after_cursor = cursor.clone();
        Ok((cursor, applied))
    }

    /// Changes the line ending as one undo step of its own.
    pub fn push_eol(&mut self, eol: Eol) {
        if self.eol == eol {
            return;
        }
        self.push_stack_element();
        self.open_element(None);
        self.set_eol(eol);
        let version = self.alternative_version_id;
        let element = self.past.last_mut().expect("open element");
        element.after_eol = eol;
        element.after_version = version;
        element.after_cursor = None;
        self.push_stack_element();
    }

    /// Closes the open undo step: the next edits start a new one.
    pub fn push_stack_element(&mut self) {
        if let Some(last) = self.last_element() {
            last.open = false;
        }
    }

    /// Opens the last undo step again, so the next edits join it.
    pub fn pop_stack_element(&mut self) {
        if let Some(last) = self.last_element() {
            last.open = true;
        }
    }

    pub fn clear_history(&mut self) {
        self.past.clear();
        self.future.clear();
    }

    pub fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }

    /// Takes back the last undo step.
    pub fn undo(&mut self) -> Option<Restored<C>> {
        let mut element = self.past.pop()?;
        element.open = false;
        let edits = element.changes.iter().map(TextChange::undo_edit).collect();
        let content = self.apply_recorded(edits);
        let eol_changed = self.set_eol(element.before_eol);
        self.alternative_version_id = element.before_version;
        let cursor = element.before_cursor.clone();
        self.future.push(element);
        Some(Restored { cursor, content, eol_changed })
    }

    /// Does again the last undo step that was taken back.
    pub fn redo(&mut self) -> Option<Restored<C>> {
        let element = self.future.pop()?;
        let edits = element.changes.iter().map(TextChange::redo_edit).collect();
        let content = self.apply_recorded(edits);
        let eol_changed = self.set_eol(element.after_eol);
        self.alternative_version_id = element.after_version;
        let cursor = element.after_cursor.clone();
        self.past.push(element);
        Some(Restored { cursor, content, eol_changed })
    }

    /// The last undo step, if new edits could join it: once something was undone, they cannot.
    fn last_element(&mut self) -> Option<&mut Element<C>> {
        if self.future.is_empty() { self.past.last_mut() } else { None }
    }

    /// Makes sure the last element of `past` is open, starting a new step if needed. A new step drops what
    /// was undone: it can no longer be redone.
    fn open_element(&mut self, before: Option<C>) {
        if self.last_element().is_some_and(|e| e.open) {
            return;
        }
        self.future.clear();
        self.past.push(Element {
            before_version: self.alternative_version_id,
            after_version: self.alternative_version_id,
            before_eol: self.eol,
            after_eol: self.eol,
            after_cursor: before.clone(),
            before_cursor: before,
            changes: Vec::new(),
            open: true,
        });
    }

    /// The decorations: ranges that follow the text as it is edited, undo and redo included.
    pub fn decorations(&self) -> &Decorations {
        &self.decorations
    }

    /// A range made valid for the text: inside it, on characters, start before end
    /// (`_validateRangeRelaxedNoAllocations`).
    fn valid_range(&self, range: Range<usize>) -> Range<usize> {
        let fit = |mut at: usize| {
            at = at.min(self.tree.len());
            while !self.tree.is_char_boundary(at) {
                at -= 1;
            }
            at
        };
        let (a, b) = (fit(range.start), fit(range.end));
        a.min(b)..a.max(b)
    }

    /// Replaces the decorations `old` of `owner` with `new` (`deltaDecorations`); see [`Decorations::delta`].
    /// Ranges are made valid for the text first.
    pub fn delta_decorations(
        &mut self,
        owner: u32,
        old: &[DecorationId],
        new: Vec<(Range<usize>, DecorationOptions)>,
    ) -> Vec<DecorationId> {
        let new = new.into_iter().map(|(r, o)| (self.valid_range(r), o)).collect();
        self.decorations.delta(owner, old, new)
    }

    pub fn add_decoration(&mut self, owner: u32, range: Range<usize>, options: DecorationOptions) -> DecorationId {
        let range = self.valid_range(range);
        self.decorations.add(owner, range, options)
    }

    pub fn remove_decoration(&mut self, id: DecorationId) -> bool {
        self.decorations.remove(id)
    }

    /// Moves a decoration (`changeDecorations` → `changeDecoration`).
    pub fn set_decoration_range(&mut self, id: DecorationId, range: Range<usize>) -> bool {
        let range = self.valid_range(range);
        self.decorations.set_range(id, range)
    }

    pub fn remove_decorations_of(&mut self, owner: u32) {
        self.decorations.remove_owner(owner);
    }

    /// A decoration as VS Code reports it: through a line and column, so an end that an edit left between the
    /// `\r` and `\n` of a line break is before the `\r`. The tree keeps the offset as it is, and later edits
    /// move it from there.
    fn reported(&self, mut d: Decoration) -> Decoration {
        d.range = before_line_break(&self.tree, d.range.start)..before_line_break(&self.tree, d.range.end);
        d
    }

    /// Reported, and sorted again: two offsets of one line break both became the one before it.
    fn reported_all(&self, found: Vec<Decoration>) -> Vec<Decoration> {
        let mut out: Vec<Decoration> = found.into_iter().map(|d| self.reported(d)).collect();
        out.sort_by_key(|d| (d.range.start, d.range.end, d.id));
        out
    }

    pub fn decoration(&self, id: DecorationId) -> Option<Decoration> {
        self.decorations.get(id).map(|d| self.reported(d))
    }

    pub fn decoration_range(&self, id: DecorationId) -> Option<Range<usize>> {
        self.decoration(id).map(|d| d.range)
    }

    /// The decorations touching `range` (see [`Decorations::in_range`]).
    pub fn decorations_in_range(&self, range: Range<usize>, owner: u32) -> Vec<Decoration> {
        self.reported_all(self.decorations.in_range(self.valid_range(range), owner))
    }

    /// The decorations touching lines `first..=last`, line breaks left out (`getLinesDecorations`).
    pub fn line_decorations(&self, first: usize, last: usize, owner: u32) -> Vec<Decoration> {
        let max = self.tree.line_count() - 1;
        let (first, last) = (first.min(max), last.min(max));
        self.reported_all(self.decorations.in_range(self.tree.line_start(first)..self.tree.line_range(last).end, owner))
    }

    pub fn all_decorations(&self, owner: u32) -> Vec<Decoration> {
        self.reported_all(self.decorations.all(owner))
    }

    /// Undo and redo put back exactly the text that was there: no line ending or `\r` handling.
    fn apply_recorded(&mut self, edits: Vec<Edit>) -> Vec<ContentChange> {
        let (ops, touching) = self.prepare(edits, false).expect("recorded changes fit the text");
        self.apply_ops(ops, touching).content
    }

    /// Checks the edits and sorts them as VS Code does: by end, then start, then the order given. Also
    /// returns whether two ranges touch.
    fn prepare(&self, edits: Vec<Edit>, adjust_text: bool) -> Result<(Vec<Op>, bool), EditError> {
        let len = self.tree.len();
        let mut ops = Vec::with_capacity(edits.len());
        for (index, Edit { range, mut text, auto_whitespace, force_move_markers }) in edits.into_iter().enumerate() {
            if range.start > range.end || range.end > len {
                return Err(EditError::OutOfBounds { range, len });
            }
            for at in [range.start, range.end] {
                if !self.tree.is_char_boundary(at) {
                    return Err(EditError::NotCharBoundary(at));
                }
            }
            if adjust_text {
                if self.eol == Eol::CrLf && text.ends_with('\r') && self.at_line_end(range.end) {
                    text.pop();
                }
                text = normalize_inserted(text, self.eol);
            }
            ops.push(Op { range, text, index, auto_whitespace, force_move_markers });
        }
        ops.sort_by_key(|op| (op.range.end, op.range.start, op.index));
        let mut touching = false;
        for pair in ops.windows(2) {
            let (a, b) = (&pair[0].range, &pair[1].range);
            if b.start < a.end {
                return Err(EditError::Overlap { first: a.clone(), second: b.clone() });
            }
            touching |= b.start == a.end;
        }
        Ok((ops, touching))
    }

    /// `offset` is where a line's content ends: before its line break, or at the end of the text.
    fn at_line_end(&self, offset: usize) -> bool {
        match self.tree.byte_at(offset) {
            None | Some(b'\r') => true,
            Some(b'\n') => offset == 0 || self.tree.byte_at(offset - 1) != Some(b'\r'),
            Some(_) => false,
        }
    }

    /// Applies sorted, checked edits from the last to the first, so that each range is still where it was.
    fn apply_ops(&mut self, ops: Vec<Op>, touching: bool) -> Applied {
        let mut changes = Vec::with_capacity(ops.len());
        let mut delta = 0isize;
        // `PieceTreeTextBuffer.applyEdits`: lines that may hold only automatic indentation afterwards, with
        // what they held before.
        let mut candidates: Vec<(usize, String)> = Vec::new();
        for op in &ops {
            let old = self.tree.slice(op.range.clone());
            let new_offset = op.range.start.checked_add_signed(delta).expect("edits in order");
            delta += op.text.len() as isize - old.len() as isize;
            if self.trim_auto_whitespace && op.auto_whitespace && op.range.is_empty() {
                let at = self.tree.position_at(op.range.start);
                // The lines of the inserted text in the text after: the edits before it shifted it by the
                // lines they added.
                let line_delta: isize = changes
                    .iter()
                    .map(|(_, c): &(usize, TextChange)| lines_in(&c.new_text) as isize - lines_in(&c.old_text) as isize)
                    .sum();
                let first = at.line.checked_add_signed(line_delta).expect("lines in order");
                for line in first..=first + lines_in(&op.text) {
                    let old_content = if line == first {
                        let current = self.tree.line(at.line);
                        if current.contains(|c| c != ' ' && c != '\t') {
                            continue;
                        }
                        current
                    } else {
                        String::new()
                    };
                    candidates.push((line, old_content));
                }
            }
            changes.push((op.index, TextChange::new(op.range.start, old, new_offset, op.text.clone())));
        }
        if !touching {
            changes.sort_by_key(|(index, _)| *index);
        }
        let mut content = Vec::new();
        for op in ops.into_iter().rev() {
            if op.range.is_empty() && op.text.is_empty() {
                continue;
            }
            let old_text = self.tree.slice(op.range.clone());
            self.tree.delete(op.range.start, op.range.len());
            self.tree.insert(op.range.start, &op.text);
            let change =
                ContentChange { range: op.range, text: op.text, old_text, force_move_markers: op.force_move_markers };
            self.decorations.accept_change(&change);
            content.push(change);
        }
        if !content.is_empty() {
            self.increase_version();
        }
        self.auto_whitespace_lines = None;
        if !candidates.is_empty() {
            // Stable, so the first candidate of a line wins.
            candidates.sort_by_key(|c| std::cmp::Reverse(c.0));
            let mut lines = Vec::new();
            for (i, (line, old_content)) in candidates.iter().enumerate() {
                if i > 0 && candidates[i - 1].0 == *line {
                    continue;
                }
                let current = self.tree.line(*line);
                if current.is_empty() || current == *old_content || current.contains(|c| c != ' ' && c != '\t') {
                    continue;
                }
                lines.push(*line);
            }
            self.auto_whitespace_lines = Some(lines);
        }
        let (indices, changes) = changes.into_iter().unzip();
        Applied { changes, indices, content }
    }
}

/// `offset`, or the `\r` before it if it is between a `\r` and its `\n`.
fn before_line_break(tree: &PieceTree, offset: usize) -> usize {
    if offset > 0 && tree.byte_at(offset) == Some(b'\n') && tree.byte_at(offset - 1) == Some(b'\r') {
        offset - 1
    } else {
        offset
    }
}

/// How many line breaks `text` holds (`\r\n` counts once).
fn lines_in(text: &str) -> usize {
    let b = text.as_bytes();
    let mut n = 0;
    for (i, &c) in b.iter().enumerate() {
        if c == b'\n' || (c == b'\r' && b.get(i + 1) != Some(&b'\n')) {
            n += 1;
        }
    }
    n
}

/// Line breaks in inserted text become `eol`, unless the text has none or uses only `eol` (VS Code's
/// `countEOL` check: a lone `\r`, or a mix, is always rewritten).
fn normalize_inserted(text: String, eol: Eol) -> String {
    let (mut lf, mut crlf, mut cr) = (false, false, false);
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'\r' if b.get(i + 1) == Some(&b'\n') => {
                crlf = true;
                i += 1;
            }
            b'\r' => cr = true,
            b'\n' => lf = true,
            _ => {}
        }
        i += 1;
    }
    let keep = !cr
        && match eol {
            Eol::Lf => !crlf,
            Eol::CrLf => !lf,
        };
    if keep { text } else { normalize(&text, eol) }
}
