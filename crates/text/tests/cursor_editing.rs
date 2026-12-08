//! Tests of VS Code's `editor/test/browser/controller/cursor.test.ts`, ported, and tests of typing in TypeScript
//! and Python with the configurations VS Code ships (their expectations are what VS Code's editor did, see
//! `fixtures/cursor.json`). Positions in the comments and helpers are VS Code's (from 1).

use hutaca_text::{CursorConfig, Editor, Position, Selection, TextModel};

fn editor(lines: &[&str]) -> Editor {
    Editor::new(TextModel::new(&lines.join("\n")), CursorConfig::default())
}

fn editor_with(lines: &[&str], config: CursorConfig) -> Editor {
    Editor::new(TextModel::new(&lines.join("\n")), config)
}

/// A selection from VS Code's 1-based ASCII positions.
fn sel(l1: usize, c1: usize, l2: usize, c2: usize) -> Selection {
    Selection::new(Position::new(l1 - 1, c1 - 1), Position::new(l2 - 1, c2 - 1))
}

fn at(l: usize, c: usize) -> Selection {
    sel(l, c, l, c)
}

fn line(e: &Editor, l: usize) -> String {
    e.model().tree().line(l - 1)
}

#[test]
fn bug_16740_cut_line_cuts_the_last_line() {
    let mut e = editor(&["asdasd", "qwerty"]);
    e.move_to(Position::new(1, 0), false);
    e.cut();
    assert_eq!(e.text(), "asdasd");

    let mut e = editor(&["asdasd", ""]);
    e.move_to(Position::new(1, 0), false);
    e.cut();
    assert_eq!(e.text(), "asdasd");
    e.cut();
    assert_eq!(e.text(), "");
}

#[test]
fn issue_128602_cutting_lines_with_several_cursors_erases_the_last_one() {
    let mut e = editor(&["a1", "a2", "a3"]);
    e.set_selections(&[at(1, 1), at(2, 1), at(3, 1)]);
    e.cut();
    assert_eq!(e.text(), "");
}

#[test]
fn bug_11476_double_bracket_surrounding() {
    let mut e = editor(&["hello"]);
    e.set_selections(&[sel(1, 3, 1, 5)]);
    e.type_text("(");
    assert_eq!(e.selections(), [sel(1, 4, 1, 6)]);
    e.type_text("(");
    assert_eq!(e.selections(), [sel(1, 5, 1, 7)]);
    assert_eq!(e.text(), "he((ll))o");
}

#[test]
fn issue_1140_backspace_stops_prematurely() {
    let mut e = editor(&["function baz() {", "  return 1;", "};"]);
    e.set_selections(&[sel(3, 2, 1, 14)]);
    e.delete_left();
    assert_eq!(e.selections(), [at(1, 14)]);
    assert_eq!(e.text(), "function baz(;");
}

#[test]
fn issue_10212_and_74722_pasting_a_whole_line_replaces_the_selection() {
    let mut e = editor(&["line1", "line2"]);
    e.set_selections(&[sel(2, 1, 2, 6)]);
    e.paste("line1\n", true, None);
    assert_eq!(e.text(), "line1\nline1\n");

    let mut e = editor(&["line1", "line sel 2", "line3"]);
    e.set_selections(&[sel(2, 6, 2, 9)]);
    e.paste("line1\n", true, None);
    assert_eq!(e.text(), "line1\nline line1\n 2\nline3");
}

#[test]
fn issue_4996_multiple_cursor_paste() {
    let mut e = editor(&["line1", "line2", "line3"]);
    e.set_selections(&[at(1, 1), at(2, 1)]);
    e.paste("a\nb\nc\nd", false, Some(&["a\nb".into(), "c\nd".into()]));
    assert_eq!(e.text(), "a\nbline1\nc\ndline2\nline3");
}

#[test]
fn multi_cursor_paste_cases() {
    let four = [sel(1, 1, 1, 5), sel(2, 1, 2, 5), sel(3, 1, 3, 5), sel(4, 1, 4, 5)];
    let three = [at(1, 1), at(2, 1), at(3, 1)];
    // Name, text, selections, pasted text, result.
    type Case<'a> = (&'a str, &'a [&'a str], &'a [Selection], &'a str, &'a str);
    let cases: [Case; 4] = [
        (
            "issue #16155: one line fewer than cursors",
            &["test", "test", "test", "test"],
            &four,
            "aaa\nbbb\nccc\n",
            "aaa\nbbb\nccc\n\naaa\nbbb\nccc\n\naaa\nbbb\nccc\n\naaa\nbbb\nccc\n",
        ),
        (
            "issue #43722: multiline paste",
            &["test", "test", "test", "test"],
            &four,
            "aaa\r\nbbb\r\nccc\r\nddd\r\n",
            "aaa\nbbb\nccc\nddd",
        ),
        ("issue #46440 (1)", &["line1", "line2", "line3"], &three, "a\nb\nc", "aline1\nbline2\ncline3"),
        ("issue #46440 (2)", &["line1", "line2", "line3"], &three, "a\nb\nc\n", "aline1\nbline2\ncline3"),
    ];
    for (name, text, selections, pasted, expected) in cases {
        let mut e = editor(text);
        e.set_selections(selections);
        e.paste(pasted, false, None);
        assert_eq!(e.text(), expected, "{name}");
    }
}

#[test]
fn issue_12950_typing_an_emoji() {
    let mut e = editor(&["some lines", "and more lines", "just some text"]);
    e.move_to(Position::new(2, 0), false);
    e.type_text("😍");
    assert_eq!(e.text(), "some lines\nand more lines\n😍just some text");
}

#[test]
fn issue_3463_tab_in_indentation_adds_spaces_to_the_next_stop() {
    let mut e = editor(&["function a() {", "\tvar a = {", "\t\tx: 3", "\t};", "}"]);
    e.move_to(Position::new(2, 1), false);
    e.tab();
    assert_eq!(line(&e, 3), "\t    \tx: 3");
}

#[test]
fn issue_4312_tab_over_spaces() {
    let config = CursorConfig { insert_spaces: false, ..CursorConfig::default() };
    let mut e =
        editor_with(&["var foo = 123;       // this is a comment", "var bar = 4;       // another comment"], config);
    e.set_selections(&[sel(1, 15, 1, 22)]);
    e.tab();
    assert_eq!(line(&e, 1), "var foo = 123;\t// this is a comment");
}

#[test]
fn issue_37315_overtypes_only_what_it_inserted() {
    let mut e = editor(&["", "y=();"]);
    e.type_text("x=(");
    assert_eq!(line(&e, 1), "x=()");
    e.type_text("asd");
    assert_eq!(line(&e, 1), "x=(asd)");
    e.type_text(")");
    assert_eq!(line(&e, 1), "x=(asd)", "overtyped");
    e.set_selections(&[at(2, 4)]);
    e.type_text(")");
    assert_eq!(line(&e, 2), "y=());", "not typed by the editor, so not overtyped");
}

#[test]
fn issue_37315_stops_overtyping_once_the_cursor_leaves() {
    let mut e = editor(&["", "y=();"]);
    e.type_text("x=(");
    e.set_selections(&[at(1, 5)]);
    e.type_text(")");
    assert_eq!(line(&e, 1), "x=())");
}

#[test]
fn issue_37315_overtypes_only_once() {
    let mut e = editor(&["", "y=();"]);
    e.type_text("x=(");
    e.type_text(")");
    assert_eq!(line(&e, 1), "x=()");
    e.set_selections(&[at(1, 4)]);
    e.type_text(")");
    assert_eq!(line(&e, 1), "x=())");
}

#[test]
fn issue_37315_remembers_several_closed_pairs() {
    let mut e = editor(&["", "y=();"]);
    e.type_text("x=(");
    e.type_text("(");
    assert_eq!(line(&e, 1), "x=(())");
    e.type_text(")");
    e.type_text(")");
    assert_eq!(line(&e, 1), "x=(())");
}

#[test]
fn undo_stop_between_deleting_left_and_typing() {
    let mut e = editor(&["A  line", "Another line"]);
    e.set_selections(&[at(2, 8)]);
    for _ in 0..7 {
        e.delete_left();
    }
    assert_eq!(line(&e, 2), " line");
    assert_eq!(e.selections(), [at(2, 1)]);
    e.type_text("Second");
    assert_eq!(line(&e, 2), "Second line");
    assert_eq!(e.selections(), [at(2, 7)]);
    e.undo();
    assert_eq!(line(&e, 2), " line");
    assert_eq!(e.selections(), [at(2, 1)]);
    e.undo();
    assert_eq!(line(&e, 2), "Another line");
    assert_eq!(e.selections(), [at(2, 8)]);
}

#[test]
fn undo_stop_when_typing_space() {
    let mut e = editor(&["A  line", "Another line"]);
    e.set_selections(&[at(1, 3)]);
    e.type_text("first and interesting");
    assert_eq!(line(&e, 1), "A first and interesting line");
    assert_eq!(e.selections(), [at(1, 24)]);
    e.undo();
    assert_eq!(line(&e, 1), "A first and line");
    assert_eq!(e.selections(), [at(1, 12)]);
    e.undo();
    assert_eq!(line(&e, 1), "A first line");
    assert_eq!(e.selections(), [at(1, 8)]);
    e.undo();
    assert_eq!(line(&e, 1), "A  line");
    assert_eq!(e.selections(), [at(1, 3)]);
}

#[test]
fn enter_between_brackets_and_closing_bracket_reindents() {
    let mut e = editor(&["if (x) {}"]);
    e.set_selections(&[at(1, 9)]);
    e.type_text("\n");
    assert_eq!(e.text(), "if (x) {\n    \n}");
    assert_eq!(e.selections(), [at(2, 5)]);

    let mut e = editor(&["{", "    foo", "    "]);
    e.set_selections(&[at(3, 5)]);
    e.type_text("}");
    assert_eq!(e.text(), "{\n    foo\n}");
}

#[test]
fn automatic_indentation_is_removed_when_left_alone() {
    let mut e = editor(&["    foo"]);
    e.set_selections(&[at(1, 8)]);
    e.type_text("\n");
    assert_eq!(e.text(), "    foo\n    ");
    e.cursor_up(false);
    e.type_text("x");
    assert_eq!(e.text(), "    xfoo\n", "the indentation Enter added goes with the next edit");
}

/// The configuration VS Code ships for `language`, as the oracle fixture embeds it.
fn language(name: &str) -> hutaca_text::cursor::LanguageConfig {
    let fixtures: serde_json::Value = serde_json::from_str(include_str!("fixtures/cursor.json")).expect("cursor.json");
    let json = serde_json::to_string(&fixtures["languages"][name]).unwrap();
    hutaca_text::cursor::LanguageConfig::from_json(&json).expect("language configuration")
}

fn editor_in(name: &str, lines: &[&str]) -> Editor {
    let mut e = editor(lines);
    e.set_language(language(name));
    e
}

#[test]
fn typescript_doc_comment_enter() {
    let mut e = editor_in("typescript", &[""]);
    e.type_text("/**");
    assert_eq!(e.text(), "/** */", "the comment closes");
    e.type_text("\nDoc.\n");
    assert_eq!(e.text(), "/**\n * Doc.\n * \n */");
    assert_eq!(e.selections(), [at(3, 4)]);
}

#[test]
fn typescript_block_after_a_single_line_if() {
    let mut e = editor_in("typescript", &["if (x)"]);
    e.cursor_end(false, false);
    e.type_text("\n");
    assert_eq!(e.text(), "if (x)\n    ", "indented for the next line only");
    e.type_text("{");
    assert_eq!(e.text(), "if (x)\n{}", "the brace goes back to the if's indentation, closed");
    e.type_text("\ny;\n}");
    assert_eq!(e.text(), "if (x)\n{\n    y;\n}\n}", "the closing brace was typed after the line");
}

#[test]
fn typescript_switch_case_indentation() {
    let mut e = editor_in("typescript", &["switch (k) {"]);
    e.cursor_end(false, false);
    e.type_text("\ncase 1:\nbreak;");
    assert_eq!(e.text(), "switch (k) {\n    case 1:\n        break;");
}

#[test]
fn typescript_template_placeholder_closes_after_an_undo_stop() {
    let mut e = editor_in("typescript", &["x = `"]);
    e.cursor_end(false, false);
    e.type_text("${");
    assert_eq!(e.text(), "x = `${}");
    e.undo();
    assert_eq!(e.text(), "x = `${", "undo takes away only the closing brace");

    let mut e = editor_in("typescript", &["x = `}`"]);
    e.set_selections(&[at(1, 6)]);
    e.type_text("${");
    assert_eq!(e.text(), "x = `${}`", "the brace after the cursor already closes it");
}

#[test]
fn typescript_enter_in_the_middle_of_white_space() {
    let mut e = editor_in("typescript", &["    foo();    bar();"]);
    e.set_selections(&[at(1, 11)]);
    e.type_text("\n");
    assert_eq!(e.text(), "    foo();\n        bar();");
    assert_eq!(e.selections(), [at(2, 5)]);
}

#[test]
fn typescript_tab_keeps_doc_comment_alignment() {
    let mut e = editor_in("typescript", &["/**", " * a", " */", "x"]);
    e.select_all();
    e.tab();
    assert_eq!(e.text(), "    /**\n     * a\n     */\n    x");
}

#[test]
fn python_enter_after_a_colon_indents() {
    let mut e = editor_in("python", &["def f(x):"]);
    e.cursor_end(false, false);
    e.type_text("\nreturn 1");
    assert_eq!(e.text(), "def f(x):\n    return 1");
    e.type_text(" + f\"");
    assert_eq!(e.text(), "def f(x):\n    return 1 + f\"\"", "a prefixed string closes");
}
