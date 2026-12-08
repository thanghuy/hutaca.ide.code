//! Breakpoints and problems that follow the code as it is edited, moved as VS Code moves its decorations
//! (`hutaca_text::Decorations`).
//!
//! The editor reports an edit as the text before and after it. [`text_changes`] turns that into the changes
//! that make it (a line diff, each changed block trimmed to what changed in it), and the points ride through
//! them in an interval tree. A breakpoint is an empty decoration at the start of its line that never grows,
//! as VS Code's: Enter at the start of the line takes it down with the code, Enter at its end leaves it. A
//! problem is one at its position.
//!
//! A change all over the file (format, a file rewritten on disk, replace all) would pile them up that way.
//! [`LineMap`] maps them through VS Code's diff instead (`hutaca_text::diff`): each line goes where its code
//! went, re-indented, split or joined.

use std::collections::BTreeSet;
use std::path::Path;

use hutaca_text::diff::{DiffOptions, LinesDiff, diff_lines, split_lines};
use hutaca_text::{ContentChange, DecorationOptions, Decorations, Position, Stickiness};

use crate::problems::Problem;
use crate::text::LineIndex;

/// Byte length of the longest common prefix of `a` and `b`, on a char boundary.
fn common_prefix(a: &str, b: &str) -> usize {
    let mut n = a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count();
    while !a.is_char_boundary(n) {
        n -= 1;
    }
    n
}

/// Byte length of the longest common suffix of `a` and `b`, on a char boundary.
fn common_suffix(a: &str, b: &str) -> usize {
    let mut n = a.bytes().rev().zip(b.bytes().rev()).take_while(|(x, y)| x == y).count();
    while !a.is_char_boundary(a.len() - n) || !b.is_char_boundary(b.len() - n) {
        n -= 1;
    }
    n
}

/// `old` → `new` as one change at `base`, without what they start and end with in common.
fn trimmed(old: &str, new: &str, base: usize) -> Option<ContentChange> {
    let p = common_prefix(old, new);
    let s = common_suffix(&old[p..], &new[p..]);
    if p == old.len() && p == new.len() {
        return None;
    }
    Some(ContentChange {
        range: base + p..base + old.len() - s,
        text: new[p..new.len() - s].to_string(),
        old_text: old[p..old.len() - s].to_string(),
        force_move_markers: false,
    })
}

/// The changes that take `old` to `new`, in order, ranges in `old`, not touching. One edit gives one change;
/// edits on several lines at once (multi-cursor, replace all) give one per block of changed lines, so the
/// lines between them do not move.
pub fn text_changes(old: &str, new: &str) -> Vec<ContentChange> {
    let Some(whole) = trimmed(old, new, 0) else { return Vec::new() };
    if !whole.old_text.contains('\n') || !whole.text.contains('\n') {
        return vec![whole];
    }
    let a: Vec<&str> = whole.old_text.split_inclusive('\n').collect();
    let b: Vec<&str> = whole.text.split_inclusive('\n').collect();
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(100);
    let ops = similar::capture_diff_slices_deadline(similar::Algorithm::Myers, &a, &b, Some(deadline));
    let offsets = |lines: &[&str]| {
        let mut v = Vec::with_capacity(lines.len() + 1);
        v.push(0);
        for l in lines {
            v.push(v.last().unwrap() + l.len());
        }
        v
    };
    let (oa, ob) = (offsets(&a), offsets(&b));
    let mut changes = Vec::new();
    // Consecutive inserts, deletes and replaces make one block.
    let mut block: Option<(std::ops::Range<usize>, std::ops::Range<usize>)> = None;
    let mut flush = |block: &mut Option<(std::ops::Range<usize>, std::ops::Range<usize>)>| {
        if let Some((x, y)) = block.take() {
            let (old_part, new_part) = (&whole.old_text[oa[x.start]..oa[x.end]], &whole.text[ob[y.start]..ob[y.end]]);
            changes.extend(trimmed(old_part, new_part, whole.range.start + oa[x.start]));
        }
    };
    for op in ops {
        let (tag, x, y) = op.as_tag_tuple();
        if tag == similar::DiffTag::Equal {
            flush(&mut block);
            continue;
        }
        block = Some(match block {
            Some((bx, by)) => (bx.start..x.end, by.start..y.end),
            None => (x, y),
        });
    }
    flush(&mut block);
    changes
}

/// Where `points` (line, column in chars, from 0) of `old` are in `new`, each moved as an empty decoration
/// with `stickiness`.
pub fn follow_points(old: &str, new: &str, points: &[(usize, usize)], stickiness: Stickiness) -> Vec<(usize, usize)> {
    if old == new || points.is_empty() {
        return points.to_vec();
    }
    let index = LineIndex::new(old);
    let mut decorations = Decorations::new();
    let ids: Vec<_> = points
        .iter()
        .map(|&(line, column)| {
            let at = index.offset(old, line, column);
            decorations.add(0, at..at, DecorationOptions::new(stickiness))
        })
        .collect();
    // From the last to the first, so each range is still where it was.
    for change in text_changes(old, new).iter().rev() {
        decorations.accept_change(change);
    }
    let index = LineIndex::new(new);
    ids.into_iter().map(|id| index.position(new, decorations.range(id).expect("still there").start)).collect()
}

/// Where breakpoint `lines` of `old` are in `new`. Two that end up on one line become one.
pub fn follow_lines(old: &str, new: &str, lines: &BTreeSet<usize>) -> BTreeSet<usize> {
    let points: Vec<(usize, usize)> = lines.iter().map(|&l| (l, 0)).collect();
    follow_points(old, new, &points, Stickiness::NeverGrowsWhenTypingAtEdges).into_iter().map(|(l, _)| l).collect()
}

/// Moves the problems of `path` with the code, after an edit of that file: they stay on what they point at
/// until the build or the language server reports again.
pub fn follow_problems(problems: &mut [Problem], path: &Path, old: &str, new: &str) {
    let mine: Vec<usize> = (0..problems.len()).filter(|&i| problems[i].path == path).collect();
    if mine.is_empty() {
        return;
    }
    let points: Vec<(usize, usize)> = mine.iter().map(|&i| (problems[i].line, problems[i].column)).collect();
    let moved = follow_points(old, new, &points, Stickiness::NeverGrowsWhenTypingAtEdges);
    for (&i, (line, column)) in mine.iter().zip(moved) {
        problems[i].line = line;
        problems[i].column = column;
    }
}

/// Where lines of a text are after a change all over it, through VS Code's diff (lines that differ only in
/// leading and trailing white space are the same line).
pub struct LineMap {
    diff: Option<LinesDiff>,
    /// Each old line's indentation, in bytes: a line is where its first character goes.
    indents: Vec<usize>,
    new_lines: usize,
}

impl LineMap {
    pub fn new(old: &str, new: &str) -> Self {
        let (a, b) = (split_lines(old), split_lines(new));
        let indents = a.iter().map(|l| l.len() - l.trim_start().len()).collect();
        let options = DiffOptions {
            ignore_trim_whitespace: true,
            max_computation_time: Some(std::time::Duration::from_millis(500)),
            ..DiffOptions::default()
        };
        let diff = (old != new).then(|| diff_lines(&a, &b, &options));
        Self { diff, indents, new_lines: b.len() }
    }

    /// Where `pos` of the old text is in the new: moved with the last character change before it. A position
    /// inside text that was replaced goes to the start of its replacement.
    pub fn position(&self, pos: Position) -> Position {
        let Some(diff) = &self.diff else { return pos };
        let mut at = pos;
        for c in diff.changes.iter().flat_map(|c| &c.inner) {
            let (o, m) = (c.original, c.modified);
            if o.start > pos {
                break;
            }
            at = if pos < o.end {
                m.start
            } else if pos.line == o.end.line {
                Position::new(m.end.line, m.end.column + (pos.column - o.end.column))
            } else {
                Position::new(m.end.line + (pos.line - o.end.line), pos.column)
            };
        }
        Position::new(at.line.min(self.new_lines.saturating_sub(1)), at.column)
    }

    /// Where line `line` (from 0) of the old text is in the new.
    pub fn line(&self, line: usize) -> usize {
        let indent = self.indents.get(line).copied().unwrap_or(0);
        self.position(Position::new(line, indent)).line
    }

    pub fn lines(&self, lines: &BTreeSet<usize>) -> BTreeSet<usize> {
        lines.iter().map(|&l| self.line(l)).collect()
    }
}

/// Where breakpoint `lines` of `old` are in `new` after a change all over the file ([`LineMap`]).
pub fn map_lines(old: &str, new: &str, lines: &BTreeSet<usize>) -> BTreeSet<usize> {
    if old == new || lines.is_empty() {
        return lines.clone();
    }
    LineMap::new(old, new).lines(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(v: &[usize]) -> BTreeSet<usize> {
        v.iter().copied().collect()
    }

    #[test]
    fn breakpoints_follow_edits() {
        let old = "a\nb\nc\nd\n";
        // Two lines inserted above line 2 (c): c and d move down, so does b, whose start the text went in at.
        assert_eq!(follow_lines(old, "a\nx\ny\nb\nc\nd\n", &set(&[0, 1, 2, 3])), set(&[0, 3, 4, 5]));
        // Line b removed: c moves up, a breakpoint on b goes to the line that took its place.
        assert_eq!(follow_lines(old, "a\nc\nd\n", &set(&[1, 2])), set(&[1]));
        // Typing inside a line keeps it.
        assert_eq!(follow_lines(old, "a\nbb\nc\nd\n", &set(&[1, 3])), set(&[1, 3]));
        // Enter at the end of a line leaves its breakpoint; at its start, takes it down.
        assert_eq!(follow_lines(old, "a\nb\n\nc\nd\n", &set(&[1])), set(&[1]));
        assert_eq!(follow_lines(old, "a\n\nb\nc\nd\n", &set(&[1])), set(&[2]));
        // Joining a line to the one above takes its breakpoint along.
        assert_eq!(follow_lines(old, "a\nbc\nd\n", &set(&[2])), set(&[1]));
        // Same text: unchanged.
        assert_eq!(follow_lines(old, old, &set(&[2])), set(&[2]));
        // Everything deleted: line 0.
        assert_eq!(follow_lines(old, "", &set(&[3])), set(&[0]));
    }

    #[test]
    fn edits_far_apart_leave_the_lines_between() {
        // Two cursors typing at the start of lines 1 and 5: line 3 between them does not move.
        let old = "0\n1\n2\n3\n4\n5\n";
        let new = "0\n// 1\n2\n3\n4\n// 5\n";
        let changes = text_changes(old, new);
        assert_eq!(changes.len(), 2, "{changes:?}");
        assert_eq!(changes[0].range, 2..2);
        assert_eq!(changes[0].text, "// ");
        assert_eq!(follow_lines(old, new, &set(&[1, 3, 5])), set(&[1, 3, 5]));
        assert_eq!(
            follow_points(old, new, &[(3, 1), (5, 1)], Stickiness::NeverGrowsWhenTypingAtEdges),
            vec![(3, 1), (5, 4)]
        );
    }

    #[test]
    fn lines_follow_a_reformat() {
        let old = "class A {\nvoid B(){\nx=1;\n  y();\n}\n}\n";
        // Re-indented, a line split in two, spaces added: each line is still found.
        let new = "class A\n{\n    void B()\n    {\n        x = 1;\n        y();\n    }\n}\n";
        assert_eq!(map_lines(old, new, &set(&[1, 2, 3, 5])), set(&[2, 4, 5, 7]));
        // A deleted line maps to the line that took its place; past the end, to the last line.
        assert_eq!(map_lines("a\nb\nc", "a\nc", &set(&[1, 2])), set(&[1]));
        assert_eq!(LineMap::new("a\nb\nc", "a").line(2), 0);
        // Lines moved down by an insertion far above, and joined into one.
        let old = "x\nfn f() {\n    a();\n    b();\n}\n";
        let new = "use y;\n\nx\nfn f() { a(); b(); }\n";
        assert_eq!(map_lines(old, new, &set(&[0, 1, 2, 3])), set(&[2, 3]));
    }

    #[test]
    fn reindenting_keeps_every_line() {
        // A formatter that only changes indentation: every line stays itself, whatever the code.
        let mut seed = 7u64;
        let mut next = |n: u64| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) % n
        };
        for _ in 0..50 {
            let words = ["if (x) {", "}", "a();", "", "return b;", "else {", "// c", "x = y + 1;"];
            let lines: Vec<&str> = (0..1 + next(40)).map(|_| words[next(words.len() as u64) as usize]).collect();
            let old = lines.join("\n");
            let new: Vec<String> = lines.iter().map(|l| format!("{}{l}", " ".repeat(next(9) as usize))).collect();
            let all: BTreeSet<usize> = (0..lines.len()).collect();
            assert_eq!(map_lines(&old, &new.join("\n"), &all), all, "{old:?}");
        }
    }

    #[test]
    fn problems_move_with_the_code() {
        let path = Path::new("a.cs");
        let problem = |line, column, path: &Path| Problem {
            severity: crate::Severity::Error,
            path: path.to_path_buf(),
            line,
            column,
            code: String::new(),
            message: String::new(),
            source: String::new(),
        };
        let mut list = vec![problem(1, 4, path), problem(1, 4, Path::new("b.cs"))];
        follow_problems(&mut list, path, "x\nint y = z;\n", "// é\nx\nint  y = z;\n");
        assert_eq!((list[0].line, list[0].column), (2, 5));
        assert_eq!((list[1].line, list[1].column), (1, 4), "another file's problem stays");
    }
}
