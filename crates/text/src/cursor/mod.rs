//! Cursors, selections and the commands that move them, ported from VS Code's editor
//! (`src/vs/editor/common/cursor/`, `browser/coreCommands.ts`, `contrib/wordOperations`).
//!
//! An [`Editor`] is a [`TextModel`] with one or more cursors. Each cursor has a selection and remembers the
//! visible column it wants when moving up and down. Cursors are kept apart: after every command, cursors that
//! touch or overlap are merged, as in VS Code. The first cursor is the primary one.
//!
//! Editing goes through the cursors too (`editing.rs`): typing with brackets and quotes closed automatically,
//! Enter that indents, Tab and Shift+Tab, Backspace and Delete, deleting by words, paste and cut, undo and redo.
//! Each edit is one command per cursor, made together as one undo step. What brackets, pairs, Enter and
//! indentation do depends on the language (`language.rs`, read from a `language-configuration.json`, and
//! `indent.rs`); without one, the editor uses VS Code's configuration for plain text.
//!
//! Positions are bytes and lines from 0, as in the rest of the crate; there is no word wrap or folding (VS Code's
//! view positions are its model positions). Results are checked against VS Code's own editor
//! (`tests/cursor_fixtures.rs`).

mod chars;
mod columns;
mod commands;
mod editing;
mod grapheme_table;
mod indent;
mod jsregex;
pub(crate) mod language;
mod moves;
mod state;
mod tracker;
mod words;

pub use chars::{
    CharClass, USUAL_WORD_SEPARATORS, WordClassifier, graphemes, is_emoji_imprecise, is_full_width, left_delete_offset,
    next_grapheme_len, prev_grapheme_len,
};
pub use columns::{column_from_visible, next_render_tab_stop, prev_render_tab_stop, visible_column};
pub use editing::{
    AutoClosingEditStrategy, AutoClosingStrategy, AutoIndent, AutoSurround, EditOperationType, MultiCursorPaste,
};
pub use jsregex::{JsRegex, RegexError};
pub use language::{
    AutoClosingPair, BracketPair, Brackets, ConfigError, EnterAction, IndentAction, IndentRules, LanguageConfig,
    LanguageDefinition, OnEnterRule, Pair,
};
pub use state::{CursorState, Selection, SelectionStartKind, TextRange};
pub use tracker::{Stickiness, Tracked};
pub use words::WordNavigation;

use crate::{Position, TextModel};
use state::Lines;
use tracker::AutoClosed;

/// The editor options cursors depend on, with VS Code's defaults.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CursorConfig {
    pub tab_size: usize,
    pub indent_size: usize,
    pub insert_spaces: bool,
    pub word_separators: WordClassifier,
    /// Merge cursors whose selections overlap (`multiCursorMergeOverlapping`).
    pub merge_overlapping: bool,
    /// At most this many cursors (`multiCursorLimit`).
    pub cursor_limit: usize,
    pub auto_closing_brackets: AutoClosingStrategy,
    pub auto_closing_quotes: AutoClosingStrategy,
    /// For the pairs that open a block comment (`/**` and ` */`).
    pub auto_closing_comments: AutoClosingStrategy,
    pub auto_closing_delete: AutoClosingEditStrategy,
    pub auto_closing_overtype: AutoClosingEditStrategy,
    pub auto_surround: AutoSurround,
    pub auto_indent: AutoIndent,
    /// Backspace in indentation goes back to the previous tab stop; Tab and Shift+Tab indent by tab stops.
    pub use_tab_stops: bool,
    /// Cut with an empty selection cuts the line (`emptySelectionClipboard`).
    pub empty_selection_clipboard: bool,
    pub multi_cursor_paste: MultiCursorPaste,
}

impl Default for CursorConfig {
    fn default() -> Self {
        Self {
            tab_size: 4,
            indent_size: 4,
            insert_spaces: true,
            word_separators: WordClassifier::default(),
            merge_overlapping: true,
            cursor_limit: 10_000,
            auto_closing_brackets: AutoClosingStrategy::LanguageDefined,
            auto_closing_quotes: AutoClosingStrategy::LanguageDefined,
            auto_closing_comments: AutoClosingStrategy::LanguageDefined,
            auto_closing_delete: AutoClosingEditStrategy::Auto,
            auto_closing_overtype: AutoClosingEditStrategy::Auto,
            auto_surround: AutoSurround::LanguageDefined,
            auto_indent: AutoIndent::Full,
            use_tab_stops: true,
            empty_selection_clipboard: true,
            multi_cursor_paste: MultiCursorPaste::Spread,
        }
    }
}

/// A text model and its cursors (VS Code's `CursorsController` with its `CursorCollection`). Undo steps keep
/// the selections, so undo puts the cursors back.
#[derive(Clone, Debug)]
pub struct Editor {
    model: TextModel<Vec<Selection>>,
    config: CursorConfig,
    /// Never empty; the first is the primary cursor, the others in the order they were added.
    cursors: Vec<CursorState>,
    last_added: usize,
    language: LanguageConfig,
    prev_edit: EditOperationType,
    auto_closed: Vec<AutoClosed>,
}

impl Editor {
    /// An editor on `model` with one cursor at the start.
    pub fn new(model: TextModel<Vec<Selection>>, config: CursorConfig) -> Self {
        let start = CursorState::from_selection(Selection::caret(Position::new(0, 0)));
        Self {
            model,
            config,
            cursors: vec![start],
            last_added: 0,
            language: LanguageConfig::plain_text(),
            prev_edit: EditOperationType::Other,
            auto_closed: Vec::new(),
        }
    }

    pub fn language(&self) -> &LanguageConfig {
        &self.language
    }

    /// Uses another language's brackets, pairs, Enter and indentation rules. The closing characters typed so
    /// far are forgotten.
    pub fn set_language(&mut self, language: LanguageConfig) {
        self.language = language;
        self.auto_closed.clear();
    }

    pub fn model(&self) -> &TextModel<Vec<Selection>> {
        &self.model
    }

    pub fn config(&self) -> &CursorConfig {
        &self.config
    }

    pub fn text(&self) -> String {
        self.model.text()
    }

    /// The selections of all cursors, the primary one first.
    pub fn selections(&self) -> Vec<Selection> {
        self.cursors.iter().map(CursorState::selection).collect()
    }

    pub fn primary(&self) -> Selection {
        self.cursors[0].selection()
    }

    pub fn cursor_states(&self) -> &[CursorState] {
        &self.cursors
    }

    /// The index of the cursor added last (`getLastAddedCursorIndex`).
    pub fn last_added_cursor(&self) -> usize {
        if self.cursors.len() == 1 { 0 } else { self.last_added }
    }

    fn lines(&self) -> Lines<'_> {
        Lines(self.model.tree())
    }

    /// Puts the cursors where the selections say (`setSelections`). The first becomes the primary cursor.
    pub fn set_selections(&mut self, selections: &[Selection]) {
        assert!(!selections.is_empty(), "an editor has at least one cursor");
        self.set_states(selections.iter().map(|&s| CursorState::from_selection(s)).collect());
    }

    /// Replaces the cursors (`CursorsController.setStates`): at most `cursor_limit`, positions moved into the
    /// text, then overlapping cursors merged.
    pub fn set_states(&mut self, mut states: Vec<CursorState>) {
        states.truncate(self.config.cursor_limit.max(1));
        self.set_states_unchecked(states);
        self.validate_auto_closed();
    }

    /// Replaces the cursors with valid states and merges them.
    fn replace_states(&mut self, states: Vec<CursorState>) {
        assert!(!states.is_empty(), "an editor has at least one cursor");
        // `CursorCollection._setSecondaryStates`: cursors are added at the end and removed from the end.
        let mut len = self.cursors.len();
        while len < states.len() {
            len += 1;
            self.last_added = len - 1;
        }
        while len > states.len() {
            if self.last_added >= len - 1 {
                self.last_added -= 1;
            }
            len -= 1;
        }
        self.cursors = states;
        self.normalize();
    }

    /// Removes a secondary cursor (`_removeSecondaryCursor`, which counts secondary cursors from 0).
    fn remove_cursor(&mut self, index: usize) {
        if self.last_added >= index {
            self.last_added -= 1;
        }
        self.cursors.remove(index);
    }

    /// Merges cursors that overlap, or touch when one of them is empty (`CursorCollection.normalize`). The
    /// cursor added earlier survives; the selection's direction is the survivor's, unless the other one was the
    /// cursor added last.
    fn normalize(&mut self) {
        if self.cursors.len() == 1 || !self.config.merge_overlapping {
            return;
        }
        struct Sorted {
            index: usize,
            selection: Selection,
        }
        let mut sorted: Vec<Sorted> =
            self.cursors.iter().enumerate().map(|(index, c)| Sorted { index, selection: c.selection() }).collect();
        sorted.sort_by_key(|s| (s.selection.start(), s.selection.end()));
        let mut i = 0;
        while i + 1 < sorted.len() {
            let (current, next) = (sorted[i].selection, sorted[i + 1].selection);
            let merge = if next.is_empty() || current.is_empty() {
                next.start() <= current.end()
            } else {
                next.start() < current.end()
            };
            if !merge {
                i += 1;
                continue;
            }
            let (winner, loser) = if sorted[i].index < sorted[i + 1].index { (i, i + 1) } else { (i + 1, i) };
            let (winner_index, loser_index) = (sorted[winner].index, sorted[loser].index);
            let (winner_sel, loser_sel) = (sorted[winner].selection, sorted[loser].selection);
            if loser_sel != winner_sel {
                let range = loser_sel.range().plus(&winner_sel.range());
                let forward = if loser_index == self.last_added {
                    self.last_added = winner_index;
                    loser_sel.is_forward()
                } else {
                    winner_sel.is_forward()
                };
                let merged = if forward {
                    Selection::new(range.start, range.end)
                } else {
                    Selection::new(range.end, range.start)
                };
                sorted[winner].selection = merged;
                self.cursors[winner_index] = CursorState::from_selection(merged);
            }
            for s in sorted.iter_mut() {
                if s.index > loser_index {
                    s.index -= 1;
                }
            }
            sorted.remove(loser);
            self.remove_cursor(loser_index);
            // The same place is looked at again, with the cursor that now follows it.
        }
    }

    // ---- Navigation (`coreCommands.ts`): every move closes the open undo step ----------------------------------

    fn move_all(&mut self, f: impl Fn(&Lines, &CursorConfig, &CursorState) -> CursorState) {
        self.model.push_stack_element();
        let lines = self.lines();
        let states = self.cursors.iter().map(|c| f(&lines, &self.config, c)).collect();
        self.set_states(states);
    }

    /// Left arrow (`cursorLeft`, `cursorLeftSelect` with `select`).
    pub fn cursor_left(&mut self, select: bool) {
        self.move_all(|l, _, c| moves::move_left(l, c, select));
    }

    pub fn cursor_right(&mut self, select: bool) {
        self.move_all(|l, _, c| moves::move_right(l, c, select));
    }

    pub fn cursor_up(&mut self, select: bool) {
        self.move_all(|l, cfg, c| moves::move_up(l, cfg.tab_size, c, select));
    }

    pub fn cursor_down(&mut self, select: bool) {
        self.move_all(|l, cfg, c| moves::move_down(l, cfg.tab_size, c, select));
    }

    /// Home: the first non-blank character of the line, then its start.
    pub fn cursor_home(&mut self, select: bool) {
        self.move_all(|l, _, c| moves::move_to_line_start(l, c, select));
    }

    /// End. `sticky`: the cursors then stay at line ends when moving up and down.
    pub fn cursor_end(&mut self, select: bool, sticky: bool) {
        self.move_all(|l, _, c| moves::move_to_line_end(l, c, select, sticky));
    }

    /// Ctrl+Home.
    pub fn cursor_top(&mut self, select: bool) {
        self.move_all(|_, _, c| moves::move_to_text_start(c, select));
    }

    /// Ctrl+End.
    pub fn cursor_bottom(&mut self, select: bool) {
        self.move_all(|l, _, c| moves::move_to_text_end(l, c, select));
    }

    /// Word moves (`cursorWordLeft` is `WordStartFast`, `cursorWordEndRight` is `WordEnd`). The selections lose
    /// what they remembered: they are set again from anchor and position.
    pub fn cursor_word(&mut self, right: bool, nav: WordNavigation, select: bool) {
        let lines = self.lines();
        let multi = self.cursors.len() > 1;
        let ws = &self.config.word_separators;
        let states = self
            .cursors
            .iter()
            .map(|c| {
                let s = c.selection();
                let to = if right {
                    words::move_word_right(&lines, ws, s.active, nav)
                } else {
                    words::move_word_left(&lines, ws, s.active, nav, multi)
                };
                CursorState::from_selection(if select { Selection::new(s.anchor, to) } else { Selection::caret(to) })
            })
            .collect();
        self.model.push_stack_element();
        self.set_states(states);
    }

    /// Selects the whole text, leaving one cursor.
    pub fn select_all(&mut self) {
        self.model.push_stack_element();
        let end = self.lines().last();
        self.set_states(vec![CursorState::from_selection(Selection::new(Position::new(0, 0), end))]);
    }

    /// Selects the lines of each selection, with the line break after them (`expandLineSelection`, Ctrl+L).
    pub fn expand_line_selection(&mut self) {
        self.move_all(|l, _, c| {
            let s = c.selection();
            let last = l.count() - 1;
            let end = if s.end().line == last { l.last() } else { Position::new(s.end().line + 1, 0) };
            CursorState::new(TextRange::empty(Position::new(s.start().line, 0)), SelectionStartKind::Simple, 0, end, 0)
        });
    }

    /// Escape: one cursor, the primary one, without its selection (`cancelSelection`).
    pub fn cancel_selection(&mut self) {
        self.model.push_stack_element();
        let primary = self.cursors[0];
        let state = if primary.has_selection() {
            CursorState::from_selection(Selection::caret(primary.position))
        } else {
            primary
        };
        self.set_states(vec![state]);
    }

    /// Escape with several cursors: only the primary one stays (`removeSecondaryCursors`).
    pub fn remove_secondary_cursors(&mut self) {
        self.model.push_stack_element();
        self.set_states(vec![self.cursors[0]]);
    }

    /// A click: one cursor at `to`, or the primary cursor's selection extended to it (`moveTo`,
    /// `moveToSelect`).
    pub fn move_to(&mut self, to: Position, select: bool) {
        let to = self.lines().validate(to);
        let state = self.cursors[0].move_to(select, to, 0);
        self.model.push_stack_element();
        self.set_states(vec![state]);
    }

    /// Alt+click: a new cursor at `at`, or, with several cursors, removing the one whose selection holds it
    /// (`createCursor`).
    pub fn create_cursor(&mut self, at: Position) {
        let at = self.lines().validate(at);
        let mut states = self.cursors.clone();
        if states.len() > 1
            && let Some(i) = states.iter().position(|s| s.selection().range().contains(at))
        {
            states.remove(i);
        } else {
            states.push(self.cursors[0].move_to(false, at, 0));
        }
        self.model.push_stack_element();
        self.set_states(states);
    }

    /// Ctrl+Alt+Up and Down: a cursor added above or below each one (`insertCursorAbove`, `insertCursorBelow`).
    pub fn insert_cursor(&mut self, below: bool) {
        self.model.push_stack_element();
        let lines = self.lines();
        let mut states = Vec::with_capacity(self.cursors.len() * 2);
        for c in &self.cursors {
            states.push(*c);
            states.push(moves::translate(&lines, self.config.tab_size, c, below));
        }
        self.set_states(states);
    }
}

/// A cursor state moved into the text; what it remembered is dropped for positions that had to move
/// (`Cursor._setState`).
fn validate(lines: &Lines, s: CursorState) -> CursorState {
    let selection_start = lines.validate_range(s.selection_start);
    let position = lines.validate(s.position);
    CursorState {
        selection_start,
        selection_start_leftover: if selection_start == s.selection_start { s.selection_start_leftover } else { 0 },
        position,
        leftover: if position == s.position { s.leftover } else { 0 },
        ..s
    }
}
