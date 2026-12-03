//! A small, fast tokenizer for syntax colors. It is also what the callers
//! search reads, so calls inside comments and strings are never counted.
//!
//! It is deliberately not a parser: one linear pass, no allocation per token
//! beyond the output vector, good enough for C#, TypeScript/JavaScript,
//! JSON, CSS, HTML/XML and SQL.

use crate::lang::Language;
use crate::text::is_ident_char;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TokenKind {
    Whitespace,
    Comment,
    String,
    Number,
    Keyword,
    /// An identifier starting with a capital letter (types, namespaces).
    Type,
    /// An identifier followed by `(`.
    Function,
    Ident,
    /// `@Decorator` in TypeScript, `#region` in C#.
    Attribute,
    /// Markup tag names.
    Tag,
    Punct,
    Text,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Token {
    pub kind: TokenKind,
    pub start: usize,
    pub end: usize,
}

impl Token {
    pub fn text<'a>(&self, source: &'a str) -> &'a str {
        &source[self.start..self.end]
    }

    pub fn is_trivia(&self) -> bool {
        matches!(self.kind, TokenKind::Whitespace | TokenKind::Comment)
    }

    pub fn is_word(&self) -> bool {
        matches!(self.kind, TokenKind::Keyword | TokenKind::Type | TokenKind::Function | TokenKind::Ident)
    }
}

const MULTI_PUNCT: &[&str] = &[
    "===", "!==", "...", "??=", "=>", "==", "!=", "<=", ">=", "&&", "||", "??", "?.", "++", "--", "+=", "-=", "*=",
    "/=", "::",
];

pub fn tokenize(text: &str, lang: Language) -> Vec<Token> {
    let mut out = Vec::with_capacity(text.len() / 4);
    if lang.is_markup() && !lang.is_csharp() {
        markup(text, &mut out);
    } else if lang.is_c_like() || lang.is_csharp() || matches!(lang, Language::Sql) {
        c_like(text, lang, &mut out);
    } else {
        simple(text, lang, &mut out);
    }
    out
}

fn push(out: &mut Vec<Token>, kind: TokenKind, start: usize, end: usize) {
    if end > start {
        out.push(Token { kind, start, end });
    }
}

/// Byte index of the end of the char at `i`.
fn next_char(s: &str, i: usize) -> usize {
    i + s[i..].chars().next().map_or(1, char::len_utf8)
}

fn c_like(text: &str, lang: Language, out: &mut Vec<Token>) {
    let b = text.as_bytes();
    let n = b.len();
    let csharp = lang.is_csharp();
    let ts = matches!(lang, Language::TypeScript | Language::Tsx | Language::JavaScript | Language::Jsx);
    let sql = matches!(lang, Language::Sql);
    let mut i = 0;
    let mut line_start = true;
    while i < n {
        let c = b[i];
        let start = i;
        // Whitespace.
        if c.is_ascii_whitespace() {
            while i < n && b[i].is_ascii_whitespace() {
                if b[i] == b'\n' {
                    line_start = true;
                }
                i += 1;
            }
            push(out, TokenKind::Whitespace, start, i);
            continue;
        }
        let at_line_start = line_start;
        line_start = false;
        // Comments.
        if (c == b'/' && i + 1 < n && b[i + 1] == b'/') || (sql && c == b'-' && i + 1 < n && b[i + 1] == b'-') {
            while i < n && b[i] != b'\n' {
                i += 1;
            }
            push(out, TokenKind::Comment, start, i);
            continue;
        }
        if c == b'/' && i + 1 < n && b[i + 1] == b'*' {
            i += 2;
            while i < n && !(b[i] == b'*' && i + 1 < n && b[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(n);
            push(out, TokenKind::Comment, start, i);
            continue;
        }
        // C# preprocessor lines.
        if csharp && c == b'#' && at_line_start {
            while i < n && b[i] != b'\n' {
                i += 1;
            }
            push(out, TokenKind::Attribute, start, i);
            continue;
        }
        // C# string prefixes: @"..", $"..", $@"..", @$"..", raw """...""".
        if csharp && (c == b'@' || c == b'$') {
            let mut j = i;
            let mut verbatim = false;
            while j < n && (b[j] == b'@' || b[j] == b'$') && j - i < 4 {
                verbatim |= b[j] == b'@';
                j += 1;
            }
            if j < n && b[j] == b'"' && j > i {
                i = csharp_string(b, j, verbatim);
                push(out, TokenKind::String, start, i);
                continue;
            }
        }
        if c == b'"' || c == b'\'' || (ts && c == b'`') {
            i = if csharp && c == b'"' { csharp_string(b, i, false) } else { quoted(b, i, c, c == b'`') };
            push(out, TokenKind::String, start, i);
            continue;
        }
        // Numbers.
        if c.is_ascii_digit() || (c == b'.' && i + 1 < n && b[i + 1].is_ascii_digit()) {
            i += 1;
            while i < n && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'.') {
                if b[i] == b'.' && !(i + 1 < n && b[i + 1].is_ascii_digit()) {
                    break;
                }
                i += 1;
            }
            push(out, TokenKind::Number, start, i);
            continue;
        }
        // Decorators.
        if ts && c == b'@' && i + 1 < n && (b[i + 1].is_ascii_alphabetic() || b[i + 1] == b'_') {
            i += 1;
            while i < n && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            push(out, TokenKind::Attribute, start, i);
            continue;
        }
        // Identifiers (C# allows @keyword as an identifier).
        let ch = text[i..].chars().next().unwrap_or(' ');
        if ch.is_alphabetic() || ch == '_' || ch == '$' || (csharp && c == b'@') {
            i = next_char(text, i);
            while i < n {
                let ch = text[i..].chars().next().unwrap_or(' ');
                if !is_ident_char(ch) {
                    break;
                }
                i += ch.len_utf8();
            }
            let word = &text[start..i];
            let kind = if lang.is_keyword(word) {
                TokenKind::Keyword
            } else if next_non_space(b, i) == Some(b'(') {
                TokenKind::Function
            } else if word.chars().next().is_some_and(char::is_uppercase) {
                TokenKind::Type
            } else {
                TokenKind::Ident
            };
            push(out, kind, start, i);
            continue;
        }
        // Punctuation.
        let rest = &text[i..];
        if let Some(p) = MULTI_PUNCT.iter().find(|p| rest.starts_with(**p)) {
            i += p.len();
        } else {
            i = next_char(text, i);
        }
        push(out, TokenKind::Punct, start, i);
    }
}

fn next_non_space(b: &[u8], mut i: usize) -> Option<u8> {
    while i < b.len() && (b[i] == b' ' || b[i] == b'\t') {
        i += 1;
    }
    b.get(i).copied()
}

/// End of a quoted string starting at `i` (the opening quote).
fn quoted(b: &[u8], i: usize, quote: u8, multiline: bool) -> usize {
    let n = b.len();
    let mut j = i + 1;
    while j < n {
        match b[j] {
            b'\\' => j += 2,
            b'\n' if !multiline => return j,
            x if x == quote => return j + 1,
            _ => j += 1,
        }
    }
    n
}

/// End of a C# string whose first quote is at `i`.
fn csharp_string(b: &[u8], i: usize, verbatim: bool) -> usize {
    let n = b.len();
    // Raw string literal: three or more quotes.
    let mut quotes = 0;
    while i + quotes < n && b[i + quotes] == b'"' {
        quotes += 1;
    }
    if quotes >= 3 {
        let mut j = i + quotes;
        while j < n {
            if b[j] == b'"' {
                let mut k = 0;
                while j + k < n && b[j + k] == b'"' {
                    k += 1;
                }
                if k >= quotes {
                    return j + k;
                }
                j += k;
            } else {
                j += 1;
            }
        }
        return n;
    }
    if !verbatim {
        return quoted(b, i, b'"', false);
    }
    let mut j = i + 1;
    while j < n {
        if b[j] == b'"' {
            if j + 1 < n && b[j + 1] == b'"' {
                j += 2;
                continue;
            }
            return j + 1;
        }
        j += 1;
    }
    n
}

fn markup(text: &str, out: &mut Vec<Token>) {
    let b = text.as_bytes();
    let n = b.len();
    let mut i = 0;
    while i < n {
        let start = i;
        if text[i..].starts_with("<!--") {
            i = text[i..].find("-->").map_or(n, |p| i + p + 3);
            push(out, TokenKind::Comment, start, i);
            continue;
        }
        if b[i] == b'<' {
            // Tag: `<`, optional `/`, the name, attributes, `>`.
            i += 1;
            if i < n && (b[i] == b'/' || b[i] == b'?' || b[i] == b'!') {
                i += 1;
            }
            push(out, TokenKind::Punct, start, i);
            let name_start = i;
            while i < n && (b[i].is_ascii_alphanumeric() || matches!(b[i], b'-' | b':' | b'.' | b'_')) {
                i += 1;
            }
            push(out, TokenKind::Tag, name_start, i);
            while i < n && b[i] != b'>' {
                let s = i;
                if b[i].is_ascii_whitespace() {
                    while i < n && b[i].is_ascii_whitespace() {
                        i += 1;
                    }
                    push(out, TokenKind::Whitespace, s, i);
                } else if b[i] == b'"' || b[i] == b'\'' {
                    i = quoted(b, i, b[i], true);
                    push(out, TokenKind::String, s, i);
                } else if b[i].is_ascii_alphanumeric()
                    || matches!(b[i], b'-' | b':' | b'_' | b'(' | b'[' | b'*' | b'#' | b'@')
                {
                    while i < n && !b[i].is_ascii_whitespace() && !matches!(b[i], b'=' | b'>' | b'"' | b'\'' | b'/') {
                        i += 1;
                    }
                    push(out, TokenKind::Type, s, i);
                } else {
                    i = next_char(text, i);
                    push(out, TokenKind::Punct, s, i);
                }
            }
            if i < n {
                push(out, TokenKind::Punct, i, i + 1);
                i += 1;
            }
            continue;
        }
        while i < n && b[i] != b'<' {
            i += 1;
        }
        push(out, TokenKind::Text, start, i);
    }
}

fn simple(text: &str, lang: Language, out: &mut Vec<Token>) {
    // Markdown, YAML, TOML, plain text: comments and strings only.
    let hash_comments = matches!(lang, Language::Yaml | Language::Toml);
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if hash_comments && trimmed.starts_with('#') {
            let lead = line.len() - trimmed.len();
            push(out, TokenKind::Whitespace, offset, offset + lead);
            push(out, TokenKind::Comment, offset + lead, offset + line.len());
        } else if matches!(lang, Language::Markdown) && trimmed.starts_with('#') {
            push(out, TokenKind::Keyword, offset, offset + line.len());
        } else {
            push(out, TokenKind::Text, offset, offset + line.len());
        }
        offset += line.len();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(text: &str, lang: Language) -> Vec<(TokenKind, String)> {
        tokenize(text, lang)
            .into_iter()
            .filter(|t| !t.is_trivia() || t.kind == TokenKind::Comment)
            .map(|t| (t.kind, t.text(text).to_string()))
            .collect()
    }

    #[test]
    fn covers_every_byte() {
        let samples = [
            ("using Dapper;\nvar s = @\"a\"\"b\"; // hi\n/* x */ int y = 0x1F;", Language::CSharp),
            ("const a = `x ${b}`; @Component({}) class A { m() { return 'q'; } }", Language::TypeScript),
            ("<div class=\"a\" (click)=\"save()\">hi<!-- c --></div>", Language::Html),
            ("# t\nkey = \"v\"", Language::Toml),
            ("SELECT TOP (@pageSize) Id FROM dbo.SalesOrder -- c", Language::Sql),
            ("đặt \"chuỗi", Language::CSharp),
        ];
        for (text, lang) in samples {
            let toks = tokenize(text, lang);
            let mut pos = 0;
            for t in &toks {
                assert_eq!(t.start, pos, "gap in {text:?} at {pos}");
                assert!(t.end > t.start);
                pos = t.end;
            }
            assert_eq!(pos, text.len(), "{text:?}");
        }
    }

    #[test]
    fn csharp_tokens() {
        let k = kinds("public async Task<IActionResult> GetOrders(int id) { var s = $@\"x{id}\"; }", Language::CSharp);
        assert!(k.contains(&(TokenKind::Keyword, "public".into())));
        assert!(k.contains(&(TokenKind::Type, "Task".into())));
        assert!(k.contains(&(TokenKind::Function, "GetOrders".into())));
        assert!(k.contains(&(TokenKind::String, "$@\"x{id}\"".into())));
        assert!(k.contains(&(TokenKind::Ident, "id".into())));
    }

    #[test]
    fn verbatim_and_raw_strings() {
        let src = "var a = @\"line1\nline \"\"2\"\"\"; var b = \"\"\"raw \" text\"\"\";";
        let strings: Vec<_> =
            kinds(src, Language::CSharp).into_iter().filter(|(k, _)| *k == TokenKind::String).map(|(_, s)| s).collect();
        assert_eq!(strings, vec!["@\"line1\nline \"\"2\"\"\"", "\"\"\"raw \" text\"\"\""]);
    }

    #[test]
    fn comments_hide_code() {
        let k = kinds("// Save()\n/* Save() */ x", Language::TypeScript);
        assert_eq!(k.iter().filter(|(kind, _)| *kind == TokenKind::Comment).count(), 2);
        assert!(!k.iter().any(|(_, s)| s == "Save"));
    }

    #[test]
    fn ts_tokens() {
        let k = kinds("@Input() name = `a${b}`; this.save(); x => x?.y === 1", Language::TypeScript);
        assert_eq!(k[0], (TokenKind::Attribute, "@Input".into()));
        assert!(k.contains(&(TokenKind::String, "`a${b}`".into())));
        assert!(k.contains(&(TokenKind::Function, "save".into())));
        assert!(k.contains(&(TokenKind::Punct, "=>".into())));
        assert!(k.contains(&(TokenKind::Punct, "?.".into())));
        assert!(k.contains(&(TokenKind::Punct, "===".into())));
    }

    #[test]
    fn markup_tokens() {
        let k = kinds("<app-orders [id]=\"x\"></app-orders>", Language::Html);
        assert!(k.contains(&(TokenKind::Tag, "app-orders".into())));
        assert!(k.contains(&(TokenKind::Type, "[id]".into())));
        assert!(k.contains(&(TokenKind::String, "\"x\"".into())));
    }

    #[test]
    fn large_file_is_fast() {
        let line = "    var total = orders.Sum(o => o.Total); // comment \"x\"\n";
        let text = line.repeat(50_000); // ~2.9 MB
        let t = std::time::Instant::now();
        let toks = tokenize(&text, Language::CSharp);
        let elapsed = t.elapsed();
        assert!(toks.len() > 500_000);
        // Generous so slow CI machines pass; locally this is ~30 ms.
        assert!(elapsed.as_millis() < 2000, "{elapsed:?}");
    }
}
