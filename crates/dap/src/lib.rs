//! Debug Adapter Protocol: a client ([`DapClient`]) and a session
//! ([`DebugSession`]) that does the launch handshake, keeps breakpoints in
//! sync and follows js-debug's child sessions.
//!
//! Adapters: netcoredbg for .NET (stdio), vscode-js-debug for Angular/React
//! in Chrome or Edge and for Node (tests, attaching to a process) (TCP).

mod adapters;
mod client;
mod session;

pub use adapters::{
    AdapterSpec, Transport as AdapterTransport, find_js_debug, find_netcoredbg, js_debug_launch, js_debug_node_attach,
    js_debug_node_launch, netcoredbg_attach, netcoredbg_launch, node_adapter,
};
pub use client::{DapClient, DapError, DapEvent};
pub use session::{DebugSession, LaunchPlan, SessionEvent, StackFrame, Variable};

pub type Waker = std::sync::Arc<dyn Fn() + Send + Sync>;
