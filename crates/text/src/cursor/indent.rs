//! Indentation from a language's indentation rules (`languages/autoIndent.ts`): what a line inherits from the
//! lines above, what Enter indents to, and what typing a character that ends a block re-indents to.
//!
//! VS Code removes brackets inside strings, comments and regular expressions before testing the rules; without
//! a tokenizer there are none, so the rules see the lines as they are.

use super::commands::IndentOptions;
use super::language::{DECREASE_MASK, INCREASE_MASK, INDENT_NEXT_LINE_MASK, IndentRules, is_js_space};
use super::moves::first_non_whitespace;

/// The leading spaces and tabs of a line (`getLeadingWhitespace`).
pub(crate) fn leading_whitespace(line: &str) -> &str {
    &line[..first_non_whitespace(line).unwrap_or(line.len())]
}

/// The lines the rules look at, numbered from 1 as in VS Code (`IVirtualModel`): the text, or the text with
/// one line replaced.
pub(crate) type Get<'a> = &'a dyn Fn(usize) -> String;

/// What a line inherits from the lines above: an indentation, whether to indent once more, and the line it
/// comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Inherited {
    pub indentation: String,
    pub indent: bool,
    pub line: Option<usize>,
}

impl Inherited {
    fn at(indentation: &str, indent: bool, line: usize) -> Option<Self> {
        Some(Self { indentation: indentation.into(), indent, line: Some(line) })
    }
}

fn blank(text: &str) -> bool {
    text.chars().all(is_js_space)
}

/// The nearest line above that is neither blank nor unindented (`getPrecedingValidLine`).
fn preceding_valid_line(rules: &IndentRules, get: Get, line: usize) -> Option<usize> {
    (1..line).rev().find(|&l| {
        let text = get(l);
        !(rules.should_ignore(&text) || blank(&text))
    })
}

/// `getInheritIndentForLine`, for a line from 1. `honor_intentional`: keep the indentation of a line that
/// matches no rule, rather than going up to one whose indentation is not temporary.
pub(crate) fn inherit_indent_for_line(
    rules: &IndentRules,
    get: Get,
    line: usize,
    honor_intentional: bool,
) -> Option<Inherited> {
    let none = || Some(Inherited { indentation: String::new(), indent: false, line: None });
    if line <= 1 {
        return none();
    }
    // No indentation for the first line that is not empty.
    for prior in (1..line).rev() {
        if !get(prior).is_empty() {
            break;
        }
        if prior == 1 {
            return none();
        }
    }
    let p = preceding_valid_line(rules, get, line)?;
    let text = get(p);
    let lead = |n: usize| leading_whitespace(&get(n)).to_string();
    if rules.should_increase(&text) || rules.should_indent_next_line(&text) {
        return Inherited::at(leading_whitespace(&text), true, p);
    }
    if rules.should_decrease(&text) {
        return Inherited::at(leading_whitespace(&text), false, p);
    }
    if p == 1 {
        return Inherited::at(leading_whitespace(&text), false, 1);
    }
    // The first line above a run of lines indented only for the next one.
    let stop_above = |from: usize| (1..from).rev().find(|&i| !rules.should_indent_next_line(&get(i))).unwrap_or(0);
    let previous = p - 1;
    let metadata = rules.metadata(&get(previous));
    if metadata & (INCREASE_MASK | DECREASE_MASK) == 0 && metadata & INDENT_NEXT_LINE_MASK != 0 {
        let stop = stop_above(previous);
        return Inherited::at(&lead(stop + 1), false, stop + 1);
    }
    if honor_intentional {
        return Inherited::at(leading_whitespace(&text), false, p);
    }
    for i in (1..=p).rev() {
        let text = get(i);
        if rules.should_increase(&text) {
            return Inherited::at(leading_whitespace(&text), true, i);
        }
        if rules.should_indent_next_line(&text) {
            let stop = stop_above(i);
            return Inherited::at(&lead(stop + 1), false, stop + 1);
        }
        if rules.should_decrease(&text) {
            return Inherited::at(leading_whitespace(&text), false, i);
        }
    }
    Inherited::at(&lead(1), false, 1)
}

/// `shiftIndent(config, indentation)`: one step more than the indentation reaches.
pub(crate) fn shift(o: &IndentOptions, indentation: &str) -> String {
    o.shift_indent(indentation, indentation.len())
}

/// `unshiftIndent(config, indentation)`.
pub(crate) fn unshift(o: &IndentOptions, indentation: &str) -> String {
    o.unshift_indent(indentation, indentation.len())
}

/// `getIndentForEnter`: the indentation of the new line when Enter splits line `line` (from 1) into `before`
/// and `after`, with the rules looking at `before` in place of the line.
pub(crate) fn indent_for_enter(
    rules: &IndentRules,
    o: &IndentOptions,
    get: Get,
    line: usize,
    before: &str,
    after: &str,
) -> String {
    let virtual_get = |n: usize| if n == line { before.to_string() } else { get(n) };
    let Some(inherited) = inherit_indent_for_line(rules, &virtual_get, line + 1, true) else {
        return leading_whitespace(before).to_string();
    };
    let mut indentation = inherited.indentation;
    if inherited.indent {
        indentation = shift(o, &indentation);
    }
    if rules.should_decrease(after) {
        indentation = unshift(o, &indentation);
    }
    indentation
}

/// `getIndentActionForType`: the indentation line `line` (from 1) takes when `ch` is typed between `before` and
/// `after`, the rest of the line around the selection.
#[allow(clippy::too_many_arguments)]
pub(crate) fn indent_for_type(
    rules: &IndentRules,
    o: &IndentOptions,
    get: Get,
    line: usize,
    empty: bool,
    before: &str,
    after: &str,
    ch: &str,
    ch_opens_a_pair: bool,
) -> Option<String> {
    let around = format!("{before}{after}");
    let with_ch = format!("{before}{ch}{after}");
    // Typing makes the line one that is indented less, and it was not already: adjust it. A line already
    // indented less keeps the indentation it was given on purpose.
    if !rules.should_decrease(&around) && rules.should_decrease(&with_ch) {
        let r = inherit_indent_for_line(rules, get, line, false)?;
        return Some(if r.indent { r.indentation } else { unshift(o, &r.indentation) });
    }
    if empty && line > 1 {
        let previous = get(line - 1);
        if rules.should_indent_next_line(&previous) && rules.should_increase(&with_ch) {
            let inherited = inherit_indent_for_line(rules, get, line, false)?.indentation;
            let actual = leading_whitespace(&get(line)).to_string();
            if shift(o, &inherited) == actual && ch_opens_a_pair && blank(&around) {
                return Some(inherited);
            }
        }
    }
    None
}
