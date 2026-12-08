//! JavaScript regular expressions, as language configurations write them (`new RegExp(pattern, flags)`),
//! run with `fancy-regex`. The pattern is rewritten so that it means what it means in JavaScript without the
//! `u` flag: `\w`, `\d`, `\b` are ASCII, `\s` is JavaScript's white space, `.` stops at any line terminator, a
//! `{` or `]` that does not start or close anything is a literal, and so on. With the `u` flag (find in the
//! editor) the pattern is read as JavaScript reads it then: `\u{1F600}` and `\p{L}` escapes, and a lone brace,
//! bracket or an unknown escape is an error.

use std::fmt;
use std::ops::Range;

/// A compiled JavaScript regular expression.
#[derive(Clone)]
pub struct JsRegex {
    source: String,
    flags: String,
    re: fancy_regex::Regex,
}

impl fmt::Debug for JsRegex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "/{}/{}", self.source, self.flags)
    }
}

impl PartialEq for JsRegex {
    fn eq(&self, other: &Self) -> bool {
        self.source == other.source && self.flags == other.flags
    }
}

impl Eq for JsRegex {}

/// Why a pattern could not be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegexError(pub String);

impl fmt::Display for RegexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for RegexError {}

const WORD: &str = "0-9A-Za-z_";
const DIGIT: &str = "0-9";
/// JavaScript's `\s`.
const SPACE: &str = r"\t\n\x0B\x0C\r \xA0\x{1680}\x{2000}-\x{200A}\x{2028}\x{2029}\x{202F}\x{205F}\x{3000}\x{FEFF}";

impl JsRegex {
    /// `new RegExp(pattern, flags)`. Of the flags, `i`, `m`, `s` and `u` change what matches; `g`, `y`, `d`
    /// and `v` are ignored (callers say where to search from).
    pub fn new(pattern: &str, flags: &str) -> Result<Self, RegexError> {
        let dot_all = flags.contains('s');
        let unicode = flags.contains('u');
        let mut out = String::new();
        if flags.contains('i') {
            out.push_str("(?i)");
        }
        if flags.contains('m') {
            out.push_str("(?m)");
        }
        translate(pattern, dot_all, unicode, &mut out)?;
        let re = fancy_regex::Regex::new(&out).map_err(|e| RegexError(format!("/{pattern}/{flags}: {e}")))?;
        Ok(Self { source: pattern.into(), flags: flags.into(), re })
    }

    /// `RegExp.prototype.test`: a match anywhere in `text`. A pattern that gives up (backtracking limit) does
    /// not match.
    pub fn test(&self, text: &str) -> bool {
        self.re.is_match(text).unwrap_or(false)
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    /// `exec` with `lastIndex` at byte `from`: the first match starting there or after, and its groups (`None`
    /// for a group that took no part). A pattern that gives up (backtracking limit) does not match.
    pub fn exec_at(&self, text: &str, from: usize) -> Option<Vec<Option<Range<usize>>>> {
        if from > text.len() {
            return None;
        }
        let caps = self.re.captures_from_pos(text, from).ok()??;
        Some(caps.iter().map(|m| m.map(|m| m.range())).collect())
    }
}

/// A character as a literal of the Rust syntax, outside or inside a class.
fn literal(c: char, out: &mut String) {
    if c.is_ascii_alphanumeric() || c == '_' || (!c.is_ascii() && !c.is_control()) || c == ' ' {
        out.push(c);
    } else if c.is_ascii_punctuation() {
        out.push('\\');
        out.push(c);
    } else {
        out.push_str(&format!("\\x{{{:X}}}", c as u32));
    }
}

/// A `{n}`, `{n,}` or `{n,m}` quantifier at the start of `rest`: its length.
fn quantifier_len(rest: &[char]) -> Option<usize> {
    let mut i = 1;
    let digits = |i: &mut usize| {
        let start = *i;
        while rest.get(*i).is_some_and(char::is_ascii_digit) {
            *i += 1;
        }
        *i > start
    };
    if !digits(&mut i) {
        return None;
    }
    if rest.get(i) == Some(&',') {
        i += 1;
        digits(&mut i);
    }
    (rest.get(i) == Some(&'}')).then_some(i + 1)
}

fn hex(chars: &[char]) -> Option<u32> {
    let s: String = chars.iter().collect();
    if s.chars().all(|c| c.is_ascii_hexdigit()) { u32::from_str_radix(&s, 16).ok() } else { None }
}

/// An escape that stands for one character, `\n` or `é`: the character and how many characters follow
/// the backslash.
fn char_escape(p: &[char], i: usize, in_class: bool) -> Option<(char, usize)> {
    let c = *p.get(i)?;
    let simple = match c {
        'n' => Some('\n'),
        'r' => Some('\r'),
        't' => Some('\t'),
        'v' => Some('\u{b}'),
        'f' => Some('\u{c}'),
        'b' if in_class => Some('\u{8}'),
        '0' if !p.get(i + 1).is_some_and(char::is_ascii_digit) => Some('\0'),
        _ => None,
    };
    if let Some(s) = simple {
        return Some((s, 1));
    }
    match c {
        'x' => p.get(i + 1..i + 3).and_then(hex).and_then(char::from_u32).map(|ch| (ch, 3)).or(Some(('x', 1))),
        'u' => {
            p.get(i + 1..i + 5).and_then(hex).map(|v| (char::from_u32(v).unwrap_or('\u{fffd}'), 5)).or(Some(('u', 1)))
        }
        'c' => match p.get(i + 1) {
            Some(l) if l.is_ascii_alphabetic() => Some((char::from_u32(*l as u32 % 32).expect("control"), 2)),
            _ => None,
        },
        _ if c.is_ascii_alphanumeric() => None,
        _ => Some((c, 1)),
    }
}

fn translate(pattern: &str, dot_all: bool, unicode: bool, out: &mut String) -> Result<(), RegexError> {
    let error = |what: &str| Err(RegexError(format!("/{pattern}/u: {what}")));
    let p: Vec<char> = pattern.chars().collect();
    let mut i = 0;
    while i < p.len() {
        let c = p[i];
        match c {
            '\\' => {
                let Some(&e) = p.get(i + 1) else {
                    return Err(RegexError(format!("/{pattern}/: \\ at end of pattern")));
                };
                match e {
                    'd' => out.push_str(&format!("[{DIGIT}]")),
                    'D' => out.push_str(&format!("[^{DIGIT}]")),
                    'w' => out.push_str(&format!("[{WORD}]")),
                    'W' => out.push_str(&format!("[^{WORD}]")),
                    's' => out.push_str(&format!("[{SPACE}]")),
                    'S' => out.push_str(&format!("[^{SPACE}]")),
                    'b' => out.push_str(&format!("(?:(?<=[{WORD}])(?![{WORD}])|(?<![{WORD}])(?=[{WORD}]))")),
                    'B' => out.push_str(&format!("(?:(?<=[{WORD}])(?=[{WORD}])|(?<![{WORD}])(?![{WORD}]))")),
                    'p' | 'P' if unicode => {
                        let n = property(&p, i + 1).ok_or_else(|| RegexError(format!("/{pattern}/u: bad \\{e}")))?;
                        out.extend(&p[i..i + 1 + n]);
                        i += 1 + n;
                        continue;
                    }
                    'k' if p.get(i + 2) == Some(&'<') => {
                        // A named back reference: `\k<name>` is also Rust's syntax.
                        let close = p[i + 3..].iter().position(|&c| c == '>').map(|k| i + 3 + k);
                        let Some(k) = close else { return Err(RegexError(format!("/{pattern}/: bad \\k"))) };
                        out.extend(&p[i..=k]);
                        i = k + 1;
                        continue;
                    }
                    'u' if unicode && p.get(i + 2) == Some(&'{') => {
                        let close = p[i + 3..].iter().position(|&c| c == '}').map(|k| i + 3 + k);
                        let ch = close.and_then(|k| hex(&p[i + 3..k])).and_then(char::from_u32);
                        let (Some(ch), Some(k)) = (ch, close) else { return error("bad \\u{...}") };
                        literal(ch, out);
                        i = k + 1;
                        continue;
                    }
                    '1'..='9' => {
                        let mut j = i + 1;
                        while p.get(j).is_some_and(char::is_ascii_digit) {
                            j += 1;
                        }
                        out.push('\\');
                        out.extend(&p[i + 1..j]);
                        i = j;
                        continue;
                    }
                    _ if unicode && e.is_ascii_punctuation() && !"^$\\.*+?()[]{}|/".contains(e) => {
                        return error(&format!("invalid escape \\{e}"));
                    }
                    _ => match char_escape(&p, i + 1, false) {
                        Some((_, 1)) if unicode && matches!(e, 'x' | 'u') => return error(&format!("bad \\{e}")),
                        Some((ch, n)) => {
                            literal(ch, out);
                            i += 1 + n;
                            continue;
                        }
                        // An unknown letter escape is the letter itself, or with `u` an error.
                        None if unicode => return error(&format!("invalid escape \\{e}")),
                        None => literal(e, out),
                    },
                }
                i += 2;
            }
            '[' => i = class(&p, i, unicode, out)?,
            '.' => {
                out.push_str(if dot_all { "(?s:.)" } else { r"[^\n\r\x{2028}\x{2029}]" });
                i += 1;
            }
            '{' => match quantifier_len(&p[i..]) {
                Some(n) => {
                    out.extend(&p[i..i + n]);
                    i += n;
                }
                None if unicode => return error("lone {"),
                None => {
                    out.push_str("\\{");
                    i += 1;
                }
            },
            '}' | ']' if unicode => return error(&format!("lone {c}")),
            '}' | ']' => {
                out.push('\\');
                out.push(c);
                i += 1;
            }
            '(' if p.get(i + 1) == Some(&'?')
                && p.get(i + 2) == Some(&'<')
                && !matches!(p.get(i + 3), Some('=' | '!')) =>
            {
                // A named group: `(?<name>` is also Rust's syntax.
                out.push_str("(?<");
                i += 3;
            }
            _ => {
                out.push(c);
                i += 1;
            }
        }
    }
    Ok(())
}

/// A `\p{...}` at `p[i] == 'p'`: how many characters it takes.
fn property(p: &[char], i: usize) -> Option<usize> {
    if p.get(i + 1) != Some(&'{') {
        return None;
    }
    let close = p[i + 2..].iter().position(|&c| c == '}')?;
    let name = &p[i + 2..i + 2 + close];
    (!name.is_empty() && name.iter().all(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '=')).then_some(close + 3)
}

/// One item of a character class.
enum Item {
    Char(char),
    /// A class escape (`\d`, `\S`...) written as Rust class content.
    Set(String),
}

/// A character class starting at `p[start] == '['`; returns the index after it.
fn class(p: &[char], start: usize, unicode: bool, out: &mut String) -> Result<usize, RegexError> {
    let mut i = start + 1;
    let negated = p.get(i) == Some(&'^');
    if negated {
        i += 1;
    }
    let mut items = Vec::new();
    loop {
        let Some(&c) = p.get(i) else {
            return Err(RegexError("unterminated character class".into()));
        };
        if c == ']' {
            i += 1;
            break;
        }
        if c == '\\' {
            let e = *p.get(i + 1).ok_or_else(|| RegexError("\\ at end of pattern".into()))?;
            let set = match e {
                'd' => Some(DIGIT.to_string()),
                'D' => Some(format!("[^{DIGIT}]")),
                'w' => Some(WORD.to_string()),
                'W' => Some(format!("[^{WORD}]")),
                's' => Some(SPACE.to_string()),
                'S' => Some(format!("[^{SPACE}]")),
                'p' | 'P' if unicode => {
                    let n = property(p, i + 1).ok_or_else(|| RegexError(format!("bad \\{e} in class")))?;
                    items.push(Item::Set(format!("[{}]", p[i..i + 1 + n].iter().collect::<String>())));
                    i += 1 + n;
                    continue;
                }
                'u' if unicode && p.get(i + 2) == Some(&'{') => {
                    let close = p[i + 3..].iter().position(|&c| c == '}').map(|k| i + 3 + k);
                    let ch = close.and_then(|k| hex(&p[i + 3..k])).and_then(char::from_u32);
                    let (Some(ch), Some(k)) = (ch, close) else {
                        return Err(RegexError("bad \\u{...} in class".into()));
                    };
                    items.push(Item::Char(ch));
                    i = k + 1;
                    continue;
                }
                _ => None,
            };
            if let Some(set) = set {
                items.push(Item::Set(set));
                i += 2;
                continue;
            }
            let (ch, n) = char_escape(p, i + 1, true).unwrap_or((e, 1));
            items.push(Item::Char(ch));
            i += 1 + n;
        } else {
            items.push(Item::Char(c));
            i += 1;
        }
    }
    if items.is_empty() {
        // `[]` matches nothing, `[^]` any character.
        out.push_str(if negated { "(?s:.)" } else { r"[^\x00-\x{10FFFF}]" });
        return Ok(i);
    }
    out.push('[');
    if negated {
        out.push('^');
    }
    let mut k = 0;
    while k < items.len() {
        match &items[k] {
            Item::Set(s) => {
                if s.starts_with('[') {
                    out.push_str(s);
                } else {
                    out.push('[');
                    out.push_str(s);
                    out.push(']');
                }
                k += 1;
            }
            Item::Char(a) => {
                // `a-b` is a range when both ends are characters; otherwise `-` is a literal.
                if let (Some(Item::Char('-')), Some(Item::Char(b))) = (items.get(k + 1), items.get(k + 2)) {
                    if a > b {
                        return Err(RegexError("range out of order in character class".into()));
                    }
                    literal(*a, out);
                    out.push('-');
                    literal(*b, out);
                    k += 3;
                } else {
                    literal(*a, out);
                    k += 1;
                }
            }
        }
    }
    out.push(']');
    Ok(i)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(pattern: &str, text: &str) -> bool {
        JsRegex::new(pattern, "").unwrap().test(text)
    }

    #[test]
    fn javascript_semantics() {
        assert!(t(r"^\s*$", " \t\u{a0}"));
        assert!(!t(r"\w", "é"), "\\w is ASCII");
        assert!(t(r"\bcase\s", "  case 1:"));
        assert!(!t(r"\bcase\s", "  xcase 1:"));
        assert!(!t(r"^.$", "\r"));
        assert!(t(r"a{", "a{"), "a lone brace is a literal");
        assert!(t(r"]", "]"));
        assert!(t(r"[^{i\s]", "x"));
        assert!(!t(r"[^{i\s]", " "));
        assert!(t(r"^.*\{[^\}]*$", "if (x) {"));
        assert!(t(r"[\w-]", "-"));
        assert!(t(r"[a-c]", "b"));
        assert!(t(r"é", "é"));
        assert!(JsRegex::new("A", "i").unwrap().test("a"));
    }

    #[test]
    fn unicode_flag() {
        let u = |p: &str| JsRegex::new(p, "u");
        assert!(u(r"\u{1F600}").unwrap().test("😀"));
        assert!(u(r"^\p{L}+$").unwrap().test("éa中"));
        assert!(u(r"[\p{Lu}]").unwrap().test("É"));
        assert!(u(r"(?<n>o)\k<n>").unwrap().test("foo"));
        for bad in ["a{", "]", "}", r"\a", r"\-", r"\x", "["] {
            assert!(u(bad).is_err(), "{bad} is an error with u");
        }
        assert!(JsRegex::new("a{", "").is_ok(), "but not without");
        let m = u("o(x)?").unwrap();
        assert_eq!(m.exec_at("foo", 0), Some(vec![Some(1..2), None]));
        assert_eq!(m.exec_at("foo", 2), Some(vec![Some(2..3), None]));
        assert_eq!(m.exec_at("foo", 3), None);
        assert_eq!(u("(?<=f)o").unwrap().exec_at("foo", 1), Some(vec![Some(1..2)]), "looks behind `from`");
    }

    #[test]
    fn typescript_rules() {
        let jsdoc = r"^\s*/\*\*(?!/)([^\*]|\*(?!/))*$";
        assert!(t(jsdoc, "  /** doc"));
        assert!(!t(jsdoc, "  /** doc */"));
        let previous = r"(?=^(\s*(/\*\*|\*)).*)(?=(?!(\s*\*/)))";
        assert!(t(previous, " * x"));
        let before = r"^\s+([^{i\s]|i(?!f\b))";
        assert!(t(before, "  return"));
        assert!(!t(before, "  if (x)"));
        assert!(t(before, "  iffy"));
        assert!(t(r"^(?!\s*(\bcase\b|\bdefault\b))", "x"));
        assert!(!t(r"^(?!\s*(\bcase\b|\bdefault\b))", " case"));
    }
}
