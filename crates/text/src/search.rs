//! Find in the text (`textModelSearch.ts`): plain text or JavaScript regular expressions, case, whole words,
//! line by line or, for a pattern that can span lines, over the lines joined by `\n` (so `\n` matches any line
//! ending). Next and previous wrap around the end of the text.
//!
//! As VS Code, a regular expression runs with the `u` flag, and an empty match moves the search on by one
//! character. Positions are lines from 0 and byte columns.

use std::ops::Range;

use crate::PieceTree;
use crate::Position;
use crate::cursor::{CharClass, JsRegex, TextRange, WordClassifier};

/// The most matches the editor asks for at once (`LIMIT_FIND_COUNT`).
pub const LIMIT_FIND_COUNT: usize = 999;

/// What to find (`SearchParams`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchParams {
    pub search: String,
    pub is_regex: bool,
    pub match_case: bool,
    /// Whole words only: the characters that separate words (the editor's `wordSeparators`).
    pub word_separators: Option<String>,
}

/// A search ready to run (`SearchData`). `None` from [`SearchParams::parse`] means there is nothing to find:
/// an empty string or a pattern that is not valid.
#[derive(Clone, Debug)]
pub struct SearchData {
    regex: JsRegex,
    multiline: bool,
    words: Option<WordClassifier>,
    /// The string itself, when a plain substring search gives the same matches.
    simple: Option<String>,
}

/// A match: its range and, when asked for, the text of the match and of each group (`None` for a group that
/// took no part).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FindMatch {
    pub range: TextRange,
    pub matches: Option<Vec<Option<String>>>,
}

impl SearchParams {
    pub fn new(search: &str, is_regex: bool, match_case: bool, word_separators: Option<&str>) -> Self {
        Self { search: search.into(), is_regex, match_case, word_separators: word_separators.map(Into::into) }
    }

    /// `parseSearchRequest`.
    pub fn parse(&self) -> Option<SearchData> {
        if self.search.is_empty() {
            return None;
        }
        let multiline =
            if self.is_regex { is_multiline_regex_source(&self.search) } else { self.search.contains('\n') };
        let source = if self.is_regex { self.search.clone() } else { escape_regex(&self.search) };
        let mut flags = String::from("g");
        if !self.match_case {
            flags.push('i');
        }
        if multiline {
            flags.push('m');
        }
        flags.push('u');
        let regex = JsRegex::new(&source, &flags).ok()?;
        let mut simple = !self.is_regex && !multiline;
        if simple && self.search.to_lowercase() != self.search.to_uppercase() {
            // Case might make a difference.
            simple = self.match_case;
        }
        Some(SearchData {
            regex,
            multiline,
            words: self.word_separators.as_deref().map(WordClassifier::new),
            simple: simple.then(|| self.search.clone()),
        })
    }
}

/// `escapeRegExpCharacters`.
fn escape_regex(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if "\\{}*+?|^$.[]()".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// `isMultilineRegexSource`: whether a pattern can match across lines (`\n`, `\r` or `\W`).
pub fn is_multiline_regex_source(s: &str) -> bool {
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match c {
            '\n' => return true,
            '\\' => match chars.next() {
                None => break,
                Some('n' | 'r' | 'W') => return true,
                Some(_) => {}
            },
            _ => {}
        }
    }
    false
}

/// Whether the character next to a match, outside it, ends a word: a separator, white space or a line break.
fn ends_word(words: &WordClassifier, c: char) -> bool {
    words.get(c) != CharClass::Regular || c == '\r' || c == '\n'
}

/// `isValidMatch`: the match starts and ends at word boundaries. Inside the match only separators and white
/// space count, as in VS Code: a match that starts with a line break after a word is not a whole word.
fn is_valid_match(words: &WordClassifier, text: &str, m: Range<usize>) -> bool {
    let separator = |c: char| words.get(c) != CharClass::Regular;
    let left = m.start == 0
        || ends_word(words, text[..m.start].chars().next_back().expect("a character before"))
        || (!m.is_empty() && separator(text[m.start..].chars().next().expect("a character")));
    let right = m.end == text.len()
        || ends_word(words, text[m.end..].chars().next().expect("a character after"))
        || (!m.is_empty() && separator(text[..m.end].chars().next_back().expect("a character")));
    left && right
}

/// `Searcher`: runs the regular expression from match to match, skipping matches that are not whole words
/// and stepping over empty ones.
struct Searcher<'a> {
    data: &'a SearchData,
    last_index: usize,
    prev: Option<Range<usize>>,
}

type Groups = Vec<Option<Range<usize>>>;

impl<'a> Searcher<'a> {
    fn new(data: &'a SearchData) -> Self {
        Self { data, last_index: 0, prev: None }
    }

    fn reset(&mut self, last_index: usize) {
        self.last_index = last_index;
        self.prev = None;
    }

    fn next(&mut self, text: &str) -> Option<Groups> {
        loop {
            if self.prev.as_ref().is_some_and(|p| p.end == text.len()) {
                // Reached the end of the text.
                return None;
            }
            let Some(m) = self.data.regex.exec_at(text, self.last_index) else {
                self.last_index = 0;
                return None;
            };
            let whole = m[0].clone().expect("the match");
            self.last_index = whole.end;
            if self.prev.as_ref() == Some(&whole) {
                if whole.is_empty() {
                    // An empty match does not move on by itself: step over a character.
                    self.last_index += text[self.last_index.min(text.len())..].chars().next().map_or(1, char::len_utf8);
                    continue;
                }
                // The same range twice.
                return None;
            }
            self.prev = Some(whole.clone());
            if self.data.words.as_ref().is_none_or(|w| is_valid_match(w, text, whole)) {
                return Some(m);
            }
        }
    }
}

fn captures(text: &str, groups: &Groups, capture: bool) -> Option<Vec<Option<String>>> {
    capture.then(|| groups.iter().map(|g| g.clone().map(|r| text[r].to_string())).collect())
}

/// Lines `first..=last` of `tree` joined by `\n`, from `start` on the first line to `end` on the last, and
/// where each line starts in that text.
struct Joined {
    text: String,
    starts: Vec<usize>,
    first: Position,
}

impl Joined {
    fn new(tree: &PieceTree, range: TextRange) -> Self {
        let mut text = String::new();
        let mut starts = Vec::new();
        for line in range.start.line..=range.end.line {
            if line > range.start.line {
                text.push('\n');
            }
            starts.push(text.len());
            let content = tree.line(line);
            let from = if line == range.start.line { range.start.column.min(content.len()) } else { 0 };
            let to = if line == range.end.line { range.end.column.min(content.len()) } else { content.len() };
            text.push_str(&content[from..to.max(from)]);
        }
        Self { text, starts, first: range.start }
    }

    fn position(&self, offset: usize) -> Position {
        let i = self.starts.partition_point(|&s| s <= offset) - 1;
        let column = offset - self.starts[i] + if i == 0 { self.first.column } else { 0 };
        Position::new(self.first.line + i, column)
    }

    fn found(&self, groups: &Groups, capture: bool) -> FindMatch {
        let whole = groups[0].clone().expect("the match");
        FindMatch {
            range: TextRange::new(self.position(whole.start), self.position(whole.end)),
            matches: captures(&self.text, groups, capture),
        }
    }
}

fn end_of(tree: &PieceTree) -> Position {
    let last = tree.line_count() - 1;
    Position::new(last, tree.line_range(last).len())
}

/// `findMatches`: the matches in `range`, at most `limit`.
pub fn find_matches(
    tree: &PieceTree,
    params: &SearchParams,
    range: TextRange,
    capture: bool,
    limit: usize,
) -> Vec<FindMatch> {
    let Some(data) = params.parse() else { return Vec::new() };
    if data.multiline {
        return matches_multiline(tree, range, &mut Searcher::new(&data), capture, limit);
    }
    matches_line_by_line(tree, &data, range, capture, limit)
}

/// `_doFindMatchesLineByLine`: each line searched alone, the first from `range`'s start, the last up to its end.
fn matches_line_by_line(
    tree: &PieceTree,
    data: &SearchData,
    range: TextRange,
    capture: bool,
    limit: usize,
) -> Vec<FindMatch> {
    let mut result = Vec::new();
    let last = range.end.line;
    for line in range.start.line..=last {
        if result.len() >= limit {
            break;
        }
        let content = tree.line(line);
        let from = if line == range.start.line { range.start.column.min(content.len()) } else { 0 };
        let to = if line == last { range.end.column.min(content.len()) } else { content.len() };
        matches_in_line(data, &content[from..to.max(from)], line, from, &mut result, capture, limit);
    }
    result
}

fn matches_multiline(
    tree: &PieceTree,
    range: TextRange,
    searcher: &mut Searcher,
    capture: bool,
    limit: usize,
) -> Vec<FindMatch> {
    let joined = Joined::new(tree, range);
    let mut result = Vec::new();
    searcher.reset(0);
    while let Some(m) = searcher.next(&joined.text) {
        result.push(joined.found(&m, capture));
        if result.len() >= limit {
            break;
        }
    }
    result
}

/// `_findMatchesInLine`: `text` is the part of line `line` from byte `delta`.
fn matches_in_line(
    data: &SearchData,
    text: &str,
    line: usize,
    delta: usize,
    result: &mut Vec<FindMatch>,
    capture: bool,
    limit: usize,
) {
    let range =
        |r: Range<usize>| TextRange::new(Position::new(line, r.start + delta), Position::new(line, r.end + delta));
    if let (false, Some(search)) = (capture, &data.simple) {
        let mut from = 0;
        while let Some(i) = text.get(from..).and_then(|t| t.find(search.as_str())) {
            let at = from + i;
            let m = at..at + search.len();
            from = m.end;
            if data.words.as_ref().is_none_or(|w| is_valid_match(w, text, m.clone())) {
                result.push(FindMatch { range: range(m), matches: None });
                if result.len() >= limit {
                    return;
                }
            }
        }
        return;
    }
    let mut searcher = Searcher::new(data);
    while let Some(m) = searcher.next(text) {
        let whole = m[0].clone().expect("the match");
        result.push(FindMatch { range: range(whole), matches: captures(text, &m, capture) });
        if result.len() >= limit {
            return;
        }
    }
}

/// `findNextMatch` (of the model): the first match at `start` or after, wrapping around to the top.
pub fn find_next_match(tree: &PieceTree, params: &SearchParams, start: Position, capture: bool) -> Option<FindMatch> {
    let data = params.parse()?;
    if !params.is_regex && !params.search.contains('\n') {
        // The model's own way for plain text (`TextModel.findNextMatch`): from `start` to the end, then from the
        // top to the end of `start`'s line. The first part starts at `start`, as at the start of a line.
        let first = |range| matches_line_by_line(tree, &data, range, capture, 1).into_iter().next();
        let line_end = Position::new(start.line, tree.line_range(start.line).len());
        return first(TextRange::new(start, end_of(tree)))
            .or_else(|| first(TextRange::new(Position::new(0, 0), line_end)));
    }
    let mut searcher = Searcher::new(&data);
    if data.multiline {
        return next_multiline(tree, start, &mut searcher, capture);
    }
    let count = tree.line_count();
    let first_in_line = |searcher: &mut Searcher, line: usize, from: usize| {
        let text = tree.line(line);
        searcher.reset(from);
        searcher.next(&text).map(|m| {
            let whole = m[0].clone().expect("the match");
            FindMatch {
                range: TextRange::new(Position::new(line, whole.start), Position::new(line, whole.end)),
                matches: captures(&text, &m, capture),
            }
        })
    };
    if let Some(m) = first_in_line(&mut searcher, start.line, start.column) {
        return Some(m);
    }
    (1..=count).find_map(|i| first_in_line(&mut searcher, (start.line + i) % count, 0))
}

fn next_multiline(tree: &PieceTree, start: Position, searcher: &mut Searcher, capture: bool) -> Option<FindMatch> {
    let joined = Joined::new(tree, TextRange::new(Position::new(start.line, 0), end_of(tree)));
    searcher.reset(start.column);
    if let Some(m) = searcher.next(&joined.text) {
        return Some(joined.found(&m, capture));
    }
    if start != Position::new(0, 0) {
        // Again from the top.
        return next_multiline(tree, Position::new(0, 0), searcher, capture);
    }
    None
}

/// `findPreviousMatch`: the last match before `start`, wrapping around to the bottom.
pub fn find_previous_match(
    tree: &PieceTree,
    params: &SearchParams,
    start: Position,
    capture: bool,
) -> Option<FindMatch> {
    let data = params.parse()?;
    let mut searcher = Searcher::new(&data);
    if data.multiline {
        return previous_multiline(tree, start, &mut searcher, capture);
    }
    let count = tree.line_count();
    let last_in_line = |searcher: &mut Searcher, line: usize, text: &str| {
        let mut best = None;
        searcher.reset(0);
        while let Some(m) = searcher.next(text) {
            let whole = m[0].clone().expect("the match");
            best = Some(FindMatch {
                range: TextRange::new(Position::new(line, whole.start), Position::new(line, whole.end)),
                matches: captures(text, &m, capture),
            });
        }
        best
    };
    let line = tree.line(start.line);
    if let Some(m) = last_in_line(&mut searcher, start.line, &line[..start.column.min(line.len())]) {
        return Some(m);
    }
    (1..=count).find_map(|i| {
        let index = (count + start.line - i) % count;
        last_in_line(&mut searcher, index, &tree.line(index))
    })
}

fn previous_multiline(tree: &PieceTree, start: Position, searcher: &mut Searcher, capture: bool) -> Option<FindMatch> {
    let matches =
        matches_multiline(tree, TextRange::new(Position::new(0, 0), start), searcher, capture, 10 * LIMIT_FIND_COUNT);
    if let Some(last) = matches.into_iter().last() {
        return Some(last);
    }
    let end = end_of(tree);
    if start != end {
        // Again with the whole text.
        return previous_multiline(tree, end, searcher, capture);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(text: &str) -> PieceTree {
        PieceTree::from_chunks(vec![text.to_string()])
    }

    fn all(text: &str, params: &SearchParams) -> Vec<(usize, usize, usize, usize)> {
        let t = tree(text);
        find_matches(&t, params, TextRange::new(Position::new(0, 0), end_of(&t)), false, LIMIT_FIND_COUNT)
            .into_iter()
            .map(|m| (m.range.start.line, m.range.start.column, m.range.end.line, m.range.end.column))
            .collect()
    }

    #[test]
    fn plain_case_and_words() {
        let p = |s: &str, case, words: Option<&str>| SearchParams::new(s, false, case, words);
        assert_eq!(all("foo Foo\nfoobar", &p("foo", false, None)), [(0, 0, 0, 3), (0, 4, 0, 7), (1, 0, 1, 3)]);
        assert_eq!(all("foo Foo\nfoobar", &p("foo", true, None)), [(0, 0, 0, 3), (1, 0, 1, 3)]);
        let words = Some(crate::cursor::USUAL_WORD_SEPARATORS);
        assert_eq!(all("foo Foo\nfoobar", &p("foo", false, words)), [(0, 0, 0, 3), (0, 4, 0, 7)]);
        assert_eq!(all("a.b", &p(".", false, None)), [(0, 1, 0, 2)], "not a pattern");
    }

    #[test]
    fn regex_across_lines_and_empty_matches() {
        let r = |s: &str| SearchParams::new(s, true, false, None);
        assert_eq!(all("ab\r\ncd", &r("b\\nc")), [(0, 1, 1, 1)]);
        assert_eq!(all("ab\ncd", &r("^")), [(0, 0, 0, 0), (1, 0, 1, 0)]);
        assert_eq!(all("é😀", &r("")), Vec::<(usize, usize, usize, usize)>::new(), "empty string finds nothing");
        assert_eq!(all("é😀", &r("x*")), [(0, 0, 0, 0), (0, 2, 0, 2), (0, 6, 0, 6)]);
        assert!(all("a", &r("(")).is_empty(), "invalid pattern");
    }

    #[test]
    fn next_and_previous_wrap() {
        let t = tree("x1\nx2\nx3");
        let p = SearchParams::new("x\\d", true, true, None);
        let next = |l, c| find_next_match(&t, &p, Position::new(l, c), false).map(|m| m.range.start);
        let prev = |l, c| find_previous_match(&t, &p, Position::new(l, c), false).map(|m| m.range.start);
        assert_eq!(next(0, 1), Some(Position::new(1, 0)));
        assert_eq!(next(2, 1), Some(Position::new(0, 0)));
        assert_eq!(prev(1, 0), Some(Position::new(0, 0)));
        assert_eq!(prev(0, 0), Some(Position::new(2, 0)));
        let m = find_next_match(&t, &SearchParams::new("x(\\d)", true, true, None), Position::new(0, 0), true);
        assert_eq!(m.unwrap().matches, Some(vec![Some("x1".into()), Some("1".into())]));
    }
}
