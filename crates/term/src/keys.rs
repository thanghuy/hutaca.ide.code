//! Keys to the bytes a terminal program expects (xterm conventions).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Enter,
    Backspace,
    Tab,
    Escape,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Insert,
    Delete,
    /// F1..F12.
    F(u8),
    /// A character key, with Ctrl or Alt (plain typing arrives as text).
    Char(char),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

impl Mods {
    pub const NONE: Self = Self { ctrl: false, alt: false, shift: false };
    pub const CTRL: Self = Self { ctrl: true, alt: false, shift: false };
    pub const ALT: Self = Self { ctrl: false, alt: true, shift: false };
    pub const SHIFT: Self = Self { ctrl: false, alt: false, shift: true };

    /// The xterm modifier parameter: 1 + shift + 2·alt + 4·ctrl.
    fn param(self) -> u8 {
        1 + self.shift as u8 + 2 * self.alt as u8 + 4 * self.ctrl as u8
    }

    fn any(self) -> bool {
        self.ctrl || self.alt || self.shift
    }
}

/// The bytes for `key`, or `None` for a key the terminal doesn't take.
/// `app_cursor` is the program's cursor-key mode (DECCKM), which `vim` and
/// `less` turn on.
pub fn key_bytes(key: Key, mods: Mods, app_cursor: bool) -> Option<Vec<u8>> {
    let alt = |mut b: Vec<u8>| {
        if mods.alt {
            b.insert(0, 0x1b);
        }
        b
    };
    // Cursor keys: ESC [ A, ESC O A in application mode, ESC [ 1 ; m A with modifiers.
    let cursor = |c: u8| {
        if mods.any() {
            format!("\x1b[1;{}{}", mods.param(), c as char).into_bytes()
        } else if app_cursor {
            vec![0x1b, b'O', c]
        } else {
            vec![0x1b, b'[', c]
        }
    };
    // ESC [ n ~, ESC [ n ; m ~ with modifiers.
    let tilde =
        |n: u8| if mods.any() { format!("\x1b[{n};{}~", mods.param()) } else { format!("\x1b[{n}~") }.into_bytes();
    Some(match key {
        Key::Enter => alt(vec![b'\r']),
        Key::Backspace if mods.ctrl => vec![0x08],
        Key::Backspace => alt(vec![0x7f]),
        Key::Tab if mods.shift => b"\x1b[Z".to_vec(),
        Key::Tab => vec![b'\t'],
        Key::Escape => vec![0x1b],
        Key::Up => cursor(b'A'),
        Key::Down => cursor(b'B'),
        Key::Right => cursor(b'C'),
        Key::Left => cursor(b'D'),
        Key::Home => cursor(b'H'),
        Key::End => cursor(b'F'),
        Key::Insert => tilde(2),
        Key::Delete => tilde(3),
        Key::PageUp => tilde(5),
        Key::PageDown => tilde(6),
        Key::F(n @ 1..=4) => {
            let c = b"PQRS"[n as usize - 1];
            if mods.any() { format!("\x1b[1;{}{}", mods.param(), c as char).into_bytes() } else { vec![0x1b, b'O', c] }
        }
        Key::F(n @ 5..=12) => tilde([15, 17, 18, 19, 20, 21, 23, 24][n as usize - 5]),
        Key::F(_) => return None,
        Key::Char(c) if mods.ctrl => {
            let b = match c.to_ascii_lowercase() {
                c @ 'a'..='z' => c as u8 - b'a' + 1,
                '@' | ' ' | '2' => 0,
                '[' | '3' => 0x1b,
                '\\' | '4' => 0x1c,
                ']' | '5' => 0x1d,
                '^' | '6' => 0x1e,
                '_' | '-' | '7' => 0x1f,
                '?' | '8' => 0x7f,
                _ => return None,
            };
            alt(vec![b])
        }
        Key::Char(c) if mods.alt => {
            let mut b = vec![0x1b];
            b.extend(c.to_string().bytes());
            b
        }
        Key::Char(c) => c.to_string().into_bytes(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn k(key: Key, mods: Mods) -> Vec<u8> {
        key_bytes(key, mods, false).unwrap()
    }

    #[test]
    fn control_keys() {
        assert_eq!(k(Key::Char('c'), Mods::CTRL), [0x03]);
        assert_eq!(k(Key::Char('D'), Mods::CTRL), [0x04]);
        assert_eq!(k(Key::Char('['), Mods::CTRL), [0x1b]);
        assert_eq!(k(Key::Char('b'), Mods::ALT), b"\x1bb");
        assert_eq!(k(Key::Enter, Mods::NONE), b"\r");
        assert_eq!(k(Key::Backspace, Mods::NONE), [0x7f]);
        assert_eq!(k(Key::Backspace, Mods::ALT), [0x1b, 0x7f]);
        assert_eq!(k(Key::Tab, Mods::SHIFT), b"\x1b[Z");
    }

    #[test]
    fn cursor_and_editing_keys() {
        assert_eq!(k(Key::Up, Mods::NONE), b"\x1b[A");
        assert_eq!(key_bytes(Key::Up, Mods::NONE, true).unwrap(), b"\x1bOA");
        assert_eq!(k(Key::Right, Mods::CTRL), b"\x1b[1;5C");
        assert_eq!(k(Key::Left, Mods::ALT), b"\x1b[1;3D");
        assert_eq!(k(Key::Home, Mods::NONE), b"\x1b[H");
        assert_eq!(k(Key::Delete, Mods::NONE), b"\x1b[3~");
        assert_eq!(k(Key::PageUp, Mods::SHIFT), b"\x1b[5;2~");
        assert_eq!(k(Key::F(1), Mods::NONE), b"\x1bOP");
        assert_eq!(k(Key::F(5), Mods::NONE), b"\x1b[15~");
        assert_eq!(k(Key::F(12), Mods::NONE), b"\x1b[24~");
        assert_eq!(key_bytes(Key::F(13), Mods::NONE, false), None);
    }
}
