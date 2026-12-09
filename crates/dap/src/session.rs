//! A debugging session: start the adapter, do the DAP handshake in the
//! right order, keep breakpoints in sync, follow child sessions.
//!
//! The handshake, per the spec: `initialize` → `launch` (its answer may only
//! come later) → the adapter sends `initialized` → we send every
//! `setBreakpoints` → `configurationDone` → the program runs.

use std::collections::BTreeMap;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, never, select, unbounded};
use serde_json::{Value, json};

use crate::Waker;
use crate::adapters::{AdapterSpec, Transport};
use crate::client::{DapClient, DapError, DapEvent};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone, Debug)]
pub struct LaunchPlan {
    pub adapter: AdapterSpec,
    pub cwd: PathBuf,
    /// "launch" or "attach".
    pub request: String,
    pub arguments: Value,
    /// 0-based lines per file.
    pub breakpoints: BTreeMap<PathBuf, Vec<usize>>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SessionEvent {
    /// An event from one of the session's connections (0 is the first;
    /// js-debug opens more for each page or worker).
    Event {
        client: usize,
        event: DapEvent,
    },
    /// The program was launched.
    Launched,
    Failed(String),
    /// The first connection closed: the session is over.
    Ended,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StackFrame {
    pub id: i64,
    pub name: String,
    pub path: Option<PathBuf>,
    /// 0-based.
    pub line: usize,
    pub column: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Variable {
    pub name: String,
    pub value: String,
    pub type_name: String,
    /// Non-zero when it has children.
    pub reference: i64,
}

struct Inner {
    clients: Mutex<Vec<Arc<DapClient>>>,
    breakpoints: Mutex<BTreeMap<PathBuf, Vec<usize>>>,
    events: Sender<SessionEvent>,
    waker: Waker,
    tcp: Option<SocketAddr>,
    adapter_id: String,
    ended: AtomicBool,
}

#[derive(Clone)]
pub struct DebugSession {
    inner: Arc<Inner>,
}

fn free_port() -> std::io::Result<u16> {
    Ok(TcpListener::bind("127.0.0.1:0")?.local_addr()?.port())
}

fn connect_with_retry(addr: SocketAddr, within: Duration) -> std::io::Result<TcpStream> {
    let start = Instant::now();
    loop {
        match TcpStream::connect_timeout(&addr, Duration::from_millis(500)) {
            Ok(s) => {
                let _ = s.set_nodelay(true);
                return Ok(s);
            }
            Err(e) if start.elapsed() > within => return Err(e),
            Err(_) => thread::sleep(Duration::from_millis(100)),
        }
    }
}

fn client_over_tcp(
    addr: SocketAddr,
    within: Duration,
    waker: &Waker,
) -> Result<(DapClient, Receiver<DapEvent>), String> {
    let stream = connect_with_retry(addr, within).map_err(|e| format!("can't reach the debugger at {addr}: {e}"))?;
    let reader = stream.try_clone().map_err(|e| e.to_string())?;
    let (tx, rx) = unbounded();
    Ok((DapClient::from_streams(reader, stream, tx, waker.clone()), rx))
}

impl DebugSession {
    /// Starts the adapter and the handshake. Returns once connected; the
    /// launch continues in the background and reports through `events`.
    pub fn start(plan: LaunchPlan, events: Sender<SessionEvent>, waker: Waker) -> Result<Self, String> {
        let spec = &plan.adapter;
        let (client, rx, tcp) = match spec.transport {
            Transport::Stdio => {
                let mut cmd = Command::new(&spec.program);
                cmd.args(&spec.args)
                    .current_dir(&plan.cwd)
                    .env("PATH", hutaca_core::util::search_path())
                    .stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null());
                hide_window(&mut cmd);
                let mut child = cmd.spawn().map_err(|e| format!("{}: {e}", spec.name))?;
                let (stdin, stdout) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
                let (tx, rx) = unbounded();
                let client = DapClient::from_streams(stdout, stdin, tx, waker.clone());
                *client.child.lock().unwrap() = Some(child);
                (client, rx, None)
            }
            Transport::Tcp => {
                let port = free_port().map_err(|e| e.to_string())?;
                let args: Vec<String> = spec.args.iter().map(|a| a.replace("{port}", &port.to_string())).collect();
                let mut cmd = Command::new(&spec.program);
                cmd.args(&args)
                    .current_dir(&plan.cwd)
                    .env("PATH", hutaca_core::util::search_path())
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null());
                hide_window(&mut cmd);
                let mut child = cmd.spawn().map_err(|e| format!("{}: {e}", spec.name))?;
                let addr: SocketAddr = ([127, 0, 0, 1], port).into();
                let (client, rx) = match client_over_tcp(addr, Duration::from_secs(15), &waker) {
                    Ok(c) => c,
                    Err(e) => {
                        let _ = child.kill();
                        return Err(e);
                    }
                };
                *client.child.lock().unwrap() = Some(child);
                (client, rx, Some(addr))
            }
        };
        Ok(Self::with_client(
            client,
            rx,
            tcp,
            &spec.adapter_id,
            plan.request,
            plan.arguments,
            plan.breakpoints,
            events,
            waker,
        ))
    }

    /// A session over an already connected client (tests use pipes).
    #[allow(clippy::too_many_arguments)]
    pub fn with_client(
        client: DapClient,
        rx: Receiver<DapEvent>,
        tcp: Option<SocketAddr>,
        adapter_id: &str,
        request: String,
        arguments: Value,
        breakpoints: BTreeMap<PathBuf, Vec<usize>>,
        events: Sender<SessionEvent>,
        waker: Waker,
    ) -> Self {
        let inner = Arc::new(Inner {
            clients: Mutex::new(Vec::new()),
            breakpoints: Mutex::new(breakpoints),
            events,
            waker,
            tcp,
            adapter_id: adapter_id.to_string(),
            ended: AtomicBool::new(false),
        });
        attach(&inner, Arc::new(client), rx, request, arguments);
        Self { inner }
    }

    fn client(&self, index: usize) -> Result<Arc<DapClient>, DapError> {
        self.inner.clients.lock().unwrap().get(index).cloned().ok_or(DapError::Closed)
    }

    pub fn is_running(&self) -> bool {
        !self.inner.ended.load(Ordering::SeqCst)
    }

    /// Replaces the breakpoints of `path` (0-based lines) in every connection.
    pub fn set_breakpoints(&self, path: &Path, lines: Vec<usize>) {
        self.inner.breakpoints.lock().unwrap().insert(path.to_path_buf(), lines.clone());
        for client in self.inner.clients.lock().unwrap().iter() {
            let _ = client.send_request("setBreakpoints", breakpoints_args(path, &lines));
        }
    }

    fn thread_request(&self, client: usize, command: &str, thread_id: i64) -> Result<(), DapError> {
        self.client(client)?.request(command, json!({"threadId": thread_id}), REQUEST_TIMEOUT).map(|_| ())
    }

    pub fn continue_(&self, client: usize, thread_id: i64) -> Result<(), DapError> {
        self.thread_request(client, "continue", thread_id)
    }
    pub fn next(&self, client: usize, thread_id: i64) -> Result<(), DapError> {
        self.thread_request(client, "next", thread_id)
    }
    pub fn step_in(&self, client: usize, thread_id: i64) -> Result<(), DapError> {
        self.thread_request(client, "stepIn", thread_id)
    }
    pub fn step_out(&self, client: usize, thread_id: i64) -> Result<(), DapError> {
        self.thread_request(client, "stepOut", thread_id)
    }
    pub fn pause(&self, client: usize, thread_id: i64) -> Result<(), DapError> {
        self.thread_request(client, "pause", thread_id)
    }

    pub fn threads(&self, client: usize) -> Result<Vec<(i64, String)>, DapError> {
        let body = self.client(client)?.request("threads", Value::Null, REQUEST_TIMEOUT)?;
        Ok(body
            .get("threads")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|t| {
                Some((t.get("id")?.as_i64()?, t.get("name").and_then(Value::as_str).unwrap_or("").to_string()))
            })
            .collect())
    }

    pub fn stack_trace(&self, client: usize, thread_id: i64) -> Result<Vec<StackFrame>, DapError> {
        let body = self.client(client)?.request(
            "stackTrace",
            json!({"threadId": thread_id, "startFrame": 0, "levels": 64}),
            REQUEST_TIMEOUT,
        )?;
        Ok(body
            .get("stackFrames")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|f| {
                Some(StackFrame {
                    id: f.get("id")?.as_i64()?,
                    name: f.get("name").and_then(Value::as_str).unwrap_or("").to_string(),
                    path: f.pointer("/source/path").and_then(Value::as_str).map(PathBuf::from),
                    line: (f.get("line").and_then(Value::as_u64).unwrap_or(1) as usize).saturating_sub(1),
                    column: (f.get("column").and_then(Value::as_u64).unwrap_or(1) as usize).saturating_sub(1),
                })
            })
            .collect())
    }

    /// The scopes of a frame (Locals, Arguments…) as expandable variables.
    pub fn scopes(&self, client: usize, frame_id: i64) -> Result<Vec<Variable>, DapError> {
        let body = self.client(client)?.request("scopes", json!({"frameId": frame_id}), REQUEST_TIMEOUT)?;
        Ok(body
            .get("scopes")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|s| Variable {
                name: s.get("name").and_then(Value::as_str).unwrap_or("").to_string(),
                value: String::new(),
                type_name: String::new(),
                reference: s.get("variablesReference").and_then(Value::as_i64).unwrap_or(0),
            })
            .collect())
    }

    pub fn variables(&self, client: usize, reference: i64) -> Result<Vec<Variable>, DapError> {
        let body =
            self.client(client)?.request("variables", json!({"variablesReference": reference}), REQUEST_TIMEOUT)?;
        Ok(body
            .get("variables")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|v| Variable {
                name: v.get("name").and_then(Value::as_str).unwrap_or("").to_string(),
                value: v.get("value").and_then(Value::as_str).unwrap_or("").to_string(),
                type_name: v.get("type").and_then(Value::as_str).unwrap_or("").to_string(),
                reference: v.get("variablesReference").and_then(Value::as_i64).unwrap_or(0),
            })
            .collect())
    }

    pub fn evaluate(&self, client: usize, expression: &str, frame_id: Option<i64>) -> Result<String, DapError> {
        let body = self.client(client)?.request(
            "evaluate",
            json!({"expression": expression, "frameId": frame_id, "context": "repl"}),
            REQUEST_TIMEOUT,
        )?;
        Ok(body.get("result").and_then(Value::as_str).unwrap_or("").to_string())
    }

    /// Ends the session and the program being debugged.
    pub fn stop(&self) {
        self.disconnect(true);
    }

    /// Ends the session and leaves the program running: for a process the debugger attached to.
    pub fn detach(&self) {
        self.disconnect(false);
    }

    fn disconnect(&self, terminate: bool) {
        let clients: Vec<_> = self.inner.clients.lock().unwrap().clone();
        let answers: Vec<_> = clients
            .iter()
            .rev()
            .map(|c| c.send_request("disconnect", json!({"terminateDebuggee": terminate, "restart": false})))
            .collect();
        for a in answers {
            let _ = a.recv_timeout(Duration::from_secs(2));
        }
        for c in clients {
            c.kill();
        }
    }
}

fn hide_window(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let _ = cmd;
}

fn breakpoints_args(path: &Path, lines: &[usize]) -> Value {
    json!({
        "source": {"path": path.display().to_string(), "name": path.file_name().map(|n| n.to_string_lossy().into_owned())},
        "breakpoints": lines.iter().map(|l| json!({"line": l + 1})).collect::<Vec<_>>(),
        "lines": lines.iter().map(|l| l + 1).collect::<Vec<_>>(),
        "sourceModified": false,
    })
}

/// Adds a connection to the session and runs its handshake and events on a thread.
fn attach(inner: &Arc<Inner>, client: Arc<DapClient>, rx: Receiver<DapEvent>, request: String, arguments: Value) {
    let index = {
        let mut clients = inner.clients.lock().unwrap();
        clients.push(client.clone());
        clients.len() - 1
    };
    let inner = inner.clone();
    thread::spawn(move || run(inner, index, client, rx, request, arguments));
}

fn run(
    inner: Arc<Inner>,
    index: usize,
    client: Arc<DapClient>,
    rx: Receiver<DapEvent>,
    request: String,
    arguments: Value,
) {
    let send = |e: SessionEvent| {
        let _ = inner.events.send(e);
        (inner.waker)();
    };
    let init = json!({
        "clientID": "hutaca",
        "clientName": "Hutaca IDE",
        "adapterID": inner.adapter_id,
        "pathFormat": "path",
        "linesStartAt1": true,
        "columnsStartAt1": true,
        "supportsVariableType": true,
        "supportsRunInTerminalRequest": false,
        "supportsStartDebuggingRequest": true,
        "locale": "en",
    });
    let caps = match client.request("initialize", init, Duration::from_secs(30)) {
        Ok(c) => c,
        Err(e) => {
            send(SessionEvent::Failed(format!("initialize: {e}")));
            if index == 0 {
                inner.ended.store(true, Ordering::SeqCst);
                send(SessionEvent::Ended);
            }
            return;
        }
    };
    let mut launch = client.send_request(&request, arguments);
    loop {
        select! {
            recv(rx) -> event => match event {
                Ok(DapEvent::Initialized) => {
                    let all: Vec<_> = inner.breakpoints.lock().unwrap().iter().map(|(p, l)| (p.clone(), l.clone())).collect();
                    let answers: Vec<_> = all.iter().map(|(p, l)| client.send_request("setBreakpoints", breakpoints_args(p, l))).collect();
                    for a in answers {
                        let _ = a.recv_timeout(REQUEST_TIMEOUT);
                    }
                    if caps.get("supportsConfigurationDoneRequest").and_then(Value::as_bool).unwrap_or(false)
                        && let Err(e) = client.request("configurationDone", Value::Null, REQUEST_TIMEOUT)
                    {
                        send(SessionEvent::Failed(format!("configurationDone: {e}")));
                    }
                    send(SessionEvent::Event { client: index, event: DapEvent::Initialized });
                }
                Ok(DapEvent::ReverseRequest { seq, command, arguments }) => {
                    if command == "startDebugging" && let Some(addr) = inner.tcp {
                        let _ = client.respond(seq, &command, true, Value::Null);
                        let child_request = arguments.get("request").and_then(Value::as_str).unwrap_or("launch").to_string();
                        let config = arguments.get("configuration").cloned().unwrap_or(Value::Null);
                        match client_over_tcp(addr, Duration::from_secs(5), &inner.waker) {
                            Ok((c, crx)) => attach(&inner, Arc::new(c), crx, child_request, config),
                            Err(e) => send(SessionEvent::Failed(e)),
                        }
                    } else {
                        let _ = client.respond(seq, &command, false, Value::Null);
                    }
                }
                Ok(DapEvent::Closed) | Err(_) => {
                    send(SessionEvent::Event { client: index, event: DapEvent::Closed });
                    break;
                }
                Ok(event) => send(SessionEvent::Event { client: index, event }),
            },
            recv(launch) -> answer => {
                match answer {
                    Ok(Ok(_)) if index == 0 => send(SessionEvent::Launched),
                    Ok(Err(e)) => send(SessionEvent::Failed(format!("{request}: {e}"))),
                    _ => {}
                }
                launch = never();
            }
        }
    }
    if index == 0 {
        inner.ended.store(true, Ordering::SeqCst);
        send(SessionEvent::Ended);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hutaca_rpc::{read_message, write_message};
    use std::io::{self, BufReader};

    struct Fake {
        reader: BufReader<io::PipeReader>,
        writer: io::PipeWriter,
        seq: i64,
    }

    impl Fake {
        fn recv(&mut self) -> Value {
            read_message(&mut self.reader).unwrap().unwrap()
        }
        fn send(&mut self, mut v: Value) {
            self.seq += 1;
            v["seq"] = json!(self.seq);
            write_message(&mut self.writer, &v).unwrap();
        }
        fn reply(&mut self, req: &Value, body: Value) {
            self.send(json!({"type": "response", "request_seq": req["seq"], "command": req["command"], "success": true, "body": body}));
        }
        fn event(&mut self, name: &str, body: Value) {
            self.send(json!({"type": "event", "event": name, "body": body}));
        }
    }

    fn session(bps: BTreeMap<PathBuf, Vec<usize>>) -> (DebugSession, Receiver<SessionEvent>, Fake) {
        let (client_read, server_write) = io::pipe().unwrap();
        let (server_read, client_write) = io::pipe().unwrap();
        let (tx, rx) = unbounded();
        let client = DapClient::from_streams(client_read, client_write, tx, Arc::new(|| {}));
        let (etx, erx) = unbounded();
        let s = DebugSession::with_client(
            client,
            rx,
            None,
            "coreclr",
            "launch".into(),
            json!({"program": "/app/OneApi.dll"}),
            bps,
            etx,
            Arc::new(|| {}),
        );
        (s, erx, Fake { reader: BufReader::new(server_read), writer: server_write, seq: 0 })
    }

    fn next_event(rx: &Receiver<SessionEvent>) -> SessionEvent {
        rx.recv_timeout(Duration::from_secs(5)).expect("event")
    }

    #[test]
    fn handshake_order_breakpoints_and_stop() {
        let file = PathBuf::from("/w/OrdersController.cs");
        let mut bps = BTreeMap::new();
        bps.insert(file.clone(), vec![17, 24]);
        let (session, events, mut fake) = session(bps);

        let init = fake.recv();
        assert_eq!(init["command"], "initialize");
        assert_eq!(init["arguments"]["linesStartAt1"], true);
        fake.reply(&init, json!({"supportsConfigurationDoneRequest": true}));
        let launch = fake.recv();
        assert_eq!(launch["command"], "launch");
        assert_eq!(launch["arguments"]["program"], "/app/OneApi.dll");
        // The launch answer waits until configuration is done, like netcoredbg.
        fake.event("initialized", json!({}));
        let set = fake.recv();
        assert_eq!(set["command"], "setBreakpoints");
        assert_eq!(set["arguments"]["source"]["path"], "/w/OrdersController.cs");
        assert_eq!(set["arguments"]["lines"], json!([18, 25]));
        fake.reply(&set, json!({"breakpoints": [{"verified": true, "line": 18}, {"verified": true, "line": 25}]}));
        let done = fake.recv();
        assert_eq!(done["command"], "configurationDone");
        fake.reply(&done, json!({}));
        fake.reply(&launch, json!({}));

        let mut seen = Vec::new();
        while seen.len() < 2 {
            seen.push(next_event(&events));
        }
        assert!(seen.contains(&SessionEvent::Launched), "{seen:?}");
        assert!(seen.contains(&SessionEvent::Event { client: 0, event: DapEvent::Initialized }), "{seen:?}");

        // Hit a breakpoint and read the stack.
        fake.event("output", json!({"category": "stdout", "output": "Now listening on: http://localhost:5000\n"}));
        fake.event("stopped", json!({"reason": "breakpoint", "threadId": 1, "allThreadsStopped": true}));
        assert_eq!(
            next_event(&events),
            SessionEvent::Event {
                client: 0,
                event: DapEvent::Output {
                    category: "stdout".into(),
                    output: "Now listening on: http://localhost:5000\n".into()
                }
            }
        );
        match next_event(&events) {
            SessionEvent::Event { event: DapEvent::Stopped { reason, thread_id, .. }, .. } => {
                assert_eq!(reason, "breakpoint");
                assert_eq!(thread_id, Some(1));
            }
            e => panic!("{e:?}"),
        }
        let s2 = session.clone();
        let stack = thread::spawn(move || s2.stack_trace(0, 1));
        let req = fake.recv();
        assert_eq!(req["command"], "stackTrace");
        fake.reply(&req, json!({"stackFrames": [{"id": 1000, "name": "OrdersController.GetOrders()", "line": 18, "column": 13, "source": {"path": "/w/OrdersController.cs"}}]}));
        let frames = stack.join().unwrap().unwrap();
        assert_eq!(frames[0].line, 17);
        assert_eq!(frames[0].path.as_deref(), Some(Path::new("/w/OrdersController.cs")));

        let s3 = session.clone();
        let vars = thread::spawn(move || s3.variables(0, 7));
        let req = fake.recv();
        assert_eq!(req["arguments"]["variablesReference"], 7);
        fake.reply(
            &req,
            json!({"variables": [{"name": "total", "value": "1250.5", "type": "decimal", "variablesReference": 0}]}),
        );
        assert_eq!(vars.join().unwrap().unwrap()[0].value, "1250.5");

        // Changing breakpoints while running goes straight to the adapter.
        session.set_breakpoints(&file, vec![3]);
        let set = fake.recv();
        assert_eq!(set["arguments"]["lines"], json!([4]));

        let s4 = session.clone();
        let stopper = thread::spawn(move || s4.stop());
        let req = fake.recv();
        assert_eq!(req["command"], "disconnect");
        assert_eq!(req["arguments"]["terminateDebuggee"], true);
        fake.reply(&req, json!({}));
        stopper.join().unwrap();
        drop(fake);
        loop {
            if next_event(&events) == SessionEvent::Ended {
                break;
            }
        }
        assert!(!session.is_running());
    }

    #[test]
    fn launch_failure_is_reported() {
        let (_session, events, mut fake) = session(BTreeMap::new());
        let init = fake.recv();
        fake.reply(&init, json!({}));
        let launch = fake.recv();
        fake.send(json!({"type": "response", "request_seq": launch["seq"], "command": "launch", "success": false, "message": "program '/app/OneApi.dll' does not exist"}));
        match next_event(&events) {
            SessionEvent::Failed(m) => assert!(m.contains("does not exist"), "{m}"),
            e => panic!("{e:?}"),
        }
    }

    #[test]
    fn unsupported_reverse_requests_are_refused() {
        let (_session, _events, mut fake) = session(BTreeMap::new());
        let init = fake.recv();
        fake.reply(&init, json!({}));
        let _launch = fake.recv();
        fake.send(json!({"type": "request", "command": "runInTerminal", "arguments": {}}));
        let answer = fake.recv();
        assert_eq!(answer["type"], "response");
        assert_eq!(answer["success"], false);
        assert_eq!(answer["command"], "runInTerminal");
    }
}
