//! A terminal: the user's shell in a pseudo-terminal, its output kept on a
//! VT100 screen (colors, cursor, alternate screen, scrollback) for the UI to
//! draw. Interactive programs (`dotnet watch`, `ng serve`, `git add -p`,
//! `vim`) work as in any terminal.
//!
//! The PTY is ConPTY on Windows and a Unix pseudo-terminal elsewhere
//! (`portable-pty`); the screen is `vt100`.

use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};

pub use vt100::{Color, CursorStyle, Screen};

pub mod keys;

/// Called after new output arrives, so the UI can redraw.
pub type Waker = Arc<dyn Fn() + Send + Sync>;

/// Lines kept above the screen.
pub const SCROLLBACK: usize = 10_000;

/// What to run: a shell, where, with which extra environment.
#[derive(Clone, Debug)]
pub struct ShellSpec {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub env: Vec<(String, String)>,
}

impl ShellSpec {
    /// The user's shell: `$SHELL` (a login shell on macOS, like Terminal.app),
    /// PowerShell on Windows.
    pub fn default_shell(cwd: PathBuf) -> Self {
        let (program, args) = if cfg!(windows) {
            match hutaca_core::util::which("pwsh.exe") {
                Some(p) => (p.display().to_string(), vec!["-NoLogo".to_string()]),
                None => ("powershell.exe".to_string(), vec!["-NoLogo".to_string()]),
            }
        } else {
            let is_file = |s: &str| std::path::Path::new(s).is_file();
            let shell = std::env::var("SHELL")
                .ok()
                .filter(|s| is_file(s))
                .or_else(|| ["/bin/zsh", "/bin/bash"].into_iter().find(|s| is_file(s)).map(str::to_string))
                .unwrap_or_else(|| "/bin/sh".to_string());
            let args = if cfg!(target_os = "macos") { vec!["-l".to_string()] } else { Vec::new() };
            (shell, args)
        };
        Self { program, args, cwd, env: Vec::new() }
    }

    /// A short name for the terminal's tab: `zsh`, `bash`, `pwsh`.
    pub fn name(&self) -> String {
        let file = self.program.rsplit(['/', '\\']).next().unwrap_or(&self.program);
        file.trim_end_matches(".exe").to_string()
    }
}

/// Answers the few queries programs send to their terminal, and keeps the
/// window title.
#[derive(Default)]
struct Hooks {
    replies: Vec<u8>,
    title: Option<String>,
}

impl vt100::Callbacks for Hooks {
    fn unhandled_csi(
        &mut self,
        screen: &mut vt100::Screen,
        i1: Option<u8>,
        _i2: Option<u8>,
        params: &[&[u16]],
        c: char,
    ) {
        let first = params.first().and_then(|p| p.first()).copied().unwrap_or(0);
        match (i1, c, first) {
            // Device status: "where is the cursor?" (shells and prompts ask).
            (None, 'n', 6) => {
                let (row, col) = screen.cursor_position();
                self.replies.extend(format!("\x1b[{};{}R", row + 1, col + 1).bytes());
            }
            (None, 'n', 5) => self.replies.extend(b"\x1b[0n"),
            // Device attributes: a VT220 with color.
            (None, 'c', 0) => self.replies.extend(b"\x1b[?62;22c"),
            _ => {}
        }
    }

    fn set_window_title(&mut self, _: &mut vt100::Screen, title: &[u8]) {
        self.title = Some(String::from_utf8_lossy(title).trim().to_string()).filter(|t| !t.is_empty());
    }
}

pub struct Terminal {
    parser: Arc<Mutex<vt100::Parser<Hooks>>>,
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    master: Mutex<Box<dyn MasterPty + Send>>,
    killer: Mutex<Box<dyn portable_pty::ChildKiller + Send + Sync>>,
    /// The shell's exit code, set by the thread that waits for it.
    exit: Arc<Mutex<Option<u32>>>,
    alive: Arc<AtomicBool>,
    /// Bumped on every chunk of output.
    generation: Arc<AtomicU64>,
    size: Mutex<(u16, u16)>,
}

fn other(e: impl std::fmt::Display) -> io::Error {
    io::Error::other(e.to_string())
}

fn nonzero(n: u16) -> std::num::NonZeroU16 {
    std::num::NonZeroU16::new(n.max(1)).expect("at least 1")
}

impl Terminal {
    /// Starts `spec` in a new pseudo-terminal of `rows` × `cols`.
    pub fn spawn(spec: &ShellSpec, rows: u16, cols: u16, waker: Waker) -> io::Result<Self> {
        let (rows, cols) = (rows.max(2), cols.max(10));
        let pair =
            native_pty_system().openpty(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 }).map_err(other)?;
        let mut cmd = CommandBuilder::new(&spec.program);
        cmd.args(&spec.args);
        cmd.cwd(&spec.cwd);
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        cmd.env("TERM_PROGRAM", "hutaca");
        for (k, v) in &spec.env {
            cmd.env(k, v);
        }
        let mut child = pair.slave.spawn_command(cmd).map_err(other)?;
        let killer = child.clone_killer();
        // The child holds the other end now; ours must close, or the reader
        // never sees the end when the shell exits.
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader().map_err(other)?;
        let writer: Arc<Mutex<Box<dyn Write + Send>>> = Arc::new(Mutex::new(pair.master.take_writer().map_err(other)?));

        let parser = Arc::new(Mutex::new(vt100::Parser::new_with_callbacks(
            nonzero(rows),
            nonzero(cols),
            SCROLLBACK,
            Hooks::default(),
        )));
        let alive = Arc::new(AtomicBool::new(true));
        let generation = Arc::new(AtomicU64::new(0));
        {
            let (parser, writer, alive, generation, waker) =
                (parser.clone(), writer.clone(), alive.clone(), generation.clone(), waker.clone());
            thread::Builder::new().name("hutaca-term-reader".into()).spawn(move || {
                let mut buf = vec![0u8; 64 * 1024];
                loop {
                    let n = match reader.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => n,
                    };
                    let replies = {
                        let mut p = parser.lock().unwrap();
                        p.process(&buf[..n]);
                        std::mem::take(&mut p.callbacks_mut().replies)
                    };
                    if !replies.is_empty() {
                        let mut w = writer.lock().unwrap();
                        let _ = w.write_all(&replies);
                        let _ = w.flush();
                    }
                    generation.fetch_add(1, Ordering::SeqCst);
                    waker();
                }
                alive.store(false, Ordering::SeqCst);
                generation.fetch_add(1, Ordering::SeqCst);
                waker();
            })?;
        }
        // Wait for the shell itself: on Windows the pseudo-console keeps the
        // output pipe open after the shell exits, so the reader never ends.
        let exit = Arc::new(Mutex::new(None));
        {
            let (exit, alive, generation) = (exit.clone(), alive.clone(), generation.clone());
            thread::Builder::new().name("hutaca-term-wait".into()).spawn(move || {
                let code = child.wait().map(|s| s.exit_code()).unwrap_or(1);
                *exit.lock().unwrap() = Some(code);
                alive.store(false, Ordering::SeqCst);
                generation.fetch_add(1, Ordering::SeqCst);
                waker();
            })?;
        }
        Ok(Self {
            parser,
            writer,
            master: Mutex::new(pair.master),
            killer: Mutex::new(killer),
            exit,
            alive,
            generation,
            size: Mutex::new((rows, cols)),
        })
    }

    /// Sends bytes to the program, as if typed.
    pub fn write(&self, bytes: &[u8]) -> io::Result<()> {
        let mut w = self.writer.lock().map_err(|_| other("terminal writer poisoned"))?;
        w.write_all(bytes)?;
        w.flush()
    }

    /// Sends pasted text: line breaks as Enter, wrapped in bracketed-paste
    /// marks when the program asked for them (so a shell doesn't run each line).
    pub fn paste(&self, text: &str) -> io::Result<()> {
        let text = text.replace("\r\n", "\r").replace('\n', "\r");
        let bracketed = self.screen(|s| s.bracketed_paste());
        let mut bytes = Vec::with_capacity(text.len() + 12);
        if bracketed {
            bytes.extend(b"\x1b[200~");
        }
        bytes.extend(text.bytes());
        if bracketed {
            bytes.extend(b"\x1b[201~");
        }
        self.scroll_to_bottom();
        self.write(&bytes)
    }

    /// Changes the size; the program is told (SIGWINCH) and redraws.
    pub fn resize(&self, rows: u16, cols: u16) {
        let (rows, cols) = (rows.max(2), cols.max(10));
        let mut size = self.size.lock().unwrap();
        if *size == (rows, cols) {
            return;
        }
        *size = (rows, cols);
        if let Ok(m) = self.master.lock() {
            let _ = m.resize(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 });
        }
        self.parser.lock().unwrap().set_size(nonzero(rows), nonzero(cols));
        self.generation.fetch_add(1, Ordering::SeqCst);
    }

    pub fn size(&self) -> (u16, u16) {
        *self.size.lock().unwrap()
    }

    /// Reads the screen.
    pub fn screen<R>(&self, f: impl FnOnce(&Screen) -> R) -> R {
        f(self.parser.lock().unwrap().screen())
    }

    /// Scrolls the view into the scrollback: positive is up (older lines).
    pub fn scroll(&self, lines: i32) {
        let mut p = self.parser.lock().unwrap();
        let screen = p.screen_mut();
        let now = screen.scrollback() as i64;
        screen.set_scrollback((now + lines as i64).max(0) as usize);
        drop(p);
        self.generation.fetch_add(1, Ordering::SeqCst);
    }

    pub fn scroll_to_bottom(&self) {
        let mut p = self.parser.lock().unwrap();
        if p.screen().scrollback() != 0 {
            p.screen_mut().set_scrollback(0);
            drop(p);
            self.generation.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// Clears the scrollback and asks the shell to clear the screen (Ctrl+L).
    pub fn clear(&self) {
        self.parser.lock().unwrap().screen_mut().clear_scrollback();
        let _ = self.write(b"\x0c");
    }

    /// The title the program set (OSC 0/2), if any.
    pub fn title(&self) -> Option<String> {
        self.parser.lock().unwrap().callbacks().title.clone()
    }

    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    /// The shell's exit code, once it has exited.
    pub fn exit_code(&self) -> Option<u32> {
        if self.is_alive() {
            return None;
        }
        *self.exit.lock().ok()?
    }

    /// Changes whenever the screen may have changed.
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    pub fn kill(&self) {
        if let Ok(mut c) = self.killer.lock() {
            let _ = c.kill();
        }
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        self.kill();
    }
}

/// The text between two screen positions (row, col), both included, in
/// either order: what a selection copies.
pub fn selection_text(screen: &Screen, a: (u16, u16), b: (u16, u16)) -> String {
    let (start, end) = if a <= b { (a, b) } else { (b, a) };
    screen.contents_between(start.0, start.1, end.0, end.1.saturating_add(1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn shell() -> ShellSpec {
        let cwd = std::env::temp_dir();
        if cfg!(windows) {
            ShellSpec { program: "cmd.exe".into(), args: vec![], cwd, env: vec![] }
        } else {
            // A plain sh: no user rc files, a predictable prompt.
            ShellSpec { program: "/bin/sh".into(), args: vec![], cwd, env: vec![("PS1".into(), "$ ".into())] }
        }
    }

    fn wait_for(t: &Terminal, what: &str, timeout: Duration) -> bool {
        let start = Instant::now();
        while start.elapsed() < timeout {
            if t.screen(|s| s.contents()).contains(what) {
                return true;
            }
            thread::sleep(Duration::from_millis(30));
        }
        false
    }

    #[test]
    fn answers_cursor_position_queries() {
        let mut p = vt100::Parser::new_with_callbacks(nonzero(5), nonzero(20), 0, Hooks::default());
        p.process(b"ab\x1b[6n\x1b]0;my title\x07");
        assert_eq!(p.callbacks().replies, b"\x1b[1;3R");
        assert_eq!(p.callbacks().title.as_deref(), Some("my title"));
    }

    #[test]
    fn names_shells() {
        let spec = |p: &str| ShellSpec { program: p.into(), args: vec![], cwd: ".".into(), env: vec![] };
        assert_eq!(spec("/bin/zsh").name(), "zsh");
        assert_eq!(spec("C:\\Program Files\\PowerShell\\7\\pwsh.exe").name(), "pwsh");
    }

    #[test]
    fn runs_commands_and_shows_their_output() {
        let t = Terminal::spawn(&shell(), 24, 80, Arc::new(|| {})).unwrap();
        // The expansion makes the output differ from the echoed command line.
        let (cmd, out) =
            if cfg!(windows) { ("set /a 40+2\r\n", "42\r") } else { ("echo hutaca-$((40+2))\r", "hutaca-42") };
        t.write(cmd.as_bytes()).unwrap();
        let out = out.trim_end_matches('\r');
        assert!(wait_for(&t, out, Duration::from_secs(10)), "{}", t.screen(|s| s.contents()));
        t.write(if cfg!(windows) { b"exit\r\n" } else { b"exit\r" }).unwrap();
        let start = Instant::now();
        while t.is_alive() {
            assert!(start.elapsed() < Duration::from_secs(10), "shell didn't exit");
            thread::sleep(Duration::from_millis(30));
        }
        assert_eq!(t.exit_code(), Some(0));
    }

    #[cfg(unix)]
    #[test]
    fn resize_reaches_the_program() {
        let t = Terminal::spawn(&shell(), 24, 80, Arc::new(|| {})).unwrap();
        t.resize(30, 100);
        assert_eq!(t.size(), (30, 100));
        t.write(b"stty size\r").unwrap();
        assert!(wait_for(&t, "30 100", Duration::from_secs(10)), "{}", t.screen(|s| s.contents()));
    }

    #[cfg(unix)]
    #[test]
    fn ctrl_c_interrupts_the_running_program() {
        let t = Terminal::spawn(&shell(), 24, 80, Arc::new(|| {})).unwrap();
        t.write(b"sleep 30\r").unwrap();
        thread::sleep(Duration::from_millis(300));
        let ctrl_c = keys::key_bytes(keys::Key::Char('c'), keys::Mods::CTRL, false).unwrap();
        t.write(&ctrl_c).unwrap();
        t.write(b"echo after-$((1+1))\r").unwrap();
        assert!(wait_for(&t, "after-2", Duration::from_secs(5)), "{}", t.screen(|s| s.contents()));
    }

    #[test]
    fn scrollback_keeps_old_lines() {
        let mut p = vt100::Parser::new_with_callbacks(nonzero(3), nonzero(20), 100, Hooks::default());
        for i in 0..10 {
            p.process(format!("line {i}\r\n").as_bytes());
        }
        assert!(!p.screen().contents().contains("line 0"));
        p.screen_mut().set_scrollback(8);
        assert!(p.screen().contents().contains("line 0"));
        assert_eq!(selection_text(p.screen(), (0, 0), (0, 5)), "line 0");
    }
}
