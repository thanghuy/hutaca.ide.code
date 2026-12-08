//! Replays `fixtures/text_model.json` and compares with what VS Code's own `TextModel` answered: groups of
//! edits, the compression of undo steps, and sequences of edits, undo stops, undo and redo.
//!
//! The file comes from `tools/vscode-oracle` (VS Code's tests run with recorders, plus seeded random input).
//! Its offsets are UTF-16 code units; here they become UTF-8 bytes of the text they point into.

use hutaca_text::{Edit, EditError, Eol, TextChange, TextModel, compress};
use serde_json::Value;

fn fixtures() -> Value {
    serde_json::from_str(include_str!("fixtures/text_model.json")).expect("text_model.json")
}

/// The byte offset of UTF-16 offset `u16` in `s`.
fn byte_of(s: &str, u16: usize) -> usize {
    let mut units = 0;
    for (i, c) in s.char_indices() {
        if units >= u16 {
            return i;
        }
        units += c.len_utf16();
    }
    assert_eq!(units, u16, "UTF-16 offset {u16} past the end of {s:?}");
    s.len()
}

fn usize_of(v: &Value) -> usize {
    v.as_u64().expect("number") as usize
}

fn str_of(v: &Value) -> &str {
    v.as_str().expect("string")
}

fn eol_of(v: &Value) -> Eol {
    match str_of(v) {
        "\n" => Eol::Lf,
        "\r\n" => Eol::CrLf,
        other => panic!("eol {other:?}"),
    }
}

/// `[start, end, text]` in `text`.
fn edits_of(v: &Value, text: &str) -> Vec<Edit> {
    let edits = v.as_array().unwrap().iter();
    edits.map(|e| Edit::new(byte_of(text, usize_of(&e[0]))..byte_of(text, usize_of(&e[1])), str_of(&e[2]))).collect()
}

/// `[old offset, old text, new offset, new text]`, the old offset in `old`, the new one in `new`.
fn change_of(v: &Value, old: &str, new: &str) -> TextChange {
    TextChange::new(byte_of(old, usize_of(&v[0])), str_of(&v[1]), byte_of(new, usize_of(&v[2])), str_of(&v[3]))
}

fn changes_of(v: &Value, old: &str, new: &str) -> Vec<TextChange> {
    v.as_array().unwrap().iter().map(|c| change_of(c, old, new)).collect()
}

fn model_of(text: &str, eol: Eol) -> TextModel {
    let mut model: TextModel = TextModel::new(text);
    model.set_eol(eol);
    assert_eq!(model.text(), text, "VS Code's text, as the model holds it");
    model
}

#[test]
fn edit_groups_match_vscode() {
    let f = fixtures();
    let cases = f["apply"].as_array().unwrap();
    assert!(cases.len() > 100, "VS Code's tests and the random cases");
    for case in cases {
        let what = str_of(&case["name"]);
        let text = str_of(&case["text"]);
        let mut model = model_of(text, eol_of(&case["eol"]));
        let edits = edits_of(&case["edits"], text);
        let version = model.version_id();
        let applied = model.apply_edits(edits);
        if case.get("error").is_some() {
            assert!(matches!(applied, Err(EditError::Overlap { .. })), "{what}: {applied:?}");
            assert_eq!(model.text(), text, "{what}: refused edits change nothing");
            assert_eq!(model.version_id(), version, "{what}");
            continue;
        }
        let applied = applied.unwrap_or_else(|e| panic!("{what}: {e}"));
        let result = str_of(&case["result"]);
        assert_eq!(model.text(), result, "{what}: text after the edits");
        model.tree().check();
        assert_eq!(applied.changes, changes_of(&case["changes"], text, result), "{what}: changes");
        let changed = !applied.content.is_empty();
        assert_eq!(model.version_id(), version + u64::from(changed), "{what}: one version per group");

        // The changes undo the group, and undoing that gives the group back (VS Code's synced-model check).
        let undo = applied.changes.iter().map(TextChange::undo_edit).collect();
        let back = model.apply_edits(undo).unwrap_or_else(|e| panic!("{what}: undo: {e}"));
        assert_eq!(model.text(), text, "{what}: text after the inverse edits");
        let again: Vec<Edit> = back.changes.iter().map(TextChange::undo_edit).collect();
        let mut model = model_of(text, eol_of(&case["eol"]));
        model.apply_edits(again).unwrap();
        assert_eq!(model.text(), result, "{what}: the inverse of the inverse");
    }
}

#[test]
fn compression_matches_vscode() {
    let f = fixtures();
    let cases = f["compress"].as_array().unwrap();
    assert!(cases.len() > 100);
    for case in cases {
        let what = str_of(&case["name"]);
        // VS Code's own cases are ASCII: UTF-16 offsets are bytes.
        let ascii = String::from_utf8(vec![b' '; 4096]).unwrap();
        let texts: Vec<&str> = match case["texts"].as_array() {
            Some(t) => t.iter().map(str_of).collect(),
            None => vec![&ascii; 3],
        };
        let prev = changes_of(&case["prev"], texts[0], texts[1]);
        let curr = changes_of(&case["curr"], texts[1], texts[2]);
        let expected = changes_of(&case["result"], texts[0], texts[2]);
        assert_eq!(compress(prev, curr), expected, "{what}");
    }
}

#[test]
fn undo_and_redo_match_vscode() {
    let f = fixtures();
    let stacks = f["stacks"].as_array().unwrap();
    let mut steps_done = 0;
    for stack in stacks {
        let name = str_of(&stack["name"]);
        let mut model: TextModel = TextModel::new(str_of(&stack["text"]));
        compare(&model, stack, &format!("{name}, start"));
        for (i, step) in stack["steps"].as_array().unwrap().iter().enumerate() {
            let what = format!("{name}, step {} ({})", i + 1, str_of(&step["op"]));
            match str_of(&step["op"]) {
                "push" => {
                    let edits = edits_of(&step["edits"], &model.text());
                    model.push_edits(None, edits, |_, _| None).unwrap_or_else(|e| panic!("{what}: {e}"));
                }
                "stop" => model.push_stack_element(),
                "reopen" => model.pop_stack_element(),
                "undo" => {
                    model.undo();
                }
                "redo" => {
                    model.redo();
                }
                "eol" => {
                    model.push_stack_element();
                    model.push_eol(eol_of(&step["eol"]));
                    model.push_stack_element();
                }
                op => panic!("{what}: unknown step {op}"),
            }
            model.tree().check();
            compare(&model, step, &what);
            steps_done += 1;
        }
    }
    assert!(steps_done > 2000, "{steps_done} steps compared");
}

fn compare(model: &TextModel, state: &Value, what: &str) {
    assert_eq!(model.text(), str_of(&state["text"]), "{what}: text");
    assert_eq!(model.eol(), eol_of(&state["eol"]), "{what}: eol");
    assert_eq!(model.version_id(), state["version"].as_u64().unwrap(), "{what}: version");
    assert_eq!(model.alternative_version_id(), state["alt"].as_u64().unwrap(), "{what}: alternative version");
    assert_eq!(model.can_undo(), state["can_undo"].as_bool().unwrap(), "{what}: can undo");
    assert_eq!(model.can_redo(), state["can_redo"].as_bool().unwrap(), "{what}: can redo");
}
