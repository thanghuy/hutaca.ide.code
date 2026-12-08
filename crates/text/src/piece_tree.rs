//! A piece table, as in VS Code's `pieceTreeBase.ts`.
//!
//! The text is a sequence of pieces, each a range of one buffer. Buffer 0 only grows: inserted text is
//! appended to it. The other buffers are the chunks the file was read in and never change.
//!
//! VS Code keeps the pieces in a red-black tree whose nodes know the length and line breaks of their left
//! subtree. Here they are in an implicit treap whose nodes know the totals of their whole subtree: an edit is
//! a split at the offset and a merge, which leaves far fewer cases to get wrong. What callers see is the same,
//! and the tests check it against VS Code's own answers.
//!
//! As in VS Code, a `\r` that ends one piece is never followed by a `\n` that starts the next: an edit that
//! would leave them so joins the two into one piece. So the line breaks of the text are the sum of the line
//! breaks of its pieces, each counted on its own.

use std::ops::Range;

const NIL: u32 = u32::MAX;
/// The buffer that inserted text is appended to.
const ADD: u32 = 0;

/// A place in the text: line and column from 0, the column in bytes from the start of the line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Position {
    pub line: usize,
    pub column: usize,
}

impl Position {
    pub fn new(line: usize, column: usize) -> Self {
        Self { line, column }
    }
}

#[derive(Clone, Debug)]
struct Buffer {
    text: String,
    /// The offset after each line break, in order. `\r\n` is one line break.
    line_starts: Vec<usize>,
}

impl Buffer {
    fn new(text: String) -> Self {
        let mut line_starts = Vec::new();
        push_line_starts(text.as_bytes(), 0, &mut line_starts);
        Self { text, line_starts }
    }

    fn append(&mut self, s: &str) {
        let old = self.text.len();
        let bytes = s.as_bytes();
        let mut from = 0;
        if self.text.as_bytes().last() == Some(&b'\r') && bytes.first() == Some(&b'\n') {
            // The `\r` that ended the buffer is now the start of a `\r\n`.
            self.line_starts.pop();
            self.line_starts.push(old + 1);
            from = 1;
        }
        self.text.push_str(s);
        push_line_starts(&bytes[from..], old + from, &mut self.line_starts);
    }

    /// Whether `\r\n` straddles `at`: a piece that ends at `at` ends with a `\r` that is a line break of its own.
    fn splits_crlf(&self, at: usize) -> bool {
        let b = self.text.as_bytes();
        at > 0 && at < b.len() && b[at - 1] == b'\r' && b[at] == b'\n'
    }
}

fn push_line_starts(text: &[u8], base: usize, out: &mut Vec<usize>) {
    let mut i = 0;
    while i < text.len() {
        match text[i] {
            b'\r' if text.get(i + 1) == Some(&b'\n') => {
                out.push(base + i + 2);
                i += 1;
            }
            b'\r' | b'\n' => out.push(base + i + 1),
            _ => {}
        }
        i += 1;
    }
}

/// Line breaks in `text` on its own.
fn count_line_breaks(text: &[u8]) -> usize {
    let mut starts = Vec::new();
    push_line_starts(text, 0, &mut starts);
    starts.len()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Piece {
    buf: u32,
    start: usize,
    len: usize,
    /// Line breaks in the piece, counted as if it stood alone.
    lf: usize,
}

impl Piece {
    fn end(&self) -> usize {
        self.start + self.len
    }
}

#[derive(Clone, Debug)]
struct Node {
    piece: Piece,
    left: u32,
    right: u32,
    priority: u32,
    /// Bytes in the subtree.
    len: usize,
    /// Line breaks in the subtree.
    lf: usize,
}

/// The text of a document, as pieces of buffers. Cloning copies the buffers too.
#[derive(Clone, Debug)]
pub struct PieceTree {
    buffers: Vec<Buffer>,
    nodes: Vec<Node>,
    free: Vec<u32>,
    root: u32,
    seed: u64,
}

impl Default for PieceTree {
    fn default() -> Self {
        Self::new()
    }
}

impl PartialEq for PieceTree {
    /// Same text, however it is split into pieces.
    fn eq(&self, other: &Self) -> bool {
        if self.len() != other.len() {
            return false;
        }
        let mut a = self.chunks().flat_map(str::bytes);
        let mut b = other.chunks().flat_map(str::bytes);
        loop {
            match (a.next(), b.next()) {
                (None, None) => return true,
                (x, y) if x != y => return false,
                _ => {}
            }
        }
    }
}

impl Eq for PieceTree {}

impl From<&str> for PieceTree {
    fn from(text: &str) -> Self {
        Self::from_chunks(vec![text.to_string()])
    }
}

impl PieceTree {
    /// An empty text.
    pub fn new() -> Self {
        Self {
            buffers: vec![Buffer::new(String::new())],
            nodes: Vec::new(),
            free: Vec::new(),
            root: NIL,
            seed: 0x9e37_79b9_7f4a_7c15,
        }
    }

    /// The text made of these chunks, in order. Each chunk becomes a read-only buffer, so a file read in
    /// chunks is never copied into one string.
    pub fn from_chunks(chunks: Vec<String>) -> Self {
        let mut tree = Self::new();
        let mut joints = Vec::new();
        let mut at = 0;
        for chunk in chunks.into_iter().filter(|c| !c.is_empty()) {
            let buf = tree.buffers.len() as u32;
            let len = chunk.len();
            tree.buffers.push(Buffer::new(chunk));
            let piece = Piece { buf, start: 0, len, lf: 0 };
            let piece = Piece { lf: tree.piece_lf(&piece), ..piece };
            let node = tree.new_node(piece);
            tree.root = tree.merge(tree.root, node);
            at += len;
            joints.push(at);
        }
        for at in joints {
            tree.join_crlf(at);
        }
        tree
    }

    /// Length in bytes.
    pub fn len(&self) -> usize {
        self.sub_len(self.root)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Lines: one more than line breaks, so an empty text has one line.
    pub fn line_count(&self) -> usize {
        self.sub_lf(self.root) + 1
    }

    /// Inserts `text` at `offset`, as is: line endings are not changed.
    ///
    /// Panics if `offset` is past the end or inside a UTF-8 character.
    pub fn insert(&mut self, offset: usize, text: &str) {
        assert!(offset <= self.len(), "insert at {offset} past the end ({})", self.len());
        assert!(self.is_char_boundary(offset), "insert at {offset}: inside a character");
        if text.is_empty() {
            return;
        }
        let add_end = self.buffers[ADD as usize].text.len();
        let (left, right) = self.split(self.root, offset);
        // Typing: the piece just before the cursor is the last thing typed, so it grows instead of a new
        // piece for every key.
        let grows = self.rightmost(left).is_some_and(|n| {
            let p = self.nodes[n as usize].piece;
            p.buf == ADD && p.end() == add_end && add_end > 0
        });
        self.buffers[ADD as usize].append(text);
        let left = if grows {
            self.grow_rightmost(left, text.len());
            left
        } else {
            let piece = Piece { buf: ADD, start: add_end, len: text.len(), lf: 0 };
            let piece = Piece { lf: self.piece_lf(&piece), ..piece };
            let node = self.new_node(piece);
            self.merge(left, node)
        };
        self.root = self.merge(left, right);
        self.join_crlf(offset);
        self.join_crlf(offset + text.len());
    }

    /// Deletes `len` bytes from `offset` (fewer if the text ends first).
    ///
    /// Panics if `offset` is past the end, or if either end of the range is inside a UTF-8 character.
    pub fn delete(&mut self, offset: usize, len: usize) {
        let total = self.len();
        assert!(offset <= total, "delete at {offset} past the end ({total})");
        let end = offset.saturating_add(len).min(total);
        assert!(
            self.is_char_boundary(offset) && self.is_char_boundary(end),
            "delete {offset}..{end}: inside a character"
        );
        if end == offset {
            return;
        }
        let (left, rest) = self.split(self.root, offset);
        let (gone, right) = self.split(rest, end - offset);
        self.free_subtree(gone);
        self.root = self.merge(left, right);
        self.join_crlf(offset);
    }

    /// Replaces `range` with `text`.
    pub fn replace(&mut self, range: Range<usize>, text: &str) {
        self.delete(range.start, range.end.saturating_sub(range.start));
        self.insert(range.start, text);
    }

    /// The byte at `offset`.
    pub fn byte_at(&self, offset: usize) -> Option<u8> {
        let mut t = self.root;
        let mut offset = offset;
        while t != NIL {
            let n = &self.nodes[t as usize];
            let left = self.sub_len(n.left);
            if offset < left {
                t = n.left;
            } else if offset < left + n.piece.len {
                let p = n.piece;
                return Some(self.buffers[p.buf as usize].text.as_bytes()[p.start + offset - left]);
            } else {
                offset -= left + n.piece.len;
                t = n.right;
            }
        }
        None
    }

    /// `offset` is not inside a UTF-8 character (the end of the text, and past it, count as boundaries).
    pub fn is_char_boundary(&self, offset: usize) -> bool {
        self.byte_at(offset).is_none_or(|b| (b as i8) >= -0x40)
    }

    /// Where line `line` starts. Past the last line: the end of the text.
    pub fn line_start(&self, line: usize) -> usize {
        if line == 0 {
            return 0;
        }
        if line >= self.line_count() {
            return self.len();
        }
        // The end of the `line`-th line break.
        let mut k = line;
        let mut base = 0;
        let mut t = self.root;
        while t != NIL {
            let n = &self.nodes[t as usize];
            let left_lf = self.sub_lf(n.left);
            if k <= left_lf {
                t = n.left;
                continue;
            }
            k -= left_lf;
            base += self.sub_len(n.left);
            if k <= n.piece.lf {
                return base + self.break_end(&n.piece, k - 1);
            }
            k -= n.piece.lf;
            base += n.piece.len;
            t = n.right;
        }
        unreachable!("line {line} has a start: the tree counts its line breaks")
    }

    /// The bytes of line `line` with its line break.
    pub fn line_range_with_eol(&self, line: usize) -> Range<usize> {
        self.line_start(line)..self.line_start(line + 1)
    }

    /// The bytes of line `line`, without its line break.
    pub fn line_range(&self, line: usize) -> Range<usize> {
        let Range { start, end } = self.line_range_with_eol(line);
        let mut end = end;
        if end > start && self.byte_at(end - 1) == Some(b'\n') {
            end -= 1;
        }
        if end > start && self.byte_at(end - 1) == Some(b'\r') {
            end -= 1;
        }
        start..end
    }

    /// Line `line`, without its line break.
    pub fn line(&self, line: usize) -> String {
        self.slice(self.line_range(line))
    }

    /// The offset of `pos`, never past the end. A column past the end of its line is not stopped there,
    /// as in VS Code.
    pub fn offset_at(&self, pos: Position) -> usize {
        (self.line_start(pos.line) + pos.column).min(self.len())
    }

    /// The line and column of `offset`. Between the `\r` and `\n` of a line break is still on the line the
    /// break ends, as in VS Code.
    pub fn position_at(&self, offset: usize) -> Position {
        let offset = offset.min(self.len());
        let line = self.breaks_before(offset);
        Position { line, column: offset - self.line_start(line) }
    }

    /// The text in `range` (clamped to the text).
    pub fn slice(&self, range: Range<usize>) -> String {
        let end = range.end.min(self.len());
        let start = range.start.min(end);
        let mut out = String::with_capacity(end - start);
        self.visit(self.root, 0, start..end, &mut |s| out.push_str(s));
        out
    }

    /// The whole text.
    pub fn text(&self) -> String {
        let mut out = String::with_capacity(self.len());
        for c in self.chunks() {
            out.push_str(c);
        }
        out
    }

    /// The text piece by piece, in order.
    pub fn chunks(&self) -> Chunks<'_> {
        Chunks { tree: self, stack: Vec::new(), next: self.root }
    }

    /// How many pieces the text is in.
    pub fn piece_count(&self) -> usize {
        self.chunks().count()
    }

    /// Checks the tree's bookkeeping; panics with what is wrong. For tests.
    #[doc(hidden)]
    pub fn check(&self) {
        let mut prev_cr = false;
        self.check_node(self.root, u32::MAX);
        for c in self.chunks() {
            let b = c.as_bytes();
            assert!(!b.is_empty(), "empty piece");
            assert!(!(prev_cr && b[0] == b'\n'), "\\r and \\n of one line break in two pieces");
            prev_cr = b[b.len() - 1] == b'\r';
        }
    }

    fn check_node(&self, t: u32, parent_priority: u32) -> (usize, usize) {
        if t == NIL {
            return (0, 0);
        }
        let n = &self.nodes[t as usize];
        assert!(n.priority <= parent_priority, "heap order");
        let p = n.piece;
        let text = &self.buffers[p.buf as usize].text.as_bytes()[p.start..p.end()];
        assert_eq!(p.lf, count_line_breaks(text), "line breaks of piece {p:?}");
        let (ll, lf_l) = self.check_node(n.left, n.priority);
        let (rl, lf_r) = self.check_node(n.right, n.priority);
        assert_eq!(n.len, ll + p.len + rl, "subtree length");
        assert_eq!(n.lf, lf_l + p.lf + lf_r, "subtree line breaks");
        (n.len, n.lf)
    }

    // ---- pieces ----

    fn piece_lf(&self, p: &Piece) -> usize {
        let b = &self.buffers[p.buf as usize];
        let lo = b.line_starts.partition_point(|&x| x <= p.start);
        let hi = b.line_starts.partition_point(|&x| x <= p.end());
        hi - lo + usize::from(p.len > 0 && b.splits_crlf(p.end()))
    }

    /// Offset in `p` just after its `j`-th line break (from 0).
    fn break_end(&self, p: &Piece, j: usize) -> usize {
        let b = &self.buffers[p.buf as usize];
        let lo = b.line_starts.partition_point(|&x| x <= p.start);
        let hi = b.line_starts.partition_point(|&x| x <= p.end());
        if lo + j < hi { b.line_starts[lo + j] - p.start } else { p.len }
    }

    /// Line breaks that end within the first `k` bytes of `p`.
    fn breaks_in_prefix(&self, p: &Piece, k: usize) -> usize {
        let b = &self.buffers[p.buf as usize];
        let lo = b.line_starts.partition_point(|&x| x <= p.start);
        let hi = b.line_starts.partition_point(|&x| x <= p.start + k);
        hi - lo + usize::from(k == p.len && p.len > 0 && b.splits_crlf(p.end()))
    }

    fn breaks_before(&self, offset: usize) -> usize {
        let mut offset = offset;
        let mut count = 0;
        let mut t = self.root;
        while t != NIL {
            let n = &self.nodes[t as usize];
            let left = self.sub_len(n.left);
            if offset <= left {
                t = n.left;
            } else if offset <= left + n.piece.len {
                return count + self.sub_lf(n.left) + self.breaks_in_prefix(&n.piece, offset - left);
            } else {
                count += self.sub_lf(n.left) + n.piece.lf;
                offset -= left + n.piece.len;
                t = n.right;
            }
        }
        count
    }

    /// Splits `p` after `k` bytes.
    fn split_piece(&self, p: Piece, k: usize) -> (Piece, Piece) {
        let a = Piece { len: k, lf: 0, ..p };
        let b = Piece { start: p.start + k, len: p.len - k, lf: 0, ..p };
        (Piece { lf: self.piece_lf(&a), ..a }, Piece { lf: self.piece_lf(&b), ..b })
    }

    /// If a `\r` ends right before `at` and a `\n` starts there, makes them one piece.
    fn join_crlf(&mut self, at: usize) {
        if at == 0 || self.byte_at(at - 1) != Some(b'\r') || self.byte_at(at) != Some(b'\n') {
            return;
        }
        let (left, rest) = self.split(self.root, at - 1);
        let (pair, right) = self.split(rest, 2);
        let mut pieces = Vec::new();
        self.collect_pieces(pair, &mut pieces);
        let piece = match pieces[..] {
            [one] => one,
            [a, b] if a.buf == b.buf && a.end() == b.start => {
                let p = Piece { len: 2, lf: 0, ..a };
                Piece { lf: self.piece_lf(&p), ..p }
            }
            _ => {
                let start = self.buffers[ADD as usize].text.len();
                self.buffers[ADD as usize].append("\r\n");
                let p = Piece { buf: ADD, start, len: 2, lf: 0 };
                Piece { lf: self.piece_lf(&p), ..p }
            }
        };
        self.free_subtree(pair);
        let node = self.new_node(piece);
        let left = self.merge(left, node);
        self.root = self.merge(left, right);
    }

    // ---- the treap ----

    fn sub_len(&self, t: u32) -> usize {
        if t == NIL { 0 } else { self.nodes[t as usize].len }
    }

    fn sub_lf(&self, t: u32) -> usize {
        if t == NIL { 0 } else { self.nodes[t as usize].lf }
    }

    fn update(&mut self, t: u32) {
        let n = &self.nodes[t as usize];
        let (l, r, p) = (n.left, n.right, n.piece);
        let len = self.sub_len(l) + p.len + self.sub_len(r);
        let lf = self.sub_lf(l) + p.lf + self.sub_lf(r);
        let n = &mut self.nodes[t as usize];
        n.len = len;
        n.lf = lf;
    }

    fn next_priority(&mut self) -> u32 {
        // xorshift64*: deterministic, so a document's tree is the same on every run.
        let mut x = self.seed;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.seed = x;
        (x.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 32) as u32
    }

    fn new_node(&mut self, piece: Piece) -> u32 {
        let node = Node { piece, left: NIL, right: NIL, priority: self.next_priority(), len: piece.len, lf: piece.lf };
        match self.free.pop() {
            Some(i) => {
                self.nodes[i as usize] = node;
                i
            }
            None => {
                self.nodes.push(node);
                (self.nodes.len() - 1) as u32
            }
        }
    }

    fn free_subtree(&mut self, t: u32) {
        let mut stack = vec![t];
        while let Some(t) = stack.pop() {
            if t != NIL {
                let n = &self.nodes[t as usize];
                stack.push(n.left);
                stack.push(n.right);
                self.free.push(t);
            }
        }
    }

    fn merge(&mut self, a: u32, b: u32) -> u32 {
        if a == NIL {
            return b;
        }
        if b == NIL {
            return a;
        }
        if self.nodes[a as usize].priority >= self.nodes[b as usize].priority {
            let r = self.nodes[a as usize].right;
            let m = self.merge(r, b);
            self.nodes[a as usize].right = m;
            self.update(a);
            a
        } else {
            let l = self.nodes[b as usize].left;
            let m = self.merge(a, l);
            self.nodes[b as usize].left = m;
            self.update(b);
            b
        }
    }

    /// The first `offset` bytes, and the rest. A piece that straddles `offset` is cut in two.
    fn split(&mut self, t: u32, offset: usize) -> (u32, u32) {
        if t == NIL {
            return (NIL, NIL);
        }
        let n = &self.nodes[t as usize];
        let (l, r, p) = (n.left, n.right, n.piece);
        let left = self.sub_len(l);
        if offset <= left {
            let (a, b) = self.split(l, offset);
            self.nodes[t as usize].left = b;
            self.update(t);
            (a, t)
        } else if offset >= left + p.len {
            let (a, b) = self.split(r, offset - left - p.len);
            self.nodes[t as usize].right = a;
            self.update(t);
            (t, b)
        } else {
            let (p1, p2) = self.split_piece(p, offset - left);
            self.nodes[t as usize].piece = p1;
            self.nodes[t as usize].right = NIL;
            self.update(t);
            // The second half takes this node's priority: as high as anything in `r`, no higher than the parent,
            // so whatever the caller hangs it under keeps heap order.
            let second = self.new_node(p2);
            self.nodes[second as usize].priority = self.nodes[t as usize].priority;
            (t, self.merge(second, r))
        }
    }

    fn rightmost(&self, t: u32) -> Option<u32> {
        let mut t = t;
        if t == NIL {
            return None;
        }
        while self.nodes[t as usize].right != NIL {
            t = self.nodes[t as usize].right;
        }
        Some(t)
    }

    fn grow_rightmost(&mut self, t: u32, extra: usize) {
        let r = self.nodes[t as usize].right;
        if r != NIL {
            self.grow_rightmost(r, extra);
        } else {
            let mut p = self.nodes[t as usize].piece;
            p.len += extra;
            p.lf = self.piece_lf(&p);
            self.nodes[t as usize].piece = p;
        }
        self.update(t);
    }

    fn collect_pieces(&self, t: u32, out: &mut Vec<Piece>) {
        if t != NIL {
            let n = &self.nodes[t as usize];
            self.collect_pieces(n.left, out);
            out.push(n.piece);
            self.collect_pieces(n.right, out);
        }
    }

    /// Calls `f` with the parts of the pieces under `t` (which starts at `base`) that fall in `range`.
    fn visit(&self, t: u32, base: usize, range: Range<usize>, f: &mut impl FnMut(&str)) {
        if t == NIL || range.start >= range.end {
            return;
        }
        let n = &self.nodes[t as usize];
        let left = self.sub_len(n.left);
        let start = base + left;
        let end = start + n.piece.len;
        if range.start < start {
            self.visit(n.left, base, range.clone(), f);
        }
        let (a, b) = (range.start.max(start), range.end.min(end));
        if a < b {
            let p = n.piece;
            f(&self.buffers[p.buf as usize].text[p.start + a - start..p.start + b - start]);
        }
        if range.end > end {
            self.visit(n.right, end, range, f);
        }
    }
}

/// The text of a [`PieceTree`], piece by piece.
pub struct Chunks<'a> {
    tree: &'a PieceTree,
    stack: Vec<u32>,
    next: u32,
}

impl<'a> Iterator for Chunks<'a> {
    type Item = &'a str;

    fn next(&mut self) -> Option<&'a str> {
        while self.next != NIL {
            self.stack.push(self.next);
            self.next = self.tree.nodes[self.next as usize].left;
        }
        let t = self.stack.pop()?;
        let n = &self.tree.nodes[t as usize];
        self.next = n.right;
        let p = n.piece;
        Some(&self.tree.buffers[p.buf as usize].text[p.start..p.end()])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_and_lines() {
        let mut t = PieceTree::from("This is a document with some text.");
        t.insert(34, "This is some more text to insert at offset 34.");
        assert_eq!(t.text(), "This is a document with some text.This is some more text to insert at offset 34.");
        t.delete(42, 5);
        assert_eq!(t.text(), "This is a document with some text.This is more text to insert at offset 34.");
        t.check();

        let t = PieceTree::from("ab\r\ncd\ref\n\ngh");
        assert_eq!(t.line_count(), 5);
        assert_eq!((0..5).map(|i| t.line(i)).collect::<Vec<_>>(), ["ab", "cd", "ef", "", "gh"]);
        assert_eq!(t.line_start(1), 4);
        assert_eq!(t.position_at(3), Position::new(0, 3), "between \\r and \\n: still line 0");
        assert_eq!(t.offset_at(Position::new(0, 3)), 3);
        assert_eq!(t.position_at(t.len()), Position::new(4, 2));
    }

    #[test]
    fn a_line_break_split_by_edits_is_joined() {
        let mut t = PieceTree::new();
        t.insert(0, "a\r");
        t.insert(2, "\nb");
        assert_eq!(t.line_count(), 2);
        t.check();
        let mut t = PieceTree::from("a\rXb");
        t.insert(3, "\n");
        t.delete(2, 1);
        assert_eq!(t.text(), "a\r\nb");
        assert_eq!(t.line_count(), 2);
        t.check();
        let t = PieceTree::from_chunks(vec!["a\r".into(), "\nb".into()]);
        assert_eq!(t.line_count(), 2);
        t.check();
    }

    #[test]
    fn typing_grows_one_piece() {
        let mut t = PieceTree::from("fn main() {}");
        for (i, c) in "let x = 1;".chars().enumerate() {
            t.insert(11 + i, &c.to_string());
        }
        assert_eq!(t.text(), "fn main() {let x = 1;}");
        assert_eq!(t.piece_count(), 3);
        t.check();
    }

    #[test]
    fn utf8() {
        let mut t = PieceTree::from("đặt 😀\nx");
        t.insert(t.len(), "é");
        assert_eq!(t.line(0), "đặt 😀");
        assert_eq!(t.line(1), "xé");
        assert_eq!(t.position_at(t.len()), Position::new(1, 3));
        t.delete(0, "đặt ".len());
        assert_eq!(t.text(), "😀\nxé");
    }

    #[test]
    #[should_panic(expected = "inside a character")]
    fn refuses_to_split_a_character() {
        PieceTree::from("é").insert(1, "x");
    }

    #[test]
    fn equal_whatever_the_pieces() {
        let a = PieceTree::from_chunks(vec!["ab".into(), "cd".into(), "e".into()]);
        let b = PieceTree::from_chunks(vec!["ab".into(), "c".into(), "de".into()]);
        assert_eq!(a, b);
        assert_ne!(a, PieceTree::from("abcdx"));
        assert_eq!(PieceTree::new(), PieceTree::from(""));
        assert_ne!(PieceTree::from("a"), PieceTree::new());
    }
}
