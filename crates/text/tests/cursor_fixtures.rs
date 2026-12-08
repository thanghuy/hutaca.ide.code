//! Replays `fixtures/cursor.json`: commands run on VS Code's own editor (in Chromium) and the selections and text
//! after each one. The file comes from `tools/vscode-oracle/cursor.mjs`.
//!
//! VS Code's positions are lines and columns from 1, columns in UTF-16 code units; here they become lines from 0
//! and byte columns of the line they are on.

use hutaca_text::cursor::LanguageConfig;
use hutaca_text::cursor::{
    AutoClosingEditStrategy, AutoClosingStrategy, AutoIndent, AutoSurround, MultiCursorPaste, WordNavigation,
};
use hutaca_text::{CursorConfig, Editor, Position, Selection, TextModel};
use serde_json::Value;

fn fixtures() -> Value {
    serde_json::from_str(include_str!("fixtures/cursor.json")).expect("cursor.json")
}

fn lines_of(text: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find(['\r', '\n']) {
        lines.push(&rest[..i]);
        let skip = if rest[i..].starts_with("\r\n") { 2 } else { 1 };
        rest = &rest[i + skip..];
    }
    lines.push(rest);
    lines
}

fn n(v: &Value) -> usize {
    v.as_u64().expect("number") as usize
}

/// VS Code's (line, column) in `lines`, as a position.
fn pos(lines: &[&str], line: &Value, column: &Value) -> Position {
    let (line, column) = (n(line) - 1, n(column) - 1);
    let text = lines[line];
    let mut units = 0;
    for (i, c) in text.char_indices() {
        if units >= column {
            assert_eq!(units, column, "column {column} inside a character of {text:?}");
            return Position::new(line, i);
        }
        units += c.len_utf16();
    }
    assert_eq!(units, column, "column {} past the end of {text:?}", column + 1);
    Position::new(line, text.len())
}

fn selections(lines: &[&str], v: &Value) -> Vec<Selection> {
    let all = v.as_array().unwrap().iter();
    all.map(|s| Selection::new(pos(lines, &s[0], &s[1]), pos(lines, &s[2], &s[3]))).collect()
}

/// A position drawn on an earlier text, which the editor moves into the text as VS Code does: a line past the
/// end or a column past its line stay out of range, a column inside a character goes to its start.
fn loose_pos(lines: &[&str], line: &Value, column: &Value) -> Position {
    let (line, column) = (n(line) - 1, n(column) - 1);
    let Some(text) = lines.get(line) else { return Position::new(line, column) };
    let mut units = 0;
    for (i, c) in text.char_indices() {
        if units + c.len_utf16() > column {
            return Position::new(line, i);
        }
        units += c.len_utf16();
    }
    Position::new(line, if units == column { text.len() } else { usize::MAX })
}

fn loose_selections(lines: &[&str], v: &Value) -> Vec<Selection> {
    let all = v.as_array().unwrap().iter();
    all.map(|s| Selection::new(loose_pos(lines, &s[0], &s[1]), loose_pos(lines, &s[2], &s[3]))).collect()
}

fn closing(v: &Value, default: AutoClosingStrategy) -> AutoClosingStrategy {
    match v.as_str() {
        None => default,
        Some("always") => AutoClosingStrategy::Always,
        Some("languageDefined") => AutoClosingStrategy::LanguageDefined,
        Some("beforeWhitespace") => AutoClosingStrategy::BeforeWhitespace,
        Some("never") => AutoClosingStrategy::Never,
        Some(other) => panic!("autoClosing {other}"),
    }
}

fn closing_edit(v: &Value, default: AutoClosingEditStrategy) -> AutoClosingEditStrategy {
    match v.as_str() {
        None => default,
        Some("always") => AutoClosingEditStrategy::Always,
        Some("auto") => AutoClosingEditStrategy::Auto,
        Some("never") => AutoClosingEditStrategy::Never,
        Some(other) => panic!("autoClosing edit {other}"),
    }
}

fn config(scenario: &Value) -> CursorConfig {
    let m = &scenario["model"];
    let e = &scenario["editor"];
    let tab_size = m["tabSize"].as_u64().map_or(4, |t| t as usize);
    let d = CursorConfig::default();
    CursorConfig {
        tab_size,
        indent_size: m["indentSize"].as_u64().map_or(tab_size, |t| t as usize),
        insert_spaces: m["insertSpaces"].as_bool().unwrap_or(true),
        auto_closing_brackets: closing(&e["autoClosingBrackets"], d.auto_closing_brackets),
        auto_closing_quotes: closing(&e["autoClosingQuotes"], d.auto_closing_quotes),
        auto_closing_comments: closing(&e["autoClosingComments"], d.auto_closing_comments),
        auto_closing_delete: closing_edit(&e["autoClosingDelete"], d.auto_closing_delete),
        auto_closing_overtype: closing_edit(&e["autoClosingOvertype"], d.auto_closing_overtype),
        auto_surround: match e["autoSurround"].as_str() {
            None | Some("languageDefined") => AutoSurround::LanguageDefined,
            Some("quotes") => AutoSurround::Quotes,
            Some("brackets") => AutoSurround::Brackets,
            Some("never") => AutoSurround::Never,
            Some(other) => panic!("autoSurround {other}"),
        },
        auto_indent: match e["autoIndent"].as_str() {
            None | Some("full") => AutoIndent::Full,
            Some("advanced") => AutoIndent::Advanced,
            Some("brackets") => AutoIndent::Brackets,
            Some("keep") => AutoIndent::Keep,
            Some("none") => AutoIndent::None,
            Some(other) => panic!("autoIndent {other}"),
        },
        use_tab_stops: e["useTabStops"].as_bool().unwrap_or(d.use_tab_stops),
        empty_selection_clipboard: e["emptySelectionClipboard"].as_bool().unwrap_or(d.empty_selection_clipboard),
        multi_cursor_paste: match e["multiCursorPaste"].as_str() {
            None | Some("spread") => MultiCursorPaste::Spread,
            Some("full") => MultiCursorPaste::Full,
            Some(other) => panic!("multiCursorPaste {other}"),
        },
        ..d
    }
}

fn run(editor: &mut Editor, step: &Value) {
    let name = step[0].as_str().unwrap();
    let (base, select) = match name.strip_suffix("Select") {
        Some(base) if base != "MoveTo" => (base, true),
        _ => (name, false),
    };
    let lines_text = editor.text();
    let lines = lines_of(&lines_text);
    let word = |e: &mut Editor, right, nav| e.cursor_word(right, nav, select);
    match base {
        "CursorLeft" => editor.cursor_left(select),
        "CursorRight" => editor.cursor_right(select),
        "CursorUp" => editor.cursor_up(select),
        "CursorDown" => editor.cursor_down(select),
        "CursorHome" => editor.cursor_home(select),
        "CursorEnd" => editor.cursor_end(select, false),
        "CursorTop" => editor.cursor_top(select),
        "CursorBottom" => editor.cursor_bottom(select),
        "CursorWordLeft" => word(editor, false, WordNavigation::WordStartFast),
        "CursorWordStartLeft" => word(editor, false, WordNavigation::WordStart),
        "CursorWordEndLeft" => word(editor, false, WordNavigation::WordEnd),
        "CursorWordRight" | "CursorWordEndRight" => word(editor, true, WordNavigation::WordEnd),
        "CursorWordStartRight" => word(editor, true, WordNavigation::WordStart),
        "MoveTo" => editor.move_to(loose_pos(&lines, &step[1], &step[2]), false),
        "MoveToSelect" => editor.move_to(loose_pos(&lines, &step[1], &step[2]), true),
        "CreateCursor" => editor.create_cursor(loose_pos(&lines, &step[1], &step[2])),
        "SetSelections" => editor.set_selections(&loose_selections(&lines, &step[1])),
        "SelectAll" => editor.select_all(),
        "ExpandLineSelection" => editor.expand_line_selection(),
        "CancelSelection" => editor.cancel_selection(),
        "RemoveSecondaryCursors" => editor.remove_secondary_cursors(),
        "InsertCursorAbove" => editor.insert_cursor(false),
        "InsertCursorBelow" => editor.insert_cursor(true),
        "Type" => editor.type_text(step[1].as_str().unwrap()),
        "Paste" => {
            let per_cursor: Option<Vec<String>> =
                step.get(3).map(|v| v.as_array().unwrap().iter().map(|t| t.as_str().unwrap().to_string()).collect());
            editor.paste(step[1].as_str().unwrap(), step[2].as_bool().unwrap(), per_cursor.as_deref());
        }
        "Cut" => editor.cut(),
        "Tab" => editor.tab(),
        "Outdent" => editor.outdent(),
        "DeleteLeft" => editor.delete_left(),
        "DeleteRight" => editor.delete_right(),
        "DeleteWordLeft" => editor.delete_word_left(WordNavigation::WordStart, true),
        "DeleteWordStartLeft" => editor.delete_word_left(WordNavigation::WordStart, false),
        "DeleteWordEndLeft" => editor.delete_word_left(WordNavigation::WordEnd, false),
        "DeleteWordRight" => editor.delete_word_right(WordNavigation::WordEnd, true),
        "DeleteWordStartRight" => editor.delete_word_right(WordNavigation::WordStart, false),
        "DeleteWordEndRight" => editor.delete_word_right(WordNavigation::WordEnd, false),
        "Undo" => editor.undo(),
        "Redo" => editor.redo(),
        other => panic!("unknown command {other}"),
    }
}

/// Replays one scenario; the first step where Hutaca and VS Code differ.
fn replay(scenario: &Value, languages: &Value) -> Result<usize, String> {
    let name = scenario["name"].as_str().unwrap();
    let mut text = scenario["text"].as_str().unwrap().to_string();
    let mut model = TextModel::new(&text);
    model.set_trim_auto_whitespace(scenario["model"]["trimAutoWhitespace"].as_bool().unwrap_or(true));
    let mut editor = Editor::new(model, config(scenario));
    if let Some(language) = scenario["language"].as_str() {
        let json = serde_json::to_string(&languages[language]).unwrap();
        editor.set_language(LanguageConfig::from_json(&json).expect("language configuration"));
    }
    let mut steps = 0;
    for (i, (step, state)) in
        scenario["steps"].as_array().unwrap().iter().zip(scenario["states"].as_array().unwrap()).enumerate()
    {
        let what = format!("{name}, step {} {step}", i + 1);
        let before = editor.text();
        run(&mut editor, step);
        if let Some(t) = state["text"].as_str() {
            text = t.to_string();
        }
        if editor.text() != text {
            return Err(format!("{what}: text\n  before {before:?}\n  got    {:?}\n  vscode {text:?}", editor.text()));
        }
        let expected = selections(&lines_of(&text), &state["sel"]);
        if editor.selections() != expected {
            return Err(format!(
                "{what}: selections in {text:?}\n  got    {:?}\n  vscode {expected:?}",
                editor.selections()
            ));
        }
        steps += 1;
    }
    Ok(steps)
}

#[test]
fn cursors_match_vscode() {
    let f = fixtures();
    let scenarios = f["scenarios"].as_array().unwrap();
    assert!(scenarios.len() >= 100);
    let mut steps = 0;
    let mut failures = Vec::new();
    for scenario in scenarios {
        match replay(scenario, &f["languages"]) {
            Ok(n) => steps += n,
            Err(e) => failures.push(e),
        }
    }
    let shown: Vec<&String> = failures.iter().take(8).collect();
    assert!(
        failures.is_empty(),
        "{} scenarios differ from VS Code; the first ones:\n{}",
        failures.len(),
        shown.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("\n")
    );
    assert!(steps > 25000, "{steps} steps compared");
}
