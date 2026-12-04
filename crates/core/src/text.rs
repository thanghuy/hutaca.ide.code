//! Converting between byte offsets and (line, column) positions.

/// Start offsets of every line, for fast offset ↔ position conversion.
#[derive(Clone, Debug)]
pub struct LineIndex {
    starts: Vec<usize>,
    len: usize,
}

impl LineIndex {
    pub fn new(text: &str) -> Self {
        let mut starts = vec![0];
        starts.extend(text.bytes().enumerate().filter(|&(_, b)| b == b'\n').map(|(i, _)| i + 1));
        Self { starts, len: text.len() }
    }

    pub fn line_count(&self) -> usize {
        self.starts.len()
    }

    /// The 0-based line containing byte `offset`.
    pub fn line_of(&self, offset: usize) -> usize {
        match self.starts.binary_search(&offset) {
            Ok(line) => line,
            Err(next) => next - 1,
        }
    }

    pub fn line_start(&self, line: usize) -> usize {
        self.starts.get(line).copied().unwrap_or(self.len)
    }

    /// Byte range of a line, without its line break.
    pub fn line_range(&self, text: &str, line: usize) -> std::ops::Range<usize> {
        let start = self.line_start(line);
        let mut end = self.starts.get(line + 1).copied().unwrap_or(self.len);
        let bytes = text.as_bytes();
        while end > start && matches!(bytes[end - 1], b'\n' | b'\r') {
            end -= 1;
        }
        start..end
    }

    /// (line, column in chars), both 0-based.
    pub fn position(&self, text: &str, offset: usize) -> (usize, usize) {
        let offset = offset.min(self.len);
        let line = self.line_of(offset);
        let start = self.starts[line];
        (line, text[start..offset].chars().count())
    }

    /// Byte offset of (line, column in chars), clamped to the line.
    pub fn offset(&self, text: &str, line: usize, column: usize) -> usize {
        let range = self.line_range(text, line.min(self.starts.len() - 1));
        let line_text = &text[range.clone()];
        range.start + line_text.char_indices().nth(column).map(|(i, _)| i).unwrap_or(line_text.len())
    }
}

/// Column in UTF-16 code units (what LSP uses by default) for a column in chars.
pub fn utf16_column(line_text: &str, char_column: usize) -> usize {
    line_text.chars().take(char_column).map(char::len_utf16).sum()
}

/// Column in chars for a column in UTF-16 code units.
pub fn char_column_from_utf16(line_text: &str, utf16_column: usize) -> usize {
    let mut units = 0;
    for (i, c) in line_text.chars().enumerate() {
        if units >= utf16_column {
            return i;
        }
        units += c.len_utf16();
    }
    line_text.chars().count()
}

pub fn is_ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

/// The identifier under or just before byte `offset`, and its byte range.
pub fn word_at(text: &str, offset: usize) -> Option<(String, std::ops::Range<usize>)> {
    let offset = offset.min(text.len());
    let mut start = offset;
    for (i, c) in text[..offset].char_indices().rev() {
        if is_ident_char(c) {
            start = i;
        } else {
            break;
        }
    }
    let mut end = offset;
    for (i, c) in text[offset..].char_indices() {
        if is_ident_char(c) {
            end = offset + i + c.len_utf8();
        } else {
            break;
        }
    }
    if start == end {
        return None;
    }
    let word = &text[start..end];
    if word.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        return None;
    }
    Some((word.to_string(), start..end))
}

/// Where 0-based `lines` of `old` are in `new` after an edit, so breakpoints
/// and problems follow the code. Lines before and after the changed region
/// keep their place (shifted by the lines added or removed); a line inside a
/// changed region stays at the region's start, and duplicates are merged.
pub fn shift_lines(
    old: &str,
    new: &str,
    lines: &std::collections::BTreeSet<usize>,
) -> std::collections::BTreeSet<usize> {
    if old == new || lines.is_empty() {
        return lines.clone();
    }
    let a: Vec<&str> = old.split('\n').collect();
    let b: Vec<&str> = new.split('\n').collect();
    let prefix = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let max_suffix = a.len().min(b.len()) - prefix;
    let suffix = a.iter().rev().zip(b.iter().rev()).take(max_suffix).take_while(|(x, y)| x == y).count();
    let old_end = a.len() - suffix; // first unchanged line after the edit, in `old`
    let new_end = b.len() - suffix;
    lines
        .iter()
        .map(|&l| {
            if l < prefix {
                l
            } else if l >= old_end {
                l - old_end + new_end
            } else if l == prefix && prefix < new_end {
                // The edited line itself (typing inside it) keeps its breakpoint.
                prefix
            } else {
                prefix.min(b.len().saturating_sub(1))
            }
        })
        .collect()
}

/// Where 0-based `lines` of `old` are in `new` after a change that may touch
/// lines all over the file (formatting, a file rewritten on disk), where
/// [`shift_lines`] would pile them up. A line diff that ignores whitespace,
/// so a re-indented line is still the same line; a line in a rewritten block
/// keeps its offset in the block.
pub fn map_lines(old: &str, new: &str, lines: &std::collections::BTreeSet<usize>) -> std::collections::BTreeSet<usize> {
    if old == new || lines.is_empty() {
        return lines.clone();
    }
    let mapper = LineMapper::new(old, new);
    lines.iter().map(|&l| mapper.map(l)).collect()
}

/// The line diff behind [`map_lines`], to map several lines (breakpoints, the cursor) at once.
pub struct LineMapper {
    ops: Vec<(std::ops::Range<usize>, std::ops::Range<usize>)>,
    /// Each line without whitespace, old and new.
    old: Vec<String>,
    new: Vec<String>,
}

impl LineMapper {
    pub fn new(old: &str, new: &str) -> Self {
        let key = |text: &str| -> Vec<String> {
            text.split('\n').map(|l| l.chars().filter(|c| !c.is_whitespace()).collect()).collect()
        };
        let (a, b) = (key(old), key(new));
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(300);
        let ops = similar::capture_diff_slices_deadline(similar::Algorithm::Myers, &a, &b, Some(deadline))
            .iter()
            .map(|op| {
                let (_, old_range, new_range) = op.as_tag_tuple();
                (old_range, new_range)
            })
            .collect();
        Self { ops, old: a, new: b }
    }

    pub fn map(&self, line: usize) -> usize {
        let last = self.new.len().saturating_sub(1);
        for (old, new) in &self.ops {
            if !old.contains(&line) {
                continue;
            }
            if old.len() == new.len() || new.is_empty() {
                return (new.start + (line - old.start).min(new.len().saturating_sub(1))).min(last);
            }
            // A rewritten block (lines split or joined): the new line that
            // starts most like this one, else the same offset in the block.
            let key = &self.old[line];
            let common = |n: &String| key.chars().zip(n.chars()).take_while(|(x, y)| x == y).count();
            let best = new.clone().map(|j| (common(&self.new[j]), j)).max_by_key(|&(c, j)| (c, std::cmp::Reverse(j)));
            return match best {
                Some((c, j)) if c > 0 => j,
                _ => (new.start + (line - old.start).min(new.len() - 1)).min(last),
            };
        }
        line.min(last)
    }
}

/// Every match of `query` in `text`, as char ranges, at most `limit`.
/// Case-insensitive matching folds each char to its first lowercase char, so
/// char positions stay the same as in `text`.
pub fn find_all(text: &str, query: &str, case_sensitive: bool, limit: usize) -> Vec<std::ops::Range<usize>> {
    if query.is_empty() || query.contains('\n') {
        return Vec::new();
    }
    let fold = |s: &str| -> String { s.chars().map(|c| c.to_lowercase().next().unwrap_or(c)).collect() };
    let (hay, needle) = if case_sensitive { (text.to_owned(), query.to_owned()) } else { (fold(text), fold(query)) };
    let len = needle.chars().count();
    let mut out = Vec::new();
    // Byte offsets in `hay` to char offsets, counted forward as matches come.
    let (mut byte, mut ch) = (0, 0);
    let mut from = 0;
    while out.len() < limit {
        let Some(found) = hay[from..].find(&needle) else { break };
        let at = from + found;
        ch += hay[byte..at].chars().count();
        byte = at;
        out.push(ch..ch + len);
        from = at + needle.len();
    }
    out
}

/// `text` with each char range of `ranges` (sorted, not overlapping) replaced by `with`.
pub fn replace_ranges(text: &str, ranges: &[std::ops::Range<usize>], with: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut ranges = ranges.iter().peekable();
    let mut skip_until = None;
    for (i, c) in text.chars().enumerate() {
        if skip_until.is_some_and(|end| i < end) {
            continue;
        }
        skip_until = None;
        if let Some(r) = ranges.next_if(|r| r.start == i) {
            out.push_str(with);
            if r.end > i {
                skip_until = Some(r.end);
                continue;
            }
        }
        out.push(c);
    }
    if ranges.peek().is_some_and(|r| r.start >= text.chars().count()) {
        out.push_str(with);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_round_trip() {
        let text = "ab\nđặt x\r\n\nlast";
        let idx = LineIndex::new(text);
        assert_eq!(idx.line_count(), 4);
        let off = text.find('x').unwrap();
        assert_eq!(idx.position(text, off), (1, 4));
        assert_eq!(idx.offset(text, 1, 4), off);
        assert_eq!(&text[idx.line_range(text, 1)], "đặt x");
        assert_eq!(idx.offset(text, 2, 9), idx.line_start(2));
        assert_eq!(idx.position(text, text.len()), (3, 4));
    }

    #[test]
    fn utf16_columns() {
        let line = "a😀b";
        assert_eq!(utf16_column(line, 2), 3);
        assert_eq!(char_column_from_utf16(line, 3), 2);
        assert_eq!(char_column_from_utf16(line, 99), 3);
    }

    #[test]
    fn words() {
        let t = "var total = orders.Sum(o => o.Total);";
        let at = t.find("Sum").unwrap() + 1;
        assert_eq!(word_at(t, at).unwrap().0, "Sum");
        assert_eq!(word_at(t, t.find("orders").unwrap() + 6).unwrap().0, "orders");
        assert!(word_at(t, t.find(" = ").unwrap() + 1).is_none());
        assert!(word_at("x 42", 3).is_none());
    }

    #[test]
    fn breakpoints_follow_edits() {
        let set = |v: &[usize]| v.iter().copied().collect::<std::collections::BTreeSet<_>>();
        let old = "a\nb\nc\nd\n";
        // Two lines inserted above line 2 (c).
        assert_eq!(shift_lines(old, "a\nx\ny\nb\nc\nd\n", &set(&[0, 2, 3])), set(&[0, 4, 5]));
        // Line b removed: c moves up, a breakpoint on b stays where b was.
        assert_eq!(shift_lines(old, "a\nc\nd\n", &set(&[1, 2])), set(&[1]));
        // Typing inside a line keeps it.
        assert_eq!(shift_lines(old, "a\nbb\nc\nd\n", &set(&[1, 3])), set(&[1, 3]));
        // Same text: unchanged.
        assert_eq!(shift_lines(old, old, &set(&[2])), set(&[2]));
        // Everything deleted: clamps to line 0.
        assert_eq!(shift_lines(old, "", &set(&[3])), set(&[0]));
    }

    #[test]
    fn finds_in_text() {
        let text = "Đặt order\nORDER đặt order";
        assert_eq!(find_all(text, "order", true, 100), vec![4..9, 20..25]);
        assert_eq!(find_all(text, "order", false, 100), vec![4..9, 10..15, 20..25]);
        assert_eq!(find_all(text, "đặt", false, 100), vec![0..3, 16..19]);
        assert_eq!(find_all(text, "order", false, 2).len(), 2);
        assert!(find_all(text, "", false, 100).is_empty());
        assert_eq!(find_all("aaaa", "aa", true, 100), vec![0..2, 2..4], "no overlaps");
    }

    #[test]
    fn lines_follow_a_reformat() {
        let set = |v: &[usize]| v.iter().copied().collect::<std::collections::BTreeSet<_>>();
        let old = "class A {\nvoid B(){\nx=1;\n  y();\n}\n}\n";
        // Re-indented, a line split in two, spaces added: each line is still found.
        let new = "class A\n{\n    void B()\n    {\n        x = 1;\n        y();\n    }\n}\n";
        assert_eq!(map_lines(old, new, &set(&[1, 2, 3, 5])), set(&[2, 4, 5, 7]));
        assert_eq!(shift_lines(old, new, &set(&[2, 3])).len(), 1, "what map_lines fixes");
        // A deleted line maps to where it was; past the end clamps.
        assert_eq!(map_lines("a\nb\nc", "a\nc", &set(&[1, 2])), set(&[1]));
        assert_eq!(LineMapper::new("a\nb\nc", "a").map(2), 0);
    }

    #[test]
    fn replaces_ranges() {
        let text = "Đặt order, order đặt";
        let ranges = find_all(text, "order", false, 100);
        assert_eq!(replace_ranges(text, &ranges, "đơn"), "Đặt đơn, đơn đặt");
        assert_eq!(replace_ranges(text, &ranges[1..], ""), "Đặt order,  đặt");
        let end = std::slice::from_ref(&(2..2));
        assert_eq!(replace_ranges("ab", end, "!"), "ab!", "at the end");
        assert_eq!(replace_ranges("ab", &[], "!"), "ab");
    }
}
