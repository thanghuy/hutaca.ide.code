//! Running a configuration's command: one shell process (and everything it
//! starts), its output streamed line by line, and a stop that takes down the
//! whole process tree (`dotnet watch` and `ng serve` both start children).

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::{self, BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use crossbeam_channel::Sender;

pub mod format;

pub type ProcessId = u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stream {
    Stdout,
    Stderr,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunEvent {
    Line { id: ProcessId, stream: Stream, text: String },
    Exited { id: ProcessId, code: Option<i32> },
}

#[derive(Clone, Debug, Default)]
pub struct RunSpec {
    pub id: ProcessId,
    pub name: String,
    /// A shell command line (`sh -c` / `cmd /C`).
    pub command: String,
    pub cwd: PathBuf,
    pub env: BTreeMap<String, String>,
}

/// Called after every event, so the UI can wake up.
pub type Waker = Arc<dyn Fn() + Send + Sync>;

/// A started process. Dropping it doesn't stop it; call [`Self::stop`].
#[derive(Debug)]
pub struct RunningProcess {
    pub id: ProcessId,
    pub name: String,
    pub pid: u32,
    /// The Job Object holding the process and every process it starts, so
    /// stop ends the whole tree without shelling out to `taskkill`.
    #[cfg(windows)]
    job: Option<job::Job>,
}

/// PATH for a command run in `cwd`: `node_modules/.bin` of `cwd` and its
/// parents first (so `ng serve` works without a global Angular CLI), then
/// the user's PATH and the usual install folders.
pub fn path_for(cwd: &Path) -> OsString {
    let mut dirs: Vec<PathBuf> =
        cwd.ancestors().map(|d| d.join("node_modules").join(".bin")).filter(|d| d.is_dir()).collect();
    dirs.extend(std::env::split_paths(&hutaca_core::util::search_path()));
    std::env::join_paths(dirs).unwrap_or_default()
}

pub fn shell_command(command: &str) -> Command {
    #[cfg(windows)]
    {
        // cmd.exe reads its command line itself and knows no `\"` escapes, which
        // `arg` would add around every quoted path. `/S /C "…"`: cmd takes off the
        // outer quotes and runs the rest as typed.
        use std::os::windows::process::CommandExt;
        let mut c = Command::new("cmd");
        c.raw_arg("/D /S /C").raw_arg(format!("\"{command}\""));
        c
    }
    #[cfg(not(windows))]
    {
        let mut c = Command::new("sh");
        c.arg("-c").arg(command);
        c
    }
}

/// Starts `spec`. Output and the exit arrive on `events`.
pub fn spawn(spec: &RunSpec, events: Sender<RunEvent>, waker: Waker) -> io::Result<RunningProcess> {
    let mut cmd = shell_command(&spec.command);
    cmd.current_dir(&spec.cwd)
        .env("PATH", path_for(&spec.cwd))
        // Colors make no sense in the Output panel.
        .env("NO_COLOR", "1")
        .env("FORCE_COLOR", "0")
        .env("DOTNET_CLI_UI_LANGUAGE", "en")
        .env("NG_CLI_ANALYTICS", "false")
        .envs(&spec.env)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Own process group, so stop can signal the whole tree.
        cmd.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000 | 0x0000_0200); // CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP
    }
    let mut child = cmd.spawn()?;
    // Put the process in a job before it has started much: its children
    // (`dotnet watch`, `ng serve` start several) join the job too.
    #[cfg(windows)]
    let job = job::Job::holding(&child);
    let id = spec.id;
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");
    let out_done = pump(stdout, id, Stream::Stdout, events.clone(), waker.clone());
    let err_done = pump(stderr, id, Stream::Stderr, events.clone(), waker.clone());
    let pid = child.id();
    thread::spawn(move || {
        let code = child.wait().ok().and_then(|s| s.code());
        // Report the exit once both pipes are drained, so no line arrives after it.
        // (A grandchild still holding the pipes is killed with the group on stop.)
        let _ = out_done.join();
        let _ = err_done.join();
        let _ = events.send(RunEvent::Exited { id, code });
        waker();
    });
    Ok(RunningProcess {
        id,
        name: spec.name.clone(),
        pid,
        #[cfg(windows)]
        job,
    })
}

fn pump<R: Read + Send + 'static>(
    reader: R,
    id: ProcessId,
    stream: Stream,
    events: Sender<RunEvent>,
    waker: Waker,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let mut reader = BufReader::new(reader);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            match reader.read_until(b'\n', &mut buf) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    let raw = String::from_utf8_lossy(&buf);
                    let text = strip_ansi(raw.trim_end_matches(['\n', '\r']));
                    if events.send(RunEvent::Line { id, stream, text }).is_err() {
                        break;
                    }
                    waker();
                }
            }
        }
    })
}

impl RunningProcess {
    /// Stops the process and its children: a polite signal first, then a
    /// forced kill after `grace`.
    pub fn stop(&self, grace: Duration) {
        #[cfg(unix)]
        {
            let group = -(self.pid as libc::pid_t);
            // SAFETY: kill(2) on the process group spawn() created.
            unsafe { libc::kill(group, libc::SIGTERM) };
            thread::spawn(move || {
                thread::sleep(grace);
                // SAFETY: as above; harmless if the group is already gone.
                unsafe { libc::kill(group, libc::SIGKILL) };
            });
        }
        #[cfg(windows)]
        {
            // Console programs started without a console get no Ctrl+C, so
            // there is no polite signal to send: end the job at once.
            let _ = grace;
            if !self.job.as_ref().is_some_and(job::Job::terminate) {
                // No job (assigning can fail in a few sandboxes): the old way.
                use std::os::windows::process::CommandExt;
                let _ = Command::new("taskkill")
                    .args(["/PID", &self.pid.to_string(), "/T", "/F"])
                    .creation_flags(0x0800_0000)
                    .output();
            }
        }
    }
}

#[cfg(windows)]
mod job {
    use std::os::windows::io::AsRawHandle;
    use std::process::Child;

    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{AssignProcessToJobObject, CreateJobObjectW, TerminateJobObject};

    /// An anonymous Job Object, closed on drop. Closing it doesn't end the
    /// processes in it (no KILL_ON_JOB_CLOSE): only [`Job::terminate`] does.
    #[derive(Debug)]
    pub struct Job(HANDLE);

    // SAFETY: a kernel handle may be used and closed from any thread.
    unsafe impl Send for Job {}
    unsafe impl Sync for Job {}

    impl Job {
        /// A new job holding `child`, or `None` if Windows refuses.
        pub fn holding(child: &Child) -> Option<Self> {
            // SAFETY: plain Win32 calls; null attributes and name are allowed,
            // and the process handle stays valid while `child` is borrowed.
            unsafe {
                let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if handle.is_null() {
                    return None;
                }
                let job = Job(handle);
                (AssignProcessToJobObject(job.0, child.as_raw_handle() as HANDLE) != 0).then_some(job)
            }
        }

        /// Ends every process in the job. False if that failed.
        pub fn terminate(&self) -> bool {
            // SAFETY: self.0 is a job handle owned by self.
            unsafe { TerminateJobObject(self.0, 1) != 0 }
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            // SAFETY: closes the handle this Job owns, once.
            unsafe { CloseHandle(self.0) };
        }
    }
}

/// Removes ANSI escape sequences (colors, cursor moves) from a line.
pub fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            match chars.peek() {
                Some('[') => {
                    chars.next();
                    // CSI: parameters, then one final byte in @..~
                    for c in chars.by_ref() {
                        if ('@'..='~').contains(&c) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    // OSC: until BEL or ESC \
                    chars.next();
                    while let Some(c) = chars.next() {
                        if c == '\u{7}' {
                            break;
                        }
                        if c == '\u{1b}' && chars.peek() == Some(&'\\') {
                            chars.next();
                            break;
                        }
                    }
                }
                _ => {
                    chars.next();
                }
            }
        } else if c == '\r' {
            // Progress lines redraw with \r; keep what comes after the last one.
            out.clear();
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossbeam_channel::{Receiver, unbounded};
    use std::time::Instant;

    fn collect(rx: &Receiver<RunEvent>, id: ProcessId, timeout: Duration) -> (Vec<String>, Option<Option<i32>>) {
        let start = Instant::now();
        let mut lines = Vec::new();
        while start.elapsed() < timeout {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(RunEvent::Line { id: i, text, .. }) if i == id => lines.push(text),
                Ok(RunEvent::Exited { id: i, code }) if i == id => return (lines, Some(code)),
                _ => {}
            }
        }
        (lines, None)
    }

    #[test]
    fn strips_ansi() {
        assert_eq!(strip_ansi("\u{1b}[32minfo\u{1b}[0m: ok"), "info: ok");
        assert_eq!(strip_ansi("\u{1b}]0;title\u{7}done"), "done");
        assert_eq!(strip_ansi("10%\r50%\r100% đặt"), "100% đặt");
    }

    #[test]
    fn runs_and_streams_output() {
        let (tx, rx) = unbounded();
        let cmd =
            if cfg!(windows) { "echo hello& echo oops 1>&2& exit 3" } else { "echo hello; echo oops >&2; exit 3" };
        let spec =
            RunSpec { id: 7, name: "t".into(), command: cmd.into(), cwd: std::env::temp_dir(), env: BTreeMap::new() };
        let _p = spawn(&spec, tx, Arc::new(|| {})).unwrap();
        let (lines, code) = collect(&rx, 7, Duration::from_secs(10));
        assert!(lines.iter().any(|l| l.trim() == "hello"), "{lines:?}");
        assert!(lines.iter().any(|l| l.trim() == "oops"), "{lines:?}");
        assert_eq!(code, Some(Some(3)));
    }

    #[test]
    fn passes_env_and_cwd() {
        let dir = std::env::temp_dir().join(format!("hutaca-runner-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("node_modules/.bin")).unwrap();
        let (tx, rx) = unbounded();
        let cmd = if cfg!(windows) { "echo %HUTACA_X%& echo %PATH%" } else { "echo $HUTACA_X; echo $PATH" };
        let mut env = BTreeMap::new();
        env.insert("HUTACA_X".into(), "42".into());
        let spec = RunSpec { id: 1, name: "t".into(), command: cmd.into(), cwd: dir.clone(), env };
        let _p = spawn(&spec, tx, Arc::new(|| {})).unwrap();
        let (lines, _) = collect(&rx, 1, Duration::from_secs(10));
        assert_eq!(lines[0].trim(), "42");
        assert!(lines[1].contains("node_modules"), "{lines:?}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn stop_kills_the_tree() {
        let (tx, rx) = unbounded();
        // A parent that starts a long-running child, like `dotnet watch`.
        let cmd =
            if cfg!(windows) { "echo started& ping -n 30 127.0.0.1 >NUL" } else { "sleep 30 & echo started; wait" };
        let spec =
            RunSpec { id: 2, name: "t".into(), command: cmd.into(), cwd: std::env::temp_dir(), env: BTreeMap::new() };
        let p = spawn(&spec, tx, Arc::new(|| {})).unwrap();
        let start = Instant::now();
        loop {
            if let Ok(RunEvent::Line { text, .. }) = rx.recv_timeout(Duration::from_secs(5)) {
                assert_eq!(text.trim(), "started");
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(5), "no output");
        }
        p.stop(Duration::from_millis(500));
        let (_, code) = collect(&rx, 2, Duration::from_secs(8));
        assert!(code.is_some(), "process tree still running");
    }
}
