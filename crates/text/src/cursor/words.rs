//! Word navigation (`cursor/cursorWordOperations.ts`). A word is a run of regular characters or a run of word
//! separators; spaces and tabs end both. VS Code walks UTF-16 code units, which here are the characters of the
//! line: classes only change between characters, so the words are the same.

use super::chars::{CharClass, WordClassifier};
use super::state::Lines;
use crate::Position;

/// Where word navigation stops.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WordNavigation {
    /// At the start of words.
    WordStart,
    /// At the start of words, but a single separator between two words is skipped (Ctrl+Left).
    WordStartFast,
    /// At the end of words (Ctrl+Right).
    WordEnd,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WordType {
    Regular,
    Separator,
}

/// A word on a line: byte range, kind, and the class of the character that ended it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Word {
    pub start: usize,
    pub end: usize,
    pub kind: WordType,
    pub next_class: CharClass,
}

impl Word {
    /// One UTF-16 code unit long, as VS Code measures it.
    fn is_one_unit(&self, line: &str) -> bool {
        line[self.start..self.end].encode_utf16().count() == 1
    }
}

fn word_type_of(class: CharClass) -> Option<WordType> {
    match class {
        CharClass::Regular => Some(WordType::Regular),
        CharClass::WordSeparator => Some(WordType::Separator),
        CharClass::Whitespace => None,
    }
}

/// Where the word of type `kind` starting at byte `from` ends.
fn end_of_word(line: &str, ws: &WordClassifier, kind: WordType, from: usize) -> usize {
    for (i, c) in line[from..].char_indices() {
        let class = ws.get(c);
        if word_type_of(class) != Some(kind) {
            return from + i;
        }
    }
    line.len()
}

/// Where the word of type `kind` that holds the character ending at byte `to` starts.
fn start_of_word(line: &str, ws: &WordClassifier, kind: WordType, to: usize) -> usize {
    for (i, c) in line[..to].char_indices().rev() {
        let class = ws.get(c);
        if word_type_of(class) != Some(kind) {
            return i + c.len_utf8();
        }
    }
    0
}

/// The last word that starts before byte `column` (`_findPreviousWordOnLine`).
pub(crate) fn previous_word(line: &str, ws: &WordClassifier, column: usize) -> Option<Word> {
    let mut kind: Option<WordType> = None;
    for (i, c) in line[..column].char_indices().rev() {
        let class = ws.get(c);
        let after = i + c.len_utf8();
        match (kind, word_type_of(class)) {
            (Some(k), new) if new != Some(k) => {
                let end = end_of_word(line, ws, k, after);
                return Some(Word { start: after, end, kind: k, next_class: class });
            }
            (None, new) => kind = new,
            _ => {}
        }
    }
    kind.map(|k| Word { start: 0, end: end_of_word(line, ws, k, 0), kind: k, next_class: CharClass::Whitespace })
}

/// The first word that ends after byte `column` (`_findNextWordOnLine`).
pub(crate) fn next_word(line: &str, ws: &WordClassifier, column: usize) -> Option<Word> {
    let mut kind: Option<WordType> = None;
    for (i, c) in line[column..].char_indices() {
        let class = ws.get(c);
        let at = column + i;
        match (kind, word_type_of(class)) {
            (Some(k), new) if new != Some(k) => {
                let start = start_of_word(line, ws, k, at);
                return Some(Word { start, end: at, kind: k, next_class: class });
            }
            (None, new) => kind = new,
            _ => {}
        }
    }
    kind.map(|k| Word {
        start: start_of_word(line, ws, k, line.len()),
        end: line.len(),
        kind: k,
        next_class: CharClass::Whitespace,
    })
}

/// Ctrl+Left and its variants. `multi_cursor`: with several cursors, `WordStartFast` stops at every word start,
/// so the cursors stay in step.
pub fn move_word_left(
    lines: &Lines,
    ws: &WordClassifier,
    p: Position,
    nav: WordNavigation,
    multi_cursor: bool,
) -> Position {
    let (mut line_no, mut column) = (p.line, p.column);
    if column == 0 && line_no > 0 {
        line_no -= 1;
        column = lines.max_column(line_no);
    }
    let line = lines.get(line_no);
    let mut prev = previous_word(&line, ws, column);
    let at = |column| Position::new(line_no, column);
    match nav {
        WordNavigation::WordStart => at(prev.map_or(0, |w| w.start)),
        WordNavigation::WordStartFast => {
            if let Some(w) = prev
                && !multi_cursor
                && w.kind == WordType::Separator
                && w.is_one_unit(&line)
                && w.next_class == CharClass::Regular
            {
                prev = previous_word(&line, ws, w.start);
            }
            at(prev.map_or(0, |w| w.start))
        }
        WordNavigation::WordEnd => {
            if let Some(w) = prev
                && column <= w.end
            {
                prev = previous_word(&line, ws, w.start);
            }
            at(prev.map_or(0, |w| w.end))
        }
    }
}

/// Ctrl+Right and its variants.
pub fn move_word_right(lines: &Lines, ws: &WordClassifier, p: Position, nav: WordNavigation) -> Position {
    let (mut line_no, mut column) = (p.line, p.column);
    let mut moved_down = false;
    if column == lines.max_column(line_no) && line_no + 1 < lines.count() {
        moved_down = true;
        line_no += 1;
        column = 0;
    }
    let line = lines.get(line_no);
    let mut next = next_word(&line, ws, column);
    let column = match nav {
        WordNavigation::WordEnd => {
            if let Some(w) = next
                && w.kind == WordType::Separator
                && w.is_one_unit(&line)
                && w.next_class == CharClass::Regular
            {
                next = next_word(&line, ws, w.end);
            }
            next.map_or(line.len(), |w| w.end)
        }
        WordNavigation::WordStart | WordNavigation::WordStartFast => {
            if let Some(w) = next
                && !moved_down
                && column >= w.start
            {
                next = next_word(&line, ws, w.end);
            }
            next.map_or(line.len(), |w| w.start)
        }
    };
    Position::new(line_no, column)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_on_a_line() {
        let ws = WordClassifier::default();
        let line = "  foo.bar  (x)";
        let w = previous_word(line, &ws, 9).unwrap();
        assert_eq!((w.start, w.end, w.kind), (6, 9, WordType::Regular));
        assert_eq!(w.next_class, CharClass::WordSeparator);
        let w = next_word(line, &ws, 0).unwrap();
        assert_eq!((w.start, w.end, w.kind), (2, 5, WordType::Regular));
        let w = next_word(line, &ws, 9).unwrap();
        assert_eq!((w.start, w.end, w.kind), (11, 12, WordType::Separator));
        assert!(previous_word(line, &ws, 2).is_none());
    }
}
