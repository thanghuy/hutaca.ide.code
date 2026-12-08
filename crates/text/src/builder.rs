//! Reading a file into a [`PieceTree`], as VS Code's `pieceTreeTextBufferBuilder.ts` does.

use crate::PieceTree;

/// The line ending a document uses for new lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Eol {
    #[default]
    Lf,
    CrLf,
}

impl Eol {
    pub fn as_str(self) -> &'static str {
        match self {
            Eol::Lf => "\n",
            Eol::CrLf => "\r\n",
        }
    }
}

/// A file read into a buffer.
#[derive(Clone, Debug)]
pub struct BuiltText {
    pub tree: PieceTree,
    /// The file started with a UTF-8 BOM, which is not part of the text.
    pub bom: bool,
    /// The line ending of the file: the one most of its lines use.
    pub eol: Eol,
}

/// Takes a file in chunks of any size. A `\r\n` split across two chunks stays one line break.
#[derive(Default)]
pub struct TextBufferBuilder {
    chunks: Vec<String>,
    bom: bool,
    /// A `\r` at the end of the last chunk, kept back in case the next chunk starts with `\n`.
    pending_cr: bool,
    cr: usize,
    lf: usize,
    crlf: usize,
}

impl TextBufferBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn accept_chunk(&mut self, chunk: &str) {
        if chunk.is_empty() {
            return;
        }
        let mut chunk = chunk;
        if self.chunks.is_empty()
            && let Some(rest) = chunk.strip_prefix('\u{feff}')
        {
            self.bom = true;
            chunk = rest;
        }
        let mut text = String::with_capacity(chunk.len() + 1);
        if self.pending_cr {
            text.push('\r');
        }
        text.push_str(chunk);
        // VS Code drops a kept-back `\r` when the next chunk is a lone `\r`, and doubles it when the whole file is
        // one `\r`; here both stay as they are in the file.
        self.pending_cr = text.ends_with('\r');
        if self.pending_cr {
            text.pop();
        }
        self.push(text);
    }

    fn push(&mut self, text: String) {
        if text.is_empty() {
            return;
        }
        let b = text.as_bytes();
        let mut i = 0;
        while i < b.len() {
            match b[i] {
                b'\r' if b.get(i + 1) == Some(&b'\n') => {
                    self.crlf += 1;
                    i += 1;
                }
                b'\r' => self.cr += 1,
                b'\n' => self.lf += 1,
                _ => {}
            }
            i += 1;
        }
        self.chunks.push(text);
    }

    /// The buffer. `normalize_eol`: make every line break the file's [`Eol`], as VS Code does when it opens a
    /// file. `default_eol`: the line ending of a file that has none.
    pub fn finish(mut self, normalize_eol: bool, default_eol: Eol) -> BuiltText {
        if self.pending_cr {
            self.cr += 1;
            match self.chunks.last_mut() {
                Some(last) => last.push('\r'),
                None => self.chunks.push("\r".into()),
            }
        }
        let total = self.cr + self.lf + self.crlf;
        let eol = if total == 0 {
            default_eol
        } else if (self.cr + self.crlf) * 2 > total {
            Eol::CrLf
        } else {
            Eol::Lf
        };
        let mixed = match eol {
            Eol::CrLf => self.cr > 0 || self.lf > 0,
            Eol::Lf => self.cr > 0 || self.crlf > 0,
        };
        if normalize_eol && mixed {
            for chunk in &mut self.chunks {
                *chunk = normalize(chunk, eol);
            }
        }
        BuiltText { tree: PieceTree::from_chunks(self.chunks), bom: self.bom, eol }
    }
}

/// `text` with every line break made `eol`.
pub fn normalize(text: &str, eol: Eol) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find(['\r', '\n']) {
        out.push_str(&rest[..i]);
        out.push_str(eol.as_str());
        let skip = if rest[i..].starts_with("\r\n") { 2 } else { 1 };
        rest = &rest[i + skip..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build(chunks: &[&str], normalize: bool) -> BuiltText {
        let mut b = TextBufferBuilder::new();
        for c in chunks {
            b.accept_chunk(c);
        }
        b.finish(normalize, Eol::Lf)
    }

    #[test]
    fn bom_and_line_endings() {
        let t = build(&["\u{feff}a\r\nb\nc"], true);
        assert!(t.bom);
        assert_eq!(t.eol, Eol::Lf, "one \\r\\n, one \\n: not more than half");
        assert_eq!(t.tree.text(), "a\nb\nc");
        let t = build(&["a\r", "\nb\r\nc"], true);
        assert_eq!((t.eol, t.tree.text().as_str()), (Eol::CrLf, "a\r\nb\r\nc"));
        let t = build(&["a\r", "\nb\nc"], false);
        assert_eq!(t.tree.text(), "a\r\nb\nc", "left as is");
        assert_eq!(t.tree.line_count(), 3);
        assert_eq!(build(&[""], true).eol, Eol::Lf);
        assert_eq!(normalize("a\rb\r\nc\n", Eol::CrLf), "a\r\nb\r\nc\r\n");
    }

    #[test]
    fn a_lone_cr_is_kept_once() {
        // VS Code makes these "\r\r" and "a\rb" (see the generator's notes).
        let t = build(&["\r"], false);
        assert_eq!((t.tree.text().as_str(), t.tree.line_count()), ("\r", 2));
        let t = build(&["a", "\r", "\r", "b"], false);
        assert_eq!((t.tree.text().as_str(), t.tree.line_count()), ("a\r\rb", 3));
    }
}
