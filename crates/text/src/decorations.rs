//! Decorations: ranges of the text that follow it as it is edited, as VS Code's (`model/intervalTree.ts` and
//! the decorations of `model/textModel.ts`). Breakpoints, problems, search matches and highlights are
//! decorations: each edit moves every one of them, and the editor asks which ones touch the lines it draws.
//!
//! They are kept in an interval tree: a treap ordered by start, where each node also knows the largest end in
//! its subtree, so the decorations touching a range are found without looking at the others. An edit shifts
//! everything after it at once: the nodes after the edit are split off and get a pending shift, applied to a
//! node's children only when something goes down to them. Only the decorations the edit touches are taken out,
//! moved as their stickiness says, and put back.

use std::collections::HashMap;
use std::ops::Range;

use crate::cursor::{Stickiness, Tracked};
use crate::edit::ContentChange;

/// A decoration's name, unique in the model that made it. Ids are not reused, except that
/// [`Decorations::delta`] gives the old ids to the new decorations that replace them, as VS Code does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DecorationId(u64);

impl DecorationId {
    /// The id as a number, to store it elsewhere; [`from_raw`](Self::from_raw) gives it back.
    pub fn get(self) -> u64 {
        self.0
    }

    pub const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }
}

/// How a decoration follows edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecorationOptions {
    /// What it does when text is typed at one of its ends. VS Code's default: it grows.
    pub stickiness: Stickiness,
    /// An edit that replaces all of it leaves it empty at the edit's start, rather than covering the new text
    /// (`collapseOnReplaceEdit`).
    pub collapse_on_replace_edit: bool,
}

impl Default for DecorationOptions {
    fn default() -> Self {
        Self { stickiness: Stickiness::AlwaysGrowsWhenTypingAtEdges, collapse_on_replace_edit: false }
    }
}

impl DecorationOptions {
    pub fn new(stickiness: Stickiness) -> Self {
        Self { stickiness, collapse_on_replace_edit: false }
    }

    pub fn collapsing(mut self, on: bool) -> Self {
        self.collapse_on_replace_edit = on;
        self
    }
}

/// A decoration as it is now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decoration {
    pub id: DecorationId,
    /// Who made it: queries can ask for one owner's decorations. Owner 0 is nobody's, and shows up for every
    /// owner.
    pub owner: u32,
    pub range: Range<usize>,
    pub options: DecorationOptions,
}

const NIL: u32 = u32::MAX;

#[derive(Clone, Debug)]
struct Node {
    id: u64,
    owner: u32,
    options: DecorationOptions,
    /// Start, end and the largest end in the subtree, without the pending shifts of the node's ancestors.
    start: usize,
    end: usize,
    max_end: usize,
    /// A shift not yet applied to the children.
    lazy: isize,
    priority: u32,
    left: u32,
    right: u32,
    parent: u32,
}

impl Node {
    fn key(&self) -> (usize, usize, u64) {
        (self.start, self.end, self.id)
    }
}

fn shifted(value: usize, by: isize) -> usize {
    value.checked_add_signed(by).expect("decoration offsets stay in the text")
}

/// The decorations of one text.
#[derive(Clone, Debug)]
pub struct Decorations {
    nodes: Vec<Node>,
    free: Vec<u32>,
    root: u32,
    by_id: HashMap<u64, u32>,
    last_id: u64,
    seed: u32,
}

impl Default for Decorations {
    fn default() -> Self {
        Self::new()
    }
}

impl Decorations {
    pub fn new() -> Self {
        Self { nodes: Vec::new(), free: Vec::new(), root: NIL, by_id: HashMap::new(), last_id: 0, seed: 0x9e37_79b9 }
    }

    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }

    /// Adds a decoration. `range` must be valid in the text; the model checks it.
    pub fn add(&mut self, owner: u32, range: Range<usize>, options: DecorationOptions) -> DecorationId {
        self.last_id += 1;
        let id = self.last_id;
        let n = self.alloc(id, owner, options);
        self.by_id.insert(id, n);
        self.place(n, range);
        DecorationId(id)
    }

    /// Removes a decoration. Returns whether there was one.
    pub fn remove(&mut self, id: DecorationId) -> bool {
        let Some(n) = self.by_id.remove(&id.0) else { return false };
        self.detach(n);
        self.free.push(n);
        true
    }

    /// Replaces the decorations `old` with `new`, all of `owner` (`deltaDecorations`). As in VS Code, the new
    /// decorations take over the old ones in order, keeping their ids; ids of decorations that no longer exist
    /// are skipped. Returns the ids of `new`, in order.
    pub fn delta(
        &mut self,
        owner: u32,
        old: &[DecorationId],
        new: Vec<(Range<usize>, DecorationOptions)>,
    ) -> Vec<DecorationId> {
        let mut old = old.iter();
        let mut new = new.into_iter();
        let mut result = Vec::with_capacity(new.len());
        loop {
            let reused = old.by_ref().find_map(|id| self.by_id.get(&id.0).copied());
            match (reused, new.next()) {
                (None, None) => break,
                (Some(n), Some((range, options))) => {
                    self.detach(n);
                    let node = &mut self.nodes[n as usize];
                    node.owner = owner;
                    node.options = options;
                    result.push(DecorationId(node.id));
                    self.place(n, range);
                }
                (None, Some((range, options))) => result.push(self.add(owner, range, options)),
                (Some(n), None) => {
                    let id = self.nodes[n as usize].id;
                    self.remove(DecorationId(id));
                }
            }
        }
        result
    }

    /// Moves a decoration to `range` (`changeDecorations` → `changeDecoration`).
    pub fn set_range(&mut self, id: DecorationId, range: Range<usize>) -> bool {
        let Some(&n) = self.by_id.get(&id.0) else { return false };
        self.detach(n);
        self.place(n, range);
        true
    }

    /// Removes every decoration of `owner` (`removeAllDecorationsWithOwnerId`).
    pub fn remove_owner(&mut self, owner: u32) {
        let ids: Vec<DecorationId> = self.all(owner).into_iter().filter(|d| d.owner == owner).map(|d| d.id).collect();
        for id in ids {
            self.remove(id);
        }
    }

    pub fn get(&self, id: DecorationId) -> Option<Decoration> {
        let &n = self.by_id.get(&id.0)?;
        Some(self.decoration(n, self.ancestors_shift(n)))
    }

    pub fn range(&self, id: DecorationId) -> Option<Range<usize>> {
        self.get(id).map(|d| d.range)
    }

    /// The decorations that touch `range`: they start at or before its end and end at or after its start, so an
    /// empty decoration right at either end counts. With `owner` other than 0, only that owner's and
    /// nobody's. Sorted by start, then end, then id.
    pub fn in_range(&self, range: Range<usize>, owner: u32) -> Vec<Decoration> {
        let mut out = Vec::new();
        self.search(self.root, 0, range.start, range.end, &mut |n, acc| {
            if Self::owned(&self.nodes[n as usize], owner) {
                out.push(self.decoration(n, acc));
            }
        });
        out
    }

    /// Every decoration (of `owner`, as in [`in_range`](Self::in_range)), sorted as there.
    pub fn all(&self, owner: u32) -> Vec<Decoration> {
        self.in_range(0..usize::MAX, owner)
    }

    /// Follows one step of an edit (`IntervalTree.acceptReplace`): the decorations the edit touches move as
    /// their stickiness says, those after it shift by what it added.
    pub fn accept_change(&mut self, change: &ContentChange) {
        let (offset, end) = (change.range.start, change.range.end);
        let mut hits = Vec::new();
        self.search(self.root, 0, offset, end, &mut |n, _| hits.push(n));
        let mut moved = Vec::with_capacity(hits.len());
        for &n in &hits {
            let (start, stop) = self.detach(n);
            let node = &self.nodes[n as usize];
            let mut t = Tracked::new(start, stop, node.options.stickiness);
            if node.options.collapse_on_replace_edit && offset <= start && stop <= end {
                t.start = offset;
                t.end = offset;
            } else {
                t.accept(change);
            }
            moved.push((n, t.start..t.end));
        }
        let delta = change.text.len() as isize - change.old_text.len() as isize;
        if delta != 0 && self.root != NIL {
            let (left, right) = self.split(self.root, &|node: &Node| node.start <= end);
            self.apply(right, delta);
            self.root = self.merge(left, right);
            self.nodes[self.root as usize].parent = NIL;
        }
        for (n, range) in moved {
            self.place(n, range);
        }
    }

    pub fn accept_changes(&mut self, changes: &[ContentChange]) {
        for change in changes {
            self.accept_change(change);
        }
    }

    /// Moves every decoration through `f`, an offset in the old text to one in the new (what VS Code does when
    /// the line ending changes: decorations keep their lines and columns).
    pub fn remap(&mut self, f: impl Fn(usize) -> usize) {
        let all = self.all(0);
        for d in &all {
            self.detach(self.by_id[&d.id.0]);
        }
        for d in all {
            let (start, end) = (f(d.range.start), f(d.range.end));
            self.place(self.by_id[&d.id.0], start..end.max(start));
        }
    }

    /// Checks the tree's invariants: order, heap of priorities, largest ends, parents, and that every id is in
    /// it once.
    pub fn check(&self) {
        let mut count = 0;
        let mut last: Option<(usize, usize, u64)> = None;
        if self.root != NIL {
            assert_eq!(self.nodes[self.root as usize].parent, NIL, "the root has no parent");
            self.check_node(self.root, 0, &mut last, &mut count);
        }
        assert_eq!(count, self.by_id.len(), "every decoration is in the tree once");
        for (&id, &n) in &self.by_id {
            assert_eq!(self.nodes[n as usize].id, id);
        }
    }

    fn check_node(&self, n: u32, acc: isize, last: &mut Option<(usize, usize, u64)>, count: &mut usize) -> usize {
        let node = &self.nodes[n as usize];
        let child_acc = acc + node.lazy;
        let mut max_end = shifted(node.end, acc);
        for child in [node.left, node.right] {
            if child != NIL {
                let c = &self.nodes[child as usize];
                assert_eq!(c.parent, n, "parent link");
                assert!(c.priority <= node.priority, "heap order");
            }
        }
        if node.left != NIL {
            max_end = max_end.max(self.check_node(node.left, child_acc, last, count));
        }
        let key = (shifted(node.start, acc), shifted(node.end, acc), node.id);
        assert!(key.0 <= key.1, "a decoration starts before it ends");
        if let Some(prev) = *last {
            assert!(prev < key, "in order: {prev:?} before {key:?}");
        }
        *last = Some(key);
        *count += 1;
        if node.right != NIL {
            max_end = max_end.max(self.check_node(node.right, child_acc, last, count));
        }
        assert_eq!(shifted(node.max_end, acc), max_end, "largest end of the subtree");
        max_end
    }

    fn owned(node: &Node, owner: u32) -> bool {
        owner == 0 || node.owner == 0 || node.owner == owner
    }

    fn decoration(&self, n: u32, acc: isize) -> Decoration {
        let node = &self.nodes[n as usize];
        Decoration {
            id: DecorationId(node.id),
            owner: node.owner,
            range: shifted(node.start, acc)..shifted(node.end, acc),
            options: node.options,
        }
    }

    /// The pending shifts of a node's ancestors.
    fn ancestors_shift(&self, mut n: u32) -> isize {
        let mut acc = 0;
        loop {
            n = self.nodes[n as usize].parent;
            if n == NIL {
                return acc;
            }
            acc += self.nodes[n as usize].lazy;
        }
    }

    /// Calls `f` with each node touching `[from, to]` in order, and the shift its values lack.
    fn search(&self, n: u32, acc: isize, from: usize, to: usize, f: &mut dyn FnMut(u32, isize)) {
        if n == NIL {
            return;
        }
        let node = &self.nodes[n as usize];
        if shifted(node.max_end, acc) < from {
            return;
        }
        let child_acc = acc + node.lazy;
        self.search(node.left, child_acc, from, to, f);
        if shifted(node.start, acc) > to {
            return;
        }
        if shifted(node.end, acc) >= from {
            f(n, acc);
        }
        self.search(node.right, child_acc, from, to, f);
    }

    fn next_priority(&mut self) -> u32 {
        // xorshift32: the tree's shape only needs to look random.
        let mut x = self.seed;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.seed = x;
        x
    }

    fn alloc(&mut self, id: u64, owner: u32, options: DecorationOptions) -> u32 {
        let priority = self.next_priority();
        let node = Node {
            id,
            owner,
            options,
            start: 0,
            end: 0,
            max_end: 0,
            lazy: 0,
            priority,
            left: NIL,
            right: NIL,
            parent: NIL,
        };
        if let Some(n) = self.free.pop() {
            self.nodes[n as usize] = node;
            n
        } else {
            self.nodes.push(node);
            u32::try_from(self.nodes.len() - 1).expect("fewer than 2^32 decorations")
        }
    }

    /// Puts a detached node into the tree at `range`.
    fn place(&mut self, n: u32, range: Range<usize>) {
        {
            let node = &mut self.nodes[n as usize];
            node.start = range.start;
            node.end = range.end;
            node.max_end = range.end;
            node.lazy = 0;
            node.left = NIL;
            node.right = NIL;
            node.parent = NIL;
        }
        let key = self.nodes[n as usize].key();
        let (left, right) = self.split(self.root, &|node: &Node| node.key() < key);
        let left = self.merge(left, n);
        self.root = self.merge(left, right);
        self.nodes[self.root as usize].parent = NIL;
    }

    /// Takes a node out of the tree; returns its range.
    fn detach(&mut self, n: u32) -> (usize, usize) {
        let mut path = Vec::new();
        let mut p = self.nodes[n as usize].parent;
        while p != NIL {
            path.push(p);
            p = self.nodes[p as usize].parent;
        }
        for &a in path.iter().rev() {
            self.push(a);
        }
        self.push(n);
        let node = &self.nodes[n as usize];
        let (start, end, parent, left, right) = (node.start, node.end, node.parent, node.left, node.right);
        let joined = self.merge(left, right);
        if joined != NIL {
            self.nodes[joined as usize].parent = parent;
        }
        if parent == NIL {
            self.root = joined;
        } else {
            let p = &mut self.nodes[parent as usize];
            if p.left == n {
                p.left = joined;
            } else {
                p.right = joined;
            }
            for &a in &path {
                self.pull(a);
            }
        }
        let node = &mut self.nodes[n as usize];
        node.left = NIL;
        node.right = NIL;
        node.parent = NIL;
        (start, end)
    }

    /// Shifts a whole subtree.
    fn apply(&mut self, n: u32, by: isize) {
        if n == NIL {
            return;
        }
        let node = &mut self.nodes[n as usize];
        node.start = shifted(node.start, by);
        node.end = shifted(node.end, by);
        node.max_end = shifted(node.max_end, by);
        node.lazy += by;
    }

    /// Hands a node's pending shift to its children.
    fn push(&mut self, n: u32) {
        let node = &mut self.nodes[n as usize];
        let by = std::mem::take(&mut node.lazy);
        if by != 0 {
            let (left, right) = (node.left, node.right);
            self.apply(left, by);
            self.apply(right, by);
        }
    }

    /// Recomputes a node's largest end and its children's parent links; its shift must have been pushed.
    fn pull(&mut self, n: u32) {
        let (left, right, end) = {
            let node = &self.nodes[n as usize];
            (node.left, node.right, node.end)
        };
        let mut max_end = end;
        for child in [left, right] {
            if child != NIL {
                let c = &mut self.nodes[child as usize];
                c.parent = n;
                max_end = max_end.max(c.max_end);
            }
        }
        self.nodes[n as usize].max_end = max_end;
    }

    /// Splits a subtree into the nodes for which `goes_left` holds, which come first, and the rest.
    fn split(&mut self, n: u32, goes_left: &dyn Fn(&Node) -> bool) -> (u32, u32) {
        if n == NIL {
            return (NIL, NIL);
        }
        self.push(n);
        if goes_left(&self.nodes[n as usize]) {
            let (l, r) = self.split(self.nodes[n as usize].right, goes_left);
            self.nodes[n as usize].right = l;
            self.pull(n);
            if r != NIL {
                self.nodes[r as usize].parent = NIL;
            }
            (n, r)
        } else {
            let (l, r) = self.split(self.nodes[n as usize].left, goes_left);
            self.nodes[n as usize].left = r;
            self.pull(n);
            if l != NIL {
                self.nodes[l as usize].parent = NIL;
            }
            (l, n)
        }
    }

    /// Joins two subtrees, every node of `a` before every node of `b`.
    fn merge(&mut self, a: u32, b: u32) -> u32 {
        if a == NIL {
            return b;
        }
        if b == NIL {
            return a;
        }
        if self.nodes[a as usize].priority > self.nodes[b as usize].priority {
            self.push(a);
            let right = self.merge(self.nodes[a as usize].right, b);
            self.nodes[a as usize].right = right;
            self.pull(a);
            a
        } else {
            self.push(b);
            let left = self.merge(a, self.nodes[b as usize].left);
            self.nodes[b as usize].left = left;
            self.pull(b);
            b
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(range: Range<usize>, old: &str, text: &str) -> ContentChange {
        ContentChange { range, text: text.into(), old_text: old.into(), force_move_markers: false }
    }

    #[test]
    fn follows_edits() {
        let mut d = Decorations::new();
        let never = DecorationOptions::new(Stickiness::NeverGrowsWhenTypingAtEdges);
        let a = d.add(0, 2..4, never);
        let b = d.add(0, 10..12, DecorationOptions::default());
        // Typing at the start of a range that never grows pushes it; one that always grows takes the text.
        d.accept_change(&change(2..2, "", "xx"));
        d.accept_change(&change(12..12, "", "y"));
        d.check();
        assert_eq!(d.range(a), Some(4..6));
        assert_eq!(d.range(b), Some(12..15));
        // Deleting across a range leaves it empty where the deletion was.
        d.accept_change(&change(3..13, "0123456789", ""));
        d.check();
        assert_eq!(d.range(a), Some(3..3));
        assert_eq!(d.range(b), Some(3..5));
        assert_eq!(d.in_range(3..3, 0).len(), 2);
        assert!(d.in_range(6..9, 0).is_empty());
        assert_eq!(d.in_range(5..9, 0).len(), 1);
    }

    #[test]
    fn collapse_on_replace() {
        let mut d = Decorations::new();
        let a = d.add(0, 2..4, DecorationOptions::default().collapsing(true));
        let b = d.add(0, 2..4, DecorationOptions::default());
        d.accept_change(&change(1..5, "abcd", "xyzzy"));
        assert_eq!(d.range(a), Some(1..1));
        // A replacement keeps the offsets inside the text it replaces.
        assert_eq!(d.range(b), Some(2..4));
    }

    #[test]
    fn delta_reuses_ids_and_owners_filter() {
        let mut d = Decorations::new();
        let first = d.delta(1, &[], vec![(0..1, DecorationOptions::default()), (5..6, DecorationOptions::default())]);
        let other = d.add(2, 3..3, DecorationOptions::default());
        let nobody = d.add(0, 4..4, DecorationOptions::default());
        let second = d.delta(1, &[DecorationId(99), first[1]], vec![(7..8, DecorationOptions::default())]);
        assert_eq!(second, vec![first[1]]);
        assert_eq!(d.range(first[1]), Some(7..8));
        assert_eq!(d.all(1).iter().map(|x| x.id).collect::<Vec<_>>(), vec![first[0], nobody, first[1]]);
        assert_eq!(d.all(2).iter().map(|x| x.id).collect::<Vec<_>>(), vec![other, nobody]);
        let third = d.delta(1, &[first[0], first[1]], vec![]);
        assert!(third.is_empty());
        assert_eq!(d.len(), 2);
        d.remove_owner(2);
        assert_eq!(d.all(0).iter().map(|x| x.id).collect::<Vec<_>>(), vec![nobody]);
        d.check();
    }
}
