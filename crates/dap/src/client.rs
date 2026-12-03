//! One connection to a debug adapter.

use std::collections::HashMap;
use std::io;
use std::process::Child;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender, bounded};
use hutaca_rpc::Transport;
use serde_json::{Value, json};

use crate::Waker;

#[derive(Clone, Debug, PartialEq)]
pub enum DapEvent {
    Initialized,
    Stopped {
        reason: String,
        thread_id: Option<i64>,
        description: Option<String>,
        all_threads: bool,
    },
    Continued {
        thread_id: Option<i64>,
    },
    Output {
        category: String,
        output: String,
    },
    Terminated,
    Exited {
        code: i64,
    },
    Thread {
        reason: String,
        thread_id: i64,
    },
    /// A request from the adapter (`runInTerminal`, `startDebugging`).
    ReverseRequest {
        seq: i64,
        command: String,
        arguments: Value,
    },
    Other {
        event: String,
        body: Value,
    },
    /// The connection ended.
    Closed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DapError {
    Timeout,
    Closed,
    Failed(String),
    Io(String),
}

impl std::fmt::Display for DapError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Timeout => write!(f, "the debugger didn't answer in time"),
            Self::Closed => write!(f, "the debugger stopped"),
            Self::Failed(m) => write!(f, "{m}"),
            Self::Io(m) => write!(f, "{m}"),
        }
    }
}

type Pending = Arc<Mutex<HashMap<i64, Sender<Result<Value, DapError>>>>>;

pub struct DapClient {
    transport: Transport,
    seq: AtomicI64,
    pending: Pending,
    alive: Arc<AtomicBool>,
    pub(crate) child: Mutex<Option<Child>>,
}

impl DapClient {
    pub fn from_streams<R, W>(reader: R, writer: W, events: Sender<DapEvent>, waker: Waker) -> Self
    where
        R: io::Read + Send + 'static,
        W: io::Write + Send + 'static,
    {
        let pending: Pending = Arc::new(Mutex::new(HashMap::new()));
        let alive = Arc::new(AtomicBool::new(true));
        let (p, ev, wk) = (pending.clone(), events.clone(), waker.clone());
        let (p2, a2) = (pending.clone(), alive.clone());
        let transport = Transport::start(
            reader,
            writer,
            move |msg| {
                if let Some(e) = route(msg, &p) {
                    let _ = ev.send(e);
                    wk();
                }
            },
            move |_| {
                a2.store(false, Ordering::SeqCst);
                for (_, tx) in p2.lock().unwrap().drain() {
                    let _ = tx.send(Err(DapError::Closed));
                }
                let _ = events.send(DapEvent::Closed);
                waker();
            },
        );
        Self { transport, seq: AtomicI64::new(1), pending, alive, child: Mutex::new(None) }
    }

    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    /// Sends a request; the answer (its `body`) arrives on the receiver.
    pub fn send_request(&self, command: &str, arguments: Value) -> Receiver<Result<Value, DapError>> {
        let (tx, rx) = bounded(1);
        if !self.is_alive() {
            let _ = tx.send(Err(DapError::Closed));
            return rx;
        }
        let seq = self.seq.fetch_add(1, Ordering::SeqCst);
        self.pending.lock().unwrap().insert(seq, tx.clone());
        let msg = json!({"seq": seq, "type": "request", "command": command, "arguments": arguments});
        if let Err(e) = self.transport.send(&msg) {
            self.pending.lock().unwrap().remove(&seq);
            let _ = tx.send(Err(DapError::Io(e.to_string())));
        }
        rx
    }

    pub fn request(&self, command: &str, arguments: Value, timeout: Duration) -> Result<Value, DapError> {
        self.send_request(command, arguments).recv_timeout(timeout).unwrap_or(Err(DapError::Timeout))
    }

    /// Answers a reverse request.
    pub fn respond(&self, request_seq: i64, command: &str, success: bool, body: Value) -> Result<(), DapError> {
        let seq = self.seq.fetch_add(1, Ordering::SeqCst);
        let mut msg = json!({"seq": seq, "type": "response", "request_seq": request_seq, "command": command, "success": success, "body": body});
        if !success {
            msg["message"] = json!("not supported by Hutaca IDE");
        }
        self.transport.send(&msg).map_err(|e| DapError::Io(e.to_string()))
    }

    pub(crate) fn kill(&self) {
        if let Some(mut c) = self.child.lock().unwrap().take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

impl Drop for DapClient {
    fn drop(&mut self) {
        self.kill();
    }
}

fn route(msg: Value, pending: &Pending) -> Option<DapEvent> {
    match msg.get("type").and_then(Value::as_str)? {
        "response" => {
            let seq = msg.get("request_seq")?.as_i64()?;
            let tx = pending.lock().unwrap().remove(&seq)?;
            let ok = msg.get("success").and_then(Value::as_bool).unwrap_or(false);
            let result = if ok {
                Ok(msg.get("body").cloned().unwrap_or(Value::Null))
            } else {
                let text = msg
                    .pointer("/body/error/format")
                    .and_then(Value::as_str)
                    .or_else(|| msg.get("message").and_then(Value::as_str))
                    .unwrap_or("request failed");
                Err(DapError::Failed(text.to_string()))
            };
            let _ = tx.send(result);
            None
        }
        "event" => {
            let name = msg.get("event")?.as_str()?;
            let body = msg.get("body").cloned().unwrap_or(Value::Null);
            let s = |k: &str| body.get(k).and_then(Value::as_str).map(str::to_owned);
            Some(match name {
                "initialized" => DapEvent::Initialized,
                "stopped" => DapEvent::Stopped {
                    reason: s("reason").unwrap_or_default(),
                    thread_id: body.get("threadId").and_then(Value::as_i64),
                    description: s("description").or_else(|| s("text")),
                    all_threads: body.get("allThreadsStopped").and_then(Value::as_bool).unwrap_or(false),
                },
                "continued" => DapEvent::Continued { thread_id: body.get("threadId").and_then(Value::as_i64) },
                "output" => DapEvent::Output {
                    category: s("category").unwrap_or_else(|| "console".into()),
                    output: s("output").unwrap_or_default(),
                },
                "terminated" => DapEvent::Terminated,
                "exited" => DapEvent::Exited { code: body.get("exitCode").and_then(Value::as_i64).unwrap_or(0) },
                "thread" => DapEvent::Thread {
                    reason: s("reason").unwrap_or_default(),
                    thread_id: body.get("threadId").and_then(Value::as_i64).unwrap_or(0),
                },
                _ => DapEvent::Other { event: name.to_string(), body },
            })
        }
        "request" => Some(DapEvent::ReverseRequest {
            seq: msg.get("seq")?.as_i64()?,
            command: msg.get("command")?.as_str()?.to_string(),
            arguments: msg.get("arguments").cloned().unwrap_or(Value::Null),
        }),
        _ => None,
    }
}
