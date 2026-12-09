//! The sequence diff algorithms (`diffAlgorithm.ts`, `myersDiffAlgorithm.ts`, `dynamicProgrammingDiffing.ts`).
//!
//! Offsets are `i64`, as VS Code's numbers: some steps go below zero or use a huge sentinel on the way.

use std::cell::Cell;
use std::time::{Duration, Instant};

/// `OffsetRange`: `start..end`, never reversed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OffsetRange {
    pub start: i64,
    pub end: i64,
}

impl OffsetRange {
    pub fn new(start: i64, end: i64) -> Self {
        debug_assert!(start <= end, "invalid range {start}..{end}");
        Self { start, end }
    }

    pub fn of_length(len: i64) -> Self {
        Self::new(0, len)
    }

    pub fn is_empty(&self) -> bool {
        self.start == self.end
    }

    pub fn len(&self) -> i64 {
        self.end - self.start
    }

    pub fn delta(&self, by: i64) -> Self {
        Self::new(self.start + by, self.end + by)
    }

    pub fn delta_start(&self, by: i64) -> Self {
        Self::new(self.start + by, self.end)
    }

    pub fn delta_end(&self, by: i64) -> Self {
        Self::new(self.start, self.end + by)
    }

    pub fn join(&self, other: &Self) -> Self {
        Self::new(self.start.min(other.start), self.end.max(other.end))
    }

    /// Empty if they only touch; `None` if they do not even touch.
    pub fn intersect(&self, other: &Self) -> Option<Self> {
        let (start, end) = (self.start.max(other.start), self.end.min(other.end));
        (start <= end).then(|| Self::new(start, end))
    }

    pub fn intersects(&self, other: &Self) -> bool {
        self.start.max(other.start) < self.end.min(other.end)
    }
}

/// `OffsetPair`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OffsetPair {
    pub a: i64,
    pub b: i64,
}

impl OffsetPair {
    pub const ZERO: Self = Self { a: 0, b: 0 };
    /// `Number.MAX_SAFE_INTEGER`.
    pub const MAX: Self = Self { a: (1 << 53) - 1, b: (1 << 53) - 1 };

    pub fn delta(&self, by: i64) -> Self {
        Self { a: self.a + by, b: self.b + by }
    }
}

/// `SequenceDiff`: `seq1` of the first sequence became `seq2` of the second.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SequenceDiff {
    pub seq1: OffsetRange,
    pub seq2: OffsetRange,
}

impl SequenceDiff {
    pub fn new(seq1: OffsetRange, seq2: OffsetRange) -> Self {
        Self { seq1, seq2 }
    }

    pub fn from_pairs(start: OffsetPair, end: OffsetPair) -> Self {
        Self::new(OffsetRange::new(start.a, end.a), OffsetRange::new(start.b, end.b))
    }

    /// The equal parts between the diffs (`SequenceDiff.invert`).
    pub fn invert(diffs: &[SequenceDiff], len1: i64) -> Vec<SequenceDiff> {
        let mut out = Vec::with_capacity(diffs.len() + 1);
        for i in 0..=diffs.len() {
            let a = i.checked_sub(1).map(|i| diffs[i]);
            let b = diffs.get(i);
            let start = a.map_or(OffsetPair::ZERO, |a| a.ends());
            let end = b.map_or_else(
                || OffsetPair { a: len1, b: a.map_or(0, |a| a.seq2.end - a.seq1.end) + len1 },
                |b| b.starts(),
            );
            out.push(SequenceDiff::from_pairs(start, end));
        }
        out
    }

    pub fn swap(&self) -> Self {
        Self::new(self.seq2, self.seq1)
    }

    pub fn join(&self, other: &Self) -> Self {
        Self::new(self.seq1.join(&other.seq1), self.seq2.join(&other.seq2))
    }

    pub fn delta(&self, by: i64) -> Self {
        Self::new(self.seq1.delta(by), self.seq2.delta(by))
    }

    pub fn delta_start(&self, by: i64) -> Self {
        Self::new(self.seq1.delta_start(by), self.seq2.delta_start(by))
    }

    pub fn delta_end(&self, by: i64) -> Self {
        Self::new(self.seq1.delta_end(by), self.seq2.delta_end(by))
    }

    pub fn intersect(&self, other: &Self) -> Option<Self> {
        Some(Self::new(self.seq1.intersect(&other.seq1)?, self.seq2.intersect(&other.seq2)?))
    }

    pub fn starts(&self) -> OffsetPair {
        OffsetPair { a: self.seq1.start, b: self.seq2.start }
    }

    pub fn ends(&self) -> OffsetPair {
        OffsetPair { a: self.seq1.end, b: self.seq2.end }
    }
}

/// What the algorithms diff (`ISequence`). An offset outside the sequence has no element, which equals only
/// another missing one, as `undefined === undefined` in VS Code.
pub(crate) trait Sequence {
    fn element(&self, offset: i64) -> Option<u32>;
    fn len(&self) -> i64;
    /// How good a place `len` is to split the sequence at; higher is better.
    fn boundary_score(&self, len: i64) -> i64;
    fn strongly_equal(&self, a: i64, b: i64) -> bool;
}

/// A time limit (`ITimeout`): once it runs out it stays out.
pub(crate) struct Timeout {
    deadline: Option<(Instant, Duration)>,
    valid: Cell<bool>,
}

impl Timeout {
    pub fn new(limit: Option<Duration>) -> Self {
        Self { deadline: limit.map(|d| (Instant::now(), d)), valid: Cell::new(true) }
    }

    pub fn is_valid(&self) -> bool {
        if let Some((start, limit)) = self.deadline
            && start.elapsed() >= limit
        {
            self.valid.set(false);
        }
        self.valid.get()
    }
}

/// `DiffAlgorithmResult`.
pub(crate) struct DiffResult {
    pub diffs: Vec<SequenceDiff>,
    pub hit_timeout: bool,
}

impl DiffResult {
    fn trivial(a: &dyn Sequence, b: &dyn Sequence, hit_timeout: bool) -> Self {
        Self {
            diffs: vec![SequenceDiff::new(OffsetRange::of_length(a.len()), OffsetRange::of_length(b.len()))],
            hit_timeout,
        }
    }
}

/// The O(ND) algorithm (`MyersDiffAlgorithm`), with VS Code's choices on ties.
pub(crate) fn myers(x: &dyn Sequence, y: &dyn Sequence, timeout: &Timeout) -> DiffResult {
    if x.len() == 0 || y.len() == 0 {
        return DiffResult::trivial(x, y, false);
    }
    let after_snake = |mut i: i64, mut j: i64| {
        while i < x.len() && j < y.len() && x.element(i) == y.element(j) {
            i += 1;
            j += 1;
        }
        i
    };
    // Snake paths: (previous, x, y, length), in an arena.
    let mut snakes: Vec<(Option<usize>, i64, i64, i64)> = Vec::new();
    // V and the paths by diagonal; unset diagonals read as 0 and no path, as VS Code's arrays do.
    let mut v = NegArray::<i64>::default();
    let mut paths = NegArray::<Option<usize>>::default();
    let v0 = after_snake(0, 0);
    v.set(0, v0);
    paths.set(
        0,
        if v0 == 0 {
            None
        } else {
            snakes.push((None, 0, 0, v0));
            Some(snakes.len() - 1)
        },
    );
    let mut d = 0i64;
    let mut k;
    'outer: loop {
        d += 1;
        if !timeout.is_valid() {
            return DiffResult::trivial(x, y, true);
        }
        let lower = -d.min(y.len() + d % 2);
        let upper = d.min(x.len() + d % 2);
        k = lower;
        while k <= upper {
            let top = if k == upper { -1 } else { v.get(k + 1) };
            let left = if k == lower { -1 } else { v.get(k - 1) + 1 };
            let xs = top.max(left).min(x.len());
            let ys = xs - k;
            if xs > x.len() || ys > y.len() {
                k += 2;
                continue;
            }
            let new_x = after_snake(xs, ys);
            v.set(k, new_x);
            let last = if xs == top { paths.get(k + 1) } else { paths.get(k - 1) };
            let path = if new_x != xs {
                snakes.push((last, xs, ys, new_x - xs));
                Some(snakes.len() - 1)
            } else {
                last
            };
            paths.set(k, path);
            if v.get(k) == x.len() && v.get(k) - k == y.len() {
                break 'outer;
            }
            k += 2;
        }
    }
    let mut path = paths.get(k);
    let mut result = Vec::new();
    let (mut last1, mut last2) = (x.len(), y.len());
    loop {
        let (end_x, end_y) = path.map_or((0, 0), |p| (snakes[p].1 + snakes[p].3, snakes[p].2 + snakes[p].3));
        if end_x != last1 || end_y != last2 {
            result.push(SequenceDiff::new(OffsetRange::new(end_x, last1), OffsetRange::new(end_y, last2)));
        }
        let Some(p) = path else { break };
        (last1, last2) = (snakes[p].1, snakes[p].2);
        path = snakes[p].0;
    }
    result.reverse();
    DiffResult { diffs: result, hit_timeout: false }
}

/// An array indexed by any integer, unset entries reading as the default.
#[derive(Default)]
struct NegArray<T> {
    positive: Vec<T>,
    negative: Vec<T>,
}

impl<T: Clone + Default> NegArray<T> {
    fn slot(&mut self, i: i64) -> &mut T {
        let (arr, idx) = if i < 0 { (&mut self.negative, (-i - 1) as usize) } else { (&mut self.positive, i as usize) };
        if idx >= arr.len() {
            arr.resize(idx + 1, T::default());
        }
        &mut arr[idx]
    }

    fn get(&self, i: i64) -> T {
        let (arr, idx) = if i < 0 { (&self.negative, (-i - 1) as usize) } else { (&self.positive, i as usize) };
        arr.get(idx).cloned().unwrap_or_default()
    }

    fn set(&mut self, i: i64, value: T) {
        *self.slot(i) = value;
    }
}

/// The O(MN) algorithm with a score for equal elements (`DynamicProgrammingDiffing`): prefers long runs of
/// equal elements over the longest common subsequence.
pub(crate) fn dynamic_programming(
    a: &dyn Sequence,
    b: &dyn Sequence,
    timeout: &Timeout,
    equality_score: Option<&dyn Fn(i64, i64) -> f64>,
) -> DiffResult {
    let (n, m) = (a.len(), b.len());
    if n == 0 || m == 0 {
        return DiffResult::trivial(a, b, false);
    }
    let (nu, mu) = (n as usize, m as usize);
    let at = |i: usize, j: usize| i + j * nu;
    let mut lcs = vec![0f64; nu * mu];
    let mut directions = vec![0u8; nu * mu];
    let mut lengths = vec![0i64; nu * mu];
    for s1 in 0..nu {
        for s2 in 0..mu {
            if !timeout.is_valid() {
                return DiffResult::trivial(a, b, true);
            }
            let horizontal = if s1 == 0 { 0.0 } else { lcs[at(s1 - 1, s2)] };
            let vertical = if s2 == 0 { 0.0 } else { lcs[at(s1, s2 - 1)] };
            let extended = if a.element(s1 as i64) == b.element(s2 as i64) {
                let mut score = if s1 == 0 || s2 == 0 { 0.0 } else { lcs[at(s1 - 1, s2 - 1)] };
                if s1 > 0 && s2 > 0 && directions[at(s1 - 1, s2 - 1)] == 3 {
                    score += lengths[at(s1 - 1, s2 - 1)] as f64;
                }
                score + equality_score.map_or(1.0, |f| f(s1 as i64, s2 as i64))
            } else {
                -1.0
            };
            let value = horizontal.max(vertical).max(extended);
            if value == extended {
                let prev = if s1 > 0 && s2 > 0 { lengths[at(s1 - 1, s2 - 1)] } else { 0 };
                lengths[at(s1, s2)] = prev + 1;
                directions[at(s1, s2)] = 3;
            } else if value == horizontal {
                lengths[at(s1, s2)] = 0;
                directions[at(s1, s2)] = 1;
            } else if value == vertical {
                lengths[at(s1, s2)] = 0;
                directions[at(s1, s2)] = 2;
            }
            lcs[at(s1, s2)] = value;
        }
    }
    let mut result = Vec::new();
    let (mut last1, mut last2) = (n, m);
    let mut report = |s1: i64, s2: i64, result: &mut Vec<SequenceDiff>| {
        if s1 + 1 != last1 || s2 + 1 != last2 {
            result.push(SequenceDiff::new(OffsetRange::new(s1 + 1, last1), OffsetRange::new(s2 + 1, last2)));
        }
        last1 = s1;
        last2 = s2;
    };
    let (mut s1, mut s2) = (n - 1, m - 1);
    while s1 >= 0 && s2 >= 0 {
        match directions[at(s1 as usize, s2 as usize)] {
            3 => {
                report(s1, s2, &mut result);
                s1 -= 1;
                s2 -= 1;
            }
            1 => s1 -= 1,
            _ => s2 -= 1,
        }
    }
    report(-1, -1, &mut result);
    result.reverse();
    DiffResult { diffs: result, hit_timeout: false }
}
