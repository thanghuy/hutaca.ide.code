//! The text buffer of Hutaca's editor, ported from VS Code's
//! (`src/vs/editor/common/model/pieceTreeTextBuffer`).
//!
//! - [`PieceTree`] holds the text as pieces of read-only buffers: the file as it was loaded and one buffer that
//!   only grows with what was typed. An edit never copies the text; it splits pieces.
//! - [`TextBufferBuilder`] reads a file in chunks: BOM, line endings, and normalizing them as VS Code does.
//! - [`TextModel`] applies groups of [`Edit`]s at once and undoes and redoes them in steps, keeping version
//!   numbers as VS Code does.
//! - [`Editor`] is a model with cursors: selections, multi-cursor, moving by characters, lines and words.
//!
//! Offsets and columns are UTF-8 bytes, lines and columns count from 0. A line ends at `\r\n`, `\r` or `\n`,
//! as in VS Code. Results are checked against VS Code's own implementation (`tests/vscode_fixtures.rs`).

mod builder;
pub mod cursor;
mod edit;
mod model;
mod piece_tree;

pub use builder::{BuiltText, Eol, TextBufferBuilder};
pub use cursor::{CursorConfig, Editor, Selection};
pub use edit::{ContentChange, Edit, EditError, TextChange, compress};
pub use model::{Applied, Restored, TextModel};
pub use piece_tree::{Chunks, PieceTree, Position};
