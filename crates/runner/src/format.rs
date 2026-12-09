//! Runs a formatter on a file's text, unsaved edits included: through
//! stdin/stdout where the tool can (Prettier, CSharpier), on a copy in a temp
//! folder where it can't (`dotnet format`). Which tool: `hutaca_core::format`.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use hutaca_core::format::{Formatter, editorconfig_chain, merged_editorconfig};

/// The formatted text, or why not (the tool's first lines of error output).
pub fn run(formatter: &Formatter, file: &Path, root: &Path, text: &str) -> Result<String, String> {
    format(formatter, file, root, text).map(|out| keep_line_breaks(text, out))
}

/// A file with `\n` line breaks keeps them: `dotnet format` on Windows writes
/// `\r\n` when no `.editorconfig` says `end_of_line`, which would change every line.
fn keep_line_breaks(input: &str, out: String) -> String {
    if !input.contains("\r\n") && out.contains("\r\n") { out.replace("\r\n", "\n") } else { out }
}

fn format(formatter: &Formatter, file: &Path, root: &Path, text: &str) -> Result<String, String> {
    match formatter {
        Formatter::Prettier(program) => {
            let mut cmd = command(program, root);
            cmd.arg("--stdin-filepath").arg(file);
            pipe(cmd, text, Duration::from_secs(20))
        }
        Formatter::Csharpier { program, args } => {
            let mut cmd = command(program, file.parent().unwrap_or(root));
            cmd.args(args).arg("--write-stdout");
            pipe(cmd, text, Duration::from_secs(30))
        }
        Formatter::Dotnet(dotnet) => dotnet_format(dotnet, file, text),
        Formatter::Lsp => Err("the language server formats through the LSP client".into()),
    }
}

fn command(program: &Path, cwd: &Path) -> Command {
    let mut cmd = Command::new(program);
    cmd.current_dir(cwd)
        .env("PATH", crate::path_for(cwd))
        .env("DOTNET_NOLOGO", "1")
        .env("DOTNET_CLI_TELEMETRY_OPTOUT", "1")
        .env("NO_COLOR", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd
}

/// Feeds `input` to the command and returns what it printed, within `timeout`.
fn pipe(mut cmd: Command, input: &str, timeout: Duration) -> Result<String, String> {
    let program = cmd.get_program().to_string_lossy().into_owned();
    let mut child = cmd.spawn().map_err(|e| format!("{program}: {e}"))?;
    let mut stdin = child.stdin.take().ok_or("no stdin")?;
    let input = input.to_owned();
    // Write, read and wait on their own threads: a big file fills the pipes.
    let writer = thread::spawn(move || {
        let _ = stdin.write_all(input.as_bytes());
    });
    let read = |r: Option<Box<dyn Read + Send>>| {
        thread::spawn(move || {
            let mut out = Vec::new();
            if let Some(mut r) = r {
                let _ = r.read_to_end(&mut out);
            }
            out
        })
    };
    let stdout = read(child.stdout.take().map(|s| Box::new(s) as Box<dyn Read + Send>));
    let stderr = read(child.stderr.take().map(|s| Box::new(s) as Box<dyn Read + Send>));
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(15)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{program}: no answer in {} s", timeout.as_secs()));
            }
            Err(e) => return Err(e.to_string()),
        }
    };
    let _ = writer.join();
    let out = stdout.join().unwrap_or_default();
    let err = stderr.join().unwrap_or_default();
    if status.success() {
        return String::from_utf8(out).map_err(|_| "the formatter printed text that isn't UTF-8".into());
    }
    let err = if err.is_empty() { out } else { err };
    let message: Vec<String> = String::from_utf8_lossy(&err)
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .take(3)
        .map(str::to_owned)
        .collect();
    Err(if message.is_empty() { format!("{program} failed ({status})") } else { message.join("  ") })
}

/// `dotnet format` reads no stdin: format a copy, next to an `.editorconfig`
/// with the rules that apply to the real file.
fn dotnet_format(dotnet: &Path, file: &Path, text: &str) -> Result<String, String> {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("hutaca-format-{}-{nanos}", std::process::id()));
    let name = file.file_name().ok_or("no file name")?;
    let copy: PathBuf = dir.join(name);
    let result = (|| {
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        std::fs::write(&copy, text).map_err(|e| e.to_string())?;
        std::fs::write(dir.join(".editorconfig"), merged_editorconfig(&editorconfig_chain(file)))
            .map_err(|e| e.to_string())?;
        let mut cmd = command(dotnet, &dir);
        cmd.args(["format", "whitespace"]).arg(&dir).arg("--folder");
        pipe(cmd, "", Duration::from_secs(90))?;
        std::fs::read_to_string(&copy).map_err(|e| e.to_string())
    })();
    let _ = std::fs::remove_dir_all(&dir);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(unix)]
    fn pipes_through_a_program() {
        // `cat --stdin-filepath x` fails: shows the error path. GNU cat says
        // "unrecognized option '--stdin-filepath'", BSD/macOS cat "illegal option -- -",
        // uutils cat (Ubuntu 25.10 on) "unexpected argument '--stdin-filepath' found".
        let cat = Formatter::Prettier("cat".into());
        let err = run(&cat, Path::new("/x/a.ts"), Path::new("/"), "x").unwrap_err();
        assert!(err.contains("option") || err.contains("argument"), "{err}");
        // Bigger than a pipe's buffer both ways.
        let big = "đặt order\n".repeat(50_000);
        let echoed = pipe(command(Path::new("cat"), Path::new("/")), &big, Duration::from_secs(10)).unwrap();
        assert!(echoed == big, "cat gave back {} bytes of {}", echoed.len(), big.len());
        let mut slow = command(Path::new("sleep"), Path::new("/"));
        slow.arg("5");
        assert!(pipe(slow, "", Duration::from_millis(200)).unwrap_err().contains("no answer"));
        let missing = Formatter::Prettier("/nonexistent/prettier".into());
        assert!(run(&missing, Path::new("/a.ts"), Path::new("/"), "").unwrap_err().contains("/nonexistent/prettier"));
    }

    #[test]
    fn keeps_the_files_line_breaks() {
        assert_eq!(keep_line_breaks("a\nb\n", "a\r\nb\r\n".into()), "a\nb\n");
        assert_eq!(keep_line_breaks("a\r\nb\r\n", "a\r\nb\r\n".into()), "a\r\nb\r\n");
        assert_eq!(keep_line_breaks("a\r\nb", "a\nb".into()), "a\nb", "the tool's choice otherwise");
    }

    /// The real tools, when this machine has them.
    #[test]
    fn real_formatters() {
        let dir = std::env::temp_dir().join(format!("hutaca-real-format-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(".editorconfig"), hutaca_core::format::EDITORCONFIG).unwrap();
        if let Some(prettier) = hutaca_core::util::which("prettier") {
            let out =
                run(&Formatter::Prettier(prettier.clone()), &dir.join("a.ts"), &dir, "const x = {a:1,\n b:\"s\"}")
                    .unwrap();
            assert_eq!(out, "const x = { a: 1, b: \"s\" };\n");
            let bad = run(&Formatter::Prettier(prettier), &dir.join("a.ts"), &dir, "const = ;").unwrap_err();
            assert!(bad.contains("SyntaxError") || bad.contains("error"), "{bad}");
        }
        if let Some(dotnet) = hutaca_core::util::which("dotnet") {
            let src = "namespace A {\nclass B{\nvoid C(){if(true){int x=1;}\n}\n}\n}\n";
            let out = run(&Formatter::Dotnet(dotnet), &dir.join("B.cs"), &dir, src).unwrap();
            assert!(out.contains("    class B\n    {\n"), "{out}");
            assert!(out.contains("int x = 1;"), "{out}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
