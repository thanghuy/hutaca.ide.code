//! Line commands for the code editor: indent and outdent a selection, a new
//! line that keeps the indentation, toggle comments, move, duplicate and
//! delete lines. Pure functions of the text and a selection, so the editor
//! stays a thin layer over them.
//!
//! Selections are in char indices (what egui's cursor counts); the work is
//! done on byte offsets inside.

use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Selection {
    pub anchor: usize,
    pub cursor: usize,
}

impl Selection {
    pub fn new(anchor: usize, cursor: usize) -> Self {
        Self { anchor, cursor }
    }

    pub fn caret(at: usize) -> Self {
        Self { anchor: at, cursor: at }
    }
}

/// The text after a command, and where the selection is in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub text: String,
    pub selection: Selection,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// Tab: indent the selected lines, or insert indentation at the caret.
    Indent,
    /// Shift+Tab: remove one level of indentation from the selected lines.
    Outdent,
    /// Enter: a new line indented like this one, one more level after `{ ( [`.
    Newline,
    /// Ctrl+/: comment or uncomment the selected lines.
    ToggleComment,
    MoveUp,
    MoveDown,
    DuplicateUp,
    DuplicateDown,
    DeleteLines,
    /// Ctrl+]: indent the lines (even with no selection).
    IndentLines,
    /// Ctrl+Enter / Ctrl+Shift+Enter: a new indented line below / above, wherever the caret is.
    InsertLineBelow,
    InsertLineAbove,
    /// Ctrl+L: select the line; again, the next one too.
    SelectLine,
}

#[derive(Clone, Copy, Debug)]
pub struct Options<'a> {
    /// One level of indentation: `"\t"` or some spaces.
    pub indent: &'a str,
    /// The comment tokens of the language, see [`crate::Language::comment`].
    pub comment: Option<(&'a str, Option<&'a str>)>,
}

/// Runs `command`; `None` when it changes nothing (first line moved up, no
/// comment syntax, nothing to outdent…).
pub fn apply(command: Command, text: &str, selection: Selection, options: Options<'_>) -> Option<Edit> {
    let a = byte_of(text, selection.anchor);
    let c = byte_of(text, selection.cursor);
    let (out, points) = match command {
        Command::Indent => indent(text, [a, c], options.indent),
        Command::Outdent => outdent(text, [a, c], options.indent)?,
        Command::Newline => newline(text, [a, c], options.indent),
        Command::ToggleComment => toggle_comment(text, [a, c], options.comment?)?,
        Command::MoveUp => move_lines(text, [a, c], true)?,
        Command::MoveDown => move_lines(text, [a, c], false)?,
        Command::DuplicateUp => duplicate(text, [a, c], true),
        Command::DuplicateDown => duplicate(text, [a, c], false),
        Command::DeleteLines => delete_lines(text, [a, c]),
        Command::IndentLines => indent_lines(text, [a, c], options.indent),
        Command::InsertLineBelow => insert_line(text, [a, c], options.indent, false),
        Command::InsertLineAbove => insert_line(text, [a, c], options.indent, true),
        Command::SelectLine => select_line(text, [a, c])?,
    };
    let selection = Selection::new(char_of(&out, points[0]), char_of(&out, points[1]));
    Some(Edit { text: out, selection })
}

/// The indentation a file uses: a tab, or the most common step of spaces
/// between lines (4 when the file doesn't say).
pub fn detect_indent(text: &str) -> String {
    let (mut tabs, mut spaced) = (0, 0);
    let mut steps = [0usize; 9];
    let mut previous = 0;
    for line in text.lines().take(2000) {
        if line.trim().is_empty() {
            continue;
        }
        if line.starts_with('\t') {
            tabs += 1;
            previous = 0;
            continue;
        }
        let n = line.bytes().take_while(|b| *b == b' ').count();
        if n > 0 {
            spaced += 1;
        }
        let step = n.abs_diff(previous);
        if (2..=8).contains(&step) {
            steps[step] += 1;
        }
        previous = n;
    }
    if tabs > spaced {
        return "\t".into();
    }
    let mut width = 4;
    for w in [2, 8] {
        if steps[w] > steps[width] {
            width = w;
        }
    }
    " ".repeat(width)
}

/// The line break a file uses.
pub fn line_break(text: &str) -> &'static str {
    if text.contains("\r\n") { "\r\n" } else { "\n" }
}

// ----- Lines -------------------------------------------------------------------

/// A line as byte offsets: its content is `start..end` (without `\r\n`), the
/// next line starts at `next` (`== end` on the last line).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Line {
    start: usize,
    end: usize,
    next: usize,
}

impl Line {
    fn has_break(&self) -> bool {
        self.next > self.end
    }
}

fn line_at(text: &str, b: usize) -> Line {
    let start = text[..b].rfind('\n').map_or(0, |i| i + 1);
    match text[b..].find('\n') {
        Some(i) => {
            let n = b + i;
            let end = if n > start && text.as_bytes()[n - 1] == b'\r' { n - 1 } else { n };
            Line { start, end, next: n + 1 }
        }
        None => Line { start, end: text.len(), next: text.len() },
    }
}

/// The lines a selection touches. A selection that ends at the very start of
/// a line doesn't include that line.
fn block(text: &str, points: [usize; 2]) -> Vec<Line> {
    let (s, mut e) = (points[0].min(points[1]), points[0].max(points[1]));
    if e > s && text.as_bytes()[e - 1] == b'\n' {
        e -= 1;
    }
    let mut line = line_at(text, s);
    let mut lines = vec![line];
    while line.has_break() && line.next <= e {
        line = line_at(text, line.next);
        lines.push(line);
    }
    lines
}

fn byte_of(text: &str, ch: usize) -> usize {
    text.char_indices().nth(ch).map_or(text.len(), |(b, _)| b)
}

fn char_of(text: &str, b: usize) -> usize {
    text[..b.min(text.len())].chars().count()
}

/// Applies sorted, non-overlapping replacements. Points move with the text
/// around them; a point exactly where text is inserted stays before it.
fn replace(text: &str, reps: &[(Range<usize>, String)], points: [usize; 2]) -> (String, [usize; 2]) {
    let mut out = String::with_capacity(text.len() + 16 * reps.len());
    let mut last = 0;
    for (r, s) in reps {
        out.push_str(&text[last..r.start]);
        out.push_str(s);
        last = r.end;
    }
    out.push_str(&text[last..]);
    let map = |x: usize| {
        let mut delta = 0isize;
        for (r, s) in reps {
            if r.end < x || (r.end == x && !r.is_empty()) {
                delta += s.len() as isize - r.len() as isize;
            } else if r.start < x {
                // Inside removed text: to where it was.
                return (r.start as isize + delta) as usize;
            } else {
                break;
            }
        }
        (x as isize + delta) as usize
    };
    (out, [map(points[0]), map(points[1])])
}

fn is_space(c: char) -> bool {
    c == ' ' || c == '\t'
}

// ----- Commands ----------------------------------------------------------------

fn indent(text: &str, points: [usize; 2], unit: &str) -> (String, [usize; 2]) {
    let (s, e) = (points[0].min(points[1]), points[0].max(points[1]));
    if !text[s..e].contains('\n') {
        // Within a line: replace the selection with indentation to the next stop.
        let ins = if unit.starts_with('\t') {
            "\t".to_string()
        } else {
            let column = text[line_at(text, s).start..s].chars().count();
            " ".repeat(unit.len() - column % unit.len())
        };
        let caret = s + ins.len();
        return (format!("{}{ins}{}", &text[..s], &text[e..]), [caret, caret]);
    }
    indent_lines(text, points, unit)
}

fn indent_lines(text: &str, points: [usize; 2], unit: &str) -> (String, [usize; 2]) {
    let lines = block(text, points);
    if let [line] = lines[..] {
        // One line: the caret stays with the text it was on.
        let out = format!("{}{unit}{}", &text[..line.start], &text[line.start..]);
        return (out, points.map(|p| p + unit.len()));
    }
    let reps: Vec<_> =
        lines.into_iter().filter(|l| l.end > l.start).map(|l| (l.start..l.start, unit.to_string())).collect();
    replace(text, &reps, points)
}

fn insert_line(text: &str, points: [usize; 2], unit: &str, above: bool) -> (String, [usize; 2]) {
    let lines = block(text, points);
    let line = if above { lines[0] } else { lines[lines.len() - 1] };
    let content = &text[line.start..line.end];
    let mut indent: String = content.chars().take_while(|c| is_space(*c)).collect();
    if !above && matches!(content.trim_end().chars().last(), Some('{' | '(' | '[')) {
        indent.push_str(unit);
    }
    let sep = line_break(text);
    let (at, ins, caret) = if above {
        (line.start, format!("{indent}{sep}"), line.start + indent.len())
    } else {
        (line.end, format!("{sep}{indent}"), line.end + sep.len() + indent.len())
    };
    (format!("{}{ins}{}", &text[..at], &text[at..]), [caret, caret])
}

fn select_line(text: &str, points: [usize; 2]) -> Option<(String, [usize; 2])> {
    let lines = block(text, points);
    let (first, last) = (lines[0], lines[lines.len() - 1]);
    let (s, e) = (points[0].min(points[1]), points[0].max(points[1]));
    let mut end = last.next;
    if s == first.start && e == last.next && e > s && last.has_break() {
        end = line_at(text, last.next).next; // already whole lines: one more
    }
    Some((text.to_string(), [first.start, end]))
}

fn outdent(text: &str, points: [usize; 2], unit: &str) -> Option<(String, [usize; 2])> {
    let width = if unit.starts_with('\t') { 4 } else { unit.len() };
    let reps: Vec<_> = block(text, points)
        .into_iter()
        .filter_map(|l| {
            let content = &text[l.start..l.end];
            let n = if content.starts_with('\t') {
                1
            } else {
                content.bytes().take_while(|b| *b == b' ').count().min(width)
            };
            (n > 0).then(|| (l.start..l.start + n, String::new()))
        })
        .collect();
    (!reps.is_empty()).then(|| replace(text, &reps, points))
}

fn newline(text: &str, points: [usize; 2], unit: &str) -> (String, [usize; 2]) {
    let (s, mut e) = (points[0].min(points[1]), points[0].max(points[1]));
    let line = line_at(text, s);
    let before = &text[line.start..s];
    let indent: String = before.chars().take_while(|c| is_space(*c)).collect();
    let opener = before.trim_end().chars().last();
    let after_line = &text[e..line_at(text, e).end];
    let closer = after_line.trim_start().chars().next();
    let opens = matches!(opener, Some('{' | '(' | '['));
    let closes = matches!((opener, closer), (Some('{'), Some('}')) | (Some('('), Some(')')) | (Some('['), Some(']')));
    let sep = line_break(text);
    let mut ins = format!("{sep}{indent}");
    if opens {
        ins.push_str(unit);
    }
    let caret = s + ins.len();
    if closes {
        // `{|}` → the brace goes on its own line below the caret's.
        ins.push_str(sep);
        ins.push_str(&indent);
        e += after_line.len() - after_line.trim_start().len();
    }
    (format!("{}{ins}{}", &text[..s], &text[e..]), [caret, caret])
}

fn toggle_comment(text: &str, points: [usize; 2], (open, close): (&str, Option<&str>)) -> Option<(String, [usize; 2])> {
    let lines: Vec<Line> =
        block(text, points).into_iter().filter(|l| !text[l.start..l.end].trim().is_empty()).collect();
    if lines.is_empty() {
        return None;
    }
    let commented = |l: &Line| {
        let t = text[l.start..l.end].trim();
        t.starts_with(open) && close.is_none_or(|c| t.ends_with(c) && t.len() >= open.len() + c.len())
    };
    let mut reps = Vec::new();
    if lines.iter().all(commented) {
        for l in &lines {
            let content = &text[l.start..l.end];
            let o_start = l.start + (content.len() - content.trim_start().len());
            let mut o_end = o_start + open.len();
            if o_end < l.end && text.as_bytes()[o_end] == b' ' {
                o_end += 1;
            }
            reps.push((o_start..o_end, String::new()));
            if let Some(c) = close {
                let c_end = l.start + content.trim_end().len();
                let mut c_start = (c_end - c.len()).max(o_end);
                if c_start > o_end && text.as_bytes()[c_start - 1] == b' ' {
                    c_start -= 1;
                }
                reps.push((c_start..c_end, String::new()));
            }
        }
    } else {
        // Comment out at the smallest indentation, so the markers line up.
        let column = lines
            .iter()
            .map(|l| text[l.start..l.end].len() - text[l.start..l.end].trim_start().len())
            .min()
            .unwrap_or(0);
        for l in &lines {
            reps.push((l.start + column..l.start + column, format!("{open} ")));
            if let Some(c) = close {
                let end = l.start + text[l.start..l.end].trim_end().len();
                reps.push((end..end, format!(" {c}")));
            }
        }
    }
    Some(replace(text, &reps, points))
}

/// The point as (line in `lines`, byte column), to put it back after the lines moved.
fn locate(lines: &[Line], x: usize) -> (usize, usize) {
    let last = lines.len() - 1;
    if x >= lines[last].next && lines[last].has_break() {
        // Just after the block (a selection of whole lines).
        return (last + 1, 0);
    }
    let i = lines.iter().rposition(|l| l.start <= x).unwrap_or(0);
    (i, x.saturating_sub(lines[i].start).min(lines[i].end - lines[i].start))
}

fn move_lines(text: &str, points: [usize; 2], up: bool) -> Option<(String, [usize; 2])> {
    let lines = block(text, points);
    let (first, last) = (lines[0], lines[lines.len() - 1]);
    let other = if up {
        if first.start == 0 {
            return None;
        }
        line_at(text, first.start - 1)
    } else {
        if !last.has_break() {
            return None;
        }
        line_at(text, last.next)
    };
    // The region's lines in their new order; each position keeps its own line
    // break, so a last line without one stays last.
    let mut region: Vec<Line> = lines.clone();
    if up {
        region.insert(0, other);
    } else {
        region.push(other);
    }
    let breaks: Vec<&str> = region.iter().map(|l| &text[l.end..l.next]).collect();
    let mut order: Vec<Line> = lines.clone();
    if up {
        order.push(other);
    } else {
        order.insert(0, other);
    }
    let start = region[0].start;
    let end = region[region.len() - 1].next;
    let mut out = String::with_capacity(text.len());
    out.push_str(&text[..start]);
    // Where each of the block's lines starts now, and where the block ends.
    let mut starts = Vec::new();
    let mut block_end = 0;
    for (k, (l, br)) in order.iter().zip(&breaks).enumerate() {
        let is_block = if up { k < lines.len() } else { k > 0 };
        if is_block {
            starts.push(out.len());
        }
        out.push_str(&text[l.start..l.end]);
        out.push_str(br);
        if is_block {
            block_end = out.len();
        }
    }
    out.push_str(&text[end..]);
    let map = |x: usize| match locate(&lines, x) {
        (i, _) if i == lines.len() => block_end,
        (i, col) => starts[i] + col,
    };
    Some((out, [map(points[0]), map(points[1])]))
}

fn duplicate(text: &str, points: [usize; 2], up: bool) -> (String, [usize; 2]) {
    let lines = block(text, points);
    let (first, last) = (lines[0], lines[lines.len() - 1]);
    let body = &text[first.start..last.end];
    let br = if last.has_break() { &text[last.end..last.next] } else { line_break(text) };
    if up {
        let out = format!("{}{body}{br}{}", &text[..first.start], &text[first.start..]);
        return (out, points);
    }
    let (at, ins, copy_start) = if last.has_break() {
        (last.next, format!("{body}{br}"), last.next)
    } else {
        (last.end, format!("{br}{body}"), last.end + br.len())
    };
    let out = format!("{}{ins}{}", &text[..at], &text[at..]);
    let map = |x: usize| x - first.start + copy_start;
    (out, [map(points[0]), map(points[1])])
}

fn delete_lines(text: &str, points: [usize; 2]) -> (String, [usize; 2]) {
    let lines = block(text, points);
    let (first, last) = (lines[0], lines[lines.len() - 1]);
    let column = text[line_at(text, points[1]).start..points[1]].chars().count();
    let (range, at) = if last.has_break() {
        (first.start..last.next, first.start)
    } else if first.start > 0 {
        let previous = line_at(text, first.start - 1);
        (previous.end..last.end, previous.start)
    } else {
        (0..last.end, 0)
    };
    let out = format!("{}{}", &text[..range.start], &text[range.end..]);
    let line = line_at(&out, at);
    let caret = out[line.start..line.end].char_indices().nth(column).map_or(line.end, |(b, _)| line.start + b);
    (out, [caret, caret])
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPACES: Options = Options { indent: "    ", comment: Some(("//", None)) };

    /// `|` marks the caret, `[`…`]` a selection (anchor at `[`).
    fn parse(marked: &str) -> (String, Selection) {
        let mut text = String::new();
        let (mut anchor, mut cursor) = (None, None);
        for c in marked.chars() {
            match c {
                '|' => cursor = Some(text.chars().count()),
                '[' => anchor = Some(text.chars().count()),
                ']' => cursor = Some(text.chars().count()),
                _ => text.push(c),
            }
        }
        let cursor = cursor.expect("a caret");
        (text, Selection::new(anchor.unwrap_or(cursor), cursor))
    }

    fn show(edit: &Edit) -> String {
        let Selection { anchor, cursor } = edit.selection;
        let mut out = String::new();
        for (i, c) in edit.text.chars().chain(std::iter::once('\0')).enumerate() {
            if anchor != cursor && i == anchor {
                out.push('[');
            }
            if i == cursor {
                out.push(if anchor == cursor { '|' } else { ']' });
            }
            if c != '\0' {
                out.push(c);
            }
        }
        out
    }

    fn run(command: Command, marked: &str, options: Options) -> Option<String> {
        let (text, sel) = parse(marked);
        apply(command, &text, sel, options).map(|e| show(&e))
    }

    fn ok(command: Command, marked: &str) -> String {
        run(command, marked, SPACES).expect("a change")
    }

    #[test]
    fn indents_and_outdents() {
        assert_eq!(ok(Command::Indent, "ab|c"), "ab  |c", "to the next tab stop");
        assert_eq!(ok(Command::Indent, "a[bc]d"), "a   |d", "a selection inside a line is replaced");
        assert_eq!(ok(Command::Indent, "[one\n\ntwo]\nthree"), "[    one\n\n    two]\nthree", "blank lines stay");
        assert_eq!(ok(Command::Indent, "o[ne\ntwo\n]three"), "    o[ne\n    two\n]three");
        let tabs = Options { indent: "\t", ..SPACES };
        assert_eq!(run(Command::Indent, "x\n[a\nb]", tabs).unwrap(), "x\n[\ta\n\tb]");
        assert_eq!(ok(Command::Outdent, "      a[b\n\tc\nd]"), "  a[b\nc\nd]");
        assert_eq!(run(Command::Outdent, "a|b", SPACES), None, "nothing to remove");
    }

    #[test]
    fn new_lines_keep_indentation() {
        assert_eq!(ok(Command::Newline, "    var x = 1;|"), "    var x = 1;\n    |");
        assert_eq!(ok(Command::Newline, "  if (a) {|"), "  if (a) {\n      |");
        assert_eq!(ok(Command::Newline, "  f() {|  }"), "  f() {\n      |\n  }");
        assert_eq!(ok(Command::Newline, "call(|)"), "call(\n    |\n)");
        assert_eq!(ok(Command::Newline, "  a[bc]d"), "  a\n  |d", "replaces the selection");
        assert_eq!(ok(Command::Newline, "  |x"), "  \n  |x", "inside the indentation");
        assert_eq!(ok(Command::Newline, "a\r\n  b|\r\n"), "a\r\n  b\r\n  |\r\n", "keeps CRLF");
    }

    #[test]
    fn toggles_comments() {
        assert_eq!(ok(Command::ToggleComment, "  a|b\n  c"), "  // a|b\n  c");
        assert_eq!(ok(Command::ToggleComment, "  // a|b\n  c"), "  a|b\n  c");
        assert_eq!(
            ok(Command::ToggleComment, "[    a\n\n  b]"),
            "[  //   a\n\n  // b]",
            "at the smallest indentation, blank lines skipped"
        );
        assert_eq!(ok(Command::ToggleComment, "[  // a\n  //b]"), "[  a\n  b]");
        assert_eq!(ok(Command::ToggleComment, "[// a\n  b]"), "[// // a\n//   b]", "a mixed block is commented");
        let html = Options { indent: "  ", comment: Some(("<!--", Some("-->"))) };
        assert_eq!(run(Command::ToggleComment, "  <b>|</b>", html).unwrap(), "  <!-- <b>|</b> -->");
        assert_eq!(run(Command::ToggleComment, "  <!-- <b>|</b> -->", html).unwrap(), "  <b>|</b>");
        let none = Options { indent: "  ", comment: None };
        assert_eq!(run(Command::ToggleComment, "a|", none), None);
        assert_eq!(run(Command::ToggleComment, "a\n|\nb", SPACES), None, "a blank line");
    }

    #[test]
    fn moves_lines() {
        assert_eq!(ok(Command::MoveUp, "a\nb|b\nc"), "b|b\na\nc");
        assert_eq!(ok(Command::MoveDown, "a\nb|b\nc"), "a\nc\nb|b");
        assert_eq!(ok(Command::MoveDown, "x[1\n2]\ny"), "y\nx[1\n2]");
        assert_eq!(ok(Command::MoveUp, "y\n[1\n2\n]z"), "[1\n2\n]y\nz", "whole lines stay selected");
        assert_eq!(run(Command::MoveUp, "a|\nb", SPACES), None);
        assert_eq!(run(Command::MoveDown, "a\nb|", SPACES), None);
        assert_eq!(ok(Command::MoveUp, "a\r\nb|"), "b|\r\na", "the last line keeps no break");
        assert_eq!(ok(Command::MoveDown, "đặt|\nx"), "x\nđặt|", "chars, not bytes");
    }

    #[test]
    fn duplicates_and_deletes_lines() {
        assert_eq!(ok(Command::DuplicateDown, "a\nb|\nc"), "a\nb\nb|\nc");
        assert_eq!(ok(Command::DuplicateDown, "a\nb|"), "a\nb\nb|");
        assert_eq!(ok(Command::DuplicateUp, "a\nb|\nc"), "a\nb|\nb\nc");
        assert_eq!(ok(Command::DuplicateDown, "[a\nb]"), "a\nb\n[a\nb]");
        assert_eq!(ok(Command::DeleteLines, "a\nbb|b\ncccc"), "a\ncc|cc", "keeps the column");
        assert_eq!(ok(Command::DeleteLines, "a\nb|"), "a|");
        assert_eq!(ok(Command::DeleteLines, "[a\nb]\nc"), "c|");
        assert_eq!(ok(Command::DeleteLines, "on|ly"), "|");
    }

    #[test]
    fn insert_select_and_indent_lines() {
        assert_eq!(ok(Command::InsertLineBelow, "  a|b\nc"), "  ab\n  |\nc");
        assert_eq!(ok(Command::InsertLineBelow, "  if (x) {|  "), "  if (x) {  \n      |");
        assert_eq!(ok(Command::InsertLineAbove, "a\n  b|c"), "a\n  |\n  bc");
        assert_eq!(ok(Command::SelectLine, "a\nb|b\nc"), "a\n[bb\n]c");
        assert_eq!(ok(Command::SelectLine, "a\n[bb\n]c\nd"), "a\n[bb\nc\n]d", "again: one more line");
        assert_eq!(ok(Command::SelectLine, "a\nb|"), "a\n[b]");
        assert_eq!(ok(Command::IndentLines, "|ab"), "    |ab", "the caret stays on its text");
        assert_eq!(ok(Command::IndentLines, "a|b"), "    a|b");
        assert_eq!(ok(Command::IndentLines, "[a\nb]"), "[    a\n    b]");
    }

    #[test]
    fn detects_indentation() {
        assert_eq!(detect_indent("class A {\n    void B() {\n        x();\n    }\n}\n"), "    ");
        assert_eq!(detect_indent("a:\n  b:\n    c: 1\n  d: 2\n"), "  ");
        assert_eq!(detect_indent("{\n\tx\n\t\ty\n}"), "\t");
        assert_eq!(detect_indent("no indentation"), "    ");
        assert_eq!(line_break("a\r\nb"), "\r\n");
    }
}
