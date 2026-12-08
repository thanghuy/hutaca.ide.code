//! Blocks of lines that moved (`computeMovedLines.ts`).

use std::collections::HashMap;

use super::algorithms::{SequenceDiff, Timeout, myers};
use super::mapping::{DetailedMapping, LineRange, LineRangeMapping, Rng};
use super::sequences::{SliceSequence, is_space_or_tab, trim16};

/// `computeMovedLines`: lines deleted in one place and inserted in another, and lines that stayed equal
/// while what was around them changed.
pub(crate) fn compute_moved_lines(
    changes: &[DetailedMapping],
    original: &[Vec<u16>],
    modified: &[Vec<u16>],
    hashes1: &[u32],
    hashes2: &[u32],
    timeout: &Timeout,
) -> Vec<LineRangeMapping> {
    let (mut moves, excluded) = moves_from_deletions_to_insertions(changes, original, modified, timeout);
    if !timeout.is_valid() {
        return Vec::new();
    }
    let filtered: Vec<&DetailedMapping> =
        changes.iter().enumerate().filter(|(i, _)| !excluded.contains(i)).map(|(_, c)| c).collect();
    moves.extend(unchanged_moves(&filtered, hashes1, hashes2, original, modified, timeout));
    let moves = join_close_consecutive(moves);
    let moves: Vec<LineRangeMapping> = moves
        .into_iter()
        .filter(|m| {
            let lines: Vec<&[u16]> =
                (m.original.start..m.original.end).map(|l| trim16(&original[(l - 1) as usize])).collect();
            let text_len = lines.iter().map(|l| l.len()).sum::<usize>() + lines.len().saturating_sub(1);
            text_len >= 15 && lines.iter().filter(|l| l.len() >= 2).count() >= 2
        })
        .collect();
    remove_moves_in_same_diff(changes, moves)
}

/// The characters of lines as counts (`LineRangeFragment`).
struct Fragment {
    range: LineRange,
    source: usize,
    histogram: HashMap<u16, i64>,
    total: i64,
}

impl Fragment {
    fn new(range: LineRange, lines: &[Vec<u16>], source: usize) -> Self {
        let mut histogram = HashMap::new();
        let mut total = 0;
        for l in range.start..range.end {
            for &u in &lines[(l - 1) as usize] {
                total += 1;
                *histogram.entry(u).or_insert(0) += 1;
            }
            total += 1;
            *histogram.entry(b'\n' as u16).or_insert(0) += 1;
        }
        Self { range, source, histogram, total }
    }

    fn similarity(&self, other: &Self) -> f64 {
        let mut diff = 0;
        for (k, v) in &self.histogram {
            diff += (v - other.histogram.get(k).copied().unwrap_or(0)).abs();
        }
        for (k, v) in &other.histogram {
            if !self.histogram.contains_key(k) {
                diff += v;
            }
        }
        1.0 - diff as f64 / (self.total + other.total) as f64
    }
}

/// `computeMovesFromSimpleDeletionsToSimpleInsertions`.
fn moves_from_deletions_to_insertions(
    changes: &[DetailedMapping],
    original: &[Vec<u16>],
    modified: &[Vec<u16>],
    timeout: &Timeout,
) -> (Vec<LineRangeMapping>, std::collections::HashSet<usize>) {
    let mut moves = Vec::new();
    let deletions: Vec<Fragment> = changes
        .iter()
        .enumerate()
        .filter(|(_, c)| c.modified.is_empty() && c.original.len() >= 3)
        .map(|(i, c)| Fragment::new(c.original, original, i))
        .collect();
    // In the order they were found, as VS Code's `Set`; taken ones become `None`.
    let mut insertions: Vec<Option<Fragment>> = changes
        .iter()
        .enumerate()
        .filter(|(_, c)| c.original.is_empty() && c.modified.len() >= 3)
        .map(|(i, c)| Some(Fragment::new(c.modified, modified, i)))
        .collect();
    let mut excluded = std::collections::HashSet::new();
    for deletion in &deletions {
        let mut highest = -1.0;
        let mut best = None;
        for (i, insertion) in insertions.iter().enumerate() {
            if let Some(insertion) = insertion {
                let s = deletion.similarity(insertion);
                if s > highest {
                    highest = s;
                    best = Some(i);
                }
            }
        }
        if highest > 0.90
            && let Some(b) = best
        {
            let taken = insertions[b].take().expect("still there");
            moves.push(LineRangeMapping::new(deletion.range, taken.range));
            excluded.insert(deletion.source);
            excluded.insert(taken.source);
        }
        if !timeout.is_valid() {
            break;
        }
    }
    (moves, excluded)
}

/// Sorted line ranges that neither touch nor overlap (`LineRangeSet`).
#[derive(Default)]
struct LineRangeSet(Vec<LineRange>);

impl LineRangeSet {
    /// First index whose range touches `range` or is after it, and the index after the last that touches it
    /// or is before it.
    fn touching(&self, range: LineRange) -> (usize, usize) {
        let start = self.0.partition_point(|r| r.end < range.start);
        let end = self.0.partition_point(|r| r.start <= range.end);
        (start, end)
    }

    fn add(&mut self, range: LineRange) {
        if range.is_empty() {
            return;
        }
        let (start, end) = self.touching(range);
        if start == end {
            self.0.insert(start, range);
        } else {
            let joined = self.0[start].join(&self.0[end - 1]).join(&range);
            self.0.splice(start..end, [joined]);
        }
    }

    fn contains(&self, line: i64) -> bool {
        let i = self.0.partition_point(|r| r.start <= line);
        i > 0 && self.0[i - 1].end > line
    }

    fn subtract_from(&self, range: LineRange) -> LineRangeSet {
        let (start, end) = self.touching(range);
        if start == end {
            return LineRangeSet(vec![range]);
        }
        let mut result = Vec::new();
        let mut line = range.start;
        for r in &self.0[start..end] {
            if r.start > line {
                result.push(LineRange::new(line, r.start));
            }
            line = r.end;
        }
        if line < range.end {
            result.push(LineRange::new(line, range.end));
        }
        LineRangeSet(result)
    }

    fn intersection(&self, other: &LineRangeSet) -> LineRangeSet {
        let mut result = Vec::new();
        let (mut i1, mut i2) = (0, 0);
        while i1 < self.0.len() && i2 < other.0.len() {
            let (r1, r2) = (self.0[i1], other.0[i2]);
            if let Some(i) = r1.intersect(&r2)
                && !i.is_empty()
            {
                result.push(i);
            }
            if r1.end < r2.end {
                i1 += 1;
            } else {
                i2 += 1;
            }
        }
        LineRangeSet(result)
    }

    fn with_delta(&self, by: i64) -> LineRangeSet {
        LineRangeSet(self.0.iter().map(|r| r.delta(by)).collect())
    }
}

/// The last index where `pred` holds, for a `pred` that holds up to some index and then not.
fn find_last<T>(items: &[T], pred: impl Fn(&T) -> bool) -> Option<usize> {
    items.partition_point(pred).checked_sub(1)
}

/// `computeUnchangedMoves`: runs of three or more lines that changed in one place and show up again,
/// equal after trimming, in a change elsewhere.
fn unchanged_moves(
    changes: &[&DetailedMapping],
    hashes1: &[u32],
    hashes2: &[u32],
    original: &[Vec<u16>],
    modified: &[Vec<u16>],
    timeout: &Timeout,
) -> Vec<LineRangeMapping> {
    let key = |h: &[u32], i: i64| {
        let i = (i - 1) as usize;
        (h[i], h[i + 1], h[i + 2])
    };
    let mut original3: HashMap<(u32, u32, u32), Vec<LineRange>> = HashMap::new();
    for c in changes {
        for i in c.original.start..c.original.end - 2 {
            original3.entry(key(hashes1, i)).or_default().push(LineRange::new(i, i + 3));
        }
    }
    let mut changes: Vec<&DetailedMapping> = changes.to_vec();
    changes.sort_by_key(|c| c.modified.start);
    // (original, modified), extended in place while consecutive.
    let mut possible: Vec<(LineRange, LineRange)> = Vec::new();
    for c in &changes {
        let mut last: Vec<usize> = Vec::new();
        for i in c.modified.start..c.modified.end - 2 {
            let current = LineRange::new(i, i + 3);
            let mut next = Vec::new();
            if let Some(ranges) = original3.get(&key(hashes2, i)) {
                'ranges: for &range in ranges {
                    for &m in &last {
                        let (o, md) = possible[m];
                        if o.end + 1 == range.end && md.end + 1 == current.end {
                            possible[m] = (LineRange::new(o.start, range.end), LineRange::new(md.start, current.end));
                            next.push(m);
                            continue 'ranges;
                        }
                    }
                    possible.push((range, current));
                    next.push(possible.len() - 1);
                }
            }
            last = next;
        }
        if !timeout.is_valid() {
            return Vec::new();
        }
    }
    possible.sort_by_key(|p| std::cmp::Reverse(p.1.len()));

    let mut moves = Vec::new();
    let mut modified_set = LineRangeSet::default();
    let mut original_set = LineRangeSet::default();
    for &(o, m) in &possible {
        let delta = m.start - o.start;
        let modified_sections = modified_set.subtract_from(m);
        let original_sections = original_set.subtract_from(o).with_delta(delta);
        for &s in &modified_sections.intersection(&original_sections).0 {
            if s.len() < 3 {
                continue;
            }
            let original_range = s.delta(-delta);
            moves.push(LineRangeMapping::new(original_range, s));
            modified_set.add(s);
            original_set.add(original_range);
        }
    }
    moves.sort_by_key(|m: &LineRangeMapping| m.original.start);

    for slot in moves.iter_mut() {
        let mv = *slot;
        let above_o = find_last(&changes, |c| c.original.start <= mv.original.start);
        let above_m = find_last(&changes, |c| c.modified.start <= mv.modified.start);
        // VS Code is sure to find both; were one missing its number would be NaN, and nothing extended.
        let lines_above = match (above_o, above_m) {
            (Some(a), Some(b)) => {
                (mv.original.start - changes[a].original.start).max(mv.modified.start - changes[b].modified.start)
            }
            _ => 0,
        };
        let below_o = find_last(&changes, |c| c.original.start < mv.original.end);
        let below_m = find_last(&changes, |c| c.modified.start < mv.modified.end);
        let lines_below = match (below_o, below_m) {
            (Some(a), Some(b)) => {
                (changes[a].original.end - mv.original.end).max(changes[b].modified.end - mv.modified.end)
            }
            _ => 0,
        };
        let mut top = 0;
        while top < lines_above {
            let (ol, ml) = (mv.original.start - top - 1, mv.modified.start - top - 1);
            if ol < 1 || ml < 1 || modified_set.contains(ml) || original_set.contains(ol) {
                break;
            }
            if !lines_similar(&original[(ol - 1) as usize], &modified[(ml - 1) as usize], timeout) {
                break;
            }
            top += 1;
        }
        if top > 0 {
            original_set.add(LineRange::new(mv.original.start - top, mv.original.start));
            modified_set.add(LineRange::new(mv.modified.start - top, mv.modified.start));
        }
        let mut bottom = 0;
        while bottom < lines_below {
            let (ol, ml) = (mv.original.end + bottom, mv.modified.end + bottom);
            if ol > original.len() as i64 || ml > modified.len() as i64 {
                break;
            }
            if modified_set.contains(ml) || original_set.contains(ol) {
                break;
            }
            if !lines_similar(&original[(ol - 1) as usize], &modified[(ml - 1) as usize], timeout) {
                break;
            }
            bottom += 1;
        }
        if bottom > 0 {
            original_set.add(LineRange::new(mv.original.end, mv.original.end + bottom));
            modified_set.add(LineRange::new(mv.modified.end, mv.modified.end + bottom));
        }
        if top > 0 || bottom > 0 {
            *slot = LineRangeMapping::new(
                LineRange::new(mv.original.start - top, mv.original.end + bottom),
                LineRange::new(mv.modified.start - top, mv.modified.end + bottom),
            );
        }
    }
    moves
}

/// `areLinesSimilar`, with VS Code's quirks: the last character is left out of the comparison, and the
/// counts index the untrimmed first line.
fn lines_similar(line1: &[u16], line2: &[u16], timeout: &Timeout) -> bool {
    if trim16(line1) == trim16(line2) {
        return true;
    }
    if line1.len() > 300 && line2.len() > 300 {
        return false;
    }
    let l1 = [line1.to_vec()];
    let l2 = [line2.to_vec()];
    let s1 = SliceSequence::new(&l1, Rng::of(1, 1, 1, line1.len() as i64), false);
    let s2 = SliceSequence::new(&l2, Rng::of(1, 1, 1, line2.len() as i64), false);
    let result = myers(&s1, &s2, timeout);
    let mut common = 0usize;
    for seq in SequenceDiff::invert(&result.diffs, line1.len() as i64) {
        for idx in seq.seq1.start..seq.seq1.end {
            // Past the end, `charCodeAt` is NaN: not a space.
            if !line1.get(idx as usize).is_some_and(|&u| is_space_or_tab(u)) {
                common += 1;
            }
        }
    }
    let non_space = |s: &[u16]| (0..line1.len()).filter(|&i| !s.get(i).is_some_and(|&u| is_space_or_tab(u))).count();
    let longer = non_space(if line1.len() > line2.len() { line1 } else { line2 });
    common as f64 / longer as f64 > 0.6 && longer > 10
}

/// `joinCloseConsecutiveMoves`.
fn join_close_consecutive(mut moves: Vec<LineRangeMapping>) -> Vec<LineRangeMapping> {
    if moves.is_empty() {
        return moves;
    }
    moves.sort_by_key(|m| m.original.start);
    let mut result = vec![moves[0]];
    for &cur in &moves[1..] {
        let last = *result.last().unwrap();
        let od = cur.original.start - last.original.end;
        let md = cur.modified.start - last.modified.end;
        if od >= 0 && md >= 0 && od + md <= 2 {
            *result.last_mut().unwrap() = last.join(&cur);
            continue;
        }
        result.push(cur);
    }
    result
}

/// `removeMovesInSameDiff`: a move inside one change is no move.
fn remove_moves_in_same_diff(changes: &[DetailedMapping], moves: Vec<LineRangeMapping>) -> Vec<LineRangeMapping> {
    moves
        .into_iter()
        .filter(|m| {
            let o = find_last(changes, |c| c.original.start < m.original.end);
            let md = find_last(changes, |c| c.modified.start < m.modified.end);
            o.is_none() || o != md
        })
        .collect()
}
