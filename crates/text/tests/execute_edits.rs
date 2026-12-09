//! Edits made from outside the cursors (`Editor::execute_edits`).

use hutaca_text::cursor::{CursorConfig, Selection};
use hutaca_text::{Edit, Editor, Position, TextModel};

fn editor(text: &str) -> Editor {
    Editor::new(TextModel::new(text), CursorConfig::default())
}

#[test]
fn one_undo_step_and_cursors_follow() {
    let mut e = editor("a\nbb\nc");
    e.set_selections(&[Selection::caret(Position::new(1, 1))]);
    e.type_text("x");
    e.execute_edits(vec![Edit::new(0..0, "// \n"), Edit::new(3..3, "y")], None).unwrap();
    assert_eq!(e.text(), "// \na\nbyxb\nc");
    assert_eq!(e.primary(), Selection::caret(Position::new(2, 3)), "the caret followed both edits");
    e.undo();
    assert_eq!(e.text(), "a\nbxb\nc", "the edits are one step, apart from the typing");
    assert_eq!(e.primary(), Selection::caret(Position::new(1, 2)));
    e.redo();
    assert_eq!(e.text(), "// \na\nbyxb\nc");
    e.execute_edits(vec![Edit::new(0..4, "")], Some(&[Selection::caret(Position::new(0, 1))])).unwrap();
    assert_eq!((e.text().as_str(), e.primary()), ("a\nbyxb\nc", Selection::caret(Position::new(0, 1))));
    assert!(e.execute_edits(vec![Edit::new(0..99, "")], None).is_err());
    assert_eq!(e.text(), "a\nbyxb\nc");
}
