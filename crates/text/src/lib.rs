//! The text buffer of Hutaca's editor, ported from VS Code's
//! (`src/vs/editor/common/model/pieceTreeTextBuffer`).
//!
//! - [`PieceTree`] holds the text as pieces of read-only buffers: the file as it was loaded and one buffer that
//!   only grows with what was typed. An edit never copies the text; it splits pieces.
//! - [`TextBufferBuilder`] reads a file in chunks: BOM, line endings, and normalizing them as VS Code does.
//!
//! Offsets and columns are UTF-8 bytes, lines and columns count from 0. A line ends at `\r\n`, `\r` or `\n`,
//! as in VS Code. Results are checked against VS Code's own implementation (`tests/vscode_fixtures.rs`).

mod builder;
mod piece_tree;

pub use builder::{BuiltText, Eol, TextBufferBuilder};
pub use piece_tree::{Chunks, PieceTree, Position};
