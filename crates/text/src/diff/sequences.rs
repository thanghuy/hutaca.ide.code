//! What the diff algorithms run on: lines (`lineSequence.ts`) and the characters of a slice of lines
//! (`linesSliceCharSequence.ts`). Characters are UTF-16 code units, as in VS Code.

use super::algorithms::{OffsetRange, Sequence};
use super::mapping::{Pos, Rng};
use crate::cursor::language::is_js_space;

/// JavaScript's `\s` for one UTF-16 code unit (every such space is in the BMP).
pub(crate) fn is_space16(u: u16) -> bool {
    char::from_u32(u as u32).is_some_and(is_js_space)
}

/// `String.prototype.trim` on code units.
pub(crate) fn trim16(s: &[u16]) -> &[u16] {
    let start = s.iter().position(|&u| !is_space16(u)).unwrap_or(s.len());
    let end = s.iter().rposition(|&u| !is_space16(u)).map_or(start, |i| i + 1);
    &s[start..end.max(start)]
}

/// Space or tab (`isSpace` of the diff's utils).
pub(crate) fn is_space_or_tab(u: u16) -> bool {
    u == b' ' as u16 || u == b'\t' as u16
}

/// Lines, compared by a number standing for the line without its leading and trailing white space.
pub(crate) struct LineSequence<'a> {
    pub hashes: &'a [u32],
    pub lines: &'a [Vec<u16>],
}

fn indentation(line: &[u16]) -> i64 {
    line.iter().take_while(|&&u| is_space_or_tab(u)).count() as i64
}

impl LineSequence<'_> {
    /// How many code units of lines `range`, joined by line breaks, are not white space (what
    /// `getText(range).replace(/\s/g, '')` keeps).
    pub fn non_space_len(&self, range: OffsetRange) -> usize {
        (range.start..range.end).map(|i| self.lines[i as usize].iter().filter(|&&u| !is_space16(u)).count()).sum()
    }
}

impl Sequence for LineSequence<'_> {
    fn element(&self, offset: i64) -> Option<u32> {
        usize::try_from(offset).ok().and_then(|i| self.hashes.get(i).copied())
    }

    fn len(&self) -> i64 {
        self.hashes.len() as i64
    }

    fn boundary_score(&self, len: i64) -> i64 {
        let before = if len == 0 { 0 } else { indentation(&self.lines[(len - 1) as usize]) };
        let after = if len == self.lines.len() as i64 { 0 } else { indentation(&self.lines[len as usize]) };
        1000 - (before + after)
    }

    fn strongly_equal(&self, a: i64, b: i64) -> bool {
        let get = |i: i64| usize::try_from(i).ok().and_then(|i| self.lines.get(i));
        get(a) == get(b)
    }
}

/// The characters of `range` of `lines`, line breaks as `\n`. Without `consider_whitespace`, each line's
/// leading and trailing white space is left out.
pub(crate) struct SliceSequence<'a> {
    elements: Vec<u16>,
    first_element_by_line: Vec<i64>,
    line_start_offsets: Vec<i64>,
    trimmed_ws_lengths: Vec<i64>,
    range: Rng,
    _lines: std::marker::PhantomData<&'a ()>,
}

const LF: u16 = b'\n' as u16;
const CR: u16 = b'\r' as u16;

impl<'a> SliceSequence<'a> {
    pub fn new(lines: &'a [Vec<u16>], range: Rng, consider_whitespace: bool) -> Self {
        let mut s = Self {
            elements: Vec::new(),
            first_element_by_line: vec![0],
            line_start_offsets: Vec::new(),
            trimmed_ws_lengths: Vec::new(),
            range,
            _lines: std::marker::PhantomData,
        };
        for line_number in range.start.line..=range.end.line {
            let mut line: &[u16] = &lines[(line_number - 1) as usize];
            let mut line_start = 0i64;
            if line_number == range.start.line && range.start.column > 1 {
                line_start = range.start.column - 1;
                line = &line[(line_start as usize).min(line.len())..];
            }
            s.line_start_offsets.push(line_start);
            let mut trimmed = 0i64;
            if !consider_whitespace {
                let lead = line.iter().take_while(|&&u| is_space16(u)).count();
                trimmed = lead as i64;
                line = &line[lead..];
                let end = line.iter().rposition(|&u| !is_space16(u)).map_or(0, |i| i + 1);
                line = &line[..end];
            }
            s.trimmed_ws_lengths.push(trimmed);
            let len = if line_number == range.end.line {
                (range.end.column - 1 - line_start - trimmed).min(line.len() as i64)
            } else {
                line.len() as i64
            };
            for i in 0..len.max(0) {
                s.elements.push(line[i as usize]);
            }
            if line_number < range.end.line {
                s.elements.push(LF);
                s.first_element_by_line.push(s.elements.len() as i64);
            }
        }
        s
    }

    pub fn elements(&self, range: OffsetRange) -> &[u16] {
        &self.elements[range.start as usize..range.end as usize]
    }

    /// `translateOffset`: where an offset is in the lines. `left` puts an offset at a line's start before the
    /// white space that was left out.
    pub fn translate_offset(&self, offset: i64, left: bool) -> Pos {
        let i = self.first_element_by_line.partition_point(|&v| v <= offset) - 1;
        let line_offset = offset - self.first_element_by_line[i];
        let trimmed = if line_offset == 0 && left { 0 } else { self.trimmed_ws_lengths[i] };
        Pos::new(self.range.start.line + i as i64, 1 + self.line_start_offsets[i] + line_offset + trimmed)
    }

    pub fn translate_range(&self, range: OffsetRange) -> Rng {
        let a = self.translate_offset(range.start, false);
        let b = self.translate_offset(range.end, true);
        if b < a { Rng::new(b, b) } else { Rng::new(a, b) }
    }

    /// The word (ASCII letters and digits) holding the character at `offset`.
    pub fn find_word_containing(&self, offset: i64) -> Option<OffsetRange> {
        if offset < 0 || offset >= self.elements.len() as i64 || !is_word_char(self.elements[offset as usize]) {
            return None;
        }
        let mut start = offset;
        while start > 0 && is_word_char(self.elements[(start - 1) as usize]) {
            start -= 1;
        }
        let mut end = offset;
        while end < self.elements.len() as i64 && is_word_char(self.elements[end as usize]) {
            end += 1;
        }
        Some(OffsetRange::new(start, end))
    }

    /// The sub-word holding the character at `offset`: `fooBar` has `foo` and `Bar`.
    pub fn find_sub_word_containing(&self, offset: i64) -> Option<OffsetRange> {
        if offset < 0 || offset >= self.elements.len() as i64 || !is_word_char(self.elements[offset as usize]) {
            return None;
        }
        let e = &self.elements;
        let mut start = offset;
        while start > 0 && is_word_char(e[(start - 1) as usize]) && !is_upper(e[start as usize]) {
            start -= 1;
        }
        let mut end = offset;
        while end < e.len() as i64 && is_word_char(e[end as usize]) && !is_upper(e[end as usize]) {
            end += 1;
        }
        Some(OffsetRange::new(start, end))
    }

    pub fn count_lines_in(&self, range: OffsetRange) -> i64 {
        self.translate_offset(range.end, false).line - self.translate_offset(range.start, false).line
    }

    pub fn extend_to_full_lines(&self, range: OffsetRange) -> OffsetRange {
        let f = &self.first_element_by_line;
        let i = f.partition_point(|&x| x <= range.start);
        let start = if i == 0 { 0 } else { f[i - 1] };
        let j = f.partition_point(|&x| x < range.end);
        let end = f.get(j).copied().unwrap_or(self.elements.len() as i64);
        OffsetRange::new(start, end)
    }
}

fn is_word_char(u: u16) -> bool {
    (b'a' as u16..=b'z' as u16).contains(&u)
        || (b'A' as u16..=b'Z' as u16).contains(&u)
        || (b'0' as u16..=b'9' as u16).contains(&u)
}

fn is_upper(u: u16) -> bool {
    (b'A' as u16..=b'Z' as u16).contains(&u)
}

/// `CharBoundaryCategory`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Category {
    WordLower,
    WordUpper,
    WordNumber,
    End,
    Other,
    Separator,
    Space,
    LineBreakCr,
    LineBreakLf,
}

fn category(u: Option<u16>) -> Category {
    match u {
        None => Category::End,
        Some(LF) => Category::LineBreakLf,
        Some(CR) => Category::LineBreakCr,
        Some(u) if is_space_or_tab(u) => Category::Space,
        Some(u) if (b'a' as u16..=b'z' as u16).contains(&u) => Category::WordLower,
        Some(u) if is_upper(u) => Category::WordUpper,
        Some(u) if (b'0' as u16..=b'9' as u16).contains(&u) => Category::WordNumber,
        Some(u) if u == b',' as u16 || u == b';' as u16 => Category::Separator,
        Some(_) => Category::Other,
    }
}

fn category_score(c: Category) -> i64 {
    match c {
        Category::WordLower | Category::WordUpper | Category::WordNumber => 0,
        Category::End => 10,
        Category::Other => 2,
        Category::Separator => 30,
        Category::Space => 3,
        Category::LineBreakCr | Category::LineBreakLf => 10,
    }
}

impl Sequence for SliceSequence<'_> {
    fn element(&self, offset: i64) -> Option<u32> {
        usize::try_from(offset).ok().and_then(|i| self.elements.get(i)).map(|&u| u as u32)
    }

    fn len(&self) -> i64 {
        self.elements.len() as i64
    }

    fn boundary_score(&self, len: i64) -> i64 {
        let prev = category(if len > 0 { self.elements.get((len - 1) as usize).copied() } else { None });
        let next = category(self.elements.get(len as usize).copied());
        if prev == Category::LineBreakCr && next == Category::LineBreakLf {
            return 0;
        }
        if prev == Category::LineBreakLf {
            return 150;
        }
        let mut score = 0;
        if prev != next {
            score += 10;
            if prev == Category::WordLower && next == Category::WordUpper {
                score += 1;
            }
        }
        score + category_score(prev) + category_score(next)
    }

    fn strongly_equal(&self, a: i64, b: i64) -> bool {
        self.element(a) == self.element(b)
    }
}
