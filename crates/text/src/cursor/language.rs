//! What the editor knows about a language: brackets, the pairs it closes and surrounds with, what Enter does
//! and how lines are indented. It comes from the language's `language-configuration.json`
//! (`languages/languageConfigurationRegistry.ts`, `supports/onEnter.ts`, `supports/indentRules.ts`,
//! `supports/characterPair.ts`, `supports/languageBracketsConfiguration.ts`, and the bracket pair tree of
//! `model/bracketPairsTextModelPart`). The file is read as `workbench/contrib/codeEditor/common/
//! languageConfigurationExtensionPoint.ts` reads it: entries of the wrong shape are left out.
//!
//! Hutaca has no tokenizer yet, so every character is code: the `notIn` of a pair (`string`, `comment`) never
//! stops it from closing, as in VS Code for a language without a grammar.

use std::fmt;
use std::ops::Range;

use serde_json::Value;

use super::jsregex::JsRegex;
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

/// A pair closed as its opening is typed (`IAutoClosingPairConditional`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AutoClosingPair {
    pub open: String,
    pub close: String,
    /// The kinds of tokens it is not closed in; without a tokenizer, all text is code.
    pub not_in: Vec<String>,
    /// Closed only when the line up to the cursor, with what is typed, matches.
    pub before_text: Option<JsRegex>,
}

impl AutoClosingPair {
    pub fn new(open: &str, close: &str) -> Self {
        Self { open: open.into(), close: close.into(), not_in: Vec::new(), before_text: None }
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

/// What a rule makes Enter do (`EnterAction`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnterAction {
    pub indent: IndentAction,
    /// Text added after the new line's indentation.
    pub append_text: Option<String>,
    /// Characters taken off the new line's indentation.
    pub remove_text: usize,
}

impl EnterAction {
    fn new(indent: IndentAction) -> Self {
        Self { indent, append_text: None, remove_text: 0 }
    }
}

/// An Enter rule (`OnEnterRule`): applies when the text before the cursor matches, and the text after it and
/// the line above when given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OnEnterRule {
    pub before_text: JsRegex,
    pub after_text: Option<JsRegex>,
    pub previous_line_text: Option<JsRegex>,
    pub action: EnterAction,
}

/// The indentation rules (`IndentationRule`, `IndentRulesSupport`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndentRules {
    /// The lines after this one are indented once more.
    pub increase: JsRegex,
    /// This line is indented once less.
    pub decrease: JsRegex,
    /// Only the next line is indented once more.
    pub indent_next_line: Option<JsRegex>,
    /// The line's indentation is not to be changed or followed.
    pub unindented_line: Option<JsRegex>,
}

/// `IndentConsts`.
pub(crate) const INCREASE_MASK: u8 = 0b1;
pub(crate) const DECREASE_MASK: u8 = 0b10;
pub(crate) const INDENT_NEXT_LINE_MASK: u8 = 0b100;
pub(crate) const UNINDENT_MASK: u8 = 0b1000;

impl IndentRules {
    pub fn should_increase(&self, text: &str) -> bool {
        self.increase.test(text)
    }

    pub fn should_decrease(&self, text: &str) -> bool {
        self.decrease.test(text)
    }

    pub fn should_indent_next_line(&self, text: &str) -> bool {
        self.indent_next_line.as_ref().is_some_and(|r| r.test(text))
    }

    pub fn should_ignore(&self, text: &str) -> bool {
        self.unindented_line.as_ref().is_some_and(|r| r.test(text))
    }

    /// `getIndentMetadata`.
    pub fn metadata(&self, text: &str) -> u8 {
        let mut out = 0;
        if self.should_increase(text) {
            out |= INCREASE_MASK;
        }
        if self.should_decrease(text) {
            out |= DECREASE_MASK;
        }
        if self.should_indent_next_line(text) {
            out |= INDENT_NEXT_LINE_MASK;
        }
        if self.should_ignore(text) {
            out |= UNINDENT_MASK;
        }
        out
    }
}

/// A language configuration as written, every part optional (`LanguageConfiguration`).
#[derive(Clone, Debug, Default)]
pub struct LanguageDefinition {
    pub brackets: Option<Vec<Pair>>,
    pub colorized_bracket_pairs: Option<Vec<Pair>>,
    pub auto_closing_pairs: Option<Vec<AutoClosingPair>>,
    pub surrounding_pairs: Option<Vec<Pair>>,
    pub auto_close_before: Option<String>,
    pub block_comment: Option<Pair>,
    pub on_enter_rules: Option<Vec<OnEnterRule>>,
    pub indentation_rules: Option<IndentRules>,
}

/// A configuration that could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigError(pub String);

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ConfigError {}

/// A bracket of the bracket pair tree: an opening one, or a closing one with the opening ones it closes.
#[derive(Clone, Debug, PartialEq, Eq)]
enum BracketKind {
    Open(usize),
    Close(Vec<usize>),
}

/// The parts of a language configuration the cursor commands use, resolved
/// (`ResolvedLanguageConfiguration`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LanguageConfig {
    /// The configured brackets, which re-indent a line when closed (`RichEditBrackets`). Empty when none.
    pub brackets: Vec<Pair>,
    /// Typing `open` also types `close` after the cursor.
    pub auto_closing_pairs: Vec<AutoClosingPair>,
    /// Typing `open` with a selection puts the pair around it.
    pub surrounding_pairs: Vec<Pair>,
    /// Pairs are closed only before these characters (`autoCloseBefore`), for quotes and for the others.
    pub auto_close_before_quote: String,
    pub auto_close_before_bracket: String,
    /// What starts a block comment: pairs whose opening contains it follow `autoClosingComments`.
    pub block_comment_start: Option<String>,
    pub on_enter_rules: Vec<OnEnterRule>,
    pub indent_rules: Option<IndentRules>,
    /// Whether Enter is language aware at all (`OnEnterSupport` exists), and the bracket regular expressions
    /// it uses: `open\s*$` and `^\s*close`.
    on_enter: bool,
    enter_brackets: Vec<(JsRegex, JsRegex)>,
    /// The bracket texts of the bracket pair tree, in the order its regular expression tries them.
    tree_brackets: Vec<(String, BracketKind)>,
}

/// VS Code's `DEFAULT_AUTOCLOSE_BEFORE_LANGUAGE_DEFINED_QUOTES` and `..._BRACKETS`.
const AUTOCLOSE_BEFORE_QUOTES: &str = ";:.,=}])> \n\t";
const AUTOCLOSE_BEFORE_BRACKETS: &str = "'\"`;:.,=}])> \n\t";

fn escape_regex(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if "\\{}*+?|^$.[]()-/".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// UTF-16 order, as JavaScript sorts strings.
fn utf16_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

impl LanguageConfig {
    /// Resolves a configuration as VS Code does: pairs closed automatically default to the brackets, surrounding
    /// pairs to those, the colorized brackets to the brackets but `<>`.
    pub fn new(def: LanguageDefinition) -> Self {
        let brackets: Vec<Pair> = def.brackets.clone().unwrap_or_default();
        let on_enter = def.brackets.is_some() || def.indentation_rules.is_some() || def.on_enter_rules.is_some();
        let enter_pairs =
            def.brackets.clone().unwrap_or_else(|| vec![Pair::new("(", ")"), Pair::new("{", "}"), Pair::new("[", "]")]);
        let enter_brackets = enter_pairs
            .iter()
            .filter_map(|b| {
                // `_createOpenBracketRegExp` and `_createCloseBracketRegExp`.
                let mut open = escape_regex(&b.open);
                if open.chars().next().is_some_and(is_word) {
                    open = format!("\\b{open}");
                }
                let mut close = escape_regex(&b.close);
                if close.chars().last().is_some_and(is_word) {
                    close.push_str("\\b");
                }
                let open = JsRegex::new(&format!("{open}\\s*$"), "").ok()?;
                let close = JsRegex::new(&format!("^\\s*{close}"), "").ok()?;
                Some((open, close))
            })
            .collect();
        let auto_closing_pairs = def
            .auto_closing_pairs
            .clone()
            .unwrap_or_else(|| brackets.iter().map(|b| AutoClosingPair::new(&b.open, &b.close)).collect());
        let surrounding_pairs = def
            .surrounding_pairs
            .clone()
            .unwrap_or_else(|| auto_closing_pairs.iter().map(|p| Pair::new(&p.open, &p.close)).collect());
        let tree_brackets = Self::tree_brackets(&def);
        Self {
            brackets,
            auto_close_before_quote: def.auto_close_before.clone().unwrap_or_else(|| AUTOCLOSE_BEFORE_QUOTES.into()),
            auto_close_before_bracket: def
                .auto_close_before
                .clone()
                .unwrap_or_else(|| AUTOCLOSE_BEFORE_BRACKETS.into()),
            auto_closing_pairs,
            surrounding_pairs,
            block_comment_start: def.block_comment.map(|p| p.open),
            on_enter_rules: def.on_enter_rules.unwrap_or_default(),
            indent_rules: def.indentation_rules,
            on_enter,
            enter_brackets,
            tree_brackets,
        }
    }

    /// `LanguageBracketsConfiguration` and `BracketTokens`: the brackets and the colorized pairs (by default the
    /// brackets but `<>`), each text once, longest alternatives first as the reversed sort puts them.
    fn tree_brackets(def: &LanguageDefinition) -> Vec<(String, BracketKind)> {
        let valid = |pairs: &[Pair]| -> Vec<Pair> {
            pairs.iter().filter(|p| !p.open.is_empty() && !p.close.is_empty()).cloned().collect()
        };
        let brackets = valid(def.brackets.as_deref().unwrap_or_default());
        let colorized = match &def.colorized_bracket_pairs {
            Some(c) => valid(c),
            None => brackets.iter().filter(|p| !(p.open == "<" && p.close == ">")).cloned().collect(),
        };
        let mut openings: Vec<String> = Vec::new();
        let mut closings: Vec<(String, Vec<usize>)> = Vec::new();
        for p in brackets.iter().chain(&colorized) {
            let id = match openings.iter().position(|o| *o == p.open) {
                Some(i) => i,
                None => {
                    openings.push(p.open.clone());
                    openings.len() - 1
                }
            };
            match closings.iter_mut().find(|(c, _)| *c == p.close) {
                Some((_, ids)) => {
                    if !ids.contains(&id) {
                        ids.push(id);
                    }
                }
                None => closings.push((p.close.clone(), vec![id])),
            }
        }
        // A map from the text: a closing bracket replaces an opening one with the same text.
        let mut map: Vec<(String, BracketKind)> =
            openings.iter().enumerate().map(|(i, o)| (o.clone(), BracketKind::Open(i))).collect();
        for (text, ids) in closings {
            match map.iter_mut().find(|(t, _)| *t == text) {
                Some(entry) => entry.1 = BracketKind::Close(ids),
                None => map.push((text, BracketKind::Close(ids))),
            }
        }
        map.sort_by(|a, b| utf16_cmp(&b.0, &a.0));
        map
    }

    /// Plain text (`plaintext` in VS Code): brackets, closed automatically, and the default surrounding pairs.
    pub fn plain_text() -> Self {
        let pairs = |list: &[(&str, &str)]| list.iter().map(|(o, c)| Pair::new(o, c)).collect::<Vec<_>>();
        Self::new(LanguageDefinition {
            brackets: Some(pairs(&[("(", ")"), ("[", "]"), ("{", "}")])),
            surrounding_pairs: Some(pairs(&[
                ("{", "}"),
                ("[", "]"),
                ("(", ")"),
                ("<", ">"),
                ("\"", "\""),
                ("'", "'"),
                ("`", "`"),
            ])),
            colorized_bracket_pairs: Some(Vec::new()),
            ..LanguageDefinition::default()
        })
    }

    /// Reads a `language-configuration.json`: JSON with comments and trailing commas. Entries of the wrong
    /// shape, and regular expressions that do not compile, are left out as VS Code leaves them out.
    pub fn from_json(text: &str) -> Result<Self, ConfigError> {
        let value: Value = serde_json::from_str(&strip_jsonc(text))
            .map_err(|e| ConfigError(format!("language configuration: {e}")))?;
        Ok(Self::new(definition_from_json(&value)))
    }

    /// The pairs whose opening string ends with `c` (`autoClosingPairsOpenByEnd`).
    pub fn pairs_open_by_end(&self, c: char) -> impl Iterator<Item = &AutoClosingPair> {
        self.auto_closing_pairs.iter().filter(move |p| p.open.ends_with(c))
    }

    pub fn pairs_open_by_start(&self, c: char) -> impl Iterator<Item = &AutoClosingPair> {
        self.auto_closing_pairs.iter().filter(move |p| p.open.starts_with(c))
    }

    pub fn pairs_close_by_start(&self, c: char) -> impl Iterator<Item = &AutoClosingPair> {
        self.auto_closing_pairs.iter().filter(move |p| p.close.starts_with(c))
    }

    pub fn pairs_close_by_end(&self, c: char) -> impl Iterator<Item = &AutoClosingPair> {
        self.auto_closing_pairs.iter().filter(move |p| p.close.ends_with(c))
    }

    /// A pair of single characters closed by `c` (`autoClosingPairsCloseSingleChar`).
    pub fn closes_single_char(&self, c: &str) -> bool {
        self.auto_closing_pairs
            .iter()
            .any(|p| p.close == c && p.open.encode_utf16().count() == 1 && c.encode_utf16().count() == 1)
    }

    pub fn surrounding_close(&self, open: &str) -> Option<&str> {
        // A plain object in VS Code: a later pair with the same opening wins.
        self.surrounding_pairs.iter().rev().find(|p| p.open == open).map(|p| p.close.as_str())
    }

    /// The characters that may re-indent a line when typed: the last characters of closing brackets.
    pub fn is_electric(&self, c: &str) -> bool {
        self.brackets.iter().any(|b| b.close.chars().last().is_some_and(|l| c.chars().eq(std::iter::once(l))))
    }

    /// What Enter does, from the line above, the text before the cursor and the text after it
    /// (`OnEnterSupport.onEnter`): the rules, from `Advanced` on, then the brackets.
    pub fn on_enter(&self, advanced: bool, previous: &str, before: &str, after: &str) -> Option<EnterAction> {
        if !self.on_enter {
            return None;
        }
        if advanced {
            for rule in &self.on_enter_rules {
                let ok = rule.before_text.test(before)
                    && rule.after_text.as_ref().is_none_or(|r| r.test(after))
                    && rule.previous_line_text.as_ref().is_none_or(|r| r.test(previous));
                if ok {
                    return Some(rule.action.clone());
                }
            }
        }
        if !before.is_empty()
            && !after.is_empty()
            && self.enter_brackets.iter().any(|(open, close)| open.test(before) && close.test(after))
        {
            return Some(EnterAction::new(IndentAction::IndentOutdent));
        }
        if !before.is_empty() && self.enter_brackets.iter().any(|(open, _)| open.test(before)) {
            return Some(EnterAction::new(IndentAction::Indent));
        }
        None
    }

    /// Whether `text` is an opening bracket of the configured brackets (`textIsOpenBracket`).
    pub fn is_open_bracket(&self, text: &str) -> bool {
        self.brackets.iter().any(|b| b.open == text)
    }

    /// The brackets of the text, matched (`BracketPairsTree`).
    pub fn bracket_tree(&self, tree: &PieceTree) -> Brackets {
        Brackets::parse(&tree.text(), self)
    }

    /// The ids of the opening brackets the closing bracket `text` closes.
    fn closing_ids(&self, text: &str) -> Option<&[usize]> {
        self.tree_brackets.iter().find_map(|(t, k)| match k {
            BracketKind::Close(ids) if t == text => Some(ids.as_slice()),
            _ => None,
        })
    }

    fn opening_id(&self, text: &str) -> Option<usize> {
        self.tree_brackets.iter().find_map(|(t, k)| match k {
            BracketKind::Open(id) if t == text => Some(*id),
            _ => None,
        })
    }
}

/// White space as JavaScript's `\s` sees it.
pub fn is_js_space(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}'
    )
}

/// JSON with `//` and `/* */` comments and trailing commas, made plain JSON.
fn strip_jsonc(text: &str) -> String {
    let b: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            '"' => {
                out.push('"');
                i += 1;
                while i < b.len() {
                    out.push(b[i]);
                    if b[i] == '\\' && i + 1 < b.len() {
                        out.push(b[i + 1]);
                        i += 2;
                        continue;
                    }
                    i += 1;
                    if b[i - 1] == '"' {
                        break;
                    }
                }
            }
            '/' if b.get(i + 1) == Some(&'/') => {
                while i < b.len() && b[i] != '\n' {
                    i += 1;
                }
            }
            '/' if b.get(i + 1) == Some(&'*') => {
                i += 2;
                while i < b.len() && !(b[i] == '*' && b.get(i + 1) == Some(&'/')) {
                    i += 1;
                }
                i += 2;
            }
            c @ ('}' | ']') => {
                // A comma before a closing bracket, past white space and comments, goes.
                let kept = out.trim_end().len();
                if out[..kept].ends_with(',') {
                    out.remove(kept - 1);
                }
                out.push(c);
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}

fn pair_from(v: &Value) -> Option<Pair> {
    match v {
        Value::Array(a) if a.len() == 2 => Some(Pair::new(a[0].as_str()?, a[1].as_str()?)),
        _ => None,
    }
}

fn pairs_from(v: Option<&Value>) -> Option<Vec<Pair>> {
    Some(v?.as_array()?.iter().filter_map(pair_from).collect())
}

/// `_parseRegex`: a pattern, or `{ pattern, flags }`.
fn regex_from(v: &Value) -> Option<JsRegex> {
    match v {
        Value::String(s) => JsRegex::new(s, "").ok(),
        Value::Object(o) => {
            let pattern = o.get("pattern")?.as_str()?;
            let flags = match o.get("flags") {
                None => "",
                Some(f) => f.as_str()?,
            };
            JsRegex::new(pattern, flags).ok()
        }
        _ => None,
    }
}

/// `extractValidConfig`.
fn definition_from_json(v: &Value) -> LanguageDefinition {
    let brackets = v.get("brackets").and_then(|b| {
        let pairs: Vec<Pair> = b.as_array()?.iter().filter_map(pair_from).collect();
        // VS Code keeps none when no entry is valid.
        (!pairs.is_empty()).then_some(pairs)
    });
    let auto_closing_pairs = v.get("autoClosingPairs").and_then(|a| {
        let pairs: Vec<AutoClosingPair> = a
            .as_array()?
            .iter()
            .filter_map(|p| {
                if let Some(pair) = pair_from(p) {
                    return Some(AutoClosingPair::new(&pair.open, &pair.close));
                }
                let o = p.as_object()?;
                let mut pair = AutoClosingPair::new(o.get("open")?.as_str()?, o.get("close")?.as_str()?);
                if let Some(not_in) = o.get("notIn") {
                    pair.not_in =
                        not_in.as_array()?.iter().map(|s| s.as_str().map(String::from)).collect::<Option<_>>()?;
                }
                if let Some(before) = o.get("beforeText") {
                    pair.before_text = Some(regex_from(before)?);
                }
                Some(pair)
            })
            .collect();
        (!pairs.is_empty()).then_some(pairs)
    });
    let surrounding_pairs = v.get("surroundingPairs").and_then(|a| {
        let pairs: Vec<Pair> = a
            .as_array()?
            .iter()
            .filter_map(|p| {
                pair_from(p).or_else(|| {
                    let o = p.as_object()?;
                    Some(Pair::new(o.get("open")?.as_str()?, o.get("close")?.as_str()?))
                })
            })
            .collect();
        (!pairs.is_empty()).then_some(pairs)
    });
    let on_enter_rules = v.get("onEnterRules").and_then(|r| {
        let rules: Vec<OnEnterRule> = r
            .as_array()?
            .iter()
            .filter_map(|rule| {
                let action = rule.get("action")?.as_object()?;
                let indent = match action.get("indent").and_then(Value::as_str) {
                    Some("none") => IndentAction::None,
                    Some("indent") => IndentAction::Indent,
                    Some("indentOutdent") => IndentAction::IndentOutdent,
                    Some("outdent") => IndentAction::Outdent,
                    _ => return None,
                };
                let mut action_out = EnterAction::new(indent);
                if let Some(Value::String(s)) = action.get("appendText")
                    && !s.is_empty()
                {
                    action_out.append_text = Some(s.clone());
                }
                if let Some(n) = action.get("removeText").and_then(Value::as_u64) {
                    action_out.remove_text = n as usize;
                }
                let before_text = regex_from(rule.get("beforeText")?)?;
                let optional = |name: &str| match rule.get(name) {
                    None => Some(None),
                    Some(r) => regex_from(r).map(Some),
                };
                Some(OnEnterRule {
                    before_text,
                    after_text: optional("afterText")?,
                    previous_line_text: optional("previousLineText")?,
                    action: action_out,
                })
            })
            .collect();
        (!rules.is_empty()).then_some(rules)
    });
    let indentation_rules = v.get("indentationRules").and_then(|r| {
        let optional = |name: &str| r.get(name).and_then(regex_from);
        Some(IndentRules {
            increase: regex_from(r.get("increaseIndentPattern")?)?,
            decrease: regex_from(r.get("decreaseIndentPattern")?)?,
            indent_next_line: optional("indentNextLinePattern"),
            unindented_line: optional("unIndentedLinePattern"),
        })
    });
    LanguageDefinition {
        brackets,
        colorized_bracket_pairs: pairs_from(v.get("colorizedBracketPairs")),
        auto_closing_pairs,
        surrounding_pairs,
        auto_close_before: v.get("autoCloseBefore").and_then(Value::as_str).map(String::from),
        block_comment: v.get("comments").and_then(|c| pair_from(c.get("blockComment")?)),
        on_enter_rules,
        indentation_rules,
    }
}

/// A matched or unclosed bracket pair: where the opening bracket is, where the pair ends (after its closing
/// bracket, or where its content stops when it has none) and which opening bracket it is.
#[derive(Clone, Debug)]
pub struct BracketPair {
    pub open: Range<usize>,
    pub end: usize,
    pub id: usize,
}

/// The bracket pairs of a text, in the order of their opening brackets, and the closing brackets that close
/// nothing. As in VS Code's parser, a closing bracket that closes an outer pair ends the inner ones unclosed.
#[derive(Clone, Debug, Default)]
pub struct Brackets {
    pub pairs: Vec<BracketPair>,
    /// Offset of each closing bracket that closes nothing, and the opening brackets it would close.
    pub unmatched: Vec<(usize, Vec<usize>)>,
}

enum Token {
    Open(usize),
    Close(Vec<usize>),
}

impl Brackets {
    pub fn parse(text: &str, config: &LanguageConfig) -> Self {
        let mut tokens = Vec::new();
        let mut i = 0;
        let prev_is_word = |i: usize| text[..i].chars().next_back().is_some_and(is_word);
        while i < text.len() {
            let rest = &text[i..];
            // The regular expression `\bword\b|...`: a bracket that starts or ends with a letter or a space must
            // start or end a word.
            let found = config.tree_brackets.iter().find(|(t, _)| {
                if !rest.starts_with(t.as_str()) {
                    return false;
                }
                let first = t.chars().next().expect("brackets are not empty");
                let last = t.chars().next_back().expect("brackets are not empty");
                let next_is_word = rest[t.len()..].chars().next().is_some_and(is_word);
                let start_ok = !(is_word(first) || first == ' ') || prev_is_word(i) != is_word(first);
                let end_ok = !(is_word(last) || last == ' ') || next_is_word != is_word(last);
                start_ok && end_ok
            });
            match found {
                Some((t, kind)) => {
                    let token = match kind {
                        BracketKind::Open(id) => Token::Open(*id),
                        BracketKind::Close(ids) => Token::Close(ids.clone()),
                    };
                    tokens.push((token, i..i + t.len()));
                    i += t.len();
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
            match token {
                Token::Close(ids) if ids.iter().any(|id| opened.contains(id)) => return range.start,
                Token::Close(ids) => {
                    self.unmatched.push((range.start, ids.clone()));
                    *pos += 1;
                }
                &Token::Open(id) => {
                    *pos += 1;
                    let index = self.pairs.len();
                    self.pairs.push(BracketPair { open: range.clone(), end: 0, id });
                    opened.push(id);
                    let stop = self.parse_list(tokens, pos, opened, len);
                    opened.pop();
                    self.pairs[index].end = match tokens.get(*pos) {
                        Some((Token::Close(ids), r)) if ids.contains(&id) => {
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

    /// The opening bracket of the innermost pair the closing bracket `close` closes around `offset`
    /// (`findMatchingBracketUp`): the last pair, in the order of opening brackets, whose span holds it, its ends
    /// included.
    pub fn matching_open(&self, config: &LanguageConfig, close: &str, offset: usize) -> Option<Range<usize>> {
        let ids = config.closing_ids(close)?;
        self.pairs
            .iter()
            .rfind(|p| ids.contains(&p.id) && p.open.start <= offset && offset <= p.end)
            .map(|p| p.open.clone())
    }

    /// A closing bracket that closes `open` but closes nothing, at or after `offset`
    /// (`hasUnmatchedClosingBracketAfter`).
    pub fn has_unmatched_close_after(&self, config: &LanguageConfig, open: &str, offset: usize) -> bool {
        let Some(id) = config.opening_id(open) else { return false };
        self.unmatched.iter().any(|(at, ids)| ids.contains(&id) && *at >= offset)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brackets() {
        let config = LanguageConfig::plain_text();
        let b = Brackets::parse("( [ ) ]", &config);
        assert_eq!(b.pairs.len(), 2);
        assert_eq!(b.pairs[0].end, 5, "the parenthesis closes");
        assert_eq!(b.pairs[1].end, 4, "the square bracket is left open where the parenthesis closes");
        assert_eq!(b.unmatched.len(), 1);
        assert!(b.has_unmatched_close_after(&config, "[", 6));
        assert!(!b.has_unmatched_close_after(&config, "[", 7));
        assert_eq!(b.matching_open(&config, "}", 0), None);
        let b = Brackets::parse("{\n  {}\n  x", &config);
        assert_eq!(b.matching_open(&config, "}", 10), Some(0..1));
        assert_eq!(b.matching_open(&config, "}", 5), Some(4..5));
    }

    #[test]
    fn enter_between_brackets() {
        let config = LanguageConfig::plain_text();
        let indent = |a: &str, b: &str| config.on_enter(true, "", a, b).map(|a| a.indent);
        assert_eq!(indent("foo(", ")"), Some(IndentAction::IndentOutdent));
        assert_eq!(indent("foo( ", "x"), Some(IndentAction::Indent));
        assert_eq!(indent("foo", ")"), None);
    }

    const TS: &str = r#"{
        // A comment.
        "comments": { "lineComment": "//", "blockComment": [ "/*", "*/" ] },
        "brackets": [ [ "${", "}" ], [ "{", "}" ], [ "[", "]" ], [ "(", ")" ], ],
        "autoClosingPairs": [ { "open": "${", "close": "}" }, { "open": "/**", "close": " */", "notIn": [ "string" ] } ],
        "surroundingPairs": [ [ "$", "" ], [ "<", ">" ] ],
        "colorizedBracketPairs": [ [ "(", ")" ], [ "<", ">" ] ],
        "autoCloseBefore": ";:.,=}])>` \n\t",
        "indentationRules": {
            "decreaseIndentPattern": { "pattern": "^\\s*[\\}\\]\\)].*$" },
            "increaseIndentPattern": "^.*(\\{[^}]*|\\([^)]*|\\[[^\\]]*)$",
        },
        "onEnterRules": [
            { "beforeText": "^\\s*/\\*\\*(?!/)([^\\*]|\\*(?!/))*$", "action": { "indent": "none", "appendText": " * " } },
            { "beforeText": "x", "action": { "indent": "sideways" } }, /* left out */
        ]
    }"#;

    #[test]
    fn reads_a_language_configuration() {
        let c = LanguageConfig::from_json(TS).unwrap();
        assert_eq!(c.brackets.len(), 4);
        assert_eq!(c.auto_closing_pairs[1].open, "/**");
        assert_eq!(c.auto_closing_pairs[1].not_in, ["string"]);
        assert_eq!(c.surrounding_close("$"), Some(""));
        assert_eq!(c.block_comment_start.as_deref(), Some("/*"));
        assert_eq!(c.auto_close_before_quote, ";:.,=}])>` \n\t");
        assert_eq!(c.on_enter_rules.len(), 1);
        let action = c.on_enter(true, "", "  /** doc", "").unwrap();
        assert_eq!(action.append_text.as_deref(), Some(" * "));
        assert_eq!(c.on_enter(false, "", "  /** doc", ""), None, "rules need Advanced");
        let rules = c.indent_rules.as_ref().unwrap();
        assert!(rules.should_increase("if (x) {"));
        assert!(rules.should_decrease("  }"));
        // `}` closes both `{` and `${`; `<>` are brackets of the tree but not of the language.
        let b = Brackets::parse("a${b}<c>", &c);
        assert_eq!(b.pairs.len(), 2);
        assert_eq!(b.pairs[0].open, 1..3);
        assert_eq!(b.pairs[0].end, 5);
        assert_eq!(b.matching_open(&c, "}", 4), Some(1..3));
        assert!(!c.is_electric(">"));
    }

    #[test]
    fn jsonc() {
        assert_eq!(strip_jsonc("[1, // x\n 2, /* y */ ]"), "[1, \n 2  ]");
        assert_eq!(strip_jsonc(r#"{"a": "//, ]"}"#), r#"{"a": "//, ]"}"#);
    }
}
