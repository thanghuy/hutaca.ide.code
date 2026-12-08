//! Replays `fixtures/cursor.json`: commands run on VS Code's own editor (in Chromium) and the selections and text
//! after each one. The file comes from `tools/vscode-oracle/cursor.mjs`.
//!
//! VS Code's positions are lines and columns from 1, columns in UTF-16 code units; here they become lines from 0
//! and byte columns of the line they are on.

use hutaca_text::cursor::WordNavigation;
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

fn config(scenario: &Value) -> CursorConfig {
    let m = &scenario["model"];
    let tab_size = m["tabSize"].as_u64().map_or(4, |t| t as usize);
    CursorConfig {
        tab_size,
        indent_size: m["indentSize"].as_u64().map_or(tab_size, |t| t as usize),
        insert_spaces: m["insertSpaces"].as_bool().unwrap_or(true),
        ..CursorConfig::default()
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
        "MoveTo" => editor.move_to(pos(&lines, &step[1], &step[2]), false),
        "MoveToSelect" => editor.move_to(pos(&lines, &step[1], &step[2]), true),
        "CreateCursor" => editor.create_cursor(pos(&lines, &step[1], &step[2])),
        "SetSelections" => editor.set_selections(&selections(&lines, &step[1])),
        "SelectAll" => editor.select_all(),
        "ExpandLineSelection" => editor.expand_line_selection(),
        "CancelSelection" => editor.cancel_selection(),
        "RemoveSecondaryCursors" => editor.remove_secondary_cursors(),
        "InsertCursorAbove" => editor.insert_cursor(false),
        "InsertCursorBelow" => editor.insert_cursor(true),
        other => panic!("unknown command {other}"),
    }
}

#[test]
fn cursors_match_vscode() {
    let f = fixtures();
    let scenarios = f["scenarios"].as_array().unwrap();
    assert!(scenarios.len() >= 100);
    let mut steps = 0;
    for scenario in scenarios {
        let name = scenario["name"].as_str().unwrap();
        let mut text = scenario["text"].as_str().unwrap().to_string();
        let mut editor = Editor::new(TextModel::new(&text), config(scenario));
        for (i, (step, state)) in
            scenario["steps"].as_array().unwrap().iter().zip(scenario["states"].as_array().unwrap()).enumerate()
        {
            let what = format!("{name}, step {} {step}", i + 1);
            run(&mut editor, step);
            if let Some(t) = state["text"].as_str() {
                text = t.to_string();
            }
            assert_eq!(editor.text(), text, "{what}: text");
            let expected = selections(&lines_of(&text), &state["sel"]);
            assert_eq!(editor.selections(), expected, "{what}: selections in {text:?}");
            steps += 1;
        }
    }
    assert!(steps > 5000, "{steps} steps compared");
}
