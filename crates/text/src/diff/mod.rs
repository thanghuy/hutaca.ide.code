//! VS Code's diff (`defaultLinesDiffComputer`): which lines changed, what changed in them, and which blocks
//! of lines moved.
//!
//! Lines are aligned first, by their text without leading and trailing white space, with dynamic
//! programming that prefers long equal runs (Myers on big inputs). The heuristics then slide and join the
//! changes so they fall on whole lines and words, and each changed block is diffed again by characters.
//! Inside, as in VS Code, lines are UTF-16 and numbered from 1; [`diff_lines`] answers in lines from 0 and
//! byte columns.

mod algorithms;
mod heuristics;
mod mapping;
mod moves;
mod sequences;

use std::ops::Range;
use std::time::Duration;

use algorithms::{OffsetRange, Sequence, SequenceDiff, Timeout, dynamic_programming, myers};
use heuristics::Words;
use mapping::{
    DetailedMapping, LineRange, LineRangeMapping, Pos, RangeMapping, Rng, line_mappings_from_range_mappings,
};
use sequences::{LineSequence, SliceSequence, trim16};

use crate::Position;
use crate::cursor::TextRange;

/// How to diff (`ILinesDiffComputerOptions`).
#[derive(Clone, Debug)]
pub struct DiffOptions {
    /// Lines that differ only in leading or trailing white space are equal.
    pub ignore_trim_whitespace: bool,
    /// After this long the diff gives up and calls everything left one change. `None`: no limit.
    pub max_computation_time: Option<Duration>,
    /// Find blocks of lines that moved.
    pub compute_moves: bool,
    /// Show a word that changed for the most part as changed whole also for the parts of `camelCase` words.
    pub extend_to_subwords: bool,
}

impl Default for DiffOptions {
    fn default() -> Self {
        Self {
            ignore_trim_whitespace: false,
            max_computation_time: Some(Duration::from_secs(5)),
            compute_moves: false,
            extend_to_subwords: false,
        }
    }
}

/// Lines `original` (from 0, end excluded) became lines `modified`; `inner` says which characters changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineChange {
    pub original: Range<usize>,
    pub modified: Range<usize>,
    pub inner: Vec<InnerChange>,
}

/// Text `original` became text `modified`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InnerChange {
    pub original: TextRange,
    pub modified: TextRange,
}

/// Lines that moved from `original` to `modified`, and how they changed on the way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MovedLines {
    pub original: Range<usize>,
    pub modified: Range<usize>,
    pub changes: Vec<LineChange>,
}

/// What [`diff_lines`] found (`LinesDiff`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LinesDiff {
    /// In order, not touching: there is an unchanged line between two changes.
    pub changes: Vec<LineChange>,
    pub moves: Vec<MovedLines>,
    /// The time ran out, and the diff is coarser than it could be.
    pub hit_timeout: bool,
}

/// The lines of `text`, without their line breaks (`\r\n`, `\r` or `\n`), as the model has them.
pub fn split_lines(text: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let bytes = text.as_bytes();
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\n' => {
                lines.push(&text[start..i]);
                start = i + 1;
            }
            b'\r' => {
                lines.push(&text[start..i]);
                if bytes.get(i + 1) == Some(&b'\n') {
                    i += 1;
                }
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    lines.push(&text[start..]);
    lines
}

/// The diff of two texts given as lines, as VS Code's diff editor computes it.
pub fn diff_lines(original: &[&str], modified: &[&str], options: &DiffOptions) -> LinesDiff {
    let o16: Vec<Vec<u16>> = original.iter().map(|l| l.encode_utf16().collect()).collect();
    let m16: Vec<Vec<u16>> = modified.iter().map(|l| l.encode_utf16().collect()).collect();
    let raw = compute(&o16, &m16, options);
    let changes = |list: &[DetailedMapping]| -> Vec<LineChange> {
        list.iter()
            .map(|c| LineChange {
                original: lines(c.original),
                modified: lines(c.modified),
                inner: c
                    .inner
                    .iter()
                    .map(|r| InnerChange {
                        original: text_range(&r.original, original),
                        modified: text_range(&r.modified, modified),
                    })
                    .collect(),
            })
            .collect()
    };
    LinesDiff {
        changes: changes(&raw.changes),
        moves: raw
            .moves
            .iter()
            .map(|m| MovedLines {
                original: lines(m.mapping.original),
                modified: lines(m.mapping.modified),
                changes: changes(&m.changes),
            })
            .collect(),
        hit_timeout: raw.hit_timeout,
    }
}

fn lines(r: LineRange) -> Range<usize> {
    (r.start - 1) as usize..(r.end - 1) as usize
}

/// A column in UTF-16 code units from 1 as a byte column from 0. One that splits a character goes to the
/// character's start, or with `up` to its end.
fn byte_column(line: &str, column: i64, up: bool) -> usize {
    let target = (column - 1).max(0) as usize;
    let mut units = 0;
    for (i, c) in line.char_indices() {
        if units >= target {
            return i;
        }
        units += c.len_utf16();
        if units > target {
            return if up { i + c.len_utf8() } else { i };
        }
    }
    line.len()
}

fn text_range(r: &Rng, lines: &[&str]) -> TextRange {
    let pos = |p: Pos, up: bool| {
        let line = (p.line - 1) as usize;
        Position::new(line, lines.get(line).map_or(0, |l| byte_column(l, p.column, up)))
    };
    TextRange::new(pos(r.start, false), pos(r.end, true))
}

/// The diff as VS Code returns it.
struct RawDiff {
    changes: Vec<DetailedMapping>,
    moves: Vec<RawMove>,
    hit_timeout: bool,
}

struct RawMove {
    mapping: LineRangeMapping,
    changes: Vec<DetailedMapping>,
}

/// `DefaultLinesDiffComputer._computeDiff`.
fn compute(original: &[Vec<u16>], modified: &[Vec<u16>], options: &DiffOptions) -> RawDiff {
    if original.len() <= 1 && original == modified {
        return RawDiff { changes: Vec::new(), moves: Vec::new(), hit_timeout: false };
    }
    let empty = |l: &[Vec<u16>]| l.len() == 1 && l[0].is_empty();
    if empty(original) || empty(modified) {
        let whole = |l: &[Vec<u16>]| Rng::of(1, 1, l.len() as i64, l[l.len() - 1].len() as i64 + 1);
        return RawDiff {
            changes: vec![DetailedMapping {
                original: LineRange::new(1, original.len() as i64 + 1),
                modified: LineRange::new(1, modified.len() as i64 + 1),
                inner: vec![RangeMapping::new(whole(original), whole(modified))],
            }],
            moves: Vec::new(),
            hit_timeout: false,
        };
    }
    let timeout = Timeout::new(options.max_computation_time);
    let consider_whitespace = !options.ignore_trim_whitespace;

    // Each distinct trimmed line gets a number.
    let mut numbers: std::collections::HashMap<&[u16], u32> = std::collections::HashMap::new();
    let mut hashes1 = Vec::with_capacity(original.len());
    for l in original {
        let next = numbers.len() as u32;
        hashes1.push(*numbers.entry(trim16(l)).or_insert(next));
    }
    let mut hashes2 = Vec::with_capacity(modified.len());
    for l in modified {
        let next = numbers.len() as u32;
        hashes2.push(*numbers.entry(trim16(l)).or_insert(next));
    }
    let seq1 = LineSequence { hashes: &hashes1, lines: original };
    let seq2 = LineSequence { hashes: &hashes2, lines: modified };

    let alignment = if seq1.hashes.len() + seq2.hashes.len() < 1700 {
        let score = |o1: i64, o2: i64| {
            let (a, b) = (&original[o1 as usize], &modified[o2 as usize]);
            if a == b { if b.is_empty() { 0.1 } else { 1.0 + (1.0 + b.len() as f64).ln() } } else { 0.99 }
        };
        dynamic_programming(&seq1, &seq2, &timeout, Some(&score))
    } else {
        myers(&seq1, &seq2, &timeout)
    };
    let mut hit_timeout = alignment.hit_timeout;
    let line_alignments = heuristics::optimize(&seq1, &seq2, alignment.diffs);
    let line_alignments = heuristics::remove_very_short_matching_lines(&seq1, line_alignments);

    // The changed blocks in order, and between them the equal lines that differ only in white space, when
    // that counts: each is diffed by characters.
    let mut blocks: Vec<SequenceDiff> = Vec::new();
    let scan_whitespace = |start1: i64, start2: i64, count: i64, blocks: &mut Vec<SequenceDiff>| {
        if !consider_whitespace {
            return;
        }
        for i in 0..count {
            let (o1, o2) = (start1 + i, start2 + i);
            if original[o1 as usize] != modified[o2 as usize] {
                blocks.push(SequenceDiff::new(OffsetRange::new(o1, o1 + 1), OffsetRange::new(o2, o2 + 1)));
            }
        }
    };
    let (mut last1, mut last2) = (0, 0);
    for diff in &line_alignments {
        debug_assert_eq!(diff.seq1.start - last1, diff.seq2.start - last2);
        scan_whitespace(last1, last2, diff.seq1.start - last1, &mut blocks);
        last1 = diff.seq1.end;
        last2 = diff.seq2.end;
        blocks.push(*diff);
    }
    scan_whitespace(last1, last2, original.len() as i64 - last1, &mut blocks);
    let mut alignments: Vec<RangeMapping> = Vec::new();
    for block in blocks {
        let (mappings, timed_out) = refine(original, modified, block, &timeout, consider_whitespace, options);
        alignments.extend(mappings);
        hit_timeout |= timed_out;
    }

    let changes = line_mappings_from_range_mappings(&alignments, original, modified);
    let moves = if options.compute_moves {
        moves::compute_moved_lines(&changes, original, modified, &hashes1, &hashes2, &timeout)
            .into_iter()
            .map(|m| {
                let diff = SequenceDiff::new(
                    OffsetRange::new(m.original.start - 1, m.original.end - 1),
                    OffsetRange::new(m.modified.start - 1, m.modified.end - 1),
                );
                let (mappings, _) = refine(original, modified, diff, &timeout, consider_whitespace, options);
                RawMove { mapping: m, changes: line_mappings_from_range_mappings(&mappings, original, modified) }
            })
            .collect()
    } else {
        Vec::new()
    };
    RawDiff { changes, moves, hit_timeout }
}

/// `refineDiff`: the characters that changed in changed lines.
fn refine(
    original: &[Vec<u16>],
    modified: &[Vec<u16>],
    diff: SequenceDiff,
    timeout: &Timeout,
    consider_whitespace: bool,
    options: &DiffOptions,
) -> (Vec<RangeMapping>, bool) {
    let lines = LineRangeMapping::new(
        LineRange::new(diff.seq1.start + 1, diff.seq1.end + 1),
        LineRange::new(diff.seq2.start + 1, diff.seq2.end + 1),
    );
    let range = lines.to_range_mapping2(original, modified);
    let slice1 = SliceSequence::new(original, range.original, consider_whitespace);
    let slice2 = SliceSequence::new(modified, range.modified, consider_whitespace);
    let result = if slice1.len() + slice2.len() < 500 {
        dynamic_programming(&slice1, &slice2, timeout, None)
    } else {
        myers(&slice1, &slice2, timeout)
    };
    let diffs = heuristics::optimize(&slice1, &slice2, result.diffs);
    let diffs = heuristics::extend_to_entire_words(&slice1, &slice2, diffs, Words::Whole, false);
    let diffs = if options.extend_to_subwords {
        heuristics::extend_to_entire_words(&slice1, &slice2, diffs, Words::Sub, true)
    } else {
        diffs
    };
    let diffs = heuristics::remove_short_matches(diffs);
    let diffs = heuristics::remove_very_short_matching_text(&slice1, &slice2, diffs);
    let mappings = diffs
        .iter()
        .map(|d| RangeMapping::new(slice1.translate_range(d.seq1), slice2.translate_range(d.seq2)))
        .collect();
    (mappings, result.hit_timeout)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn diff(a: &str, b: &str) -> LinesDiff {
        diff_lines(&split_lines(a), &split_lines(b), &DiffOptions::default())
    }

    #[test]
    fn splits_lines_as_the_model() {
        assert_eq!(split_lines("a\r\nb\rc\n"), ["a", "b", "c", ""]);
        assert_eq!(split_lines(""), [""]);
    }

    #[test]
    fn finds_changed_lines_and_characters() {
        let d = diff("a\nfoo bar\nc\n", "a\nfoo baz\nc\n");
        assert_eq!(d.changes.len(), 1);
        let c = &d.changes[0];
        assert_eq!((c.original.clone(), c.modified.clone()), (1..2, 1..2));
        assert_eq!(c.inner.len(), 1);
        assert_eq!(c.inner[0].original, TextRange::new(Position::new(1, 6), Position::new(1, 7)));
        assert_eq!(c.inner[0].modified, TextRange::new(Position::new(1, 6), Position::new(1, 7)));
        assert_eq!(diff("x\n", "x\n"), LinesDiff::default());
    }

    #[test]
    fn columns_are_bytes() {
        let d = diff("é = 1;", "é = 2;");
        assert_eq!(d.changes[0].inner[0].original, TextRange::new(Position::new(0, 5), Position::new(0, 6)));
    }
}
