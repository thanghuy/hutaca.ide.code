//! Find, checked against VS Code's own TextModel (`tools/vscode-oracle/search.mjs`).

use std::path::Path;

use hutaca_text::cursor::{TextRange, USUAL_WORD_SEPARATORS};
use hutaca_text::search::{FindMatch, SearchParams, find_matches, find_next_match, find_previous_match};
use hutaca_text::{PieceTree, Position, TextModel};
use serde_json::{Value, json};

/// VS Code's position (from 1, UTF-16) as Hutaca's.
fn position(tree: &PieceTree, line: u64, column: u64) -> Position {
    let line = (line - 1) as usize;
    let text = tree.line(line);
    let mut units = 0;
    let mut byte = text.len();
    for (i, c) in text.char_indices() {
        if units >= column - 1 {
            byte = i;
            break;
        }
        units += c.len_utf16() as u64;
    }
    Position::new(line, byte)
}

fn vscode(tree: &PieceTree, p: Position) -> [u64; 2] {
    [p.line as u64 + 1, tree.line(p.line)[..p.column].encode_utf16().count() as u64 + 1]
}

fn found(tree: &PieceTree, m: &FindMatch) -> Value {
    let [sl, sc] = vscode(tree, m.range.start);
    let [el, ec] = vscode(tree, m.range.end);
    json!([sl, sc, el, ec, m.matches])
}

#[test]
fn matches_vscode_search() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/search.json");
    let fixture: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let mut queries = 0;
    let mut failed = 0;
    for (s, scenario) in fixture["scenarios"].as_array().unwrap().iter().enumerate() {
        let model: TextModel = TextModel::new(scenario["text"].as_str().unwrap());
        let tree = model.tree();
        let last = tree.line_count() - 1;
        let end = Position::new(last, tree.line_range(last).len());
        for (q, step) in scenario["steps"].as_array().unwrap().iter().enumerate() {
            queries += 1;
            let params = SearchParams::new(
                step["search"].as_str().unwrap(),
                step["regex"].as_bool().unwrap(),
                step["match_case"].as_bool().unwrap(),
                step["words"].as_bool().unwrap().then_some(USUAL_WORD_SEPARATORS),
            );
            let capture = step["capture"].as_bool().unwrap();
            let actual = match step["kind"].as_str().unwrap() {
                "all" => {
                    let range = match step["range"].as_array() {
                        Some(r) => {
                            let n: Vec<u64> = r.iter().map(|v| v.as_u64().unwrap()).collect();
                            TextRange::new(position(tree, n[0], n[1]), position(tree, n[2], n[3]))
                        }
                        None => TextRange::new(Position::new(0, 0), end),
                    };
                    let limit = step["limit"].as_u64().unwrap() as usize;
                    Value::Array(
                        find_matches(tree, &params, range, capture, limit).iter().map(|m| found(tree, m)).collect(),
                    )
                }
                kind => {
                    let at = step["at"].as_array().unwrap();
                    let at = position(tree, at[0].as_u64().unwrap(), at[1].as_u64().unwrap());
                    let m = if kind == "next" {
                        find_next_match(tree, &params, at, capture)
                    } else {
                        find_previous_match(tree, &params, at, capture)
                    };
                    m.map_or(Value::Null, |m| found(tree, &m))
                }
            };
            if actual != step["result"] {
                if failed < 8 {
                    eprintln!(
                        "--- scenario {s} query {q}: {} {:?} regex {} case {} words {} capture {} range {} at {}\ntext:     {:?}\nexpected: {}\nactual:   {}",
                        step["kind"],
                        step["search"].as_str().unwrap(),
                        step["regex"],
                        step["match_case"],
                        step["words"],
                        capture,
                        step["range"],
                        step["at"],
                        scenario["text"].as_str().unwrap(),
                        step["result"],
                        actual
                    );
                }
                failed += 1;
            }
        }
    }
    assert!(queries >= 6000, "fixture too small");
    assert_eq!(failed, 0, "{failed} of {queries} queries differ from VS Code");
}
