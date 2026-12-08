//! Typing and the other edits made through the cursors (`cursor/cursor.ts`'s `CursorsController` and
//! `CommandExecutor`, `cursorTypeOperations.ts`, `cursorTypeEditOperations.ts`, `cursorDeleteOperations.ts`,
//! the core editing commands and the word deletes of `contrib/wordOperations`).
//!
//! Every cursor gets a command; the commands make their edits together, as one group of the undo history, and
//! then each says where its cursor goes. When the edits of two cursors overlap, the cursor added later loses:
//! its edits are dropped and the cursor removed.

use crate::edit::{ContentChange, Edit};
use crate::{PieceTree, Position};

use super::chars::{CharClass, left_delete_offset, next_grapheme_len};
use super::columns::{column_from_visible, prev_render_tab_stop, visible_column};
use super::commands::{After, Builder, Command, Done, EditOp, IndentOptions, Shift};
use super::indent::{self, leading_whitespace};
use super::language::{AutoClosingPair, EnterAction, IndentAction, is_js_space};
use super::moves::{first_non_whitespace, right_position};
use super::state::{CursorState, Lines, Selection, TextRange};
use super::tracker::{AutoClosed, Stickiness, TrackedSelection};
use super::words::{WordNavigation, next_word, previous_word};
use super::{Editor, validate};

/// When to close brackets and quotes as they are typed (`EditorAutoClosingStrategy`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutoClosingStrategy {
    Always,
    /// Before the characters the language lists (`autoCloseBefore`).
    LanguageDefined,
    BeforeWhitespace,
    Never,
}

/// When to type over, or delete with its opening, a closing character (`EditorAutoClosingEditStrategy`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutoClosingEditStrategy {
    Always,
    /// Only one the editor added itself.
    Auto,
    Never,
}

/// Which pairs typing puts around a selection (`autoSurround`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutoSurround {
    LanguageDefined,
    Quotes,
    Brackets,
    Never,
}

/// How much Enter and typing change indentation (`EditorAutoIndentStrategy`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum AutoIndent {
    None,
    /// Keep the indentation of the line.
    Keep,
    /// Also indent after an opening bracket, and outdent a closing one.
    Brackets,
    /// Also the language's Enter rules.
    Advanced,
    /// Also the language's indentation rules.
    Full,
}

/// Pasting as many lines as there are cursors gives each cursor a line (`multiCursorPaste`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MultiCursorPaste {
    Spread,
    Full,
}

/// What the last edit was, so that typing a word is one undo step (`EditOperationType`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EditOperationType {
    #[default]
    Other,
    DeletingLeft,
    DeletingRight,
    TypingOther,
    TypingFirstSpace,
    TypingConsecutiveSpace,
}

impl EditOperationType {
    fn is_typing(self) -> bool {
        matches!(self, Self::TypingOther | Self::TypingFirstSpace | Self::TypingConsecutiveSpace)
    }

    fn normalized(self) -> Self {
        if self == Self::TypingConsecutiveSpace { Self::TypingFirstSpace } else { self }
    }
}

/// `getTypingOperation`.
fn typing_operation(typed: &str, previous: EditOperationType) -> EditOperationType {
    use EditOperationType::*;
    if typed == " " {
        if matches!(previous, TypingFirstSpace | TypingConsecutiveSpace) {
            TypingConsecutiveSpace
        } else {
            TypingFirstSpace
        }
    } else {
        TypingOther
    }
}

/// `shouldPushStackElementBetween`: a new undo step starts when the kind of typing changes, but the first space
/// after a word stays with it.
fn push_between(previous: EditOperationType, current: EditOperationType) -> bool {
    if previous.is_typing() && !current.is_typing() {
        return true;
    }
    if previous == EditOperationType::TypingFirstSpace {
        return false;
    }
    previous.normalized() != current.normalized()
}

fn is_quote(c: &str) -> bool {
    matches!(c, "'" | "\"" | "`")
}

/// JavaScript's `substring`, which swaps its ends when they are in the wrong order.
fn js_substring(s: &str, a: usize, b: usize) -> &str {
    &s[a.min(b)..a.max(b)]
}

/// Splits on `\r\n`, `\r` and `\n` (`strings.splitLines`).
fn split_lines(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let b = s.as_bytes();
    let (mut start, mut i) = (0, 0);
    while i < b.len() {
        match b[i] {
            b'\r' => {
                out.push(&s[start..i]);
                i += if b.get(i + 1) == Some(&b'\n') { 2 } else { 1 };
                start = i;
            }
            b'\n' => {
                out.push(&s[start..i]);
                i += 1;
                start = i;
            }
            _ => i += 1,
        }
    }
    out.push(&s[start..]);
    out
}

/// V8's `Array.prototype.sort` for fewer than 64 elements: the leading run, then binary insertion. VS Code sorts
/// selections with a comparator that is not always consistent, so the order depends on the algorithm.
fn js_sort<T: Copy>(v: &mut [T], cmp: impl Fn(&T, &T) -> std::cmp::Ordering) {
    use std::cmp::Ordering::Less;
    let n = v.len();
    if n < 2 {
        return;
    }
    if n >= 64 {
        v.sort_by(cmp);
        return;
    }
    // CountAndMakeRun.
    let descending = cmp(&v[1], &v[0]) == Less;
    let mut run = 2;
    while run < n {
        let order = cmp(&v[run], &v[run - 1]);
        if (descending && order != Less) || (!descending && order == Less) {
            break;
        }
        run += 1;
    }
    if descending {
        v[..run].reverse();
    }
    // BinaryInsertionSort.
    for start in run..n {
        let pivot = v[start];
        let (mut left, mut right) = (0, start);
        while left < right {
            let mid = left + (right - left) / 2;
            if cmp(&pivot, &v[mid]) == Less {
                right = mid;
            } else {
                left = mid + 1;
            }
        }
        v.copy_within(left..start, left + 1);
        v[left] = pivot;
    }
}

/// What one edit operation does (`EditOperationResult`).
pub(crate) struct OpResult {
    kind: EditOperationType,
    commands: Vec<Option<Command>>,
    push_before: bool,
    push_after: bool,
    /// Closes a pair whose opening is several characters long once its last character is typed, after an undo
    /// stop, so that undo first takes away only the closing (`typeAndAutoCloseWithUndoStop`).
    follow_up: Option<(String, String)>,
}

impl OpResult {
    fn new(kind: EditOperationType, commands: Vec<Option<Command>>, push_before: bool, push_after: bool) -> Self {
        Self { kind, commands, push_before, push_after, follow_up: None }
    }

    /// `typeAndAutoCloseWithUndoStop`: the commands type `ch`; then `close` goes after each cursor.
    fn type_and_auto_close(commands: Vec<Command>, ch: &str, close: &str) -> Self {
        let mut op = Self::all(EditOperationType::TypingOther, commands, true, true);
        op.follow_up = Some((ch.into(), close.into()));
        op
    }

    fn all(kind: EditOperationType, commands: Vec<Command>, push_before: bool, push_after: bool) -> Self {
        Self::new(kind, commands.into_iter().map(Some).collect(), push_before, push_after)
    }
}

/// The cursors whose edits overlap the edits of a cursor added before them (`_getLoserCursorMap`).
fn losing_cursors(ops: &[EditOp]) -> Vec<usize> {
    let mut ops: Vec<&EditOp> = ops.iter().collect();
    // Last edit first.
    ops.sort_by_key(|op| std::cmp::Reverse((op.range.end, op.range.start)));
    let mut losers = Vec::new();
    let mut i = 1;
    while i < ops.len() {
        let (previous, current) = (ops[i - 1], ops[i]);
        if previous.range.start < current.range.end {
            let loser = previous.major.max(current.major);
            losers.push(loser);
            let mut j = 0;
            while j < ops.len() {
                if ops[j].major == loser {
                    ops.remove(j);
                    if j < i {
                        i -= 1;
                    }
                } else {
                    j += 1;
                }
            }
            i = i.saturating_sub(1);
        }
        i += 1;
    }
    losers
}

impl Editor {
    pub(crate) fn indent_options(&self) -> IndentOptions {
        IndentOptions {
            tab_size: self.config.tab_size,
            indent_size: self.config.indent_size,
            insert_spaces: self.config.insert_spaces,
            use_tab_stops: self.config.use_tab_stops,
        }
    }

    /// The ranges of the closing characters the editor typed itself.
    pub fn auto_closed_characters(&self) -> Vec<TextRange> {
        let tree = self.model.tree();
        self.auto_closed.iter().flat_map(|a| a.characters.iter().map(|t| t.range(tree))).collect()
    }

    /// The kind of the last edit, which decides where undo steps start.
    pub fn prev_edit_operation(&self) -> EditOperationType {
        self.prev_edit
    }

    /// Drops the closing characters no cursor is inside any more (`_validateAutoClosedActions`).
    pub(crate) fn validate_auto_closed(&mut self) {
        if self.auto_closed.is_empty() {
            return;
        }
        let selections = self.selections();
        let tree = self.model.tree();
        self.auto_closed.retain(|a| a.is_valid(tree, &selections));
    }

    // ---- Running commands -----------------------------------------------------------------------------------

    /// Makes the edits of the commands, as one group, and returns where the cursors go and what changed
    /// (`CommandExecutor.executeCommands`). `commands[i]` belongs to cursor `i`.
    fn execute_commands(&mut self, commands: &mut [Option<Command>]) -> Option<(Vec<Selection>, Vec<ContentChange>)> {
        let before = self.selections();
        if commands.iter().all(Option::is_none) {
            return None;
        }
        let mut ops = Vec::new();
        let mut tracked = Vec::new();
        {
            let lines = self.lines();
            for (i, command) in commands.iter_mut().enumerate() {
                if let Some(command) = command {
                    let auto_whitespace = command.inserts_auto_whitespace();
                    command.edits(&mut Builder::new(&lines, i, auto_whitespace, &mut ops, &mut tracked));
                }
            }
        }
        if ops.is_empty() {
            return None;
        }
        let losers = losing_cursors(&ops);
        if losers.contains(&0) {
            return None;
        }
        ops.retain(|op| !losers.contains(&op.major));
        let tree = self.model.tree();
        let mut edits: Vec<Edit> = ops
            .iter()
            .map(|op| {
                Edit::new(tree.offset_at(op.range.start)..tree.offset_at(op.range.end), op.text.clone())
                    .with_auto_whitespace(op.auto_whitespace)
                    .with_force_move_markers(op.force_move_markers)
            })
            .collect();
        let spans: Vec<(usize, usize)> = before.iter().map(|s| (s.start().line, s.end().line)).collect();
        let trims = self.model.take_trim_edits(&edits, Some(&spans));
        edits.extend(trims);
        let count = ops.len();
        let (selections, applied) = self
            .model
            .push_edits(Some(before.clone()), edits, |tree: &PieceTree, applied| {
                for t in tracked.iter_mut() {
                    t.range.accept_all(&applied.content);
                }
                let mut groups: Vec<Vec<(usize, TextRange)>> = vec![Vec::new(); before.len()];
                for (change, &index) in applied.changes.iter().zip(&applied.indices) {
                    // The edits after the commands' own remove automatic indentation.
                    if index >= count {
                        continue;
                    }
                    let op = &ops[index];
                    let range = TextRange {
                        start: tree.position_at(change.new_offset),
                        end: tree.position_at(change.new_end()),
                    };
                    groups[op.major].push((op.minor, range));
                }
                let mut out = Vec::with_capacity(before.len());
                for (i, group) in groups.iter_mut().enumerate() {
                    if group.is_empty() {
                        out.push(before[i]);
                        continue;
                    }
                    group.sort_by_key(|g| g.0);
                    let done = Done { tree, inverse: group.iter().map(|g| g.1).collect(), tracked: &tracked };
                    out.push(commands[i].as_mut().expect("edits come from a command").cursor(&done));
                }
                Some(out)
            })
            .expect("the edits of cursor commands fit the text");
        for a in &mut self.auto_closed {
            a.accept_all(&applied.content);
        }
        let mut selections = selections.expect("cursor states were computed");
        let mut losers = losers;
        losers.sort_unstable_by(|a, b| b.cmp(a));
        for loser in losers {
            selections.remove(loser);
        }
        Some((selections, applied.content))
    }

    /// `_executeEditOperation`.
    fn execute_op(&mut self, op: OpResult) {
        let OpResult { kind, mut commands, push_before, push_after, follow_up } = op;
        if push_before {
            self.model.push_stack_element();
        }
        let done = self.execute_commands(&mut commands).is_some_and(|(selections, _)| {
            self.set_states_unchecked(selections.into_iter().map(CursorState::from_selection).collect());
            let (mut characters, mut enclosing) = (Vec::new(), Vec::new());
            for command in commands.iter().flatten() {
                if let Command::AutoClose { ranges: Some((c, e)), .. }
                | Command::IndentAndAutoClose { ranges: Some((c, e)), .. } = command
                {
                    characters.push(*c);
                    enclosing.push(*e);
                }
            }
            if !characters.is_empty() {
                self.auto_closed.push(AutoClosed::new(self.model.tree(), &characters, &enclosing));
            }
            self.prev_edit = kind;
            true
        });
        if push_after {
            self.model.push_stack_element();
        }
        if done && let Some((ch, close)) = follow_up {
            // The model's version moved by exactly the edits just made, so only the cursors are checked.
            let selections = self.selections();
            let lines = self.lines();
            let units = ch.encode_utf16().count();
            let can_close = selections.len() == commands.len()
                && selections.iter().all(|s| {
                    let p = s.active;
                    let line = lines.get(p.line);
                    s.is_empty() && line[..p.column].encode_utf16().count() >= units && line[..p.column].ends_with(&ch)
                });
            if can_close {
                let commands = selections
                    .into_iter()
                    .map(|selection| Command::AutoClose {
                        selection,
                        open: ch.clone(),
                        close: close.clone(),
                        insert_open: false,
                        ranges: None,
                    })
                    .collect();
                self.execute_op(OpResult::all(EditOperationType::TypingOther, commands, false, false));
            }
        }
    }

    /// Runs commands made outside the typing logic (`executeCommands`).
    fn execute_plain(&mut self, commands: Vec<Option<Command>>) {
        self.execute_op(OpResult::new(EditOperationType::Other, commands, false, false));
        self.validate_auto_closed();
    }

    // ---- Typing ---------------------------------------------------------------------------------------------

    /// Types `text` as from the keyboard, one grapheme at a time: Enter indents, brackets and quotes close,
    /// selections get surrounded, closing brackets re-indent (`type` with source `keyboard`).
    pub fn type_text(&mut self, text: &str) {
        let mut at = 0;
        while at < text.len() {
            let len = next_grapheme_len(text, at);
            let op = self.type_with_interceptors(&text[at..at + len]);
            self.execute_op(op);
            at += len;
        }
        self.validate_auto_closed();
    }

    /// `typeWithInterceptors`: Enter, re-indenting a line the language says ends a block, typing over a closing
    /// character, closing a pair, surrounding a selection, re-indenting a closing bracket, or plain typing.
    fn type_with_interceptors(&self, ch: &str) -> OpResult {
        let selections = self.selections();
        if ch == "\n" {
            let lines = self.lines();
            let commands = selections.iter().map(|s| self.enter_command(&lines, s.range(), false)).collect();
            return OpResult::all(EditOperationType::TypingOther, commands, true, false);
        }
        if let Some(op) = self.auto_indent_op(&selections, ch) {
            return op;
        }
        if self.is_auto_closing_overtype(&selections, ch) {
            let commands = selections
                .iter()
                .map(|s| {
                    let p = s.active;
                    let next = Position::new(p.line, p.column + ch.len());
                    Command::replace(TextRange { start: p, end: next }, ch)
                })
                .collect();
            let push = push_between(self.prev_edit, EditOperationType::TypingOther);
            return OpResult::all(EditOperationType::TypingOther, commands, push, false);
        }
        if let Some((open, close)) = self.auto_closing_pair(&selections, ch) {
            if open.len() > ch.len() {
                let commands = selections.iter().map(|s| Command::typing(s.range(), ch, false)).collect();
                return OpResult::type_and_auto_close(commands, ch, &close);
            }
            let commands = selections
                .iter()
                .map(|&selection| Command::AutoClose {
                    selection,
                    open: ch.into(),
                    close: close.clone(),
                    insert_open: true,
                    ranges: None,
                })
                .collect();
            return OpResult::all(EditOperationType::TypingOther, commands, true, false);
        }
        if self.is_surround_selection(&selections, ch) {
            let close = self.language.surrounding_close(ch).expect("a surrounding pair").to_string();
            let commands = selections
                .iter()
                .map(|&selection| Command::Surround { selection, open: ch.into(), close: close.clone(), end_id: 0 })
                .collect();
            return OpResult::all(EditOperationType::Other, commands, true, true);
        }
        if let Some(op) = self.electric_char(&selections, ch) {
            return op;
        }
        let commands = selections.iter().map(|s| Command::replace(s.range(), ch)).collect();
        let kind = typing_operation(ch, self.prev_edit);
        OpResult::all(kind, commands, push_between(self.prev_edit, kind), false)
    }

    /// `AutoIndentOperation`: with the indentation rules (`Full`), a character that makes the line one indented
    /// less, or that opens a block on the line after one indented only for it, re-indents the line.
    fn auto_indent_op(&self, selections: &[Selection], ch: &str) -> Option<OpResult> {
        if self.config.auto_indent < AutoIndent::Full {
            return None;
        }
        let rules = self.language.indent_rules.as_ref()?;
        let o = self.indent_options();
        let lines = self.lines();
        let get = |n: usize| lines.get(n - 1);
        let opens_pair = ch.chars().last().is_some_and(|c| self.language.pairs_open_by_end(c).next().is_some())
            && ch.chars().count() == 1;
        let mut indentations = Vec::with_capacity(selections.len());
        for s in selections {
            let (start, end) = (s.start(), s.end());
            let after_at = if s.is_empty() { start } else { end };
            let before = &lines.get(start.line)[..start.column];
            let after_line = lines.get(after_at.line);
            let after = &after_line[after_at.column..];
            let actual =
                indent::indent_for_type(rules, &o, &get, start.line + 1, s.is_empty(), before, after, ch, opens_pair)?;
            if actual == o.normalize(&Self::indentation_at(&lines, start)) {
                return None;
            }
            indentations.push(actual);
        }
        let pair = self.auto_closing_pair(selections, ch);
        let with_undo_stop = pair.as_ref().is_some_and(|(open, _)| open.len() > ch.len());
        // `_getEditFromIndentationAndSelection`.
        let edit = |s: &Selection, indentation: &str, with_ch: bool| {
            let start = s.start();
            let line = lines.get(start.line);
            let mut text = o.normalize(indentation);
            if let Some(first) = first_non_whitespace(&line) {
                text.push_str(js_substring(&line, first, start.column));
            }
            if with_ch {
                text.push_str(ch);
            }
            (TextRange { start: Position::new(start.line, 0), end: s.end() }, text)
        };
        let commands: Vec<Command> = selections
            .iter()
            .zip(&indentations)
            .map(|(s, indentation)| match &pair {
                Some((_, close)) if !with_undo_stop => {
                    let (indent_range, indent_text) = edit(s, indentation, false);
                    Command::IndentAndAutoClose {
                        indent_range,
                        indent_text,
                        selection: *s,
                        open: ch.into(),
                        close: close.clone(),
                        ranges: None,
                    }
                }
                _ => {
                    let (range, text) = edit(s, indentation, true);
                    Command::typing(range, text, false)
                }
            })
            .collect();
        if let Some((_, close)) = pair.filter(|_| with_undo_stop) {
            return Some(OpResult::type_and_auto_close(commands, ch, &close));
        }
        Some(OpResult::all(EditOperationType::TypingOther, commands, true, false))
    }

    /// The indentation at a position: the line's leading white space up to it (`getIndentationAtPosition`).
    fn indentation_at(lines: &Lines, p: Position) -> String {
        let line = lines.get(p.line);
        let lead = leading_whitespace(&line);
        lead[..lead.len().min(p.column)].to_string()
    }

    /// What Enter does at `range` (`getEnterAction`): the language's answer, with the indentation of the line
    /// (less what the rule removes) and the text to add to it (a tab for an indent).
    pub(crate) fn enter_action(
        &self,
        lines: &Lines,
        range: TextRange,
    ) -> Option<(IndentAction, String, String, usize)> {
        if self.config.auto_indent < AutoIndent::Brackets {
            return None;
        }
        let start_line = lines.get(range.start.line);
        let after_at = if range.is_empty() { range.start } else { range.end };
        let after_line = lines.get(after_at.line);
        let previous = if range.start.line == 0 { String::new() } else { lines.get(range.start.line - 1) };
        let EnterAction { indent, append_text, remove_text } = self.language.on_enter(
            self.config.auto_indent >= AutoIndent::Advanced,
            &previous,
            &start_line[..range.start.column],
            &after_line[after_at.column..],
        )?;
        let append = match append_text {
            None if matches!(indent, IndentAction::Indent | IndentAction::IndentOutdent) => "\t".to_string(),
            None => String::new(),
            Some(text) if indent == IndentAction::Indent => format!("\t{text}"),
            Some(text) => text,
        };
        let mut indentation = Self::indentation_at(lines, range.start);
        indentation.truncate(indentation.len().saturating_sub(remove_text));
        Some((indent, indentation, append, remove_text))
    }

    /// `EnterOperation._enter`.
    fn enter_command(&self, lines: &Lines, range: TextRange, keep_position: bool) -> Command {
        let o = self.indent_options();
        if self.config.auto_indent == AutoIndent::None {
            return Command::typing(range, "\n", keep_position);
        }
        if self.config.auto_indent != AutoIndent::Keep
            && let Some((action, indentation, append, _)) = self.enter_action(lines, range)
        {
            match action {
                IndentAction::None | IndentAction::Indent => {
                    return Command::typing(
                        range,
                        format!("\n{}", o.normalize(&(indentation + &append))),
                        keep_position,
                    );
                }
                IndentAction::IndentOutdent => {
                    let normal = o.normalize(&indentation);
                    let increased = o.normalize(&(indentation + &append));
                    let text = format!("\n{increased}\n{normal}");
                    let after = if keep_position {
                        After::Start
                    } else {
                        After::Offset(-1, increased.len() as isize - normal.len() as isize)
                    };
                    return Command::Replace { range, text, auto_whitespace: true, after };
                }
                IndentAction::Outdent => {
                    let actual = indent::unshift(&o, &indentation);
                    return Command::typing(range, format!("\n{}", o.normalize(&(actual + &append))), keep_position);
                }
            }
        }
        let indentation = Self::indentation_at(lines, range.start);
        if self.config.auto_indent >= AutoIndent::Full
            && let Some(rules) = &self.language.indent_rules
        {
            // `getIndentForEnter`: the new line's indentation from the rules, with what follows the cursor
            // moved to it without its own indentation.
            let get = |n: usize| lines.get(n - 1);
            let start_line = lines.get(range.start.line);
            let after_at = if range.is_empty() { range.start } else { range.end };
            let after_line = lines.get(after_at.line);
            let after_enter = indent::indent_for_enter(
                rules,
                &o,
                &get,
                range.start.line + 1,
                &start_line[..range.start.column],
                &after_line[after_at.column..],
            );
            let end = range.end;
            let end_line = lines.get(end.line);
            let mut old_end_visible = visible_column(&end_line, end.column, self.config.tab_size);
            let first = first_non_whitespace(&end_line);
            let new_end = match first {
                Some(f) => Position::new(end.line, end.column.max(f)),
                None => Position::new(end.line, end_line.len()),
            };
            let range = TextRange { start: range.start, end: new_end };
            let text = format!("\n{}", o.normalize(&after_enter));
            if keep_position {
                return Command::Replace { range, text, auto_whitespace: true, after: After::Start };
            }
            let mut offset = 0isize;
            if first.is_some_and(|f| end.column <= f) {
                if !self.config.insert_spaces {
                    old_end_visible = old_end_visible.div_ceil(self.config.indent_size);
                }
                offset = (old_end_visible as isize + 1 - (text.len() as isize - 1) - 1).min(0);
            }
            return Command::Replace { range, text, auto_whitespace: true, after: After::Offset(0, offset) };
        }
        Command::typing(range, format!("\n{}", o.normalize(&indentation)), keep_position)
    }

    /// Typing a closing character the editor added steps over it (`isAutoClosingOvertype`).
    fn is_auto_closing_overtype(&self, selections: &[Selection], ch: &str) -> bool {
        if self.config.auto_closing_overtype == AutoClosingEditStrategy::Never || !self.language.closes_single_char(ch)
        {
            return false;
        }
        let auto_closed = self.auto_closed_characters();
        let lines = self.lines();
        selections.iter().all(|s| {
            if !s.is_empty() {
                return false;
            }
            let p = s.active;
            let line = lines.get(p.line);
            if !line[p.column..].starts_with(ch) {
                return false;
            }
            let before = &line[..p.column];
            if before.encode_utf16().count() > 1 && before.ends_with('\\') && is_quote(ch) {
                return false;
            }
            self.config.auto_closing_overtype != AutoClosingEditStrategy::Auto
                || auto_closed.iter().any(|r| r.start == p)
        })
    }

    /// `_getShouldAutoClose`: `set` is the language's `autoCloseBefore` for the kind of pair.
    fn should_auto_close_before(strategy: AutoClosingStrategy, set: &str, c: char) -> bool {
        match strategy {
            AutoClosingStrategy::Always => true,
            AutoClosingStrategy::Never => false,
            AutoClosingStrategy::BeforeWhitespace => c == ' ' || c == '\t' || c == '\n',
            AutoClosingStrategy::LanguageDefined => set.contains(c),
        }
    }

    /// `_findAutoClosingPairOpen`: the longest pair whose opening ends with what is typed at every cursor.
    fn find_auto_closing_pair_open(
        &self,
        lines: &Lines,
        selections: &[Selection],
        ch: &str,
    ) -> Option<&AutoClosingPair> {
        let last = ch.chars().last()?;
        if ch.chars().count() != 1 {
            return None;
        }
        let mut pair: Option<&AutoClosingPair> = None;
        for candidate in self.language.pairs_open_by_end(last) {
            if pair.is_some_and(|p| candidate.open.encode_utf16().count() <= p.open.encode_utf16().count()) {
                continue;
            }
            let matches = selections.iter().all(|s| {
                let p = s.active;
                let line = lines.get(p.line);
                let before = &line[..p.column];
                let Some(need) = candidate.open.strip_suffix(ch) else { return false };
                if !before.ends_with(need) {
                    return false;
                }
                candidate.before_text.as_ref().is_none_or(|r| r.test(&format!("{before}{ch}")))
            });
            if matches {
                pair = Some(candidate);
            }
        }
        pair
    }

    /// `_findContainedAutoClosingPair`: a shorter pair inside a longer one, `(` `)` in `(*` `*)`.
    fn contained_pair(&self, pair: &AutoClosingPair) -> Option<&AutoClosingPair> {
        if pair.open.encode_utf16().count() <= 1 {
            return None;
        }
        let last = pair.close.chars().last()?;
        let mut out: Option<&AutoClosingPair> = None;
        for candidate in self.language.pairs_close_by_end(last) {
            if candidate.open != pair.open
                && pair.open.contains(candidate.open.as_str())
                && pair.close.ends_with(candidate.close.as_str())
                && out.is_none_or(|r| candidate.open.len() > r.open.len())
            {
                out = Some(candidate);
            }
        }
        out
    }

    /// The pair typing `ch` opens and what to close it with, if it should be closed here at every cursor
    /// (`AutoClosingOpenCharTypeOperation.getAutoClosingPair`).
    fn auto_closing_pair(&self, selections: &[Selection], ch: &str) -> Option<(String, String)> {
        if selections.iter().any(|s| !s.is_empty()) {
            return None;
        }
        let lines = self.lines();
        let pair = self.find_auto_closing_pair_open(&lines, selections, ch)?;
        let quote = is_quote(ch);
        let c = &self.config;
        let for_comments =
            !quote && self.language.block_comment_start.as_ref().is_some_and(|s| pair.open.contains(s.as_str()));
        let (strategy, set, check_balance) = if quote {
            (c.auto_closing_quotes, &self.language.auto_close_before_quote, false)
        } else if for_comments {
            (c.auto_closing_comments, &self.language.auto_close_before_bracket, false)
        } else {
            (c.auto_closing_brackets, &self.language.auto_close_before_bracket, true)
        };
        if strategy == AutoClosingStrategy::Never {
            return None;
        }
        let contained_close = self.contained_pair(pair).map_or("", |p| p.close.as_str());
        let mut contained_present = true;
        let brackets = (check_balance && strategy != AutoClosingStrategy::Always)
            .then(|| self.language.bracket_tree(self.model.tree()));
        for s in selections {
            let p = s.active;
            let line = lines.get(p.line);
            let (before, after) = line.split_at(p.column);
            if !after.starts_with(contained_close) {
                contained_present = false;
            }
            if let Some(next) = after.chars().next() {
                // `_isBeforeClosingBrace`.
                let before_open = self.language.pairs_open_by_start(next).any(|x| after.starts_with(x.open.as_str()));
                let before_close =
                    self.language.pairs_close_by_start(next).any(|x| after.starts_with(x.close.as_str()));
                if !(!before_open && before_close) && !Self::should_auto_close_before(strategy, set, next) {
                    return None;
                }
            }
            if let Some(brackets) = &brackets
                && brackets.has_unmatched_close_after(&self.language, &pair.open, self.model.tree().offset_at(p))
            {
                return None;
            }
            if pair.open.encode_utf16().count() == 1
                && (ch == "'" || ch == "\"")
                && strategy != AutoClosingStrategy::Always
                && let Some(c) = before.chars().last()
                && self.config.word_separators.get(c) == CharClass::Regular
            {
                return None;
            }
        }
        let close = if contained_present {
            pair.close[..pair.close.len() - contained_close.len()].to_string()
        } else {
            pair.close.clone()
        };
        Some((pair.open.clone(), close))
    }

    /// `SurroundSelectionOperation._isSurroundSelectionType`.
    fn is_surround_selection(&self, selections: &[Selection], ch: &str) -> bool {
        let wanted = match self.config.auto_surround {
            AutoSurround::LanguageDefined => true,
            AutoSurround::Quotes => is_quote(ch),
            AutoSurround::Brackets => !is_quote(ch),
            AutoSurround::Never => false,
        };
        if !wanted || self.language.surrounding_close(ch).is_none() {
            return false;
        }
        let lines = self.lines();
        selections.iter().all(|s| {
            if s.is_empty() {
                return false;
            }
            let (start, end) = (s.start(), s.end());
            let only_whitespace = (start.line..=end.line).all(|line_no| {
                let line = lines.get(line_no);
                let from = if line_no == start.line { start.column } else { 0 };
                let to = if line_no == end.line { end.column } else { line.len() };
                line[from..to].chars().all(|c| c == ' ' || c == '\t')
            });
            if only_whitespace {
                return false;
            }
            !(is_quote(ch)
                && start.line == end.line
                && end.column == start.column + 1
                && is_quote(&lines.get(start.line)[start.column..end.column]))
        })
    }

    /// A closing bracket typed at the start of a line takes the indentation of the line with its opening
    /// bracket (`InterceptorElectricCharOperation`).
    fn electric_char(&self, selections: &[Selection], ch: &str) -> Option<OpResult> {
        if self.config.auto_indent < AutoIndent::Brackets || selections.len() != 1 {
            return None;
        }
        let s = selections[0];
        if !self.language.is_electric(ch) || !s.is_empty() {
            return None;
        }
        let p = s.active;
        let lines = self.lines();
        let line = lines.get(p.line);
        // `BracketElectricCharacterSupport.onElectricCharacter`: the last bracket of the line up to the cursor
        // and the typed character must close something and have only white space before it.
        let typed = format!("{}{ch}", &line[..p.column]);
        let bracket = self
            .language
            .brackets
            .iter()
            .flat_map(|b| [b.open.as_str(), b.close.as_str()])
            .filter(|t| typed.ends_with(t))
            .max_by_key(|t| t.len())?;
        if self.language.is_open_bracket(bracket) {
            return None;
        }
        if !typed[..typed.len() - bracket.len()].chars().all(is_js_space) {
            return None;
        }
        // VS Code looks for the bracket in the whole line, so a later one on the line counts.
        let column = format!("{line}{ch}").rfind(bracket).expect("just added");
        let tree = self.model.tree();
        let at = tree.offset_at(Position::new(p.line, column));
        let open = self.language.bracket_tree(tree).matching_open(&self.language, bracket, at)?;
        let open_line = tree.position_at(open.start).line;
        if open_line == p.line {
            return None;
        }
        let indentation = self.indent_options().normalize(leading_whitespace(&lines.get(open_line)));
        let first = first_non_whitespace(&line).unwrap_or(p.column);
        let text = format!("{indentation}{}{ch}", js_substring(&line, first, p.column));
        let kind = typing_operation(&text, self.prev_edit);
        let range = TextRange { start: Position::new(p.line, 0), end: p };
        Some(OpResult::all(kind, vec![Command::replace(range, text)], false, true))
    }

    // ---- Indentation ----------------------------------------------------------------------------------------

    /// Tab: indents a blank line as the line above suggests, inserts spaces up to the next tab stop, or indents
    /// the selected lines (`TabOperation.getCommands`).
    pub fn tab(&mut self) {
        let lines = self.lines();
        let o = self.indent_options();
        let commands = self
            .selections()
            .into_iter()
            .map(|s| {
                if s.is_empty() {
                    let line_no = s.start().line;
                    let line = lines.get(line_no);
                    if line.chars().all(is_js_space) {
                        let good = self.good_indent_for_line(&lines, line_no).unwrap_or_else(|| "\t".into());
                        let text = o.normalize(&good);
                        if !line.starts_with(&text) {
                            let range =
                                TextRange { start: Position::new(line_no, 0), end: Position::new(line_no, line.len()) };
                            return Some(Command::Replace { range, text, auto_whitespace: true, after: After::End });
                        }
                    }
                    return Some(self.jump_to_next_indent(&lines, s, true));
                }
                if s.start().line == s.end().line
                    && (s.start().column != 0 || s.end().column != lines.max_column(s.start().line))
                {
                    return Some(self.jump_to_next_indent(&lines, s, false));
                }
                Some(Command::Shift(self.shift(&lines, s, false)))
            })
            .collect();
        self.model.push_stack_element();
        self.execute_plain(commands);
        self.model.push_stack_element();
    }

    /// Shift+Tab: the selected lines one indentation step less.
    pub fn outdent(&mut self) {
        let lines = self.lines();
        let commands =
            self.selections().into_iter().map(|s| Some(Command::Shift(self.shift(&lines, s, true)))).collect();
        self.model.push_stack_element();
        self.execute_plain(commands);
        self.model.push_stack_element();
    }

    /// A shift command, with what Enter adds after each line above the selection's lines (`ShiftCommand`).
    fn shift(&self, lines: &Lines, s: Selection, unshift: bool) -> Shift {
        let mut shift = Shift::new(s, unshift, self.indent_options());
        if self.config.use_tab_stops {
            let start = s.start().line;
            let end = if s.end().column == 0 && s.end().line != start { s.end().line - 1 } else { s.end().line };
            shift.enter_actions = (start..=end)
                .map(|line| {
                    if line == 0 {
                        return None;
                    }
                    let end = Position::new(line - 1, lines.max_column(line - 1));
                    self.enter_action(lines, TextRange::empty(end)).map(|(_, _, append, remove)| (append, remove))
                })
                .collect();
        }
        shift
    }

    /// `TabOperation._goodIndentForLine`: what the indentation rules say the line inherits, or else what Enter
    /// at the end of the last non-blank line above would indent to.
    fn good_indent_for_line(&self, lines: &Lines, line_no: usize) -> Option<String> {
        let o = self.indent_options();
        let inherited = match (&self.language.indent_rules, self.config.auto_indent >= AutoIndent::Full) {
            (Some(rules), true) => {
                let get = |n: usize| lines.get(n - 1);
                indent::inherit_indent_for_line(rules, &get, line_no + 1, false)
            }
            _ => None,
        };
        let indentation = if let Some(inherited) = inherited {
            if inherited.indent {
                o.normalize(&indent::shift(&o, &inherited.indentation))
            } else {
                inherited.indentation
            }
        } else if line_no > 0 {
            let above = (0..line_no).rev().find(|&l| lines.get(l).contains(|c| c != ' ' && c != '\t'))?;
            let end = Position::new(above, lines.max_column(above));
            match self.enter_action(lines, TextRange::empty(end)) {
                Some((_, indentation, append, _)) => indentation + &append,
                None => String::new(),
            }
        } else {
            String::new()
        };
        (!indentation.is_empty()).then_some(indentation)
    }

    /// `_replaceJumpToNextIndent`.
    fn jump_to_next_indent(&self, lines: &Lines, s: Selection, auto_whitespace: bool) -> Command {
        let text = if self.config.insert_spaces {
            let p = s.start();
            let visible = visible_column(&lines.get(p.line), p.column, self.config.tab_size);
            " ".repeat(self.config.indent_size - visible % self.config.indent_size)
        } else {
            "\t".into()
        };
        Command::Replace { range: s.range(), text, auto_whitespace, after: After::End }
    }

    // ---- Deleting -------------------------------------------------------------------------------------------

    /// Backspace between a pair the editor closed deletes both characters (`isAutoClosingPairDelete`).
    fn is_auto_closing_pair_delete(&self, selections: &[Selection]) -> bool {
        let c = &self.config;
        if c.auto_closing_brackets == AutoClosingStrategy::Never && c.auto_closing_quotes == AutoClosingStrategy::Never
        {
            return false;
        }
        if c.auto_closing_delete == AutoClosingEditStrategy::Never {
            return false;
        }
        let auto_closed = self.auto_closed_characters();
        let lines = self.lines();
        selections.iter().all(|s| {
            if !s.is_empty() {
                return false;
            }
            let p = s.active;
            let line = lines.get(p.line);
            if p.column == 0 || p.column >= line.len() {
                return false;
            }
            let (before, after) = line.split_at(p.column);
            let (Some(open), Some(close)) = (before.chars().last(), after.chars().next()) else { return false };
            let mut candidates = self.language.pairs_open_by_end(open).peekable();
            if candidates.peek().is_none() {
                return false;
            }
            let strategy = if is_quote(&open.to_string()) { c.auto_closing_quotes } else { c.auto_closing_brackets };
            if strategy == AutoClosingStrategy::Never {
                return false;
            }
            let (open, close) = (open.to_string(), close.to_string());
            if !candidates.any(|pair| pair.open == open && pair.close == close) {
                return false;
            }
            c.auto_closing_delete != AutoClosingEditStrategy::Auto || auto_closed.iter().any(|r| r.start == p)
        })
    }

    /// Backspace.
    pub fn delete_left(&mut self) {
        let selections = self.selections();
        let (push, commands) = if self.is_auto_closing_pair_delete(&selections) {
            let commands = selections
                .iter()
                .map(|s| {
                    let p = s.active;
                    let line = self.lines().get(p.line);
                    let start = p.column - line[..p.column].chars().last().map_or(0, char::len_utf8);
                    let end = p.column + line[p.column..].chars().next().map_or(0, char::len_utf8);
                    let range = TextRange { start: Position::new(p.line, start), end: Position::new(p.line, end) };
                    Some(Command::replace(range, ""))
                })
                .collect();
            (true, commands)
        } else {
            let mut push = self.prev_edit != EditOperationType::DeletingLeft;
            let lines = self.lines();
            let commands = selections
                .iter()
                .map(|&s| {
                    let range = self.delete_left_range(&lines, s);
                    if range.is_empty() {
                        return None;
                    }
                    push |= range.start.line != range.end.line;
                    Some(Command::replace(range, ""))
                })
                .collect();
            (push, commands)
        };
        if push {
            self.model.push_stack_element();
        }
        self.execute_plain(commands);
        self.prev_edit = EditOperationType::DeletingLeft;
    }

    /// `getDeleteLeftRange`: in the indentation, back to the previous tab stop.
    fn delete_left_range(&self, lines: &Lines, s: Selection) -> TextRange {
        if !s.is_empty() {
            return s.range();
        }
        let p = s.active;
        let line = lines.get(p.line);
        if self.config.use_tab_stops && p.column > 0 && p.column <= first_non_whitespace(&line).unwrap_or(line.len()) {
            let from = visible_column(&line, p.column, self.config.tab_size);
            let to = prev_render_tab_stop(from, self.config.indent_size);
            let column = column_from_visible(&line, to, self.config.tab_size);
            return TextRange::new(Position::new(p.line, column), p);
        }
        let to = if p.column > 0 {
            Position::new(p.line, left_delete_offset(&line, p.column))
        } else if p.line > 0 {
            Position::new(p.line - 1, lines.max_column(p.line - 1))
        } else {
            p
        };
        TextRange::new(to, p)
    }

    /// Delete.
    pub fn delete_right(&mut self) {
        let mut push = self.prev_edit != EditOperationType::DeletingRight;
        let lines = self.lines();
        let commands = self
            .selections()
            .into_iter()
            .map(|s| {
                let range =
                    if s.is_empty() { TextRange::new(right_position(&lines, s.active), s.active) } else { s.range() };
                if range.is_empty() {
                    return None;
                }
                push |= range.start.line != range.end.line;
                Some(Command::replace(range, ""))
            })
            .collect();
        if push {
            self.model.push_stack_element();
        }
        self.execute_plain(commands);
        self.prev_edit = EditOperationType::DeletingRight;
    }

    /// Ctrl+Backspace and its variants (`deleteWordLeft` is `WordStart` with `whitespace` heuristics,
    /// `deleteWordStartLeft` and `deleteWordEndLeft` have none).
    pub fn delete_word_left(&mut self, nav: WordNavigation, whitespace: bool) {
        let lines = self.lines();
        let commands = self
            .selections()
            .into_iter()
            .map(|s| {
                let range = self.delete_word_left_range(&lines, s, nav, whitespace);
                Some(Command::replace(range.unwrap_or(TextRange::empty(Position::new(0, 0))), ""))
            })
            .collect();
        self.model.push_stack_element();
        self.execute_plain(commands);
        self.model.push_stack_element();
    }

    /// Ctrl+Delete and its variants (`deleteWordRight` is `WordEnd` with `whitespace` heuristics).
    pub fn delete_word_right(&mut self, nav: WordNavigation, whitespace: bool) {
        let lines = self.lines();
        let commands = self
            .selections()
            .into_iter()
            .map(|s| {
                let range = self.delete_word_right_range(&lines, s, nav, whitespace);
                Some(Command::replace(range.unwrap_or(TextRange::empty(lines.last())), ""))
            })
            .collect();
        self.model.push_stack_element();
        self.execute_plain(commands);
        self.model.push_stack_element();
    }

    /// `WordOperations.deleteWordLeft`.
    fn delete_word_left_range(
        &self,
        lines: &Lines,
        s: Selection,
        nav: WordNavigation,
        whitespace: bool,
    ) -> Option<TextRange> {
        if !s.is_empty() {
            return Some(s.range());
        }
        let p = s.active;
        if self.is_auto_closing_pair_delete(&[s]) {
            let line = lines.get(p.line);
            let start = p.column - line[..p.column].chars().last().map_or(0, char::len_utf8);
            let end = p.column + line[p.column..].chars().next().map_or(0, char::len_utf8);
            return Some(TextRange { start: Position::new(p.line, start), end: Position::new(p.line, end) });
        }
        if p == Position::new(0, 0) {
            return None;
        }
        let line = lines.get(p.line);
        if whitespace && p.column >= 2 {
            // `_deleteWordLeftWhitespace`: more than one space or tab before the cursor goes at once.
            let before = &line[..p.column];
            let kept = before.trim_end_matches([' ', '\t']).len();
            if kept + 1 < p.column {
                return Some(TextRange { start: Position::new(p.line, kept), end: p });
            }
        }
        let ws = &self.config.word_separators;
        let mut prev = previous_word(&line, ws, p.column);
        let to = |column: Option<usize>| match column {
            Some(c) => Position::new(p.line, c),
            None if p.column > 0 => Position::new(p.line, 0),
            None => Position::new(p.line - 1, lines.max_column(p.line - 1)),
        };
        let start = if nav == WordNavigation::WordStart {
            to(prev.map(|w| w.start))
        } else {
            if let Some(w) = prev
                && p.column <= w.end
            {
                prev = previous_word(&line, ws, w.start);
            }
            to(prev.map(|w| w.end))
        };
        Some(TextRange::new(start, p))
    }

    /// `WordOperations.deleteWordRight`.
    fn delete_word_right_range(
        &self,
        lines: &Lines,
        s: Selection,
        nav: WordNavigation,
        whitespace: bool,
    ) -> Option<TextRange> {
        if !s.is_empty() {
            return Some(s.range());
        }
        let p = s.active;
        let last = lines.count() - 1;
        let max = lines.max_column(p.line);
        if p.line == last && p.column == max {
            return None;
        }
        let line = lines.get(p.line);
        if whitespace {
            let blank = line[p.column..].len() - line[p.column..].trim_start_matches([' ', '\t']).len();
            if blank > 0 {
                return Some(TextRange { start: p, end: Position::new(p.line, p.column + blank) });
            }
        }
        let ws = &self.config.word_separators;
        let mut next = next_word(&line, ws, p.column);
        if nav != WordNavigation::WordEnd
            && let Some(w) = next
            && p.column >= w.start
        {
            next = next_word(&line, ws, w.end);
        }
        let end = match next {
            Some(w) => Position::new(p.line, if nav == WordNavigation::WordEnd { w.end } else { w.start }),
            None if p.column < max || p.line == last => Position::new(p.line, max),
            None => {
                let below = lines.get(p.line + 1);
                let column = next_word(&below, ws, 0).map_or(below.len(), |w| w.start);
                Position::new(p.line + 1, column)
            }
        };
        Some(TextRange::new(end, p))
    }

    /// Cut: deletes the selections, or the lines of empty ones (`DeleteOperations.cut`).
    pub fn cut(&mut self) {
        let lines = self.lines();
        let mut selections = self.selections();
        // VS Code compares the start of one selection with the end of the other.
        js_sort(&mut selections, |a, b| a.start().cmp(&b.end()));
        let mut last_cut: Option<TextRange> = None;
        let mut commands = Vec::with_capacity(selections.len());
        for s in selections {
            if !s.is_empty() {
                commands.push(Some(Command::replace(s.range(), "")));
                continue;
            }
            if !self.config.empty_selection_clipboard {
                commands.push(None);
                continue;
            }
            let p = s.active;
            let range = if p.line + 1 < lines.count() {
                TextRange { start: Position::new(p.line, 0), end: Position::new(p.line + 1, 0) }
            } else if p.line > 0 && last_cut.is_none_or(|r| r.end.line != p.line) {
                TextRange {
                    start: Position::new(p.line - 1, lines.max_column(p.line - 1)),
                    end: Position::new(p.line, lines.max_column(p.line)),
                }
            } else {
                TextRange { start: Position::new(p.line, 0), end: Position::new(p.line, lines.max_column(p.line)) }
            };
            last_cut = Some(range);
            commands.push((!range.is_empty()).then(|| Command::replace(range, "")));
        }
        self.execute_op(OpResult::new(EditOperationType::Other, commands, true, true));
        self.validate_auto_closed();
    }

    /// Paste. `on_new_line`: the text was copied as a whole line (an empty selection), so it goes above the
    /// cursor's line. `per_cursor`: what each cursor copied, when as many cursors paste
    /// (`PasteOperation.getEdits`).
    pub fn paste(&mut self, text: &str, on_new_line: bool, per_cursor: Option<&[String]>) {
        let mut selections = self.selections();
        let op = if let Some(texts) = self.distribute_paste(&selections, text, on_new_line, per_cursor) {
            js_sort(&mut selections, |a, b| (a.start(), a.end()).cmp(&(b.start(), b.end())));
            let commands = selections.iter().zip(texts).map(|(s, t)| Command::replace(s.range(), t)).collect();
            OpResult::all(EditOperationType::Other, commands, true, true)
        } else {
            let mut on_new_line = on_new_line;
            let commands = selections
                .iter()
                .map(|&s| {
                    if on_new_line && !s.is_empty() {
                        on_new_line = false;
                    }
                    // JavaScript's `indexOf` gives -1 when there is none, which an empty text matches.
                    if on_new_line && text.find('\n').map_or(-1, |i| i as isize) != text.len() as isize - 1 {
                        on_new_line = false;
                    }
                    if on_new_line {
                        let range = TextRange::empty(Position::new(s.active.line, 0));
                        Command::PreservingSelection {
                            range,
                            text: text.into(),
                            selection: s,
                            force_move_markers: true,
                            id: 0,
                        }
                    } else {
                        Command::replace(s.range(), text)
                    }
                })
                .collect();
            OpResult::all(EditOperationType::Other, commands, true, true)
        };
        self.execute_op(op);
        self.validate_auto_closed();
    }

    /// `_distributePasteToCursors`.
    fn distribute_paste(
        &self,
        selections: &[Selection],
        text: &str,
        on_new_line: bool,
        per_cursor: Option<&[String]>,
    ) -> Option<Vec<String>> {
        if selections.len() == 1 {
            return None;
        }
        if let Some(texts) = per_cursor
            && texts.len() == selections.len()
        {
            return Some(texts.to_vec());
        }
        if on_new_line || self.config.multi_cursor_paste != MultiCursorPaste::Spread {
            return None;
        }
        let text = text.strip_suffix('\n').unwrap_or(text);
        let text = text.strip_suffix('\r').unwrap_or(text);
        let lines = split_lines(text);
        (lines.len() == selections.len()).then(|| lines.into_iter().map(String::from).collect())
    }

    // ---- Edits from outside the cursors ---------------------------------------------------------------------

    /// Makes `edits` (byte ranges of the text as it is, not overlapping) as one undo step of their own: a
    /// format, a replace all, the file read again from disk (`executeEdits` between undo stops). The cursors go
    /// to `selections`, or else follow the edits. Undo puts the cursors back where they were. Edits out of the
    /// text change nothing and return the error.
    pub fn execute_edits(
        &mut self,
        edits: Vec<Edit>,
        selections: Option<&[Selection]>,
    ) -> Result<(), crate::EditError> {
        let before = self.selections();
        let mut markers = self.markers();
        self.model.push_stack_element();
        let end = selections.map(<[Selection]>::to_vec);
        let (cursor, applied) = self.model.push_edits(Some(before), edits, |tree, applied| {
            Some(end.unwrap_or_else(|| {
                markers
                    .iter_mut()
                    .map(|m| {
                        m.range.accept_all(&applied.content);
                        m.selection(tree)
                    })
                    .collect()
            }))
        })?;
        self.model.push_stack_element();
        for a in &mut self.auto_closed {
            a.accept_all(&applied.content);
        }
        self.prev_edit = EditOperationType::Other;
        if let Some(selections) = cursor.filter(|s| !s.is_empty()) {
            self.set_selections(&selections);
        }
        Ok(())
    }

    // ---- Undo -----------------------------------------------------------------------------------------------

    pub fn undo(&mut self) {
        let markers = self.markers();
        if let Some(r) = self.model.undo() {
            self.after_history(markers, r.content, r.cursor);
        }
    }

    pub fn redo(&mut self) {
        let markers = self.markers();
        if let Some(r) = self.model.redo() {
            self.after_history(markers, r.content, r.cursor);
        }
    }

    /// The cursors' selections as tracked ranges, which follow edits made without them
    /// (`Cursor._selTrackedRange`).
    fn markers(&self) -> Vec<TrackedSelection> {
        let tree = self.model.tree();
        self.selections()
            .into_iter()
            .map(|s| TrackedSelection::new(tree, s, Stickiness::AlwaysGrowsWhenTypingAtEdges))
            .collect()
    }

    /// The cursors after an undo or redo (`onModelContentChanged`): where the undo step says, or where their
    /// markers went.
    fn after_history(
        &mut self,
        mut markers: Vec<TrackedSelection>,
        content: Vec<ContentChange>,
        cursor: Option<Vec<Selection>>,
    ) {
        if content.is_empty() {
            return;
        }
        for a in &mut self.auto_closed {
            a.accept_all(&content);
        }
        self.prev_edit = EditOperationType::Other;
        match cursor {
            Some(selections) if !selections.is_empty() => self.set_selections(&selections),
            _ => {
                let tree = self.model.tree();
                let selections: Vec<Selection> = markers
                    .iter_mut()
                    .map(|m| {
                        m.range.accept_all(&content);
                        m.selection(tree)
                    })
                    .collect();
                self.set_selections(&selections);
            }
        }
    }

    /// Cursor states moved into the text and merged, without dropping closing characters
    /// (`CursorCollection.setStates` and `normalize`).
    pub(crate) fn set_states_unchecked(&mut self, states: Vec<CursorState>) {
        let lines = self.lines();
        let states: Vec<CursorState> = states.into_iter().map(|s| validate(&lines, s)).collect();
        self.replace_states(states);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn js_sort_matches_v8_on_a_consistent_order() {
        let mut v = [5, 3, 9, 1, 1, 7, 2];
        js_sort(&mut v, |a, b| a.cmp(b));
        assert_eq!(v, [1, 1, 2, 3, 5, 7, 9]);
        let mut v = [4, 3, 2, 1];
        js_sort(&mut v, |a, b| a.cmp(b));
        assert_eq!(v, [1, 2, 3, 4]);
    }

    #[test]
    fn lines_split_on_every_break() {
        assert_eq!(split_lines("a\r\nb\rc\nd"), ["a", "b", "c", "d"]);
        assert_eq!(split_lines(""), [""]);
    }

    #[test]
    fn typing_kinds() {
        use EditOperationType::*;
        assert!(!push_between(TypingOther, TypingOther));
        assert!(push_between(TypingOther, TypingFirstSpace));
        assert!(!push_between(TypingFirstSpace, TypingOther));
        assert!(push_between(TypingConsecutiveSpace, TypingOther));
        assert!(push_between(DeletingLeft, TypingOther));
    }
}
