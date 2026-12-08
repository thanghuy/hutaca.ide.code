//! The ports a running app listens on: read from what it prints when it is ready, and the ports it will
//! want, read from its project files, so a port another program holds is noticed before running.

use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::path::Path;
use std::time::Duration;

use crate::{ConfigKind, RunConfig};

/// An address an app said it listens on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    /// As the app printed it, with `0.0.0.0` / `[::]` read as `localhost` and no trailing `/`.
    pub url: String,
    pub port: u16,
}

/// Words that come with a server's own address in the logs of ASP.NET Core (`Now listening on:`), Vite,
/// Angular, Vue CLI, Next and Nuxt (`Local:`), and hand-written servers (`listening on`, `running at`).
/// A URL without one of them is a request the app makes or logs, not an address it serves.
const READY_WORDS: [&str; 9] = [
    "local:",
    "listening",
    "running at",
    "running on",
    "started server",
    "server running",
    "available at",
    "available on",
    "url:",
];

/// The address in a line of an app's output, if the line says the app listens there.
pub fn address_in_line(line: &str) -> Option<Address> {
    let line = strip_ansi(line);
    let lower = line.to_ascii_lowercase();
    if !READY_WORDS.iter().any(|w| lower.contains(w)) || lower.contains("network:") {
        return None;
    }
    let start = lower.find("http://").or_else(|| lower.find("https://"))?;
    let url: String =
        line[start..].chars().take_while(|c| !c.is_whitespace() && !matches!(c, ',' | ')' | '"')).collect();
    let url = url.trim_end_matches(['/', '.', ';']);
    let (scheme, rest) = url.split_once("://")?;
    let host_port = rest.split('/').next()?;
    let (host, port) = match host_port.rsplit_once(':') {
        Some((h, p)) if !h.is_empty() && !h.ends_with(':') => (h, p.parse().ok()?),
        _ => (host_port, if scheme == "https" { 443 } else { 80 }),
    };
    let local = matches!(host, "localhost" | "127.0.0.1" | "[::1]" | "0.0.0.0" | "[::]" | "*" | "+");
    if !local {
        return None;
    }
    let shown = match host {
        "0.0.0.0" | "[::]" | "*" | "+" => url.replacen(host, "localhost", 1),
        _ => url.to_string(),
    };
    Some(Address { url: shown, port })
}

/// The text without terminal colour codes (`ESC [ … m`), which dev servers put around their URLs.
pub(crate) fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for c in chars.by_ref() {
                    if c.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

/// The ports a configuration will listen on, as far as its command and project files say: `--port`,
/// `--urls`, `launchSettings.json` for .NET, the Vite config, the `dev` / `start` script, else the
/// framework's default (the page its debugger opens). Empty when nothing says.
pub fn expected_ports(root: &Path, config: &RunConfig) -> Vec<u16> {
    let mut ports = flag_ports(&config.command);
    let cwd = config.cwd_in(root);
    match config.kind {
        ConfigKind::DotNet if ports.is_empty() => {
            let project = config.debug.as_ref().and_then(|d| d.project.as_ref()).map(|p| root.join(p));
            if let Some(dir) = project.as_deref().and_then(Path::parent) {
                ports = launch_settings_ports(&dir.join("Properties").join("launchSettings.json"));
            }
        }
        ConfigKind::React | ConfigKind::Vue | ConfigKind::Node | ConfigKind::Angular if ports.is_empty() => {
            ports = script_ports(&cwd, &config.command);
            if ports.is_empty() {
                ports = vite_port(&cwd).into_iter().collect();
            }
        }
        _ => {}
    }
    if ports.is_empty()
        && let Some(port) = config.debug.as_ref().and_then(|d| d.url.as_deref()).and_then(url_port)
    {
        ports.push(port);
    }
    ports.dedup();
    ports
}

/// `--port 4200`, `--port=4200`, `-p 3001` (Next), `--urls http://localhost:5000;https://…`.
fn flag_ports(command: &str) -> Vec<u16> {
    let words: Vec<&str> = command.split_whitespace().collect();
    let mut ports = Vec::new();
    for (i, w) in words.iter().enumerate() {
        let value = match w.split_once('=') {
            Some((flag, v)) if matches!(flag, "--port" | "--urls") => Some((flag, v)),
            _ if matches!(*w, "--port" | "-p" | "--urls") => words.get(i + 1).map(|v| (*w, *v)),
            _ => None,
        };
        match value {
            Some(("--urls", v)) => ports.extend(v.trim_matches(['"', '\'']).split(';').filter_map(url_port)),
            Some((_, v)) => ports.extend(v.trim_matches(['"', '\'']).parse::<u16>().ok()),
            None => {}
        }
    }
    ports
}

/// The port of `http://host:port/…`, or the scheme's.
fn url_port(url: &str) -> Option<u16> {
    let (scheme, rest) = url.trim().split_once("://")?;
    let host_port = rest.split('/').next()?;
    match host_port.rsplit_once(':') {
        Some((_, p)) => p.parse().ok(),
        None => Some(if scheme == "https" { 443 } else { 80 }),
    }
}

/// The `applicationUrl` ports of the first profile that runs the project (`"commandName": "Project"`).
fn launch_settings_ports(path: &Path) -> Vec<u16> {
    let Ok(text) = std::fs::read_to_string(path) else { return Vec::new() };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) else { return Vec::new() };
    let Some(profiles) = json.get("profiles").and_then(|p| p.as_object()) else { return Vec::new() };
    profiles
        .values()
        .find(|p| p.get("commandName").and_then(|c| c.as_str()) == Some("Project"))
        .and_then(|p| p.get("applicationUrl"))
        .and_then(|u| u.as_str())
        .map(|urls| urls.split(';').filter_map(url_port).collect())
        .unwrap_or_default()
}

/// A port flag in the npm script the command runs (`npm run dev` → `scripts.dev`).
fn script_ports(cwd: &Path, command: &str) -> Vec<u16> {
    let script = match command.split_whitespace().collect::<Vec<_>>()[..] {
        ["npm" | "pnpm" | "yarn", "run", name, ..] => name,
        ["npm" | "pnpm" | "yarn", "start", ..] => "start",
        ["pnpm" | "yarn", name, ..] => name,
        _ => return Vec::new(),
    };
    let Ok(text) = std::fs::read_to_string(cwd.join("package.json")) else { return Vec::new() };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) else { return Vec::new() };
    json.get("scripts").and_then(|s| s.get(script)).and_then(|s| s.as_str()).map(flag_ports).unwrap_or_default()
}

/// `server: { port: 5174 }` in `vite.config.*`.
fn vite_port(cwd: &Path) -> Option<u16> {
    let text = ["vite.config.ts", "vite.config.js", "vite.config.mts", "vite.config.mjs"]
        .iter()
        .find_map(|n| std::fs::read_to_string(cwd.join(n)).ok())?;
    let server = text.find("server")?;
    let after = &text[server..];
    let at = after.find("port")?;
    let value = after[at + 4..].trim_start().strip_prefix(':')?.trim_start();
    let digits: String = value.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// Something accepts connections on this port of this machine, over IPv4 or IPv6 (Node binds `localhost`
/// to `::1` only on some systems).
pub fn is_listening(port: u16) -> bool {
    let timeout = Duration::from_millis(300);
    [SocketAddr::from((Ipv4Addr::LOCALHOST, port)), SocketAddr::from((Ipv6Addr::LOCALHOST, port))]
        .iter()
        .any(|addr| TcpStream::connect_timeout(addr, timeout).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn addr(line: &str) -> Option<(String, u16)> {
        address_in_line(line).map(|a| (a.url, a.port))
    }

    #[test]
    fn reads_the_address_dev_servers_print() {
        let some = |url: &str, port| Some((url.to_string(), port));
        // ASP.NET Core (Kestrel), with the log level prefix on the line before.
        assert_eq!(addr("      Now listening on: https://localhost:7001"), some("https://localhost:7001", 7001));
        assert_eq!(addr("      Now listening on: http://[::]:8080"), some("http://localhost:8080", 8080));
        // Vite (React, Vue), with its colours.
        let vite = "  \u{1b}[32m➜\u{1b}[39m  \u{1b}[1mLocal\u{1b}[22m:   \u{1b}[36mhttp://localhost:\u{1b}[1m5173\u{1b}[22m/\u{1b}[39m";
        assert_eq!(addr(vite), some("http://localhost:5173", 5173));
        assert_eq!(addr("  ➜  Network: use --host to expose"), None);
        assert_eq!(addr("  ➜  Network: http://192.168.1.20:5173/"), None);
        // Angular: the esbuild builder, and the older webpack one.
        assert_eq!(addr("  ➜  Local:   http://localhost:4200/"), some("http://localhost:4200", 4200));
        let old = "** Angular Live Development Server is listening on localhost:4200, open your browser on http://localhost:4200/ **";
        assert_eq!(addr(old), some("http://localhost:4200", 4200));
        // Vue CLI, Next (old and new), Create React App.
        assert_eq!(addr("  - Local:   http://localhost:8080/ "), some("http://localhost:8080", 8080));
        assert_eq!(
            addr("ready - started server on 0.0.0.0:3000, url: http://localhost:3000"),
            some("http://localhost:3000", 3000)
        );
        assert_eq!(addr("   - Local:        http://localhost:3000"), some("http://localhost:3000", 3000));
        assert_eq!(addr("  Local:            http://localhost:3000"), some("http://localhost:3000", 3000));
        assert_eq!(addr("Server listening on http://127.0.0.1:3001."), some("http://127.0.0.1:3001", 3001));
        // Requests the app logs are not its address.
        assert_eq!(addr("info: Request starting HTTP/1.1 GET http://localhost:7001/api/orders - - -"), None);
        assert_eq!(addr("fetching http://localhost:9000/data"), None);
        assert_eq!(addr("Now listening on: http://example.com:80"), None, "not this machine");
    }

    fn config(kind: ConfigKind, command: &str, cwd: &str, project: Option<&str>, url: Option<&str>) -> RunConfig {
        RunConfig {
            name: "x".into(),
            kind,
            command: command.into(),
            cwd: cwd.into(),
            env: BTreeMap::new(),
            members: Vec::new(),
            debug: Some(crate::DebugConfig {
                adapter: crate::DebugAdapterKind::JsDebug,
                project: project.map(str::to_string),
                program: None,
                url: url.map(str::to_string),
                web_root: None,
                args: Vec::new(),
            }),
        }
    }

    #[test]
    fn finds_the_ports_an_app_will_want() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let write = |path: &str, text: &str| {
            let p = root.join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        };
        write(
            "api/Properties/launchSettings.json",
            r#"{"profiles": {
                "IIS Express": {"commandName": "IISExpress"},
                "https": {"commandName": "Project", "applicationUrl": "https://localhost:7001;http://localhost:5000"}
            }}"#,
        );
        write("api/Api.csproj", "<Project Sdk=\"Microsoft.NET.Sdk.Web\"></Project>");
        let api =
            config(ConfigKind::DotNet, "dotnet watch run --project api/Api.csproj", "", Some("api/Api.csproj"), None);
        assert_eq!(expected_ports(root, &api), vec![7001, 5000]);
        let urls = config(ConfigKind::DotNet, "dotnet run --urls http://localhost:5050", "", None, None);
        assert_eq!(expected_ports(root, &urls), vec![5050]);

        let ng = config(ConfigKind::Angular, "ng serve --port 4300", "admin", None, Some("http://localhost:4200"));
        assert_eq!(expected_ports(root, &ng), vec![4300], "the flag over the default");

        write(
            "shop/vite.config.ts",
            "export default defineConfig({\n  plugins: [react()],\n  server: { port: 5174 },\n})",
        );
        write("shop/package.json", r#"{"scripts": {"dev": "vite"}}"#);
        let shop = config(ConfigKind::React, "npm run dev", "shop", None, Some("http://localhost:5173"));
        assert_eq!(expected_ports(root, &shop), vec![5174]);

        write("next/package.json", r#"{"scripts": {"dev": "next dev -p 3001"}}"#);
        let next = config(ConfigKind::React, "npm run dev", "next", None, Some("http://localhost:3000"));
        assert_eq!(expected_ports(root, &next), vec![3001]);

        let vue = config(ConfigKind::Vue, "npm run dev", "vue", None, Some("http://localhost:5173"));
        assert_eq!(expected_ports(root, &vue), vec![5173], "the framework's default");
        let custom = RunConfig { debug: None, ..config(ConfigKind::Custom, "make serve", "", None, None) };
        assert!(expected_ports(root, &custom).is_empty());
    }

    #[test]
    fn sees_a_listening_port() {
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        assert!(is_listening(port));
        drop(listener);
        assert!(!is_listening(port));
    }
}
