//! `TextModel` behaviour that the fixture does not cover: VS Code's tests that call the model directly
//! (ported here by hand, with their names), errors, and the cursor state kept with each undo step.

use hutaca_text::{Edit, EditError, Eol, TextModel};

fn model(text: &str) -> TextModel {
    TextModel::new(text)
}

fn crlf(text: &str) -> TextModel {
    let mut m = model(text);
    m.set_eol(Eol::CrLf);
    m
}

// ---- editableTextModel.test.ts ------------------------------------------------------------------------------

#[test]
fn overlapping_edits_two_overlapping_replaces() {
    let mut m = model("hello world");
    let err = m.apply_edits(vec![Edit::new(0..1, "b"), Edit::new(0..2, "ab")]).unwrap_err();
    assert_eq!(err, EditError::Overlap { first: 0..1, second: 0..2 });
    assert_eq!(m.text(), "hello world");
}

#[test]
fn overlapping_edits_two_overlapping_deletes() {
    let mut m = model("hello world");
    assert!(matches!(m.apply_edits(vec![Edit::delete(0..1), Edit::delete(0..2)]), Err(EditError::Overlap { .. })));
}

#[test]
fn issue_47733_undo_mangles_unicode_characters() {
    let mut m = model("'👁'");
    m.apply_edits(vec![Edit::insert(0, "\""), Edit::insert(1, "\"")]).unwrap();
    assert_eq!(m.text(), "\"'\"👁'");
    m.apply_edits(vec![Edit::delete(0..1), Edit::delete(2..3)]).unwrap();
    assert_eq!(m.text(), "'👁'");
}

#[test]
fn issue_48741_broken_undo_stack_with_move_lines_up_with_multiple_cursors() {
    let mut m = model("line1\nline2\nline3\n");
    let applied = m
        .apply_edits(vec![
            Edit::insert(18, "line3"),
            Edit::delete(12..17),
            Edit::delete(6..12),
            Edit::insert(17, "\nline2"),
        ])
        .unwrap();
    m.apply_edits(applied.changes.iter().map(|c| c.undo_edit()).collect()).unwrap();
    assert_eq!(m.text(), "line1\nline2\nline3\n");
}

#[test]
fn edit_ending_with_cr_followed_by_lf_in_buffer_strips_the_cr() {
    let mut m = crlf("abc\r\ndef\r\n");
    assert_eq!(m.tree().line_count(), 3);
    m.apply_edits(vec![Edit::new(0..3, "xyz\r")]).unwrap();
    assert_eq!((m.tree().line(0), m.tree().line(1), m.tree().line_count()), ("xyz".into(), "def".into(), 3));
}

#[test]
fn edit_ending_with_crlf_is_not_modified() {
    let mut m = crlf("abc\r\ndef\r\n");
    m.apply_edits(vec![Edit::new(0..3, "xyz\r\n")]).unwrap();
    assert_eq!(m.text(), "xyz\r\n\r\ndef\r\n");
    assert_eq!(m.tree().line_count(), 4);
}

#[test]
fn edit_ending_with_cr_not_followed_by_lf_is_not_stripped() {
    let mut m = crlf("abcdef");
    m.apply_edits(vec![Edit::new(0..3, "xyz\r")]).unwrap();
    assert_eq!(m.text(), "xyz\r\ndef", "the lone \\r becomes the model's line ending");
    assert_eq!(m.tree().line_count(), 2);
}

#[test]
fn edit_in_lf_buffer_does_not_strip_trailing_cr() {
    let mut m = model("abc\ndef\n");
    m.apply_edits(vec![Edit::new(0..3, "xyz\r")]).unwrap();
    assert_eq!(m.text(), "xyz\n\ndef\n");
    assert_eq!(m.tree().line_count(), 4);
}

#[test]
fn lsp_include_sorting_edit_ending_with_cr_is_normalized() {
    let text = "#include \"a.h\"\r\n#include \"c.h\"\r\n#include \"b.h\"\r\n";
    let mut m = crlf(text);
    let end = text.len() - 2;
    m.apply_edits(vec![Edit::new(0..end, "#include \"a.h\"\r\n#include \"b.h\"\r\n#include \"c.h\"\r")]).unwrap();
    assert_eq!(m.text(), "#include \"a.h\"\r\n#include \"b.h\"\r\n#include \"c.h\"\r\n");
    assert_eq!(m.tree().line_count(), 4);
}

// ---- Errors -------------------------------------------------------------------------------------------------

#[test]
fn bad_ranges_are_refused_and_change_nothing() {
    let mut m = model("aé");
    assert_eq!(m.apply_edits(vec![Edit::insert(4, "x")]), Err(EditError::OutOfBounds { range: 4..4, len: 3 }));
    #[allow(clippy::reversed_empty_ranges)]
    let backwards = Edit::delete(2..1);
    assert!(matches!(m.apply_edits(vec![backwards]), Err(EditError::OutOfBounds { .. })));
    assert_eq!(m.apply_edits(vec![Edit::insert(2, "x")]), Err(EditError::NotCharBoundary(2)));
    // A refused group does not start an undo step either.
    assert!(m.push_edits(None, vec![Edit::insert(0, "x"), Edit::insert(9, "y")], |_, _| None).is_err());
    assert!(!m.can_undo());
    assert_eq!((m.text().as_str(), m.version_id()), ("aé", 1));
}

// ---- Undo steps ---------------------------------------------------------------------------------------------

#[test]
fn groups_join_the_open_step_until_it_is_closed() {
    let mut m: TextModel<&str> = TextModel::new("");
    for (i, c) in ["h", "i"].iter().enumerate() {
        m.push_edits(Some("before typing"), vec![Edit::insert(i, *c)], |_, _| Some("after typing")).unwrap();
    }
    m.push_stack_element();
    m.push_edits(Some("before paste"), vec![Edit::insert(2, " there")], |_, _| Some("after paste")).unwrap();
    assert_eq!(m.text(), "hi there");

    let undone = m.undo().unwrap();
    assert_eq!((m.text().as_str(), undone.cursor), ("hi", Some("before paste")));
    let undone = m.undo().unwrap();
    assert_eq!((m.text().as_str(), undone.cursor), ("", Some("before typing")), "both letters: one step");
    assert!(m.undo().is_none());
    assert_eq!(m.alternative_version_id(), 1, "back to the text the model started with");

    let redone = m.redo().unwrap();
    assert_eq!((m.text().as_str(), redone.cursor), ("hi", Some("after typing")));
    assert_eq!(m.redo().unwrap().cursor, Some("after paste"));
    assert_eq!(m.text(), "hi there");
    assert!(m.redo().is_none());
}

#[test]
fn the_changes_of_a_step_are_compressed() {
    // Typing a word, then deleting a letter of it, is one change in the step.
    let mut m = model("ab");
    for (i, c) in "xyz".chars().enumerate() {
        m.push_edits(None, vec![Edit::insert(1 + i, c.to_string())], |_, _| None).unwrap();
    }
    m.push_edits(None, vec![Edit::delete(2..3)], |_, _| None).unwrap();
    assert_eq!(m.text(), "axzb");
    let undone = m.undo().unwrap();
    assert_eq!(undone.content.len(), 1, "{:?}", undone.content);
    assert_eq!(m.text(), "ab");
}

#[test]
fn a_new_edit_after_undo_drops_the_redo_steps() {
    let mut m = model("a");
    m.push_edits(None, vec![Edit::insert(1, "b")], |_, _| None).unwrap();
    m.undo();
    assert!(m.can_redo());
    m.pop_stack_element(); // nothing to reopen: the step was undone
    m.push_edits(None, vec![Edit::insert(1, "c")], |_, _| None).unwrap();
    assert!(!m.can_redo());
    assert_eq!(m.text(), "ac");
    m.undo();
    assert_eq!(m.text(), "a");
}

#[test]
fn a_closed_step_can_be_reopened() {
    let mut m = model("");
    m.push_edits(None, vec![Edit::insert(0, "a")], |_, _| None).unwrap();
    m.push_stack_element();
    m.pop_stack_element();
    m.push_edits(None, vec![Edit::insert(1, "b")], |_, _| None).unwrap();
    m.undo();
    assert_eq!((m.text().as_str(), m.can_undo()), ("", false));
}

#[test]
fn changing_the_line_ending_is_a_step_of_its_own() {
    let mut m = model("a\nb");
    m.push_edits(None, vec![Edit::insert(3, "\nc")], |_, _| None).unwrap();
    m.push_eol(Eol::CrLf);
    assert_eq!((m.text().as_str(), m.eol()), ("a\r\nb\r\nc", Eol::CrLf));
    m.push_edits(None, vec![Edit::insert(0, "x\n")], |_, _| None).unwrap();
    assert_eq!(m.text(), "x\r\na\r\nb\r\nc", "inserted line breaks follow the model");

    m.undo();
    assert_eq!(m.text(), "a\r\nb\r\nc");
    let undone = m.undo().unwrap();
    assert!(undone.eol_changed);
    assert_eq!((m.text().as_str(), m.eol()), ("a\nb\nc", Eol::Lf));
    m.undo();
    assert_eq!(m.text(), "a\nb");
    m.redo();
    m.redo();
    assert_eq!((m.text().as_str(), m.eol()), ("a\r\nb\r\nc", Eol::CrLf));
}

#[test]
fn undo_puts_back_exactly_what_was_there() {
    // A file with mixed line endings, opened without normalizing: VS Code's undo would rewrite the line breaks
    // it puts back to the model's line ending; here they come back as they were.
    let mut b = hutaca_text::TextBufferBuilder::new();
    b.accept_chunk("a\r\nb\nc\rd");
    let mut m: TextModel = TextModel::from_built(b.finish(false, Eol::Lf));
    m.push_edits(None, vec![Edit::delete(0..m.len())], |_, _| None).unwrap();
    m.undo();
    assert_eq!(m.text(), "a\r\nb\nc\rd");
}

#[test]
fn version_ids() {
    let mut m = model("a");
    m.push_edits(None, vec![Edit::insert(1, "b")], |_, _| None).unwrap();
    m.push_stack_element();
    m.push_edits(None, vec![Edit::insert(2, "c")], |_, _| None).unwrap();
    assert_eq!((m.version_id(), m.alternative_version_id()), (3, 3));
    m.undo();
    assert_eq!((m.version_id(), m.alternative_version_id()), (4, 2), "same text as version 2");
    m.redo();
    assert_eq!((m.version_id(), m.alternative_version_id()), (5, 3));
    // Edits that change nothing do not count as a version.
    m.apply_edits(vec![Edit::insert(0, "")]).unwrap();
    assert_eq!(m.version_id(), 5);
}
