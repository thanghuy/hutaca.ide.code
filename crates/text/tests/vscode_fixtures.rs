//! Replays `fixtures/piece_tree.json` and compares with what VS Code's own piece tree answered.
//!
//! The file comes from `tools/vscode-oracle` (VS Code's tests turned into data, plus seeded random edits).
//! Its offsets and columns are VS Code's: UTF-16 code units, lines and columns from 1. Here they are turned into
//! bytes on a plain `String` that gets the same edits.

use hutaca_text::{Eol, PieceTree, Position, TextBufferBuilder};
use serde_json::Value;

fn fixtures() -> Value {
    let text = include_str!("fixtures/piece_tree.json");
    serde_json::from_str(text).expect("piece_tree.json")
}

/// The byte offset of UTF-16 offset `u16` in `s`; past the end, the end (VS Code's tests delete past the end).
fn byte_of(s: &str, u16: usize) -> usize {
    let mut units = 0;
    for (i, c) in s.char_indices() {
        if units >= u16 {
            return i;
        }
        units += c.len_utf16();
    }
    s.len()
}

fn usize_of(v: &Value) -> usize {
    v.as_u64().expect("number") as usize
}

fn build(case: &Value) -> PieceTree {
    let mut b = TextBufferBuilder::new();
    for c in case["chunks"].as_array().unwrap() {
        b.accept_chunk(c.as_str().unwrap());
    }
    b.finish(case["normalize_eol"].as_bool().unwrap(), Eol::Lf).tree
}

#[test]
fn builder_matches_vscode() {
    let f = fixtures();
    for case in f["builder"].as_array().unwrap() {
        let mut b = TextBufferBuilder::new();
        for c in case["chunks"].as_array().unwrap() {
            b.accept_chunk(c.as_str().unwrap());
        }
        let built = b.finish(case["normalize_eol"].as_bool().unwrap(), Eol::Lf);
        let what = format!("builder {case}");
        assert_eq!(built.bom, case["bom"].as_bool().unwrap(), "{what}");
        assert_eq!(built.eol.as_str(), case["eol"].as_str().unwrap(), "{what}");
        assert_eq!(built.tree.text(), case["text"].as_str().unwrap(), "{what}");
        assert_eq!(built.tree.line_count(), usize_of(&case["line_count"]), "{what}");
        built.tree.check();
    }
}

#[test]
fn edits_match_vscode() {
    let f = fixtures();
    let cases = f["cases"].as_array().unwrap();
    assert!(cases.len() > 100, "the fixture has VS Code's tests and the random cases");
    let mut checked = 0;
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let mut tree = build(case);
        let mut mirror = tree.text();
        let ops = case["ops"].as_array().unwrap();
        let checks = case["checks"].as_array().unwrap();
        let mut next_check = 0;
        for done in 0..=ops.len() {
            if done > 0 {
                let op = &ops[done - 1];
                if let Some(ins) = op.get("insert") {
                    let at = byte_of(&mirror, usize_of(&ins[0]));
                    let text = ins[1].as_str().unwrap();
                    tree.insert(at, text);
                    mirror.insert_str(at, text);
                } else {
                    let del = &op["delete"];
                    let start16 = usize_of(&del[0]);
                    let at = byte_of(&mirror, start16);
                    let end = byte_of(&mirror, start16 + usize_of(&del[1]));
                    tree.delete(at, end - at);
                    mirror.replace_range(at..end, "");
                }
                tree.check();
            }
            while next_check < checks.len() && usize_of(&checks[next_check]["after"]) == done {
                compare(&tree, &mirror, &checks[next_check], &format!("{name}, after {done} edits"));
                next_check += 1;
                checked += 1;
            }
        }
        assert_eq!(next_check, checks.len(), "{name}: every check reached");
    }
    assert!(checked > 600, "{checked} states compared");
}

fn compare(tree: &PieceTree, mirror: &str, check: &Value, what: &str) {
    assert_eq!(tree.text(), mirror, "{what}: text");
    assert_eq!(mirror, check["text"].as_str().unwrap(), "{what}: same text as VS Code");
    let lines = check["lines"].as_array().unwrap();
    assert_eq!(tree.line_count(), usize_of(&check["line_count"]), "{what}: line count");
    assert_eq!(tree.line_count(), lines.len(), "{what}");
    for (i, line) in lines.iter().enumerate() {
        assert_eq!(tree.line(i), line.as_str().unwrap(), "{what}: line {i}");
    }
    for (i, start) in check["line_starts"].as_array().unwrap().iter().enumerate() {
        assert_eq!(tree.line_start(i), byte_of(mirror, usize_of(start)), "{what}: start of line {i}");
    }
    for p in check["positions"].as_array().unwrap() {
        let offset = byte_of(mirror, usize_of(&p[0]));
        let line = usize_of(&p[1]) - 1;
        let line_start = tree.line_start(line);
        let column = byte_of(&mirror[line_start..], usize_of(&p[2]) - 1);
        let pos = Position::new(line, column);
        assert_eq!(tree.position_at(offset), pos, "{what}: position of offset {offset}");
        assert_eq!(tree.offset_at(pos), offset, "{what}: offset of {pos:?}");
    }
    for s in check["slices"].as_array().unwrap() {
        let (a, b) = (byte_of(mirror, usize_of(&s[0])), byte_of(mirror, usize_of(&s[1])));
        assert_eq!(tree.slice(a..b), s[2].as_str().unwrap(), "{what}: text in {a}..{b}");
    }
}
