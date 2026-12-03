//! Where the debug adapters are and how to launch a program with them.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use hutaca_core::util::{home_dir, which};
use serde_json::{Value, json};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Transport {
    /// The adapter speaks DAP on its stdin/stdout.
    Stdio,
    /// The adapter listens on a TCP port we pass it.
    Tcp,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdapterSpec {
    pub name: String,
    pub program: PathBuf,
    /// `{port}` is replaced with the chosen port for TCP adapters.
    pub args: Vec<String>,
    pub transport: Transport,
    /// The DAP `adapterID`.
    pub adapter_id: String,
}

/// netcoredbg (https://github.com/Samsung/netcoredbg), on PATH or in
/// `~/.hutaca/tools/netcoredbg`.
pub fn find_netcoredbg() -> Option<AdapterSpec> {
    which("netcoredbg").map(|program| AdapterSpec {
        name: "netcoredbg".into(),
        program,
        args: vec!["--interpreter=vscode".into()],
        transport: Transport::Stdio,
        adapter_id: "coreclr".into(),
    })
}

/// vscode-js-debug's DAP server: `HUTACA_JS_DEBUG` (path to
/// `dapDebugServer.js`), `~/.hutaca/tools/js-debug/src/dapDebugServer.js`,
/// or a `js-debug-adapter` command on PATH.
pub fn find_js_debug() -> Option<AdapterSpec> {
    let script = std::env::var_os("HUTACA_JS_DEBUG")
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .or_else(|| home_dir().map(|h| h.join(".hutaca/tools/js-debug/src/dapDebugServer.js")).filter(|p| p.is_file()));
    if let Some(script) = script {
        let node = which("node")?;
        return Some(AdapterSpec {
            name: "js-debug".into(),
            program: node,
            args: vec![script.display().to_string(), "{port}".into(), "127.0.0.1".into()],
            transport: Transport::Tcp,
            adapter_id: "pwa-chrome".into(),
        });
    }
    which("js-debug-adapter").map(|program| AdapterSpec {
        name: "js-debug".into(),
        program,
        args: vec!["{port}".into(), "127.0.0.1".into()],
        transport: Transport::Tcp,
        adapter_id: "pwa-chrome".into(),
    })
}

/// `launch` arguments for a .NET program under netcoredbg.
pub fn netcoredbg_launch(name: &str, dll: &Path, cwd: &Path, env: &BTreeMap<String, String>, args: &[String]) -> Value {
    json!({
        "name": name,
        "type": "coreclr",
        "request": "launch",
        "program": dll.display().to_string(),
        "args": args,
        "cwd": cwd.display().to_string(),
        "env": env,
        "stopAtEntry": false,
        "console": "internalConsole",
        "justMyCode": true,
    })
}

/// `launch` arguments for a web app opened in Chrome (or Edge) by js-debug.
pub fn js_debug_launch(name: &str, url: &str, web_root: &Path) -> Value {
    json!({
        "name": name,
        "type": "pwa-chrome",
        "request": "launch",
        "url": url,
        "webRoot": web_root.display().to_string(),
        "sourceMaps": true,
        "resolveSourceMapLocations": ["${workspaceFolder}/**", "!**/node_modules/**"],
        "userDataDir": true,
    })
}
