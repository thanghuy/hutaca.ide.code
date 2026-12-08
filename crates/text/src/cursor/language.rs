//! What the editor knows about a language: brackets, the pairs it closes and surrounds with, and what Enter does
//! after an opening bracket (`languages/languageConfigurationRegistry.ts`, `supports/onEnter.ts`,
//! `supports/electricCharacter.ts`, and the bracket pair tree of `model/bracketPairsTextModelPart`).
//!
//! Only the configuration VS Code gives plain text is here: brackets `()`, `[]`, `{}`, closed automatically,
//! and the default surrounding pairs. Languages with their own `language-configuration.json` come later.

use std::ops::Range;

use crate::PieceTree;

/// A pair of strings that open and close something.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pair {
    pub open: String,
    pub close: String,
}

impl Pair {
    pub fn new(open: &str, close: &str) -> Self {
        Self { open: open.into(), close: close.into() }
    }
}

/// The parts of a language configuration the cursor commands use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LanguageConfig {
    pub brackets: Vec<Pair>,
    /// Typing `open` also types `close` after the cursor.
    pub auto_closing_pairs: Vec<Pair>,
    /// Typing `open` with a selection puts the pair around it.
    pub surrounding_pairs: Vec<Pair>,
    /// Pairs are closed only before these characters (`autoCloseBefore`), for quotes and for the others.
    pub auto_close_before_quote: String,
    pub auto_close_before_bracket: String,
}

/// VS Code's `DEFAULT_AUTOCLOSE_BEFORE_LANGUAGE_DEFINED_QUOTES` and `..._BRACKETS`.
const AUTOCLOSE_BEFORE_QUOTES: &str = ";:.,=}])> \n\t";
const AUTOCLOSE_BEFORE_BRACKETS: &str = "'\"`;:.,=}])> \n\t";

impl LanguageConfig {
    /// Plain text (`plaintext` in VS Code): the brackets are also the pairs closed automatically.
    pub fn plain_text() -> Self {
        let brackets = vec![Pair::new("(", ")"), Pair::new("[", "]"), Pair::new("{", "}")];
        let surrounding_pairs = [("{", "}"), ("[", "]"), ("(", ")"), ("<", ">"), ("\"", "\""), ("'", "'"), ("`", "`")]
            .iter()
            .map(|(o, c)| Pair::new(o, c))
            .collect();
        Self {
            auto_closing_pairs: brackets.clone(),
            brackets,
            surrounding_pairs,
            auto_close_before_quote: AUTOCLOSE_BEFORE_QUOTES.into(),
            auto_close_before_bracket: AUTOCLOSE_BEFORE_BRACKETS.into(),
        }
    }

    /// The pairs whose opening string ends with `c` (`autoClosingPairsOpenByEnd`).
    pub fn pairs_open_by_end(&self, c: char) -> impl Iterator<Item = &Pair> {
        self.auto_closing_pairs.iter().filter(move |p| p.open.ends_with(c))
    }

    pub fn pairs_open_by_start(&self, c: char) -> impl Iterator<Item = &Pair> {
        self.auto_closing_pairs.iter().filter(move |p| p.open.starts_with(c))
    }

    pub fn pairs_close_by_start(&self, c: char) -> impl Iterator<Item = &Pair> {
        self.auto_closing_pairs.iter().filter(move |p| p.close.starts_with(c))
    }

    /// A pair of single characters closed by `c` (`autoClosingPairsCloseSingleChar`).
    pub fn closes_single_char(&self, c: &str) -> bool {
        self.auto_closing_pairs.iter().any(|p| p.close == c && p.open.chars().count() == 1 && c.chars().count() == 1)
    }

    pub fn surrounding_close(&self, open: &str) -> Option<&str> {
        // A plain object in VS Code: a later pair with the same opening wins.
        self.surrounding_pairs.iter().rev().find(|p| p.open == open).map(|p| p.close.as_str())
    }

    /// The characters that may re-indent a line when typed: the last characters of closing brackets.
    pub fn is_electric(&self, c: &str) -> bool {
        self.brackets.iter().any(|b| b.close.chars().last().is_some_and(|l| c.chars().eq(std::iter::once(l))))
    }

    /// What Enter does, from the text before and after the cursor (`OnEnterSupport.onEnter`, brackets only).
    pub fn on_enter(&self, before: &str, after: &str) -> Option<IndentAction> {
        let opens = |b: &Pair| before.trim_end_matches(is_js_space).ends_with(b.open.as_str());
        let closes = |b: &Pair| after.trim_start_matches(is_js_space).starts_with(b.close.as_str());
        if !before.is_empty() && !after.is_empty() && self.brackets.iter().any(|b| opens(b) && closes(b)) {
            return Some(IndentAction::IndentOutdent);
        }
        if !before.is_empty() && self.brackets.iter().any(opens) {
            return Some(IndentAction::Indent);
        }
        None
    }

    /// The brackets of the text, matched (`BracketPairsTree`).
    pub fn bracket_tree(&self, tree: &PieceTree) -> Brackets {
        Brackets::parse(&tree.text(), &self.brackets)
    }
}

/// What Enter does to the indentation of the new line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IndentAction {
    None,
    Indent,
    /// The cursor goes on an indented line, and what followed it on a line below at the old indentation.
    IndentOutdent,
    Outdent,
}

/// White space as JavaScript's `\s` sees it.
pub fn is_js_space(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}'
    )
}

/// A matched or unclosed bracket pair: where the opening bracket is, where the pair ends (after its closing
/// bracket, or where its content stops when it has none) and which bracket it is.
#[derive(Clone, Debug)]
pub struct BracketPair {
    pub open: Range<usize>,
    pub end: usize,
    pub kind: usize,
}

/// The bracket pairs of a text, in the order of their opening brackets, and the closing brackets that close
/// nothing. As in VS Code's parser, a closing bracket that closes an outer pair ends the inner ones unclosed.
#[derive(Clone, Debug, Default)]
pub struct Brackets {
    pub pairs: Vec<BracketPair>,
    /// Offset and kind of each closing bracket that closes nothing.
    pub unmatched: Vec<(usize, usize)>,
}

enum Token {
    Open(usize),
    Close(usize),
}

impl Brackets {
    pub fn parse(text: &str, brackets: &[Pair]) -> Self {
        let mut tokens = Vec::new();
        let mut i = 0;
        while i < text.len() {
            let rest = &text[i..];
            let found = brackets.iter().enumerate().find_map(|(k, b)| {
                if rest.starts_with(b.open.as_str()) {
                    Some((Token::Open(k), b.open.len()))
                } else if rest.starts_with(b.close.as_str()) {
                    Some((Token::Close(k), b.close.len()))
                } else {
                    None
                }
            });
            match found {
                Some((t, len)) => {
                    tokens.push((t, i..i + len));
                    i += len;
                }
                None => i += rest.chars().next().map_or(1, char::len_utf8),
            }
        }
        let mut out = Brackets::default();
        let mut pos = 0;
        out.parse_list(&tokens, &mut pos, &mut Vec::new(), text.len());
        out
    }

    /// `parseList`: children until a closing bracket of an opened kind, or the end. Returns where it stopped.
    fn parse_list(
        &mut self,
        tokens: &[(Token, Range<usize>)],
        pos: &mut usize,
        opened: &mut Vec<usize>,
        len: usize,
    ) -> usize {
        while let Some((token, range)) = tokens.get(*pos) {
            match *token {
                Token::Close(k) if opened.contains(&k) => return range.start,
                Token::Close(k) => {
                    self.unmatched.push((range.start, k));
                    *pos += 1;
                }
                Token::Open(k) => {
                    *pos += 1;
                    let index = self.pairs.len();
                    self.pairs.push(BracketPair { open: range.clone(), end: 0, kind: k });
                    opened.push(k);
                    let stop = self.parse_list(tokens, pos, opened, len);
                    opened.pop();
                    self.pairs[index].end = match tokens.get(*pos) {
                        Some((Token::Close(c), r)) if *c == k => {
                            *pos += 1;
                            r.end
                        }
                        _ => stop,
                    };
                }
            }
        }
        len
    }

    /// The opening bracket of the innermost pair of kind `kind` around `offset` (`findMatchingBracketUp`): the
    /// last pair, in the order of opening brackets, whose span holds it, its ends included.
    pub fn matching_open(&self, kind: usize, offset: usize) -> Option<Range<usize>> {
        self.pairs.iter().rfind(|p| p.kind == kind && p.open.start <= offset && offset <= p.end).map(|p| p.open.clone())
    }

    /// A closing bracket of kind `kind` that closes nothing at or after `offset`
    /// (`hasUnmatchedClosingBracketAfter`).
    pub fn has_unmatched_close_after(&self, kind: usize, offset: usize) -> bool {
        self.unmatched.iter().any(|&(at, k)| k == kind && at >= offset)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brackets() {
        let config = LanguageConfig::plain_text();
        let b = Brackets::parse("( [ ) ]", &config.brackets);
        assert_eq!(b.pairs.len(), 2);
        assert_eq!(b.pairs[0].end, 5, "the parenthesis closes");
        assert_eq!(b.pairs[1].end, 4, "the square bracket is left open where the parenthesis closes");
        assert_eq!(b.unmatched, vec![(6, 1)]);
        assert_eq!(b.matching_open(2, 0), None);
        let b = Brackets::parse("{\n  {}\n  x", &config.brackets);
        assert_eq!(b.matching_open(2, 10), Some(0..1));
        assert_eq!(b.matching_open(2, 5), Some(4..5));
    }

    #[test]
    fn enter_between_brackets() {
        let config = LanguageConfig::plain_text();
        assert_eq!(config.on_enter("foo(", ")"), Some(IndentAction::IndentOutdent));
        assert_eq!(config.on_enter("foo( ", "x"), Some(IndentAction::Indent));
        assert_eq!(config.on_enter("foo", ")"), None);
    }
}
