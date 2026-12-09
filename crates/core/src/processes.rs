//! The running processes a debugger can attach to: .NET programs (netcoredbg) and Node programs
//! (js-debug). Linux reads `/proc`; macOS asks `ps`; Windows asks PowerShell for `Win32_Process`.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Runtime {
    DotNet,
    Node,
}

impl Runtime {
    pub fn label(self) -> &'static str {
        match self {
            Runtime::DotNet => ".NET",
            Runtime::Node => "Node",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Process {
    pub pid: u32,
    /// The executable's file name: `dotnet`, `node`, `OneApi`.
    pub name: String,
    /// The whole command line, as far as the system tells it.
    pub command: String,
    pub runtime: Runtime,
}

/// Which debugger fits a process, from its executable and command line; `loads_coreclr` when the system
/// can tell the .NET runtime is loaded (Linux: an app host like `OneApi` runs .NET without `dotnet`).
/// Debug adapters, language servers and build servers are left out: attaching to them is never wanted.
pub fn classify(name: &str, command: &str, loads_coreclr: bool) -> Option<Runtime> {
    let name = name.to_ascii_lowercase();
    let stem = name.strip_suffix(".exe").unwrap_or(&name);
    let lower = command.to_ascii_lowercase();
    let tooling = [
        "netcoredbg",
        "dapdebugserver",
        "js-debug",
        "typescript-language-server",
        "tsserver",
        "csharp-ls",
        "omnisharp",
        "vbcscompiler",
        "msbuild.dll",
        "dotnet-format",
        "eslintserver",
    ];
    if tooling.iter().any(|t| lower.contains(t) || stem.contains(t)) {
        return None;
    }
    if stem == "node" || stem == "nodejs" {
        Some(Runtime::Node)
    } else if stem == "dotnet" || stem == "testhost" || loads_coreclr {
        // `dotnet` alone (the muxer, `dotnet build`) runs no program of the user's: needs a .dll or a verb
        // that starts one.
        let runs_program = lower.contains(".dll")
            || ["run", "watch", "test", "exec"].iter().any(|v| lower.split_whitespace().nth(1) == Some(v));
        (stem != "dotnet" || runs_program || loads_coreclr).then_some(Runtime::DotNet)
    } else {
        None
    }
}

/// The inspector port a Node command line asks for: `--inspect`, `--inspect-brk`, `--inspect-wait`
/// (`=port` or `=host:port`; 9229 when none).
pub fn inspect_port(command: &str) -> Option<u16> {
    command.split_whitespace().find_map(|arg| {
        let rest = ["--inspect-brk", "--inspect-wait", "--inspect"].iter().find_map(|f| arg.strip_prefix(f))?;
        match rest.strip_prefix('=') {
            None if rest.is_empty() => Some(9229),
            None => None, // --inspect-port, --inspect-publish-uid: not the switch itself
            Some(value) => value.rsplit(':').next()?.parse().ok(),
        }
    })
}

/// Turns on the inspector of the running Node `process` (what VS Code does before attaching: SIGUSR1,
/// or `process._debugProcess` on Windows) and waits for it to listen; its port.
pub fn open_node_inspector(process: &Process) -> Result<u16, String> {
    if let Some(port) = inspect_port(&process.command) {
        return Ok(port);
    }
    let pid = process.pid.to_string();
    #[cfg(unix)]
    let signal = std::process::Command::new("kill").args(["-USR1", &pid]).status();
    #[cfg(windows)]
    let signal = {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("node")
            .args(["-e", &format!("process._debugProcess({pid})")])
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .status()
    };
    #[cfg(not(any(unix, windows)))]
    let signal: std::io::Result<std::process::ExitStatus> = Err(std::io::ErrorKind::Unsupported.into());
    match signal {
        Ok(s) if s.success() => {}
        Ok(_) => return Err(format!("couldn't turn on the inspector of process {pid}")),
        Err(e) => return Err(format!("couldn't turn on the inspector of process {pid}: {e}")),
    }
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], 9229));
    let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while std::time::Instant::now() < end {
        if std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(300)).is_ok() {
            return Ok(9229);
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    Err(format!("process {pid} didn't open its inspector on port 9229 (is the port taken?)"))
}

/// The processes a debugger can attach to, newest (highest id) first, without this one.
pub fn list() -> Vec<Process> {
    let me = std::process::id();
    let mut all: Vec<Process> = raw().into_iter().filter(|p| p.pid != me).collect();
    all.sort_by_key(|p| std::cmp::Reverse(p.pid));
    all
}

#[cfg(target_os = "linux")]
fn raw() -> Vec<Process> {
    let Ok(dir) = std::fs::read_dir("/proc") else { return Vec::new() };
    let mut out = Vec::new();
    for entry in dir.flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else { continue };
        let base = entry.path();
        let Ok(cmdline) = std::fs::read(base.join("cmdline")) else { continue };
        if cmdline.is_empty() {
            continue; // a kernel thread
        }
        let args: Vec<String> = cmdline
            .split(|b| *b == 0)
            .filter(|a| !a.is_empty())
            .map(|a| String::from_utf8_lossy(a).into_owned())
            .collect();
        let name = std::fs::read_link(base.join("exe"))
            .ok()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
            .or_else(|| std::fs::read_to_string(base.join("comm")).ok().map(|c| c.trim().to_string()))
            .unwrap_or_default();
        let command = args.join(" ");
        let coreclr = || std::fs::read_to_string(base.join("maps")).is_ok_and(|m| m.contains("libcoreclr"));
        // Only look at the memory map of what isn't already known.
        let runtime = classify(&name, &command, false).or_else(|| classify(&name, &command, coreclr()));
        if let Some(runtime) = runtime {
            out.push(Process { pid, name, command, runtime });
        }
    }
    out
}

#[cfg(target_os = "macos")]
fn raw() -> Vec<Process> {
    // Two lists joined by id: macOS `ps` cuts every column but the last to a width, so the executable's
    // path (`comm`) can't share a line with the command line.
    let ps = |columns: &str, wide: bool| {
        let mut cmd = std::process::Command::new("ps");
        cmd.args([if wide { "-axww" } else { "-ax" }, "-o", columns]);
        cmd.output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
    };
    parse_ps(&ps("pid=,ucomm=", false), &ps("pid=,args=", true))
}

/// `ps -o pid=,ucomm=` (the executable's name, which may hold spaces) and `ps -o pid=,args=` (the command
/// line), joined by process id.
pub fn parse_ps(names: &str, commands: &str) -> Vec<Process> {
    let split = |line: &str| -> Option<(u32, String)> {
        let line = line.trim_start();
        let (pid, rest) = line.split_once(char::is_whitespace)?;
        Some((pid.parse().ok()?, rest.trim().to_string()))
    };
    let commands: std::collections::HashMap<u32, String> = commands.lines().filter_map(split).collect();
    names
        .lines()
        .filter_map(split)
        .filter_map(|(pid, name)| {
            let command = commands.get(&pid).cloned().unwrap_or_default();
            let runtime = classify(&name, &command, false)?;
            Some(Process { pid, name, command, runtime })
        })
        .collect()
}

#[cfg(windows)]
fn raw() -> Vec<Process> {
    use std::os::windows::process::CommandExt;
    // Tab-separated, one process a line; command lines can hold anything but tabs and newlines in practice.
    let script =
        "Get-CimInstance Win32_Process | ForEach-Object { \"$($_.ProcessId)`t$($_.Name)`t$($_.CommandLine)\" }";
    let Ok(out) = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .output()
    else {
        return Vec::new();
    };
    parse_windows(&String::from_utf8_lossy(&out.stdout))
}

/// `id<TAB>name<TAB>command line` lines from `Win32_Process`.
pub fn parse_windows(text: &str) -> Vec<Process> {
    text.lines()
        .filter_map(|line| {
            let mut parts = line.trim_end_matches('\r').splitn(3, '\t');
            let pid = parts.next()?.trim().parse().ok()?;
            let name = parts.next()?.to_string();
            let command = parts.next().unwrap_or("").to_string();
            let runtime = classify(&name, &command, false)?;
            Some(Process { pid, name, command, runtime })
        })
        .collect()
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn raw() -> Vec<Process> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_dotnet_and_node_programs_from_tooling() {
        use Runtime::*;
        let cases = [
            ("dotnet", "dotnet bin/Debug/net8.0/OneApi.dll", false, Some(DotNet)),
            ("dotnet", "dotnet watch run --project OneApi.csproj", false, Some(DotNet)),
            (
                "dotnet.exe",
                "\"C:\\Program Files\\dotnet\\dotnet.exe\" exec testhost.dll --port 5050",
                false,
                Some(DotNet),
            ),
            ("testhost.exe", "testhost.exe --port 5050", false, Some(DotNet)),
            ("OneApi", "/w/bin/Debug/net8.0/OneApi", true, Some(DotNet)),
            ("OneApi", "/w/bin/Debug/net8.0/OneApi", false, None),
            ("dotnet", "dotnet build -c Debug", false, None),
            ("dotnet", "dotnet /usr/lib/dotnet/sdk/8.0/MSBuild.dll -nodereuse:false", false, None),
            ("dotnet", "dotnet /usr/lib/dotnet/sdk/8.0/Roslyn/bincore/VBCSCompiler.dll", false, None),
            ("node", "node node_modules/.bin/vite", false, Some(Node)),
            ("node.exe", "node.exe server.js", false, Some(Node)),
            ("node", "node /home/u/.hutaca/tools/js-debug/src/dapDebugServer.js 4711", false, None),
            ("node", "node /usr/lib/node_modules/typescript-language-server/lib/cli.mjs --stdio", false, None),
            ("netcoredbg", "netcoredbg --interpreter=vscode", true, None),
            ("bash", "bash", false, None),
        ];
        for (name, command, coreclr, want) in cases {
            assert_eq!(classify(name, command, coreclr), want, "{name}: {command}");
        }
    }

    #[test]
    fn reads_ps_and_win32_process_lines() {
        let names = "  412 node\n   99 zsh\n 7001 dotnet\n 7002 Google Chrome H\n";
        let commands = "  412 /usr/local/bin/node node_modules/.bin/vite --port 5173\n   99 -zsh\n \
                        7001 dotnet bin/Debug/net8.0/OneApi.dll\n 7002 /Applications/Google Chrome.app/x --type=gpu\n";
        let found = parse_ps(names, commands);
        assert_eq!(
            found.iter().map(|p| (p.pid, p.name.as_str(), p.runtime)).collect::<Vec<_>>(),
            [(412, "node", Runtime::Node), (7001, "dotnet", Runtime::DotNet)]
        );
        assert_eq!(found[1].command, "dotnet bin/Debug/net8.0/OneApi.dll");

        let win =
            "4\tSystem\t\r\n812\tnode.exe\tnode.exe C:\\w\\server.js\r\n930\tdotnet.exe\tdotnet.exe OneApi.dll\r\n";
        let found = parse_windows(win);
        assert_eq!(
            found.iter().map(|p| (p.pid, p.runtime)).collect::<Vec<_>>(),
            [(812, Runtime::Node), (930, Runtime::DotNet)]
        );
    }

    #[test]
    fn reads_the_inspector_port_from_a_command_line() {
        assert_eq!(inspect_port("node --inspect server.js"), Some(9229));
        assert_eq!(inspect_port("node --inspect=9333 server.js"), Some(9333));
        assert_eq!(inspect_port("node --inspect-brk=0.0.0.0:9444 server.js"), Some(9444));
        assert_eq!(inspect_port("node --inspect-port=9555 server.js"), None);
        assert_eq!(inspect_port("node server.js"), None);
    }

    /// This machine's own processes: at least the test's parent tooling is not listed, and the list works.
    #[test]
    #[cfg(target_os = "linux")]
    fn lists_a_node_process_it_started() {
        let Some(node) = crate::util::which("node") else { return };
        let mut child = std::process::Command::new(node).args(["-e", "setTimeout(() => {}, 20000)"]).spawn().unwrap();
        let found = list();
        // What macOS uses, checked against this system's `ps`.
        let ps = |columns: &str| {
            let out = std::process::Command::new("ps").args(["-axww", "-o", columns]).output().unwrap();
            String::from_utf8_lossy(&out.stdout).into_owned()
        };
        let by_ps = parse_ps(&ps("pid=,ucomm="), &ps("pid=,args="));
        let _ = child.kill();
        let _ = child.wait();
        let me = found.iter().find(|p| p.pid == child.id()).expect("the node process");
        assert_eq!(me.runtime, Runtime::Node);
        assert!(me.command.contains("setTimeout"), "{}", me.command);
        let me = by_ps.iter().find(|p| p.pid == child.id()).expect("the node process, by ps");
        assert!(me.name == "node" && me.command.contains("setTimeout"), "{me:?}");
    }
}
