//! Positions, ranges and the mappings the diff returns (`core/position.ts`, `core/range.ts`,
//! `core/ranges/lineRange.ts`, `diff/rangeMapping.ts`), as VS Code has them: lines and columns from 1,
//! columns in UTF-16 code units.

/// `Position`, from 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Pos {
    pub line: i64,
    pub column: i64,
}

impl Pos {
    pub fn new(line: i64, column: i64) -> Self {
        Self { line, column }
    }
}

/// `Range`: made so that it never ends before it starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Rng {
    pub start: Pos,
    pub end: Pos,
}

impl Rng {
    pub fn new(a: Pos, b: Pos) -> Self {
        if a > b { Self { start: b, end: a } } else { Self { start: a, end: b } }
    }

    pub fn of(sl: i64, sc: i64, el: i64, ec: i64) -> Self {
        Self::new(Pos::new(sl, sc), Pos::new(el, ec))
    }
}

/// `LineRange`: lines `start..end`, from 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LineRange {
    pub start: i64,
    pub end: i64,
}

impl LineRange {
    pub fn new(start: i64, end: i64) -> Self {
        debug_assert!(start <= end, "invalid line range {start}..{end}");
        Self { start, end }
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

    pub fn join(&self, other: &Self) -> Self {
        Self::new(self.start.min(other.start), self.end.max(other.end))
    }

    pub fn intersect(&self, other: &Self) -> Option<Self> {
        let (start, end) = (self.start.max(other.start), self.end.min(other.end));
        (start <= end).then(|| Self::new(start, end))
    }

    pub fn intersects_or_touches(&self, other: &Self) -> bool {
        self.start <= other.end && other.start <= self.end
    }
}

/// `RangeMapping`: `original` became `modified`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RangeMapping {
    pub original: Rng,
    pub modified: Rng,
}

impl RangeMapping {
    pub fn new(original: Rng, modified: Rng) -> Self {
        Self { original, modified }
    }
}

/// `LineRangeMapping`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LineRangeMapping {
    pub original: LineRange,
    pub modified: LineRange,
}

impl LineRangeMapping {
    pub fn new(original: LineRange, modified: LineRange) -> Self {
        Self { original, modified }
    }

    pub fn join(&self, other: &Self) -> Self {
        Self::new(self.original.join(&other.original), self.modified.join(&other.modified))
    }

    /// `toRangeMapping2`: the lines as a character range, through the line break before or after them.
    pub fn to_range_mapping2(self, original: &[Vec<u16>], modified: &[Vec<u16>]) -> RangeMapping {
        let valid = |line: i64, lines: &[Vec<u16>]| line >= 1 && line <= lines.len() as i64;
        let (o, m) = (self.original, self.modified);
        if valid(o.end, original) && valid(m.end, modified) {
            return RangeMapping::new(Rng::of(o.start, 1, o.end, 1), Rng::of(m.start, 1, m.end, 1));
        }
        const MAX: i64 = (1 << 53) - 1;
        if !o.is_empty() && !m.is_empty() {
            return RangeMapping::new(
                Rng::new(Pos::new(o.start, 1), normalize(Pos::new(o.end - 1, MAX), original)),
                Rng::new(Pos::new(m.start, 1), normalize(Pos::new(m.end - 1, MAX), modified)),
            );
        }
        assert!(o.start > 1 && m.start > 1, "not a valid diff");
        RangeMapping::new(
            Rng::new(normalize(Pos::new(o.start - 1, MAX), original), normalize(Pos::new(o.end - 1, MAX), original)),
            Rng::new(normalize(Pos::new(m.start - 1, MAX), modified), normalize(Pos::new(m.end - 1, MAX), modified)),
        )
    }
}

fn normalize(p: Pos, lines: &[Vec<u16>]) -> Pos {
    if p.line < 1 {
        return Pos::new(1, 1);
    }
    if p.line > lines.len() as i64 {
        return Pos::new(lines.len() as i64, lines[lines.len() - 1].len() as i64 + 1);
    }
    let len = lines[(p.line - 1) as usize].len() as i64;
    if p.column > len + 1 { Pos::new(p.line, len + 1) } else { p }
}

/// `DetailedLineRangeMapping`: changed lines and the character changes in them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DetailedMapping {
    pub original: LineRange,
    pub modified: LineRange,
    pub inner: Vec<RangeMapping>,
}

/// `getLineRangeMapping`: the lines a character change touches.
fn line_range_mapping(r: &RangeMapping, original: &[Vec<u16>], modified: &[Vec<u16>]) -> LineRangeMapping {
    let line_len = |lines: &[Vec<u16>], line: i64| lines[(line - 1) as usize].len() as i64;
    let (o, m) = (r.original, r.modified);
    let mut end_delta = 0;
    if m.end.column == 1 && o.end.column == 1 && o.start.line <= o.end.line && m.start.line <= m.end.line {
        end_delta = -1;
    }
    let mut start_delta = 0;
    if m.start.column > line_len(modified, m.start.line)
        && o.start.column > line_len(original, o.start.line)
        && o.start.line <= o.end.line + end_delta
        && m.start.line <= m.end.line + end_delta
    {
        start_delta = 1;
    }
    LineRangeMapping::new(
        LineRange::new(o.start.line + start_delta, o.end.line + 1 + end_delta),
        LineRange::new(m.start.line + start_delta, m.end.line + 1 + end_delta),
    )
}

/// `lineRangeMappingFromRangeMappings`: character changes grouped into changed lines.
pub(crate) fn line_mappings_from_range_mappings(
    alignments: &[RangeMapping],
    original: &[Vec<u16>],
    modified: &[Vec<u16>],
) -> Vec<DetailedMapping> {
    // Groups of adjacent mappings: the first of the group, and the group.
    let mut changes: Vec<DetailedMapping> = Vec::new();
    let mut first: Option<LineRangeMapping> = None;
    let mut last: Option<LineRangeMapping> = None;
    for a in alignments {
        let l = line_range_mapping(a, original, modified);
        let grouped = last.is_some_and(|p| {
            p.original.intersects_or_touches(&l.original) || p.modified.intersects_or_touches(&l.modified)
        });
        if grouped {
            let f = first.expect("a group");
            let c = changes.last_mut().expect("a group");
            c.original = f.original.join(&l.original);
            c.modified = f.modified.join(&l.modified);
            c.inner.push(*a);
        } else {
            first = Some(l);
            changes.push(DetailedMapping { original: l.original, modified: l.modified, inner: vec![*a] });
        }
        last = Some(l);
    }
    changes
}
