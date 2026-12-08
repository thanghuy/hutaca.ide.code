//! The clean-ups that make a minimal diff read like a person's (`heuristicSequenceOptimizations.ts`).

use super::algorithms::{OffsetPair, OffsetRange, Sequence, SequenceDiff};
use super::sequences::{LineSequence, SliceSequence, trim16};

/// `optimizeSequenceDiffs`.
pub(crate) fn optimize(a: &dyn Sequence, b: &dyn Sequence, diffs: Vec<SequenceDiff>) -> Vec<SequenceDiff> {
    let diffs = join_by_shifting(a, b, diffs);
    let diffs = join_by_shifting(a, b, diffs);
    shift_diffs(a, b, diffs)
}

/// `joinSequenceDiffsByShifting`: an insertion or deletion slides left or right onto its neighbour when the
/// text between them repeats, so `{Add ","} {Add "Foo "}` becomes `{Add ", Foo"}`.
fn join_by_shifting(a: &dyn Sequence, b: &dyn Sequence, diffs: Vec<SequenceDiff>) -> Vec<SequenceDiff> {
    if diffs.is_empty() {
        return diffs;
    }
    let mut result = vec![diffs[0]];
    for &d in &diffs[1..] {
        let prev = *result.last().unwrap();
        let mut cur = d;
        if cur.seq1.is_empty() || cur.seq2.is_empty() {
            let length = cur.seq1.start - prev.seq1.end;
            let mut k = 1;
            while k <= length {
                if a.element(cur.seq1.start - k) != a.element(cur.seq1.end - k)
                    || b.element(cur.seq2.start - k) != b.element(cur.seq2.end - k)
                {
                    break;
                }
                k += 1;
            }
            k -= 1;
            if k == length {
                *result.last_mut().unwrap() = SequenceDiff::new(
                    OffsetRange::new(prev.seq1.start, cur.seq1.end - length),
                    OffsetRange::new(prev.seq2.start, cur.seq2.end - length),
                );
                continue;
            }
            cur = cur.delta(-k);
        }
        result.push(cur);
    }
    let mut result2 = Vec::with_capacity(result.len());
    for i in 0..result.len().saturating_sub(1) {
        let next = result[i + 1];
        let mut cur = result[i];
        if cur.seq1.is_empty() || cur.seq2.is_empty() {
            let length = next.seq1.start - cur.seq1.end;
            let mut k = 0;
            while k < length {
                if !a.strongly_equal(cur.seq1.start + k, cur.seq1.end + k)
                    || !b.strongly_equal(cur.seq2.start + k, cur.seq2.end + k)
                {
                    break;
                }
                k += 1;
            }
            if k == length {
                result[i + 1] = SequenceDiff::new(
                    OffsetRange::new(cur.seq1.start + length, next.seq1.end),
                    OffsetRange::new(cur.seq2.start + length, next.seq2.end),
                );
                continue;
            }
            if k > 0 {
                cur = cur.delta(k);
            }
        }
        result2.push(cur);
    }
    if let Some(&last) = result.last() {
        result2.push(last);
    }
    result2
}

/// `shiftSequenceDiffs`: an insertion or deletion moves, within the text that repeats around it, to where the
/// boundaries score best (whole lines, whole words).
fn shift_diffs(a: &dyn Sequence, b: &dyn Sequence, mut diffs: Vec<SequenceDiff>) -> Vec<SequenceDiff> {
    for i in 0..diffs.len() {
        let prev = i.checked_sub(1).map(|i| diffs[i]);
        let d = diffs[i];
        let next = diffs.get(i + 1).copied();
        let valid1 = OffsetRange::new(prev.map_or(0, |p| p.seq1.end + 1), next.map_or(a.len(), |n| n.seq1.start - 1));
        let valid2 = OffsetRange::new(prev.map_or(0, |p| p.seq2.end + 1), next.map_or(b.len(), |n| n.seq2.start - 1));
        if d.seq1.is_empty() {
            diffs[i] = shift_to_better_position(d, a, b, valid1, valid2);
        } else if d.seq2.is_empty() {
            diffs[i] = shift_to_better_position(d.swap(), b, a, valid2, valid1).swap();
        }
    }
    diffs
}

fn shift_to_better_position(
    d: SequenceDiff,
    a: &dyn Sequence,
    b: &dyn Sequence,
    valid1: OffsetRange,
    valid2: OffsetRange,
) -> SequenceDiff {
    const MAX_SHIFT: i64 = 100;
    let mut before = 1;
    while d.seq1.start - before >= valid1.start
        && d.seq2.start - before >= valid2.start
        && b.strongly_equal(d.seq2.start - before, d.seq2.end - before)
        && before < MAX_SHIFT
    {
        before += 1;
    }
    before -= 1;
    let mut after = 0;
    while d.seq1.start + after < valid1.end
        && d.seq2.end + after < valid2.end
        && b.strongly_equal(d.seq2.start + after, d.seq2.end + after)
        && after < MAX_SHIFT
    {
        after += 1;
    }
    if before == 0 && after == 0 {
        return d;
    }
    let (mut best_delta, mut best_score) = (0, -1);
    for delta in -before..=after {
        let score = a.boundary_score(d.seq1.start + delta)
            + b.boundary_score(d.seq2.start + delta)
            + b.boundary_score(d.seq2.end + delta);
        if score > best_score {
            best_score = score;
            best_delta = delta;
        }
    }
    d.delta(best_delta)
}

/// `removeShortMatches`: diffs at most two characters apart become one.
pub(crate) fn remove_short_matches(diffs: Vec<SequenceDiff>) -> Vec<SequenceDiff> {
    let mut result: Vec<SequenceDiff> = Vec::with_capacity(diffs.len());
    for s in diffs {
        match result.last_mut() {
            Some(last) if s.seq1.start - last.seq1.end <= 2 || s.seq2.start - last.seq2.end <= 2 => {
                *last = SequenceDiff::new(last.seq1.join(&s.seq1), last.seq2.join(&s.seq2));
            }
            _ => result.push(s),
        }
    }
    result
}

/// Which words `extend_to_entire_words` looks at.
#[derive(Clone, Copy)]
pub(crate) enum Words {
    Whole,
    Sub,
}

fn parent(seq: &SliceSequence, words: Words, offset: i64) -> Option<OffsetRange> {
    match words {
        Words::Whole => seq.find_word_containing(offset),
        Words::Sub => seq.find_sub_word_containing(offset),
    }
}

/// `extendDiffsToEntireWordIfAppropriate`: a word that changed for the most part is shown as changed whole.
pub(crate) fn extend_to_entire_words(
    a: &SliceSequence,
    b: &SliceSequence,
    diffs: Vec<SequenceDiff>,
    words: Words,
    force: bool,
) -> Vec<SequenceDiff> {
    let mut equal: std::collections::VecDeque<SequenceDiff> = SequenceDiff::invert(&diffs, a.len()).into();
    let mut additional: Vec<SequenceDiff> = Vec::new();
    let mut last_point = OffsetPair::ZERO;
    let mut scan_word = |pair: OffsetPair,
                         equal_mapping: SequenceDiff,
                         equal: &mut std::collections::VecDeque<SequenceDiff>| {
        if pair.a < last_point.a || pair.b < last_point.b {
            return;
        }
        let (Some(w1), Some(w2)) = (parent(a, words, pair.a), parent(b, words, pair.b)) else { return };
        let mut w = SequenceDiff::new(w1, w2);
        let Some(equal_part) = w.intersect(&equal_mapping) else { return };
        let mut equal1 = equal_part.seq1.len();
        let mut equal2 = equal_part.seq2.len();
        while let Some(&next) = equal.front() {
            if !(next.seq1.intersects(&w.seq1) || next.seq2.intersects(&w.seq2)) {
                break;
            }
            // VS Code reads these as words without checking; where one is missing its diff throws, and the
            // diff editor falls back to the legacy one. Stop extending there instead.
            let (Some(v1), Some(v2)) = (parent(a, words, next.seq1.start), parent(b, words, next.seq2.start)) else {
                break;
            };
            let v = SequenceDiff::new(v1, v2);
            let Some(part) = v.intersect(&next) else { break };
            equal1 += part.seq1.len();
            equal2 += part.seq2.len();
            w = w.join(&v);
            if w.seq1.end >= next.seq1.end {
                equal.pop_front();
            } else {
                break;
            }
        }
        let total = w.seq1.len() + w.seq2.len();
        // `(a + b) * 2 / 3` in floating point, as VS Code compares it.
        if (force && equal1 + equal2 < total) || ((equal1 + equal2) as f64) < (total as f64) * 2.0 / 3.0 {
            additional.push(w);
        }
        last_point = w.ends();
    };
    while let Some(next) = equal.pop_front() {
        if next.seq1.is_empty() {
            continue;
        }
        scan_word(next.starts(), next, &mut equal);
        scan_word(next.ends().delta(-1), next, &mut equal);
    }
    merge(diffs, additional)
}

/// `mergeSequenceDiffs`.
fn merge(a: Vec<SequenceDiff>, b: Vec<SequenceDiff>) -> Vec<SequenceDiff> {
    let mut result: Vec<SequenceDiff> = Vec::with_capacity(a.len() + b.len());
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        let next = if i < a.len() && (j >= b.len() || a[i].seq1.start < b[j].seq1.start) {
            i += 1;
            a[i - 1]
        } else {
            j += 1;
            b[j - 1]
        };
        match result.last_mut() {
            Some(last) if last.seq1.end >= next.seq1.start => *last = last.join(&next),
            _ => result.push(next),
        }
    }
    result
}

/// `removeVeryShortMatchingLinesBetweenDiffs`: line diffs with almost nothing equal between them, next to a
/// bigger change, become one.
pub(crate) fn remove_very_short_matching_lines(a: &LineSequence, diffs: Vec<SequenceDiff>) -> Vec<SequenceDiff> {
    if diffs.is_empty() {
        return diffs;
    }
    let mut diffs = diffs;
    let mut counter = 0;
    loop {
        let mut repeat = false;
        let mut result = vec![diffs[0]];
        for &cur in &diffs[1..] {
            let last = *result.last().unwrap();
            let unchanged = OffsetRange::new(last.seq1.end, cur.seq1.start);
            let join = a.non_space_len(unchanged) <= 4
                && (last.seq1.len() + last.seq2.len() > 5 || cur.seq1.len() + cur.seq2.len() > 5);
            if join {
                repeat = true;
                *result.last_mut().unwrap() = last.join(&cur);
            } else {
                result.push(cur);
            }
        }
        diffs = result;
        let again = counter < 10 && repeat;
        counter += 1;
        if !again {
            break;
        }
    }
    diffs
}

/// `removeVeryShortMatchingTextBetweenLongDiffs`.
pub(crate) fn remove_very_short_matching_text(
    a: &SliceSequence,
    b: &SliceSequence,
    diffs: Vec<SequenceDiff>,
) -> Vec<SequenceDiff> {
    if diffs.is_empty() {
        return diffs;
    }
    let mut diffs = diffs;
    let mut counter = 0;
    loop {
        let mut repeat = false;
        let mut result = vec![diffs[0]];
        for &cur in &diffs[1..] {
            let last = *result.last().unwrap();
            if should_join(a, b, last, cur) {
                repeat = true;
                *result.last_mut().unwrap() = last.join(&cur);
            } else {
                result.push(cur);
            }
        }
        diffs = result;
        let again = counter < 10 && repeat;
        counter += 1;
        if !again {
            break;
        }
    }
    let mut out: Vec<SequenceDiff> = Vec::with_capacity(diffs.len());
    for i in 0..diffs.len() {
        let prev = i.checked_sub(1).map(|i| diffs[i]);
        let cur = diffs[i];
        let next = diffs.get(i + 1);
        let mut new = cur;
        let mark = |text: &[u16]| !text.is_empty() && trim16(text).len() <= 3 && cur.seq1.len() + cur.seq2.len() > 100;
        let full = a.extend_to_full_lines(cur.seq1);
        let prefix = a.elements(OffsetRange::new(full.start, cur.seq1.start));
        if mark(prefix) {
            new = new.delta_start(-(prefix.len() as i64));
        }
        let suffix = a.elements(OffsetRange::new(cur.seq1.end, full.end));
        if mark(suffix) {
            new = new.delta_end(suffix.len() as i64);
        }
        let space = SequenceDiff::from_pairs(
            prev.map_or(OffsetPair::ZERO, |p| p.ends()),
            next.map_or(OffsetPair::MAX, |n| n.starts()),
        );
        let result = new.intersect(&space).expect("within its neighbours");
        match out.last_mut() {
            Some(last) if result.starts() == last.ends() => *last = last.join(&result),
            _ => out.push(result),
        }
    }
    out
}

fn should_join(a: &SliceSequence, b: &SliceSequence, before: SequenceDiff, after: SequenceDiff) -> bool {
    let unchanged = OffsetRange::new(before.seq1.end, after.seq1.start);
    if a.count_lines_in(unchanged) > 5 || unchanged.len() > 500 {
        return false;
    }
    let text = trim16(a.elements(unchanged));
    if text.len() > 20 || text.iter().any(|&u| u == b'\n' as u16 || u == b'\r' as u16) {
        return false;
    }
    const MAX: f64 = (2 * 40 + 50) as f64;
    let cap = |v: i64| (v as f64).min(MAX);
    let weight = |d: SequenceDiff| {
        let l1 = a.count_lines_in(d.seq1);
        let l2 = b.count_lines_in(d.seq2);
        (cap(l1 * 40 + d.seq1.len()).powf(1.5) + cap(l2 * 40 + d.seq2.len()).powf(1.5)).powf(1.5)
    };
    weight(before) + weight(after) > MAX.powf(1.5).powf(1.5) * 1.3
}
