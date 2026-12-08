//! Replays `fixtures/decorations.json` and compares with what VS Code's own `TextModel` answered: decorations
//! added, taken over, moved and removed, then carried through groups of edits, undo, redo and changes of line
//! ending; after each step every decoration, a range query and a line query.
//!
//! The file comes from `tools/vscode-oracle/decorations.mjs`. Its offsets are UTF-16 code units; here they become
//! UTF-8 bytes of the text they point into. Ids are VS Code's own counter, which the model must follow.

use std::ops::Range;

use hutaca_text::{DecorationId, DecorationOptions, Edit, Eol, Stickiness, TextModel};
use serde_json::Value;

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

fn utf16_of(s: &str, byte: usize) -> usize {
    s[..byte].encode_utf16().count()
}

fn usize_of(v: &Value) -> usize {
    v.as_u64().expect("number") as usize
}

fn range_of(v: &Value, text: &str) -> Range<usize> {
    byte_of(text, usize_of(&v[0]))..byte_of(text, usize_of(&v[1]))
}

fn options_of(v: &Value) -> DecorationOptions {
    let stickiness = match v["stickiness"].as_u64().unwrap() {
        0 => Stickiness::AlwaysGrowsWhenTypingAtEdges,
        1 => Stickiness::NeverGrowsWhenTypingAtEdges,
        2 => Stickiness::GrowsOnlyWhenTypingBefore,
        3 => Stickiness::GrowsOnlyWhenTypingAfter,
        other => panic!("stickiness {other}"),
    };
    DecorationOptions::new(stickiness).collapsing(v["collapse"].as_bool().unwrap())
}

fn ids(v: &Value) -> Vec<u64> {
    v.as_array().unwrap().iter().map(|x| x.as_u64().unwrap()).collect()
}

/// Runs one step; returns what went wrong, if anything.
fn step(model: &mut TextModel, s: &Value) -> Result<(), String> {
    let text = model.text();
    match s["op"].as_str().unwrap() {
        "delta" => {
            let old: Vec<DecorationId> = ids(&s["old"]).into_iter().map(DecorationId::from_raw).collect();
            let add =
                s["add"].as_array().unwrap().iter().map(|d| (range_of(&d["range"], &text), options_of(d))).collect();
            let owner = s["owner"].as_u64().unwrap() as u32;
            let result: Vec<u64> =
                model.delta_decorations(owner, &old, add).into_iter().map(DecorationId::get).collect();
            if result != ids(&s["result"]) {
                return Err(format!("ids {result:?}, VS Code {:?}", ids(&s["result"])));
            }
        }
        "move" => {
            let id = DecorationId::from_raw(s["id"].as_u64().unwrap());
            model.set_decoration_range(id, range_of(&s["range"], &text));
        }
        "remove_owner" => model.remove_decorations_of(s["owner"].as_u64().unwrap() as u32),
        "edit" => {
            let edits = s["edits"]
                .as_array()
                .unwrap()
                .iter()
                .map(|e| {
                    Edit::new(range_of(&e["range"], &text), e["text"].as_str().unwrap())
                        .with_force_move_markers(e["force"].as_bool().unwrap())
                })
                .collect();
            if s["stop"].as_bool().unwrap() {
                model.push_stack_element();
            }
            model.push_edits(None, edits, |_, _| None).map_err(|e| e.to_string())?;
        }
        "stop" => model.push_stack_element(),
        "undo" => {
            model.undo();
        }
        "redo" => {
            model.redo();
        }
        "eol" => {
            // The oracle closes the undo step on both sides, as VS Code's EOL command does.
            model.push_stack_element();
            model.push_eol(if s["eol"] == "\r\n" { Eol::CrLf } else { Eol::Lf });
            model.push_stack_element();
        }
        other => panic!("op {other}"),
    }
    Ok(())
}

fn compare(model: &TextModel, s: &Value, expected_text: &str) -> Result<(), String> {
    let text = model.text();
    if text != expected_text {
        return Err(format!("text {text:?}, VS Code {expected_text:?}"));
    }
    let all: Vec<[usize; 3]> = model
        .all_decorations(0)
        .into_iter()
        .map(|d| [d.id.get() as usize, utf16_of(&text, d.range.start), utf16_of(&text, d.range.end)])
        .collect();
    let expected: Vec<[usize; 3]> = s["decorations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| [usize_of(&d[0]), usize_of(&d[1]), usize_of(&d[2])])
        .collect();
    if all != expected {
        return Err(format!("decorations {all:?}, VS Code {expected:?}"));
    }
    let q = &s["query"];
    let owner = q["owner"].as_u64().unwrap() as u32;
    let sorted = |v: Vec<hutaca_text::Decoration>| {
        let mut ids: Vec<u64> = v.into_iter().map(|d| d.id.get()).collect();
        ids.sort();
        ids
    };
    let in_range = sorted(model.decorations_in_range(range_of(&q["range"], &text), owner));
    if in_range != ids(&q["in_range"]) {
        return Err(format!("in range {}: {in_range:?}, VS Code {:?}", q["range"], ids(&q["in_range"])));
    }
    let lines = &q["lines"];
    let in_lines = sorted(model.line_decorations(usize_of(&lines[0]) - 1, usize_of(&lines[1]) - 1, owner));
    if in_lines != ids(&q["in_lines"]) {
        return Err(format!("in lines {lines}: {in_lines:?}, VS Code {:?}", ids(&q["in_lines"])));
    }
    Ok(())
}

#[test]
fn decorations_match_vscode() {
    let f: Value = serde_json::from_str(include_str!("fixtures/decorations.json")).expect("decorations.json");
    let mut steps = 0;
    let mut failures = Vec::new();
    for (n, scenario) in f["scenarios"].as_array().unwrap().iter().enumerate() {
        let mut text = scenario["text"].as_str().unwrap().to_string();
        let mut model: TextModel = TextModel::new(&text);
        for (i, s) in scenario["steps"].as_array().unwrap().iter().enumerate() {
            if let Some(t) = s["text"].as_str() {
                text = t.to_string();
            }
            let result = step(&mut model, s).and_then(|_| compare(&model, s, &text));
            if let Err(e) = result {
                failures.push(format!("scenario {n}, step {i} ({}): {e}", s["op"]));
                break;
            }
            steps += 1;
        }
        model.decorations().check();
    }
    assert!(failures.is_empty(), "{} scenarios differ:\n{}", failures.len(), failures.join("\n"));
    assert!(steps >= 10_000, "only {steps} steps");
}
