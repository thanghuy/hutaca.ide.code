//! VS Code's own diff fixtures (`src/vs/editor/test/node/diffing/fixtures`, MIT licensed): each folder holds
//! two files and the diff VS Code's `DefaultLinesDiffComputer` gives for them, written as its fixture test
//! writes it (lines and columns from 1, columns in UTF-16 code units).

use std::path::Path;

use hutaca_text::cursor::TextRange;
use hutaca_text::diff::{DiffOptions, LineChange, diff_lines};
use serde_json::{Value, json};

fn read(dir: &Path, prefix: &str) -> String {
    let file = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.file_name().unwrap().to_str().unwrap().starts_with(prefix))
        .unwrap_or_else(|| panic!("no {prefix}* in {}", dir.display()));
    std::fs::read_to_string(file).unwrap().replace("\r\n", "\n").replace('\r', "\n")
}

fn line_range(r: &std::ops::Range<usize>) -> String {
    format!("[{},{})", r.start + 1, r.end + 1)
}

fn format_range(r: &TextRange, lines: &[&str]) -> String {
    let column = |line: usize, byte: usize| lines[line][..byte].encode_utf16().count() + 1;
    let (sc, ec) = (column(r.start.line, r.start.column), column(r.end.line, r.end.column));
    let eol = ec == lines[r.end.line].encode_utf16().count() + 1;
    format!("[{},{} -> {},{}{}]", r.start.line + 1, sc, r.end.line + 1, ec, if eol { " EOL" } else { "" })
}

fn diffs(changes: &[LineChange], a: &[&str], b: &[&str]) -> Value {
    Value::Array(
        changes
            .iter()
            .map(|c| {
                json!({
                    "originalRange": line_range(&c.original),
                    "modifiedRange": line_range(&c.modified),
                    "innerChanges": c.inner.iter().map(|i| json!({
                        "originalRange": format_range(&i.original, a),
                        "modifiedRange": format_range(&i.modified, b),
                    })).collect::<Vec<_>>(),
                })
            })
            .collect(),
    )
}

#[test]
fn matches_vscode_fixtures() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/diffing");
    let mut dirs: Vec<_> = std::fs::read_dir(&root).unwrap().map(|e| e.unwrap().path()).collect();
    dirs.sort();
    assert!(dirs.len() >= 58, "fixtures missing");
    let mut failed = Vec::new();
    for dir in &dirs {
        let name = dir.file_name().unwrap().to_str().unwrap().to_string();
        let (first, second) = (read(dir, "1."), read(dir, "2."));
        let a: Vec<&str> = first.split('\n').collect();
        let b: Vec<&str> = second.split('\n').collect();
        let options = DiffOptions {
            ignore_trim_whitespace: name.contains("trimws"),
            max_computation_time: None,
            compute_moves: true,
            extend_to_subwords: false,
        };
        let diff = diff_lines(&a, &b, &options);
        let mut actual = json!({ "diffs": diffs(&diff.changes, &a, &b) });
        if !diff.moves.is_empty() {
            actual["moves"] = Value::Array(
                diff.moves
                    .iter()
                    .map(|m| {
                        json!({
                            "originalRange": line_range(&m.original),
                            "modifiedRange": line_range(&m.modified),
                            "changes": diffs(&m.changes, &a, &b),
                        })
                    })
                    .collect(),
            );
        }
        let expected: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("advanced.expected.diff.json")).unwrap()).unwrap();
        let mut expected_part = json!({ "diffs": expected["diffs"] });
        if let Some(moves) = expected.get("moves") {
            expected_part["moves"] = moves.clone();
        }
        if actual != expected_part {
            eprintln!(
                "--- {name}\nexpected: {}\nactual:   {}",
                serde_json::to_string(&expected_part).unwrap(),
                serde_json::to_string(&actual).unwrap()
            );
            failed.push(name);
        }
    }
    assert!(failed.is_empty(), "{} of {} fixtures differ: {failed:?}", failed.len(), dirs.len());
}

/// The changes in VS Code's form: `[[start, end), [start, end), [[sl, sc, el, ec, sl, sc, el, ec]]]`.
fn raw(changes: &[LineChange], a: &[&str], b: &[&str]) -> Value {
    let pos = |lines: &[&str], p: hutaca_text::Position| {
        vec![p.line as i64 + 1, lines[p.line][..p.column].encode_utf16().count() as i64 + 1]
    };
    let range = |lines: &[&str], r: &TextRange| [pos(lines, r.start), pos(lines, r.end)].concat();
    Value::Array(
        changes
            .iter()
            .map(|c| {
                json!({
                    "original": [c.original.start + 1, c.original.end + 1],
                    "modified": [c.modified.start + 1, c.modified.end + 1],
                    "inner": c.inner.iter().map(|i| [range(a, &i.original), range(b, &i.modified)].concat()).collect::<Vec<_>>(),
                })
            })
            .collect(),
    )
}

/// `original` with the inner changes made: the text of `modified`'s ranges put in for `original`'s.
fn apply(changes: &[LineChange], a: &[&str], b: &[&str]) -> String {
    let offsets = |lines: &[&str]| {
        let mut v = vec![0];
        for l in lines {
            v.push(v.last().unwrap() + l.len() + 1);
        }
        v
    };
    let (oa, ob) = (offsets(a), offsets(b));
    let (ta, tb) = (a.join("\n"), b.join("\n"));
    let at = |o: &[usize], p: hutaca_text::Position| o[p.line] + p.column;
    let mut out = String::new();
    let mut last = 0;
    for i in changes.iter().flat_map(|c| &c.inner) {
        let (s, e) = (at(&oa, i.original.start), at(&oa, i.original.end));
        assert!(s >= last, "inner changes out of order");
        out.push_str(&ta[last..s]);
        out.push_str(&tb[at(&ob, i.modified.start)..at(&ob, i.modified.end)]);
        last = e;
    }
    out.push_str(&ta[last..]);
    out
}

/// Random pairs of texts diffed by VS Code (`tools/vscode-oracle/diff.mjs`).
#[test]
fn matches_vscode_on_random_texts() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/diff.json");
    let fixture: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let cases = fixture["cases"].as_array().unwrap();
    assert!(cases.len() >= 500);
    let mut failed = 0;
    for (n, case) in cases.iter().enumerate() {
        let lines = |v: &Value| -> Vec<String> {
            v.as_array().unwrap().iter().map(|l| l.as_str().unwrap().to_string()).collect()
        };
        let (a, b) = (lines(&case["original"]), lines(&case["modified"]));
        let a: Vec<&str> = a.iter().map(String::as_str).collect();
        let b: Vec<&str> = b.iter().map(String::as_str).collect();
        let ignore = case["options"]["ignore_trim_whitespace"].as_bool().unwrap();
        let options = DiffOptions {
            ignore_trim_whitespace: ignore,
            max_computation_time: None,
            compute_moves: true,
            extend_to_subwords: case["options"]["extend_to_subwords"].as_bool().unwrap(),
        };
        let diff = diff_lines(&a, &b, &options);
        let moves: Vec<Value> = diff
            .moves
            .iter()
            .map(|m| {
                json!({
                    "original": [m.original.start + 1, m.original.end + 1],
                    "modified": [m.modified.start + 1, m.modified.end + 1],
                    "changes": raw(&m.changes, &a, &b),
                })
            })
            .collect();
        let actual = json!({ "changes": raw(&diff.changes, &a, &b), "moves": moves });
        let expected = json!({ "changes": case["changes"], "moves": case["moves"] });
        if actual != expected {
            if failed < 5 {
                eprintln!(
                    "--- case {n}\nexpected: {}\nactual:   {}",
                    serde_json::to_string(&expected).unwrap(),
                    serde_json::to_string(&actual).unwrap()
                );
            }
            failed += 1;
        }
        // VS Code's own changes do not always rebuild the text; where they do, so must these.
        if !ignore && case["rebuilds"].as_bool().unwrap() {
            assert_eq!(apply(&diff.changes, &a, &b), b.join("\n"), "case {n}: the changes do not make the text");
        }
    }
    assert_eq!(failed, 0, "{failed} of {} cases differ from VS Code", cases.len());
}
