//! Everything in Hutaca IDE that doesn't need a window: the workspace's
//! files, the run configurations found in it, syntax tokens, the callers
//! search behind Ctrl+F12 when no language server is available, workspace
//! search, git status and the problems parsed from build output.

pub mod callers;
pub mod config;
pub mod edit;
pub mod follow;
pub mod format;
pub mod git;
pub mod highlight;
pub mod lang;
pub mod ports;
pub mod problems;
pub mod processes;
pub mod search;
pub mod testing;
pub mod testrun;
pub mod text;
pub mod util;
pub mod workspace;

pub use callers::{CallSite, SymbolKind};
pub use config::{ConfigKind, DebugAdapterKind, DebugConfig, RunConfig};
pub use highlight::{Token, TokenKind};
pub use lang::Language;
pub use problems::{Problem, Severity};
pub use text::LineIndex;
