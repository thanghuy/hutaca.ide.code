//! A small LSP client: enough for "who calls this?" (call hierarchy),
//! go to definition, and diagnostics in the Problems tab.
//!
//! One server per language family (C#: csharp-ls or OmniSharp; web:
//! typescript-language-server or vtsls), started on demand. Every method
//! blocks the calling thread with a timeout, so the UI calls them from a
//! worker thread.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use crossbeam_channel::{Sender, bounded};
use hutaca_core::callers::{CallSite, SymbolKind};
use hutaca_core::lang::Family;
use hutaca_core::problems::{Problem, Severity};
use hutaca_core::text::{char_column_from_utf16, utf16_column};
use hutaca_rpc::Transport;
use serde_json::{Value, json};

/// A language server program and its arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerSpec {
    pub name: String,
    pub program: PathBuf,
    pub args: Vec<String>,
}

/// `tsserver.js` for typescript-language-server: the workspace's own
/// TypeScript first, then the one installed next to the server (a global
/// npm install), so the server starts even before `npm install`.
pub fn find_tsserver(root: &Path, server: &Path) -> Option<PathBuf> {
    let in_modules = |dir: &Path| {
        let p = dir.join("node_modules").join("typescript").join("lib").join("tsserver.js");
        p.is_file().then_some(p)
    };
    if let Some(p) = root.ancestors().find_map(in_modules) {
        return Some(p);
    }
    // Workspace folders one level down (web-admin/, web-shop/…).
    if let Ok(entries) = std::fs::read_dir(root) {
        for e in entries.flatten() {
            if let Some(p) = in_modules(&e.path()) {
                return Some(p);
            }
        }
    }
    // <prefix>/node_modules/typescript-language-server/lib/cli.mjs → <prefix>/node_modules/typescript
    let real = std::fs::canonicalize(server).ok()?;
    real.ancestors()
        .find(|d| d.file_name().is_some_and(|n| n == "node_modules"))
        .map(|d| d.join("typescript").join("lib").join("tsserver.js"))
        .filter(|p| p.is_file())
}

/// Servers tried for each family, in order (the web family is special-cased
/// in [`find_server`]).
pub fn candidates(family: Family) -> &'static [(&'static str, &'static [&'static str])] {
    match family {
        Family::CSharp => &[("csharp-ls", &[]), ("OmniSharp", &["-lsp"]), ("omnisharp", &["-lsp"])],
        Family::Web => &[("typescript-language-server", &["--stdio"]), ("vtsls", &["--stdio"])],
        Family::Other => &[],
    }
}

/// The major version printed by `tsc --version` ("Version 7.0.2" → 7).
pub fn tsc_major(tsc: &Path) -> Option<u32> {
    let mut cmd = Command::new(tsc);
    cmd.arg("--version").stdin(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd.output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    text.trim().strip_prefix("Version ")?.split('.').next()?.parse().ok()
}

/// `tsc` programs to consider: the workspace's (and its sub-folders'), then PATH.
fn tsc_candidates(root: &Path) -> Vec<PathBuf> {
    let name = if cfg!(windows) { "tsc.cmd" } else { "tsc" };
    let mut dirs: Vec<PathBuf> = vec![root.to_path_buf()];
    if let Ok(entries) = std::fs::read_dir(root) {
        dirs.extend(entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()));
    }
    let mut out: Vec<PathBuf> =
        dirs.iter().map(|d| d.join("node_modules").join(".bin").join(name)).filter(|p| p.is_file()).collect();
    out.extend(hutaca_core::util::which("tsc"));
    out
}

/// The first usable server for `family` in the workspace at `root`.
///
/// Web: TypeScript 7+ has its own language server (`tsc --lsp --stdio`);
/// older TypeScript goes through typescript-language-server, which needs a
/// `tsserver.js` it can find.
pub fn find_server(family: Family, root: &Path) -> Option<ServerSpec> {
    if family == Family::Web {
        for tsc in tsc_candidates(root) {
            if tsc_major(&tsc).is_some_and(|v| v >= 7) {
                return Some(ServerSpec {
                    name: "tsc --lsp".into(),
                    program: tsc,
                    args: vec!["--lsp".into(), "--stdio".into()],
                });
            }
        }
    }
    candidates(family).iter().find_map(|(name, args)| {
        let program = hutaca_core::util::which(name)?;
        if *name == "typescript-language-server" && find_tsserver(root, &program).is_none() {
            return None;
        }
        Some(ServerSpec { name: (*name).to_string(), program, args: args.iter().map(|a| a.to_string()).collect() })
    })
}

#[derive(Clone, Debug, PartialEq)]
pub enum LspEvent {
    Diagnostics { path: PathBuf, problems: Vec<Problem> },
    Log(String),
    Exited,
}

#[derive(Debug, Clone, PartialEq)]
pub enum LspError {
    Timeout,
    Closed,
    Server(String),
    Io(String),
}

impl std::fmt::Display for LspError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Timeout => write!(f, "the language server didn't answer in time"),
            Self::Closed => write!(f, "the language server stopped"),
            Self::Server(m) => write!(f, "language server: {m}"),
            Self::Io(m) => write!(f, "{m}"),
        }
    }
}

type Pending = Arc<Mutex<HashMap<i64, Sender<Result<Value, LspError>>>>>;
pub type Waker = Arc<dyn Fn() + Send + Sync>;

pub struct LspClient {
    pub name: String,
    transport: Transport,
    next_id: AtomicI64,
    pending: Pending,
    child: Mutex<Option<Child>>,
    root: PathBuf,
    utf8_positions: AtomicBool,
    alive: Arc<AtomicBool>,
    versions: Mutex<HashMap<PathBuf, i32>>,
    pub capabilities: Mutex<Value>,
}

pub fn path_to_uri(path: &Path) -> String {
    url::Url::from_file_path(path).map(|u| u.to_string()).unwrap_or_else(|_| format!("file://{}", path.display()))
}

pub fn uri_to_path(uri: &str) -> Option<PathBuf> {
    url::Url::parse(uri).ok()?.to_file_path().ok()
}

impl LspClient {
    /// Starts `spec` in `root` and initializes it.
    pub fn start(spec: &ServerSpec, root: &Path, events: Sender<LspEvent>, waker: Waker) -> Result<Self, LspError> {
        let mut options = Value::Null;
        if spec.name == "typescript-language-server"
            && let Some(tsserver) = find_tsserver(root, &spec.program)
        {
            options = json!({"tsserver": {"path": tsserver.display().to_string()}});
        }
        let mut cmd = Command::new(&spec.program);
        cmd.args(&spec.args)
            .current_dir(root)
            .env("PATH", hutaca_core::util::search_path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let mut child = cmd.spawn().map_err(|e| LspError::Io(format!("{}: {e}", spec.name)))?;
        let stdin = child.stdin.take().ok_or(LspError::Closed)?;
        let stdout = child.stdout.take().ok_or(LspError::Closed)?;
        let client = Self::from_streams(&spec.name, stdout, stdin, root, events, waker);
        *client.child.lock().unwrap() = Some(child);
        client.initialize_with(options, Duration::from_secs(60))?;
        Ok(client)
    }

    /// A client over any pair of streams (tests use pipes).
    pub fn from_streams<R, W>(
        name: &str,
        reader: R,
        writer: W,
        root: &Path,
        events: Sender<LspEvent>,
        waker: Waker,
    ) -> Self
    where
        R: io::Read + Send + 'static,
        W: io::Write + Send + 'static,
    {
        let pending: Pending = Arc::new(Mutex::new(HashMap::new()));
        let alive = Arc::new(AtomicBool::new(true));
        let replier: Arc<OnceLock<Transport>> = Arc::new(OnceLock::new());
        let (p, r, ev, wk) = (pending.clone(), replier.clone(), events.clone(), waker.clone());
        let (p2, a2, ev2, wk2) = (pending.clone(), alive.clone(), events, waker);
        let transport = Transport::start(
            reader,
            writer,
            move |msg| handle_message(msg, &p, &r, &ev, &wk),
            move |_| {
                a2.store(false, Ordering::SeqCst);
                for (_, tx) in p2.lock().unwrap().drain() {
                    let _ = tx.send(Err(LspError::Closed));
                }
                let _ = ev2.send(LspEvent::Exited);
                wk2();
            },
        );
        let _ = replier.set(transport.clone());
        Self {
            name: name.to_string(),
            transport,
            next_id: AtomicI64::new(1),
            pending,
            child: Mutex::new(None),
            root: root.to_path_buf(),
            utf8_positions: AtomicBool::new(false),
            alive,
            versions: Mutex::new(HashMap::new()),
            capabilities: Mutex::new(Value::Null),
        }
    }

    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    pub fn request(&self, method: &str, params: Value, timeout: Duration) -> Result<Value, LspError> {
        if !self.is_alive() {
            return Err(LspError::Closed);
        }
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = bounded(1);
        self.pending.lock().unwrap().insert(id, tx);
        let msg = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        if let Err(e) = self.transport.send(&msg) {
            self.pending.lock().unwrap().remove(&id);
            return Err(LspError::Io(e.to_string()));
        }
        match rx.recv_timeout(timeout) {
            Ok(r) => r,
            Err(_) => {
                self.pending.lock().unwrap().remove(&id);
                let _ = self.notify("$/cancelRequest", json!({"id": id}));
                Err(LspError::Timeout)
            }
        }
    }

    pub fn notify(&self, method: &str, params: Value) -> Result<(), LspError> {
        self.transport
            .send(&json!({"jsonrpc": "2.0", "method": method, "params": params}))
            .map_err(|e| LspError::Io(e.to_string()))
    }

    pub fn initialize(&self, timeout: Duration) -> Result<Value, LspError> {
        self.initialize_with(Value::Null, timeout)
    }

    pub fn initialize_with(&self, initialization_options: Value, timeout: Duration) -> Result<Value, LspError> {
        let root_uri = path_to_uri(&self.root);
        let name = self.root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let params = json!({
            "processId": std::process::id(),
            "clientInfo": {"name": "Hutaca IDE", "version": env!("CARGO_PKG_VERSION")},
            "rootUri": root_uri,
            "rootPath": self.root.display().to_string(),
            "workspaceFolders": [{"uri": root_uri, "name": name}],
            "initializationOptions": initialization_options,
            "capabilities": {
                "general": {"positionEncodings": ["utf-8", "utf-16"]},
                "workspace": {"configuration": true, "workspaceFolders": true},
                "window": {"workDoneProgress": true},
                "textDocument": {
                    "synchronization": {"didSave": true, "dynamicRegistration": false},
                    "definition": {"linkSupport": true},
                    "references": {},
                    "callHierarchy": {"dynamicRegistration": false},
                    "publishDiagnostics": {"relatedInformation": false},
                    "hover": {"contentFormat": ["plaintext", "markdown"]},
                    "formatting": {"dynamicRegistration": false}
                }
            }
        });
        let result = self.request("initialize", params, timeout)?;
        let caps = result.get("capabilities").cloned().unwrap_or(Value::Null);
        self.utf8_positions
            .store(caps.get("positionEncoding").and_then(Value::as_str) == Some("utf-8"), Ordering::SeqCst);
        *self.capabilities.lock().unwrap() = caps;
        self.notify("initialized", json!({}))?;
        Ok(result)
    }

    pub fn supports_call_hierarchy(&self) -> bool {
        let caps = self.capabilities.lock().unwrap();
        caps.get("callHierarchyProvider").is_some_and(|v| !v.is_null() && v != &Value::Bool(false))
    }

    pub fn supports_formatting(&self) -> bool {
        let caps = self.capabilities.lock().unwrap();
        caps.get("documentFormattingProvider").is_some_and(|v| !v.is_null() && v != &Value::Bool(false))
    }

    /// `text` (the open document, in sync with the server) formatted by the
    /// server: `textDocument/formatting`, its edits applied.
    pub fn format(
        &self,
        path: &Path,
        text: &str,
        tab_size: usize,
        insert_spaces: bool,
        timeout: Duration,
    ) -> Result<String, LspError> {
        let options = json!({
            "tabSize": tab_size, "insertSpaces": insert_spaces,
            "trimTrailingWhitespace": true, "insertFinalNewline": true, "trimFinalNewlines": true
        });
        let result = self.request(
            "textDocument/formatting",
            json!({"textDocument": {"uri": path_to_uri(path)}, "options": options}),
            timeout,
        )?;
        let index = hutaca_core::LineIndex::new(text);
        let offset = |pos: &Value| -> Option<usize> {
            let line = pos.get("line")?.as_u64()? as usize;
            let character = pos.get("character")?.as_u64()? as usize;
            if line >= index.line_count() {
                return Some(text.len());
            }
            let range = index.line_range(text, line);
            let column = self.column_in(&text[range.clone()], character);
            Some(index.offset(text, line, column))
        };
        let mut edits: Vec<(usize, usize, &str)> = result
            .as_array()
            .map(|a| a.as_slice())
            .unwrap_or_default()
            .iter()
            .filter_map(|e| {
                let start = offset(e.pointer("/range/start")?)?;
                let end = offset(e.pointer("/range/end")?)?;
                Some((start, end.max(start), e.get("newText")?.as_str()?))
            })
            .collect();
        // From the end, so earlier offsets stay right.
        edits.sort_by_key(|e| std::cmp::Reverse((e.0, e.1)));
        let mut out = text.to_string();
        let mut limit = out.len();
        for (start, end, new_text) in edits {
            if end > limit {
                continue; // overlapping edits: not allowed by LSP, skip rather than corrupt
            }
            out.replace_range(start..end, new_text);
            limit = start;
        }
        Ok(out)
    }

    fn column_out(&self, line_text: &str, column: usize) -> usize {
        if self.utf8_positions.load(Ordering::SeqCst) {
            line_text.chars().take(column).map(char::len_utf8).sum()
        } else {
            utf16_column(line_text, column)
        }
    }

    fn column_in(&self, line_text: &str, column: usize) -> usize {
        if self.utf8_positions.load(Ordering::SeqCst) {
            let mut bytes = 0;
            for (i, c) in line_text.chars().enumerate() {
                if bytes >= column {
                    return i;
                }
                bytes += c.len_utf8();
            }
            line_text.chars().count()
        } else {
            char_column_from_utf16(line_text, column)
        }
    }

    pub fn did_open(&self, path: &Path, language_id: &str, text: &str) -> Result<(), LspError> {
        self.versions.lock().unwrap().insert(path.to_path_buf(), 1);
        self.notify(
            "textDocument/didOpen",
            json!({"textDocument": {"uri": path_to_uri(path), "languageId": language_id, "version": 1, "text": text}}),
        )
    }

    /// Sends the whole new text (full sync keeps this simple and is fast enough for source files).
    pub fn did_change(&self, path: &Path, text: &str) -> Result<(), LspError> {
        let version = {
            let mut v = self.versions.lock().unwrap();
            let e = v.entry(path.to_path_buf()).or_insert(1);
            *e += 1;
            *e
        };
        self.notify(
            "textDocument/didChange",
            json!({"textDocument": {"uri": path_to_uri(path), "version": version}, "contentChanges": [{"text": text}]}),
        )
    }

    pub fn did_save(&self, path: &Path) -> Result<(), LspError> {
        self.notify("textDocument/didSave", json!({"textDocument": {"uri": path_to_uri(path)}}))
    }

    pub fn did_close(&self, path: &Path) -> Result<(), LspError> {
        self.versions.lock().unwrap().remove(path);
        self.notify("textDocument/didClose", json!({"textDocument": {"uri": path_to_uri(path)}}))
    }

    pub fn is_open(&self, path: &Path) -> bool {
        self.versions.lock().unwrap().contains_key(path)
    }

    fn position(&self, line: usize, column: usize, line_text: &str) -> Value {
        json!({"line": line, "character": self.column_out(line_text, column)})
    }

    fn site(
        &self,
        uri: &str,
        pos: &Value,
        caller: String,
        kind: SymbolKind,
        read: &dyn Fn(&Path) -> Option<String>,
    ) -> Option<CallSite> {
        let path = uri_to_path(uri)?;
        let line = pos.get("line")?.as_u64()? as usize;
        let raw_col = pos.get("character")?.as_u64()? as usize;
        let line_text = read(&path).and_then(|t| t.lines().nth(line).map(str::to_owned)).unwrap_or_default();
        Some(CallSite {
            column: self.column_in(&line_text, raw_col),
            text: line_text.trim().to_string(),
            path,
            line,
            caller,
            kind,
        })
    }

    /// Ctrl+F12: every place that calls the function at (line, column).
    pub fn incoming_calls(
        &self,
        path: &Path,
        line: usize,
        column: usize,
        line_text: &str,
        read: &dyn Fn(&Path) -> Option<String>,
        timeout: Duration,
    ) -> Result<Vec<CallSite>, LspError> {
        let items = self.request(
            "textDocument/prepareCallHierarchy",
            json!({"textDocument": {"uri": path_to_uri(path)}, "position": self.position(line, column, line_text)}),
            timeout,
        )?;
        let mut out = Vec::new();
        for item in items.as_array().into_iter().flatten() {
            let calls = self.request("callHierarchy/incomingCalls", json!({"item": item}), timeout)?;
            for call in calls.as_array().into_iter().flatten() {
                let Some(from) = call.get("from") else { continue };
                let uri = from.get("uri").and_then(Value::as_str).unwrap_or_default();
                let mut caller = from.get("name").and_then(Value::as_str).unwrap_or_default().to_string();
                if let Some(detail) = from.get("detail").and_then(Value::as_str).filter(|d| !d.is_empty()) {
                    caller = format!("{caller} · {detail}");
                }
                let ranges = call.get("fromRanges").and_then(Value::as_array).cloned().unwrap_or_default();
                if ranges.is_empty()
                    && let Some(start) = from.pointer("/selectionRange/start")
                {
                    out.extend(self.site(uri, start, caller.clone(), SymbolKind::Call, read));
                }
                for range in ranges {
                    if let Some(start) = range.get("start") {
                        out.extend(self.site(uri, start, caller.clone(), SymbolKind::Call, read));
                    }
                }
            }
        }
        out.sort_by(|a, b| a.path.cmp(&b.path).then(a.line.cmp(&b.line)).then(a.column.cmp(&b.column)));
        out.dedup_by(|a, b| a.path == b.path && a.line == b.line && a.column == b.column);
        Ok(out)
    }

    /// F12: where the symbol at (line, column) is defined.
    pub fn definition(
        &self,
        path: &Path,
        line: usize,
        column: usize,
        line_text: &str,
        read: &dyn Fn(&Path) -> Option<String>,
        timeout: Duration,
    ) -> Result<Vec<CallSite>, LspError> {
        let result = self.request(
            "textDocument/definition",
            json!({"textDocument": {"uri": path_to_uri(path)}, "position": self.position(line, column, line_text)}),
            timeout,
        )?;
        let list = match result {
            Value::Array(a) => a,
            Value::Null => Vec::new(),
            other => vec![other],
        };
        Ok(list
            .iter()
            .filter_map(|loc| {
                // Location { uri, range } or LocationLink { targetUri, targetSelectionRange }
                let uri = loc.get("uri").or_else(|| loc.get("targetUri"))?.as_str()?;
                let start = loc
                    .pointer("/range/start")
                    .or_else(|| loc.pointer("/targetSelectionRange/start"))
                    .or_else(|| loc.pointer("/targetRange/start"))?;
                self.site(uri, start, String::new(), SymbolKind::Definition, read)
            })
            .collect())
    }

    /// Politely stops the server, then kills it.
    pub fn shutdown(&self) {
        if self.is_alive() {
            let _ = self.request("shutdown", Value::Null, Duration::from_millis(800));
            let _ = self.notify("exit", Value::Null);
        }
        if let Some(mut child) = self.child.lock().unwrap().take() {
            std::thread::sleep(Duration::from_millis(50));
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for LspClient {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.lock().unwrap().take() {
            let _ = child.kill();
        }
    }
}

fn handle_message(
    msg: Value,
    pending: &Pending,
    replier: &OnceLock<Transport>,
    events: &Sender<LspEvent>,
    waker: &Waker,
) {
    let method = msg.get("method").and_then(Value::as_str);
    let id = msg.get("id");
    match (method, id) {
        // A response to one of our requests.
        (None, Some(id)) => {
            let Some(id) = id.as_i64() else { return };
            if let Some(tx) = pending.lock().unwrap().remove(&id) {
                let result = match msg.get("error") {
                    Some(err) => Err(LspError::Server(
                        err.get("message").and_then(Value::as_str).unwrap_or("unknown error").to_string(),
                    )),
                    None => Ok(msg.get("result").cloned().unwrap_or(Value::Null)),
                };
                let _ = tx.send(result);
            }
        }
        // A request from the server: answer so it never waits on us.
        (Some(method), Some(id)) => {
            let result = match method {
                "workspace/configuration" => {
                    let n = msg.pointer("/params/items").and_then(Value::as_array).map_or(0, Vec::len);
                    Value::Array(vec![Value::Null; n])
                }
                "workspace/workspaceFolders" => Value::Null,
                _ => Value::Null,
            };
            if let Some(t) = replier.get() {
                let _ = t.send(&json!({"jsonrpc": "2.0", "id": id, "result": result}));
            }
        }
        (Some("textDocument/publishDiagnostics"), None) => {
            let Some(params) = msg.get("params") else { return };
            let Some(path) = params.get("uri").and_then(Value::as_str).and_then(uri_to_path) else { return };
            let problems = params
                .get("diagnostics")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(|d| diagnostic_to_problem(&path, d))
                .collect();
            let _ = events.send(LspEvent::Diagnostics { path, problems });
            waker();
        }
        (Some("window/logMessage" | "window/showMessage"), None) => {
            if let Some(m) = msg.pointer("/params/message").and_then(Value::as_str) {
                let _ = events.send(LspEvent::Log(m.to_string()));
                waker();
            }
        }
        _ => {}
    }
}

/// Columns stay as the server sent them (UTF-16 or UTF-8); for diagnostics
/// on ASCII code that is the char column, and close enough otherwise.
fn diagnostic_to_problem(path: &Path, d: &Value) -> Problem {
    let num = |p: &str| d.pointer(p).and_then(Value::as_u64).unwrap_or(0) as usize;
    Problem {
        severity: match d.get("severity").and_then(Value::as_u64) {
            Some(1) => Severity::Error,
            Some(2) => Severity::Warning,
            _ => Severity::Info,
        },
        path: path.to_path_buf(),
        line: num("/range/start/line"),
        column: num("/range/start/character"),
        code: match d.get("code") {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Number(n)) => n.to_string(),
            _ => String::new(),
        },
        message: d.get("message").and_then(Value::as_str).unwrap_or_default().to_string(),
        source: d.get("source").and_then(Value::as_str).unwrap_or("lsp").to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossbeam_channel::unbounded;
    use hutaca_rpc::{read_message, write_message};
    use std::io::BufReader;
    use std::thread;

    /// A scripted language server on the other end of two pipes.
    fn fake_server<F>(script: F) -> (LspClient, crossbeam_channel::Receiver<LspEvent>, thread::JoinHandle<()>)
    where
        F: FnOnce(&mut dyn FnMut() -> Value, &mut dyn FnMut(Value)) + Send + 'static,
    {
        let (client_read, mut server_write) = io::pipe().unwrap();
        let (server_read, client_write) = io::pipe().unwrap();
        let handle = thread::spawn(move || {
            let mut reader = BufReader::new(server_read);
            let mut recv = || read_message(&mut reader).unwrap().unwrap();
            let mut send = |v: Value| write_message(&mut server_write, &v).unwrap();
            script(&mut recv, &mut send);
        });
        let (tx, rx) = unbounded();
        let root = std::env::temp_dir();
        let client = LspClient::from_streams("fake", client_read, client_write, &root, tx, Arc::new(|| {}));
        (client, rx, handle)
    }

    #[test]
    fn initialize_call_hierarchy_and_diagnostics() {
        let dir = std::env::temp_dir().join(format!("hutaca-lsp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("Orders.cs");
        let caller_file = dir.join("Report.cs");
        std::fs::write(&caller_file, "class R {\n  void Run() { /*đ*/ api.GetOrders(1); }\n}\n").unwrap();
        let file_uri = path_to_uri(&file);
        let caller_uri = path_to_uri(&caller_file);

        let (cu, fu) = (caller_uri.clone(), file_uri.clone());
        let (client, events, server) = fake_server(move |recv, send| {
            let init = recv();
            assert_eq!(init["method"], "initialize");
            assert_eq!(init["params"]["capabilities"]["general"]["positionEncodings"][0], "utf-8");
            send(
                json!({"jsonrpc": "2.0", "id": init["id"], "result": {"capabilities": {"callHierarchyProvider": true}}}),
            );
            assert_eq!(recv()["method"], "initialized");
            // The server asks for settings; the client must answer.
            send(
                json!({"jsonrpc": "2.0", "id": 99, "method": "workspace/configuration", "params": {"items": [{}, {}]}}),
            );
            // The reply and the client's next request can arrive in either order.
            let (a, b) = (recv(), recv());
            let (reply, prep) = if a.get("method").is_none() { (a, b) } else { (b, a) };
            assert_eq!(reply["id"], 99);
            assert_eq!(reply["result"], json!([null, null]));

            assert_eq!(prep["method"], "textDocument/prepareCallHierarchy");
            assert_eq!(prep["params"]["position"], json!({"line": 3, "character": 22}));
            let item = json!({"name": "GetOrders", "uri": fu, "kind": 6,
                "range": {"start": {"line": 3, "character": 0}, "end": {"line": 9, "character": 1}},
                "selectionRange": {"start": {"line": 3, "character": 22}, "end": {"line": 3, "character": 31}}});
            send(json!({"jsonrpc": "2.0", "id": prep["id"], "result": [item]}));
            let inc = recv();
            assert_eq!(inc["method"], "callHierarchy/incomingCalls");
            // GetOrders starts at char 25; "đ" is one UTF-16 unit, so that is UTF-16 25 too.
            send(json!({"jsonrpc": "2.0", "id": inc["id"], "result": [{
                "from": {"name": "Run", "detail": "R", "uri": cu, "kind": 6,
                    "range": {"start": {"line": 1, "character": 2}, "end": {"line": 1, "character": 40}},
                    "selectionRange": {"start": {"line": 1, "character": 7}, "end": {"line": 1, "character": 10}}},
                "fromRanges": [{"start": {"line": 1, "character": 25}, "end": {"line": 1, "character": 34}}]
            }]}));
            send(
                json!({"jsonrpc": "2.0", "method": "textDocument/publishDiagnostics", "params": {"uri": fu, "diagnostics": [
                    {"range": {"start": {"line": 24, "character": 28}, "end": {"line": 24, "character": 34}}, "severity": 2, "code": "CS8602", "source": "csharp", "message": "Dereference of a possibly null reference."}
                ]}}),
            );
            let shutdown = recv();
            assert_eq!(shutdown["method"], "shutdown");
            send(json!({"jsonrpc": "2.0", "id": shutdown["id"], "result": null}));
            assert_eq!(recv()["method"], "exit");
        });

        client.initialize(Duration::from_secs(5)).unwrap();
        assert!(client.supports_call_hierarchy());
        let line_text = "    public async Task<IActionResult> GetOrders(int id)";
        let read = |p: &Path| std::fs::read_to_string(p).ok();
        let calls = client.incoming_calls(&file, 3, 22, line_text, &read, Duration::from_secs(5)).unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].caller, "Run · R");
        assert_eq!(calls[0].path, caller_file);
        assert_eq!((calls[0].line, calls[0].column), (1, 25));
        assert_eq!(calls[0].text, "void Run() { /*đ*/ api.GetOrders(1); }");

        let ev = events.recv_timeout(Duration::from_secs(5)).unwrap();
        match ev {
            LspEvent::Diagnostics { path, problems } => {
                assert_eq!(path, file);
                assert_eq!(problems[0].severity, Severity::Warning);
                assert_eq!(problems[0].code, "CS8602");
                assert_eq!(problems[0].line, 24);
            }
            other => panic!("{other:?}"),
        }
        client.shutdown();
        server.join().unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn formatting_applies_the_edits() {
        let (client, _events, server) = fake_server(|recv, send| {
            let init = recv();
            assert_eq!(init["params"]["capabilities"]["textDocument"]["formatting"]["dynamicRegistration"], false);
            send(
                json!({"jsonrpc": "2.0", "id": init["id"], "result": {"capabilities": {"documentFormattingProvider": true}}}),
            );
            assert_eq!(recv()["method"], "initialized");
            let f = recv();
            assert_eq!(f["method"], "textDocument/formatting");
            assert_eq!(
                f["params"]["options"],
                json!({"tabSize": 2, "insertSpaces": true,
                "trimTrailingWhitespace": true, "insertFinalNewline": true, "trimFinalNewlines": true})
            );
            // "đặt" is 3 UTF-16 units: `{` on line 0 is at UTF-16 10.
            let edit = |l0: u32, c0: u32, l1: u32, c1: u32, t: &str| json!({"range": {"start": {"line": l0, "character": c0}, "end": {"line": l1, "character": c1}}, "newText": t});
            send(json!({"jsonrpc": "2.0", "id": f["id"], "result": [
                edit(1, 0, 1, 0, "  "),
                edit(0, 10, 0, 10, " "),
                edit(2, 1, 9, 0, "\n"),
            ]}));
            let shutdown = recv();
            send(json!({"jsonrpc": "2.0", "id": shutdown["id"], "result": null}));
            assert_eq!(recv()["method"], "exit");
        });
        client.initialize(Duration::from_secs(5)).unwrap();
        assert!(client.supports_formatting());
        let text = "if (đặt) {\nx();\n}";
        let out = client.format(Path::new("/a.ts"), text, 2, true, Duration::from_secs(5)).unwrap();
        assert_eq!(out, "if (đặt) { \n  x();\n}\n");
        client.shutdown();
        server.join().unwrap();
    }

    #[test]
    fn errors_timeouts_and_close() {
        let (client, events, server) = fake_server(|recv, send| {
            let r = recv();
            send(json!({"jsonrpc": "2.0", "id": r["id"], "error": {"code": -32601, "message": "no such method"}}));
            let _slow = recv(); // never answered
            let cancel = recv();
            assert_eq!(cancel["method"], "$/cancelRequest");
            // Dropping the pipes closes the connection.
        });
        let err = client.request("foo", json!({}), Duration::from_secs(5)).unwrap_err();
        assert_eq!(err, LspError::Server("no such method".into()));
        assert_eq!(client.request("slow", json!({}), Duration::from_millis(200)).unwrap_err(), LspError::Timeout);
        server.join().unwrap();
        assert_eq!(events.recv_timeout(Duration::from_secs(5)).unwrap(), LspEvent::Exited);
        assert!(!client.is_alive());
        assert_eq!(client.request("x", json!({}), Duration::from_secs(1)).unwrap_err(), LspError::Closed);
    }

    #[test]
    fn definition_accepts_locations_and_links() {
        let dir = std::env::temp_dir();
        let target = dir.join(format!("hutaca-def-{}.ts", std::process::id()));
        std::fs::write(&target, "export class A {\n  load() {}\n}\n").unwrap();
        let tu = path_to_uri(&target);
        let (client, _events, server) = fake_server(move |recv, send| {
            let r = recv();
            send(
                json!({"jsonrpc": "2.0", "id": r["id"], "result": {"uri": tu, "range": {"start": {"line": 1, "character": 2}, "end": {"line": 1, "character": 6}}}}),
            );
            let r = recv();
            send(
                json!({"jsonrpc": "2.0", "id": r["id"], "result": [{"targetUri": tu, "targetRange": {"start": {"line": 1, "character": 0}}, "targetSelectionRange": {"start": {"line": 1, "character": 2}}}]}),
            );
        });
        let read = |p: &Path| std::fs::read_to_string(p).ok();
        for _ in 0..2 {
            let defs = client.definition(&target, 5, 3, "this.load()", &read, Duration::from_secs(5)).unwrap();
            assert_eq!(defs.len(), 1);
            assert_eq!((defs[0].line, defs[0].column, defs[0].text.as_str()), (1, 2, "load() {}"));
        }
        server.join().unwrap();
        let _ = std::fs::remove_file(target);
    }

    #[test]
    fn uris_round_trip() {
        let p = std::env::temp_dir().join("a b").join("Đơn hàng.cs");
        let uri = path_to_uri(&p);
        assert!(uri.starts_with("file://"));
        assert!(!uri.contains(' '));
        assert_eq!(uri_to_path(&uri), Some(p));
    }
}
