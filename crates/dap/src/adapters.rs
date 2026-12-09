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

/// `attach` arguments for a running .NET process (a test host waiting under `VSTEST_HOST_DEBUG`, or any
/// app) under netcoredbg.
pub fn netcoredbg_attach(name: &str, pid: u32) -> Value {
    json!({
        "name": name,
        "type": "coreclr",
        "request": "attach",
        "processId": pid,
        "justMyCode": true,
    })
}

/// js-debug for Node programs rather than browsers: the same server, another `adapterID`.
pub fn node_adapter(js_debug: AdapterSpec) -> AdapterSpec {
    AdapterSpec { adapter_id: "pwa-node".into(), ..js_debug }
}

/// Paths js-debug never steps into: Node's internals and installed packages.
const NODE_SKIP: [&str; 2] = ["<node_internals>/**", "**/node_modules/**"];

/// `launch` arguments for `node program args…` under js-debug: child processes (Vitest's workers) are
/// debugged too, and their output comes back as output events.
pub fn js_debug_node_launch(
    name: &str,
    program: &Path,
    args: &[String],
    cwd: &Path,
    env: &BTreeMap<String, String>,
) -> Value {
    json!({
        "name": name,
        "type": "pwa-node",
        "request": "launch",
        "program": program.display().to_string(),
        "args": args,
        "cwd": cwd.display().to_string(),
        "env": env,
        "console": "internalConsole",
        "outputCapture": "std",
        "autoAttachChildProcesses": true,
        "sourceMaps": true,
        "skipFiles": NODE_SKIP,
    })
}

/// `attach` arguments for a running Node process whose inspector listens on `port` (on this machine).
pub fn js_debug_node_attach(name: &str, port: u16) -> Value {
    json!({
        "name": name,
        "type": "pwa-node",
        "request": "attach",
        "address": "127.0.0.1",
        "port": port,
        "sourceMaps": true,
        "skipFiles": NODE_SKIP,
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
