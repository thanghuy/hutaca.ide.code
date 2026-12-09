//! Characters as VS Code's cursor sees them (`base/common/strings.ts`, `core/wordCharacterClassifier.ts`):
//! graphemes (what one press of an arrow key steps over), how many columns a character takes on screen, and
//! which characters make words.

use super::grapheme_table::GRAPHEME_BREAK;

/// VS Code's `GraphemeBreakType`, numbered as there.
mod kind {
    pub const OTHER: u8 = 0;
    pub const PREPEND: u8 = 1;
    pub const CR: u8 = 2;
    pub const LF: u8 = 3;
    pub const CONTROL: u8 = 4;
    pub const EXTEND: u8 = 5;
    pub const REGIONAL_INDICATOR: u8 = 6;
    pub const SPACING_MARK: u8 = 7;
    pub const L: u8 = 8;
    pub const V: u8 = 9;
    pub const T: u8 = 10;
    pub const LV: u8 = 11;
    pub const LVT: u8 = 12;
    pub const ZWJ: u8 = 13;
    pub const EXTENDED_PICTOGRAPHIC: u8 = 14;
}

fn break_type(c: char) -> u8 {
    let c = c as u32;
    if c < 32 {
        return match c {
            0x0a => kind::LF,
            0x0d => kind::CR,
            _ => kind::CONTROL,
        };
    }
    if c < 127 {
        return kind::OTHER;
    }
    match GRAPHEME_BREAK.binary_search_by(|&(first, last, _)| {
        if last < c {
            std::cmp::Ordering::Less
        } else if first > c {
            std::cmp::Ordering::Greater
        } else {
            std::cmp::Ordering::Equal
        }
    }) {
        Ok(i) => GRAPHEME_BREAK[i].2,
        Err(_) => kind::OTHER,
    }
}

/// VS Code's `breakBetweenGraphemeBreakType`: the rules of UAX #29, with GB11 and GB12/13 simplified (no state).
fn breaks_between(a: u8, b: u8) -> bool {
    use kind::*;
    if a == OTHER {
        return b != EXTEND && b != SPACING_MARK;
    }
    if a == CR && b == LF {
        return false; // GB3
    }
    if a == CONTROL || a == CR || a == LF {
        return true; // GB4
    }
    if b == CONTROL || b == CR || b == LF {
        return true; // GB5
    }
    if a == L && (b == L || b == V || b == LV || b == LVT) {
        return false; // GB6
    }
    if (a == LV || a == V) && (b == V || b == T) {
        return false; // GB7
    }
    if (a == LVT || a == T) && b == T {
        return false; // GB8
    }
    if b == EXTEND || b == ZWJ || b == SPACING_MARK {
        return false; // GB9, GB9a
    }
    if a == PREPEND {
        return false; // GB9b
    }
    if a == ZWJ && b == EXTENDED_PICTOGRAPHIC {
        return false; // GB11
    }
    if a == REGIONAL_INDICATOR && b == REGIONAL_INDICATOR {
        return false; // GB12, GB13
    }
    true
}

/// The length in bytes of the grapheme that starts at byte `at` of `s` (0 at the end).
pub fn next_grapheme_len(s: &str, at: usize) -> usize {
    let mut chars = s[at..].char_indices();
    let Some((_, first)) = chars.next() else { return 0 };
    let mut kind = break_type(first);
    for (i, c) in chars {
        let next = break_type(c);
        if breaks_between(kind, next) {
            return i;
        }
        kind = next;
    }
    s.len() - at
}

/// The length in bytes of the grapheme that ends at byte `at` of `s` (0 at the start).
pub fn prev_grapheme_len(s: &str, at: usize) -> usize {
    let mut chars = s[..at].char_indices().rev();
    let Some((mut start, last)) = chars.next() else { return 0 };
    let mut kind = break_type(last);
    for (i, c) in chars {
        let prev = break_type(c);
        if breaks_between(prev, kind) {
            break;
        }
        kind = prev;
        start = i;
    }
    at - start
}

/// The graphemes of `s` as byte ranges' ends, with the first character of each.
pub fn graphemes(s: &str) -> impl Iterator<Item = (char, usize)> + '_ {
    let mut at = 0;
    std::iter::from_fn(move || {
        let first = s[at..].chars().next()?;
        at += next_grapheme_len(s, at);
        Some((first, at))
    })
}

/// CJK and other characters drawn two columns wide (`isFullWidthCharacter`).
pub fn is_full_width(c: char) -> bool {
    matches!(c as u32, 0x2E80..=0xD7AF | 0xF900..=0xFAFF | 0xFF01..=0xFF5E | 0xFFE0..=0xFFE6)
}

/// VS Code's fast, imprecise test for emoji (`isEmojiImprecise`), also drawn two columns wide.
pub fn is_emoji_imprecise(c: char) -> bool {
    matches!(
        c as u32,
        0x1F1E6..=0x1F1FF
            | 8986
            | 8987
            | 9200
            | 9203
            | 9728..=10175
            | 11088
            | 11093
            | 127744..=128591
            | 128640..=128764
            | 128992..=129008
            | 129280..=129535
            | 129648..=129782
    )
}

fn is_emoji_modifier(c: char) -> bool {
    matches!(c as u32, 0x1F3FB..=0x1F3FF)
}

/// Where Backspace at byte `at` of `s` deletes back to (`getLeftDeleteOffset`): the last part of an emoji
/// sequence (with its modifiers and the joiner before it), or else one character. Not a whole grapheme:
/// backspace after `é` written as `e` and an accent takes away only the accent.
pub fn left_delete_offset(s: &str, at: usize) -> usize {
    if at == 0 {
        return 0;
    }
    let mut chars = s[..at].char_indices().rev().peekable();
    let (mut offset, mut c) = chars.next().unwrap();
    // Modifiers, variation selector 16 and the keycap mark go with the emoji before them.
    while is_emoji_modifier(c) || c == '\u{FE0F}' || c == '\u{20E3}' {
        match chars.next() {
            Some((i, prev)) => (offset, c) = (i, prev),
            None => return s[..at].char_indices().next_back().map_or(0, |(i, _)| i),
        }
    }
    if !is_emoji_imprecise(c) {
        return s[..at].char_indices().next_back().map_or(0, |(i, _)| i);
    }
    if let Some(&(i, '\u{200D}')) = chars.peek() {
        offset = i;
    }
    offset
}

/// What a character is to word navigation (`WordCharacterClass`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CharClass {
    Regular,
    Whitespace,
    WordSeparator,
}

/// The characters that separate words, as the editor's `wordSeparators` option gives them; space and tab are
/// whitespace, every other character is part of a word.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WordClassifier {
    ascii: [CharClass; 128],
    others: Vec<char>,
}

/// VS Code's default `wordSeparators`.
pub const USUAL_WORD_SEPARATORS: &str = "`~!@#$%^&*()-=+[{]}\\|;:'\",.<>/?";

impl WordClassifier {
    pub fn new(separators: &str) -> Self {
        let mut ascii = [CharClass::Regular; 128];
        let mut others = Vec::new();
        for c in separators.chars() {
            if c.is_ascii() {
                ascii[c as usize] = CharClass::WordSeparator;
            } else {
                others.push(c);
            }
        }
        ascii[b' ' as usize] = CharClass::Whitespace;
        ascii[b'\t' as usize] = CharClass::Whitespace;
        Self { ascii, others }
    }

    pub fn get(&self, c: char) -> CharClass {
        if c.is_ascii() {
            self.ascii[c as usize]
        } else if self.others.contains(&c) {
            CharClass::WordSeparator
        } else {
            CharClass::Regular
        }
    }
}

impl Default for WordClassifier {
    fn default() -> Self {
        Self::new(USUAL_WORD_SEPARATORS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split(s: &str) -> Vec<&str> {
        let mut out = Vec::new();
        let mut at = 0;
        for (_, end) in graphemes(s) {
            out.push(&s[at..end]);
            at = end;
        }
        out
    }

    #[test]
    fn graphemes_as_vscode_splits_them() {
        assert_eq!(split("ae\u{301}b"), ["a", "e\u{301}", "b"]);
        assert_eq!(split("👨‍👩‍👧x"), ["👨‍👩‍👧", "x"]);
        assert_eq!(split("🇻🇳🇺🇸"), ["🇻🇳🇺🇸"], "GB12/13 without state: all regional indicators stay together");
        assert_eq!(split("\r\n\n"), ["\r\n", "\n"]);
        assert_eq!(split("각"), ["각"]);
        let s = "x👍🏽y";
        assert_eq!(prev_grapheme_len(s, s.len() - 1), "👍🏽".len());
        assert_eq!(next_grapheme_len(s, 1), "👍🏽".len());
    }

    #[test]
    fn backspace_takes_the_last_part_of_an_emoji() {
        let s = "a👨‍👩‍👧";
        assert_eq!(left_delete_offset(s, s.len()), s.len() - "\u{200D}👧".len());
        assert_eq!(left_delete_offset("e\u{301}", 3), 1);
        assert_eq!(left_delete_offset("👍🏽", 8), 0);
        assert_eq!(left_delete_offset("\u{FE0F}", 3), 0);
    }
}
