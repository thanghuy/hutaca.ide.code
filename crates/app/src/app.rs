//! The application state and everything the user can do with it. Drawing
//! lives in `ui.rs`; it only reads this state and queues [`Action`]s, which
//! are applied after the frame is drawn.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, unbounded};
use hutaca_core::callers::{self, CallSite};
use hutaca_core::config::{self, ConfigSource};
use hutaca_core::edit::Command;
use hutaca_core::format::{self, Finder, Formatter, Pick, Settings};
use hutaca_core::git::GitStatus;
use hutaca_core::lang::Family;
use hutaca_core::processes::{self, Process, Runtime};
use hutaca_core::search::SearchHit;
use hutaca_core::testing::{ItemKind, ProjectTests, Runner, TestCache, TestItem};
use hutaca_core::testrun::{self, Outcome, Target, TestCommand, TestResult};
use hutaca_core::workspace::{self, FileOpError, TreeNode};
use hutaca_core::{ConfigKind, Language, Problem, RunConfig, ports, problems};
use hutaca_dap::{DapEvent, DebugSession, LaunchPlan, SessionEvent, StackFrame, Variable};
use hutaca_lsp::{LspClient, LspEvent};
use hutaca_runner::{ProcessId, RunEvent, RunSpec, RunningProcess, Stream};
use serde::{Deserialize, Serialize};

use crate::editor::{Conflict, DiskChange, Document};

pub const MAX_OUTPUT_LINES: usize = 20_000;
const LSP_SYNC_DELAY: Duration = Duration::from_millis(300);
/// How often open files are compared with the disk while the window has focus.
pub const DISK_CHECK_EVERY: Duration = Duration::from_millis(1500);
/// How often the ports of running apps are tried: soon while one hasn't answered yet, then now and then.
const PORT_CHECK_WAITING: Duration = Duration::from_millis(500);
const PORT_CHECK_OPEN: Duration = Duration::from_secs(3);
/// How often test files are looked at again while the Test Explorer shows (only changed files are read).
const TEST_SCAN_EVERY: Duration = Duration::from_secs(2);
const NETCOREDBG_MISSING: &str =
    "netcoredbg not found. Install it (scripts/install-debuggers.sh or .ps1) or put it on PATH.";
const JS_DEBUG_MISSING: &str = "js-debug not found. Install it with scripts/install-debuggers.sh (or .ps1), or set HUTACA_JS_DEBUG to dapDebugServer.js.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Activity {
    Explorer,
    Search,
    Git,
}

/// The views of the panel on the right, picked in its own icon bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunView {
    Run,
    Debug,
    Ports,
    Tests,
}

/// The Test Explorer: tests found in the workspace's test projects.
#[derive(Default)]
pub struct TestExplorer {
    pub projects: Vec<ProjectTests>,
    pub filter: String,
    /// Keys of folded rows (see `ui::test_key`).
    pub collapsed: BTreeSet<String>,
    /// The file and id of the chosen test.
    pub selected: Option<(PathBuf, String)>,
    /// Found once at least: until then the view says it is looking.
    pub loaded: bool,
    /// The last result of each test, by file and id.
    pub results: HashMap<(PathBuf, String), TestOutcome>,
    /// Tests waiting for, or in, a run.
    pub pending: BTreeSet<(PathBuf, String)>,
    pub run: Option<TestRun>,
    /// Why the last run gave no results (its build failed), shown above the tree.
    pub error: Option<String>,
    /// How long the last runs took, all projects together.
    pub last_duration: Option<Duration>,
    queue: VecDeque<QueuedRun>,
    runs: u64,
    /// In tests: the command run in place of the runner, `{report}` standing for the report's path.
    #[cfg(test)]
    pub fake_command: Option<String>,
    cache: Arc<Mutex<TestCache>>,
    scanning: bool,
    last_scan: Option<Instant>,
}

impl TestExplorer {
    pub fn outcome(&self, path: &Path, id: &str) -> Option<Outcome> {
        self.results.get(&(path.to_path_buf(), id.to_string())).map(|r| r.outcome)
    }

    pub fn is_pending(&self, path: &Path, id: &str) -> bool {
        self.pending.contains(&(path.to_path_buf(), id.to_string()))
    }

    /// (passed, failed, skipped) among the tests that ran.
    pub fn counts(&self) -> (usize, usize, usize) {
        let mut c = (0, 0, 0);
        for r in self.results.values() {
            match r.outcome {
                Outcome::Passed => c.0 += 1,
                Outcome::Failed => c.1 += 1,
                Outcome::Skipped => c.2 += 1,
            }
        }
        c
    }
}

/// What happened to a test the last time it ran: every row of a theory or `each`.
#[derive(Clone, Debug, PartialEq)]
pub struct TestOutcome {
    pub outcome: Outcome,
    pub duration_ms: Option<f64>,
    pub runs: Vec<TestResult>,
}

/// What a Run button asks for.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TestScope {
    All,
    Failed,
    /// A project, by its folder.
    Project(PathBuf),
    /// A file (empty id), a group or a test.
    Node {
        path: PathBuf,
        id: String,
    },
}

struct QueuedRun {
    project: PathBuf,
    /// Under the debugger.
    debug: bool,
    targets: Vec<Target>,
    /// The tests the run is for: only theirs results are kept.
    covers: Vec<(PathBuf, String)>,
}

/// A test run in progress.
pub struct TestRun {
    /// The process running the tests; `None` while the debugger runs them (Vitest, Jest under js-debug).
    pub pid: Option<ProcessId>,
    pub project: PathBuf,
    pub label: String,
    /// Under the debugger (its session is named `label`).
    pub debug: bool,
    /// .NET: the debugger to attach once the test host says its process id.
    attach: Option<hutaca_dap::AdapterSpec>,
    command: TestCommand,
    covers: Vec<(PathBuf, String)>,
    output: String,
    started: Instant,
}

/// An address a running app said it listens on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenPort {
    pub config: String,
    pub pid: ProcessId,
    pub url: String,
    pub port: u16,
    /// It answered the last connection tried.
    pub open: bool,
}

/// Ports a configuration wants that something already listens on: asked before running it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PortConflict {
    pub index: usize,
    /// Each port, and the configuration holding it when it is one of Hutaca's.
    pub ports: Vec<(u16, Option<String>)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BottomTab {
    Output,
    Terminal,
    Problems,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcKind {
    Run,
    Build,
    Test,
}

pub struct Proc {
    pub handle: RunningProcess,
    pub config: String,
    pub kind: ProcKind,
    pub cwd: PathBuf,
    pub command: String,
    /// Stopped by the user: its exit isn't a failure.
    pub stopped: bool,
}

#[derive(Clone, Debug)]
pub struct OutLine {
    pub source: Arc<str>,
    pub text: String,
    pub err: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListKind {
    Callers,
    Definitions,
}

pub struct ListPopup {
    pub kind: ListKind,
    pub symbol: String,
    pub items: Vec<CallSite>,
    pub loading: bool,
    /// "LSP" or "text"
    pub via: &'static str,
    pub error: Option<String>,
    pub selected: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PromptKind {
    NewFile,
    NewFolder,
    Rename,
}

/// Asks for a name in the Explorer: a new file or folder in `target` (a
/// folder), or a new name for `target`.
pub struct Prompt {
    pub kind: PromptKind,
    pub target: PathBuf,
    pub text: String,
    pub error: Option<String>,
    /// Give the field the keyboard on the next frame.
    pub focus: bool,
}

pub struct QuickOpen {
    pub query: String,
    pub selected: usize,
}

/// "Attach to Process…": the .NET and Node processes running, to pick one; `None` while they are listed.
pub struct AttachPicker {
    pub query: String,
    pub selected: usize,
    pub processes: Option<Vec<Process>>,
}

#[derive(Default)]
pub struct SearchState {
    pub query: String,
    pub case_sensitive: bool,
    pub hits: Vec<SearchHit>,
    pub searched: Option<String>,
}

/// Find in the open file (Ctrl+F).
#[derive(Default)]
pub struct FindState {
    pub open: bool,
    pub query: String,
    pub case_sensitive: bool,
    pub matches: Vec<std::ops::Range<usize>>,
    pub current: Option<usize>,
    /// Ask the find field for the keyboard on the next frame.
    pub focus: bool,
    /// The replace row is shown (Ctrl+H).
    pub replace_open: bool,
    pub replace: String,
    /// What `matches` were computed for: (file, revision, query, case).
    key: Option<(PathBuf, u64, String, bool)>,
}

pub const FIND_LIMIT: usize = 10_000;

/// One terminal in the Terminal panel: a shell in a pseudo-terminal.
pub struct TermTab {
    pub term: hutaca_term::Terminal,
    pub name: String,
    /// A selection on the visible screen: (row, col) where the drag began and ended.
    pub selection: Option<((u16, u16), (u16, u16))>,
    /// Scroll wheel movement not yet a whole line.
    pub scroll_rem: f32,
}

pub struct VarNode {
    pub var: Variable,
    pub children: Option<Vec<VarNode>>,
    pub loading: bool,
}

pub struct Stopped {
    pub client: usize,
    pub thread_id: i64,
    pub reason: String,
}

pub struct DebugState {
    pub session: Option<DebugSession>,
    pub name: String,
    /// Attached to a process the user picked: stopping detaches and leaves it running.
    pub attached: bool,
    pub starting: bool,
    pub stopped: Option<Stopped>,
    pub frames: Vec<StackFrame>,
    pub selected_frame: usize,
    pub scopes: Vec<VarNode>,
}

pub enum LspSlot {
    Starting,
    Ready(Arc<LspClient>),
    Missing,
    Failed(String),
}

/// Results from worker threads.
pub enum Job {
    Scanned {
        root: PathBuf,
        scan: workspace::Scan,
    },
    LspStarted {
        family: Family,
        result: Result<Arc<LspClient>, String>,
    },
    List {
        kind: ListKind,
        symbol: String,
        result: Result<Vec<CallSite>, String>,
        via: &'static str,
    },
    Search {
        query: String,
        hits: Vec<SearchHit>,
    },
    Git(Option<GitStatus>),
    /// Whether each port answered.
    PortsChecked(Vec<(u16, bool)>),
    Tests {
        root: PathBuf,
        projects: Vec<ProjectTests>,
    },
    /// Before running configuration `index`: which of the ports it wants are taken.
    PortsBusy {
        index: usize,
        busy: Vec<u16>,
    },
    DebugStarted {
        name: String,
        result: Result<DebugSession, String>,
    },
    /// The processes a debugger can attach to.
    Processes(Vec<Process>),
    Frames {
        result: Result<Vec<StackFrame>, String>,
    },
    Variables {
        path: Vec<usize>,
        result: Result<Vec<Variable>, String>,
    },
    /// A formatter's output for the text of `path` at `revision`.
    Formatted {
        path: PathBuf,
        revision: u64,
        result: Result<String, String>,
        tool: &'static str,
        then_save: bool,
    },
}

/// What the UI asked for during a frame.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    OpenFile(PathBuf, Option<(usize, usize)>),
    ActivateTab(usize),
    CloseTab(usize),
    ForceCloseTab(usize),
    SelectConfig(usize),
    Run(usize),
    Debug(usize),
    StopConfig(usize),
    StopAll,
    Continue,
    StepOver,
    StepInto,
    StepOut,
    Pause,
    ToggleBreakpoint(PathBuf, usize),
    /// Open the find bar (Ctrl+F), with the word under the cursor.
    Find,
    FindNext,
    FindPrevious,
    CloseFind,
    /// The document at this path was edited; the text before the edit.
    Edited(PathBuf, String),
    RemoveBreakpoint(PathBuf, usize),
    ShowCallers,
    GoToDefinition,
    OpenFolderDialog,
    /// A folder path typed by the user.
    OpenFolder(PathBuf),
    Reload,
    EditLaunchFile,
    SelectFrame(usize),
    ExpandVariable(Vec<usize>),
    Search,
    ClearOutput,
    NewTerminal,
    CloseTerminal(usize),
    RestartTerminal(usize),
    ActivateTerminal(usize),
    SaveActive,
    QuickOpen,
    ShowBottom(BottomTab),
    /// Find and replace in the open file (Ctrl+H).
    FindReplace,
    /// Replace the current match, then go to the next.
    ReplaceOne,
    ReplaceAll,
    /// Ask for a line to go to (Ctrl+G).
    GoToLine,
    /// Jump in the active file to (line, column), 0-based.
    JumpTo(usize, usize),
    SaveAll,
    CloseOthers(usize),
    CloseToRight(usize),
    CloseSaved,
    /// Show this file in the Explorer.
    Reveal(PathBuf),
    /// Ask for the name of a new file / folder in this folder.
    NewFile(PathBuf),
    NewFolder(PathBuf),
    /// Ask for a new name for this file or folder.
    Rename(PathBuf),
    /// Ask before deleting this file or folder.
    Delete(PathBuf),
    /// The name typed in the prompt was confirmed.
    SubmitPrompt,
    DeleteConfirmed(PathBuf),
    /// Tab `i`'s file changed on disk: take the disk's text, or write ours over it.
    ReloadFromDisk(usize),
    OverwriteDisk(usize),
    /// Format the active file (Shift+Alt+F).
    FormatDocument,
    ToggleFormatOnSave,
    /// Write the standard .editorconfig / .prettierrc.json / settings that are missing.
    CreateFormatConfig,
    /// Open .hutaca/settings.toml (written first when missing).
    EditSettings,
    /// The command palette (Ctrl+Shift+P, F1).
    CommandPalette,
    ToggleSidebar,
    TogglePanel,
    ShowActivity(Activity),
    /// Show a view of the run panel on the right.
    ShowRunView(RunView),
    /// Stop configuration `i`, then run it again.
    Restart(usize),
    /// Run configuration `i` though a port it wants is taken.
    RunAnyway(usize),
    /// Don't run the configuration whose ports are taken.
    CancelRun,
    /// Open a page in the default browser.
    OpenUrl(String),
    /// Turn `run.open_browser` on or off.
    ToggleOpenBrowser,
    /// Choose a test, and show it in the editor at `line`.
    SelectTest {
        path: PathBuf,
        id: String,
        line: Option<usize>,
    },
    /// Fold or unfold a row of the Test Explorer.
    ToggleTestRow(String),
    RunTests(TestScope),
    /// Stop the test run and forget the ones waiting.
    StopTests,
    /// Run the test at this line of this file (the editor gutter).
    RunTestAt(PathBuf, usize),
    /// Run tests under the debugger.
    DebugTests(TestScope),
    DebugTestAt(PathBuf, usize),
    /// Show the processes a debugger can attach to.
    PickProcess,
    /// Attach the debugger to a process.
    AttachTo(Process),
    NextTab,
    PreviousTab,
    /// A line command on the active editor (from the palette).
    EditorCommand(Command),
}

/// A row of the command palette.
pub struct PaletteCommand {
    pub label: String,
    /// The shortcut as the user's platform writes it ("Ctrl+Shift+P", "⇧⌘P"), or "".
    pub keys: String,
    pub action: Action,
}

/// A shortcut for the palette. `Mod` is Ctrl, or ⌘ on a Mac; `Ctrl` stays Ctrl.
pub fn key_label(keys: &str) -> String {
    if keys.is_empty() || !cfg!(target_os = "macos") {
        return keys.replace("Mod+", "Ctrl+");
    }
    // macOS order: ⌃ ⌥ ⇧ ⌘, then the key.
    let parts: Vec<&str> = keys.split('+').collect();
    let (mods, key) = parts.split_at(parts.len() - 1);
    let mut out = String::new();
    for (name, sign) in [("Ctrl", "⌃"), ("Alt", "⌥"), ("Shift", "⇧"), ("Mod", "⌘")] {
        if mods.contains(&name) {
            out.push_str(sign);
        }
    }
    out + key[0]
}

#[derive(Default, Serialize, Deserialize)]
struct Persisted {
    root: Option<PathBuf>,
    selected_config: Option<String>,
    breakpoints: Vec<(PathBuf, Vec<usize>)>,
    open_files: Vec<PathBuf>,
}

pub struct HutacaApp {
    pub root: Option<PathBuf>,
    pub files: Vec<PathBuf>,
    pub rel_files: Vec<String>,
    pub tree: Option<TreeNode>,
    pub configs: Vec<RunConfig>,
    pub config_source: ConfigSource,
    pub config_error: Option<String>,
    pub selected_config: usize,
    pub activity: Activity,
    pub docs: Vec<Document>,
    pub active: Option<usize>,
    pub bottom_tab: BottomTab,
    pub output: VecDeque<OutLine>,
    pub procs: HashMap<ProcessId, Proc>,
    next_pid: ProcessId,
    /// Problems parsed from each configuration's output, by configuration name,
    /// so running one configuration clears only its own.
    pub build_problems: BTreeMap<String, Vec<Problem>>,
    /// The side bar is shown (clicking the active activity icon hides it).
    pub sidebar_open: bool,
    /// The run panel on the right: which view, and whether it is shown.
    pub run_view: RunView,
    pub run_open: bool,
    /// The side panels were fitted to the first frame's window width.
    pub layout_fitted: bool,
    /// Addresses the running apps listen on, in the order they said so.
    pub ports: Vec<OpenPort>,
    pub tests: TestExplorer,
    pub port_conflict: Option<PortConflict>,
    /// Pages opened in the browser (by Run with `open_browser`, or from the Ports view), latest last.
    pub opened_urls: Vec<String>,
    /// Give the keyboard to the workspace search field / terminal input on the next frame.
    pub focus_search: bool,
    pub focus_terminal: bool,
    pub lsp_problems: HashMap<PathBuf, Vec<Problem>>,
    pub lsp: HashMap<Family, LspSlot>,
    pub debug: Option<DebugState>,
    pending_debug: Option<(ProcessId, RunConfig, hutaca_dap::AdapterSpec)>,
    /// A configuration stopped to be run again once its processes have exited.
    restart: Option<String>,
    /// Configurations whose page opens in the browser once their port answers.
    open_when_ready: BTreeSet<String>,
    ports_checking: bool,
    last_port_check: Instant,
    pub breakpoints: BTreeMap<PathBuf, BTreeSet<usize>>,
    pub list: Option<ListPopup>,
    pub quick_open: Option<QuickOpen>,
    /// The command palette, while it's open.
    pub palette: Option<QuickOpen>,
    pub attach: Option<AttachPicker>,
    /// `.hutaca/settings.toml`, and why it couldn't be read.
    pub settings: Settings,
    pub settings_error: Option<String>,
    /// Files being formatted, with the tool (shown in the status bar).
    pub formatting: BTreeMap<PathBuf, &'static str>,
    /// "No formatter installed" was said once already while formatting on save.
    format_hint_shown: bool,
    /// The bottom panel (Output, Terminal, Problems) is shown.
    pub panel_open: bool,
    pub confirm_close: Option<usize>,
    /// The window was asked to close with unsaved files.
    pub confirm_quit: bool,
    /// The user answered: close even with unsaved files.
    pub allow_close: bool,
    /// The folder typed in the workspace menu (for when no folder dialog is available).
    pub folder_input: String,
    pub search: SearchState,
    pub find: FindState,
    /// The name being typed for a new / renamed file or folder.
    pub prompt: Option<Prompt>,
    /// A file or folder waiting for "Delete?" to be answered.
    pub confirm_delete: Option<PathBuf>,
    /// The Go to line field (Ctrl+G), while it's open.
    pub goto_line: Option<String>,
    last_disk_check: Instant,
    pub terminals: Vec<TermTab>,
    pub active_terminal: usize,
    /// The terminal had the keyboard last frame: app shortcuts with Ctrl+letter
    /// then go to the shell (Ctrl+P, Ctrl+W, Ctrl+F mean something there).
    pub terminal_focused: bool,
    terminal_count: usize,
    pub git: Option<GitStatus>,
    pub status: Option<(String, Instant)>,
    pub actions: Vec<Action>,
    pub expanded: BTreeSet<PathBuf>,
    pub netcoredbg: Option<hutaca_dap::AdapterSpec>,
    pub js_debug: Option<hutaca_dap::AdapterSpec>,
    waker: Arc<dyn Fn() + Send + Sync>,
    run_tx: Sender<RunEvent>,
    run_rx: Receiver<RunEvent>,
    lsp_tx: Sender<LspEvent>,
    lsp_rx: Receiver<LspEvent>,
    job_tx: Sender<Job>,
    job_rx: Receiver<Job>,
    debug_tx: Sender<SessionEvent>,
    debug_rx: Receiver<SessionEvent>,
    focused: bool,
}

const STORAGE_KEY: &str = "hutaca-state";

impl HutacaApp {
    /// `files` are opened after the folder; `path:line` jumps to the line.
    pub fn new(cc: &eframe::CreationContext<'_>, folder: Option<PathBuf>, files: Vec<String>) -> Self {
        crate::theme::apply(&cc.egui_ctx);
        let ctx = cc.egui_ctx.clone();
        let persisted: Persisted = cc.storage.and_then(|s| eframe::get_value(s, STORAGE_KEY)).unwrap_or_default();
        let mut app = Self::with_waker(Arc::new(move || ctx.request_repaint()));
        let explicit = !files.is_empty();
        app.apply_persisted(persisted, folder, explicit);
        for f in files {
            let (path, line) = split_line_suffix(&f);
            let path = app.root.as_ref().filter(|_| path.is_relative()).map_or(path.clone(), |r| r.join(&path));
            app.open_file(&path, line.map(|l| (l.saturating_sub(1), 0)));
        }
        app
    }

    /// The state without a window (tests drive it this way).
    pub fn with_waker(waker: Arc<dyn Fn() + Send + Sync>) -> Self {
        let (run_tx, run_rx) = unbounded();
        let (lsp_tx, lsp_rx) = unbounded();
        let (job_tx, job_rx) = unbounded();
        let (debug_tx, debug_rx) = unbounded();
        Self {
            root: None,
            files: Vec::new(),
            rel_files: Vec::new(),
            tree: None,
            configs: Vec::new(),
            config_source: ConfigSource::Detected,
            config_error: None,
            selected_config: 0,
            activity: Activity::Explorer,
            docs: Vec::new(),
            active: None,
            bottom_tab: BottomTab::Output,
            output: VecDeque::new(),
            procs: HashMap::new(),
            next_pid: 1,
            build_problems: BTreeMap::new(),
            sidebar_open: true,
            run_view: RunView::Run,
            run_open: true,
            layout_fitted: false,
            ports: Vec::new(),
            tests: TestExplorer::default(),
            port_conflict: None,
            opened_urls: Vec::new(),
            focus_search: false,
            focus_terminal: false,
            lsp_problems: HashMap::new(),
            lsp: HashMap::new(),
            debug: None,
            pending_debug: None,
            restart: None,
            open_when_ready: BTreeSet::new(),
            ports_checking: false,
            last_port_check: Instant::now(),
            breakpoints: BTreeMap::new(),
            list: None,
            quick_open: None,
            palette: None,
            attach: None,
            settings: Settings::default(),
            settings_error: None,
            formatting: BTreeMap::new(),
            format_hint_shown: false,
            panel_open: true,
            confirm_close: None,
            confirm_quit: false,
            allow_close: false,
            folder_input: String::new(),
            search: SearchState::default(),
            find: FindState::default(),
            prompt: None,
            confirm_delete: None,
            goto_line: None,
            last_disk_check: Instant::now(),
            terminals: Vec::new(),
            active_terminal: 0,
            terminal_focused: false,
            terminal_count: 0,
            git: None,
            status: None,
            actions: Vec::new(),
            expanded: BTreeSet::new(),
            netcoredbg: hutaca_dap::find_netcoredbg(),
            js_debug: hutaca_dap::find_js_debug(),
            waker,
            run_tx,
            run_rx,
            lsp_tx,
            lsp_rx,
            job_tx,
            job_rx,
            debug_tx,
            debug_rx,
            focused: true,
        }
    }

    fn apply_persisted(&mut self, p: Persisted, folder: Option<PathBuf>, skip_files: bool) {
        for (path, lines) in p.breakpoints {
            self.breakpoints.insert(path, lines.into_iter().collect());
        }
        let same_root = folder.is_none() || folder == p.root;
        if let Some(root) = folder.or(p.root).filter(|r| r.is_dir()) {
            self.open_folder(root);
            if let Some(name) = p.selected_config
                && let Some(i) = self.configs.iter().position(|c| c.name == name)
            {
                self.selected_config = i;
            }
            if same_root && !skip_files {
                for f in p.open_files.into_iter().filter(|f| f.is_file()) {
                    self.open_file(&f, None);
                }
            }
        }
    }

    pub fn toast(&mut self, text: impl Into<String>) {
        self.status = Some((text.into(), Instant::now()));
    }

    fn info(&mut self, source: &str, text: impl Into<String>) {
        self.push_output(OutLine { source: source.into(), text: text.into(), err: false });
    }

    fn error(&mut self, source: &str, text: impl Into<String>) {
        self.push_output(OutLine { source: source.into(), text: text.into(), err: true });
    }

    fn push_output(&mut self, line: OutLine) {
        if self.output.len() >= MAX_OUTPUT_LINES {
            self.output.pop_front();
        }
        self.output.push_back(line);
    }

    fn spawn_job(&self, f: impl FnOnce() -> Job + Send + 'static) {
        let tx = self.job_tx.clone();
        let waker = self.waker.clone();
        std::thread::spawn(move || {
            let _ = tx.send(f());
            waker();
        });
    }

    // ----- Workspace -------------------------------------------------------

    pub fn open_folder(&mut self, root: PathBuf) {
        let root = root.canonicalize().unwrap_or(root);
        if self.root.as_ref() != Some(&root) {
            self.stop_all();
            self.docs.clear();
            self.active = None;
            for slot in self.lsp.drain().map(|(_, s)| s) {
                if let LspSlot::Ready(c) = slot {
                    std::thread::spawn(move || c.shutdown());
                }
            }
            self.lsp_problems.clear();
            self.build_problems.clear();
            self.selected_config = 0;
            self.tests = TestExplorer::default();
        }
        self.root = Some(root.clone());
        let scan = workspace::scan(&root);
        self.set_files(&root, scan);
        self.refresh_git();
    }

    fn set_files(&mut self, root: &Path, scan: workspace::Scan) {
        let workspace::Scan { files, dirs } = scan;
        self.rel_files = files.iter().map(|f| workspace::display_path(root, f)).collect();
        self.tree = Some(workspace::build_tree_with_dirs(root, &files, &dirs));
        let previous = self.configs.get(self.selected_config).map(|c| c.name.clone());
        match config::load(root, &files) {
            Ok((configs, source)) => {
                self.configs = configs;
                self.config_source = source;
                self.config_error = None;
            }
            Err(e) => {
                self.config_error = Some(e);
                self.configs.clear();
            }
        }
        self.selected_config = previous
            .and_then(|n| self.configs.iter().position(|c| c.name == n))
            .unwrap_or(0)
            .min(self.configs.len().saturating_sub(1));
        self.files = files;
        let (settings, error) = match format::load_settings(root) {
            Ok(s) => (s, None),
            Err(e) => (Settings::default(), Some(e)),
        };
        if error.is_some() && error != self.settings_error {
            self.toast(error.clone().unwrap_or_default());
        }
        self.settings = settings;
        self.settings_error = error;
        self.find_tests();
    }

    // ----- Test runs ---------------------------------------------------------------

    /// The test whose line this is in `path`, if any.
    pub fn test_at(&self, path: &Path, line: usize) -> Option<String> {
        let file = self.tests.projects.iter().flat_map(|p| &p.files).find(|f| f.path == path)?;
        file.items.iter().flat_map(|i| i.tests()).find(|t| t.line == line).map(|t| t.id.clone())
    }

    /// Queues runs for `scope`, one per project, and starts the first.
    pub fn run_tests(&mut self, scope: TestScope) {
        self.queue_tests(scope, false);
    }

    /// Runs `scope` under the debugger: one project at a time, each in its own session.
    pub fn debug_tests(&mut self, scope: TestScope) {
        if self.debug.is_some() {
            self.toast("A debug session is already running");
            return;
        }
        if self.tests.run.is_some() {
            self.toast("Wait for the test run to finish, or stop it");
            return;
        }
        self.queue_tests(scope, true);
    }

    fn queue_tests(&mut self, scope: TestScope, debug: bool) {
        let mut queued = Vec::new();
        let mut karma = false;
        for p in &self.tests.projects {
            let all_tests = || -> Vec<(PathBuf, String)> {
                p.files
                    .iter()
                    .flat_map(|f| f.items.iter().flat_map(|i| i.tests()).map(|t| (f.path.clone(), t.id.clone())))
                    .collect()
            };
            let (targets, covers): (Vec<Target>, Vec<(PathBuf, String)>) = match &scope {
                TestScope::All => (Vec::new(), all_tests()),
                TestScope::Project(dir) if *dir == p.project.dir => (Vec::new(), all_tests()),
                TestScope::Project(_) => continue,
                TestScope::Failed => {
                    let failed: Vec<(PathBuf, String)> = all_tests()
                        .into_iter()
                        .filter(|(f, id)| self.tests.outcome(f, id) == Some(Outcome::Failed))
                        .collect();
                    let targets = failed
                        .iter()
                        .map(|(file, id)| Target { file: file.clone(), id: id.clone(), kind: ItemKind::Test })
                        .collect();
                    (targets, failed)
                }
                TestScope::Node { path, id } => {
                    let Some(f) = p.files.iter().find(|f| &f.path == path) else { continue };
                    if id.is_empty() {
                        let covers =
                            f.items.iter().flat_map(|i| i.tests()).map(|t| (f.path.clone(), t.id.clone())).collect();
                        // vstest has no file filter: run the file's classes.
                        let targets = if p.project.runner == Runner::Dotnet {
                            f.items
                                .iter()
                                .map(|i| Target { file: f.path.clone(), id: i.id.clone(), kind: i.kind })
                                .collect()
                        } else {
                            vec![Target { file: f.path.clone(), id: String::new(), kind: ItemKind::Group }]
                        };
                        (targets, covers)
                    } else {
                        let Some(item) = find_item(&f.items, id) else { continue };
                        let covers = item.tests().iter().map(|t| (f.path.clone(), t.id.clone())).collect();
                        (vec![Target { file: f.path.clone(), id: item.id.clone(), kind: item.kind }], covers)
                    }
                }
            };
            if covers.is_empty() {
                continue;
            }
            // Karma can only run everything.
            let (targets, covers) =
                if p.project.runner == Runner::Karma { (Vec::new(), all_tests()) } else { (targets, covers) };
            if debug && p.project.runner == Runner::Karma {
                karma = true;
                continue;
            }
            queued.push(QueuedRun { project: p.project.dir.clone(), debug, targets, covers });
        }
        if karma {
            self.toast("Karma tests run in a browser: debugging them isn't supported");
        }
        if queued.is_empty() {
            if scope == TestScope::Failed {
                self.toast("No failed tests to run.".to_string());
            }
            return;
        }
        if self.tests.run.is_none() && self.tests.queue.is_empty() {
            self.tests.last_duration = Some(Duration::ZERO);
        }
        for q in queued {
            self.tests.pending.extend(q.covers.iter().cloned());
            self.tests.queue.push_back(q);
        }
        self.tests.error = None;
        self.start_next_test_run();
    }

    fn start_next_test_run(&mut self) {
        while self.tests.run.is_none() {
            let Some(q) = self.tests.queue.pop_front() else { return };
            let Some(project) =
                self.tests.projects.iter().find(|p| p.project.dir == q.project).map(|p| p.project.clone())
            else {
                continue;
            };
            let dir = std::env::temp_dir().join("hutaca-tests");
            let _ = std::fs::create_dir_all(&dir);
            self.tests.runs += 1;
            // Distinct across Hutaca windows too.
            let run = u64::from(std::process::id()) * 1_000_000 + self.tests.runs;
            if q.debug {
                self.start_test_debug(&project, q, &dir, run);
                continue;
            }
            let command = testrun::command(&project, &q.targets, &dir, run);
            #[cfg(test)]
            let command = match &self.tests.fake_command {
                Some(fake) => {
                    let report = command.report.as_ref().map_or(String::new(), |r| r.to_string_lossy().into_owned());
                    TestCommand { command: fake.replace("{report}", &report), ..command }
                }
                None => command,
            };
            if let Some(report) = &command.report {
                let _ = std::fs::remove_file(report);
            }
            let label = format!("Tests: {}", project.name);
            self.build_problems.remove(&label);
            match self.spawn_process(&label, &command.command, command.cwd.clone(), BTreeMap::new(), ProcKind::Test) {
                Some(pid) => {
                    self.tests.run = Some(TestRun {
                        pid: Some(pid),
                        project: project.dir.clone(),
                        label,
                        debug: false,
                        attach: None,
                        command,
                        covers: q.covers,
                        output: String::new(),
                        started: Instant::now(),
                    });
                }
                None => {
                    for c in &q.covers {
                        self.tests.pending.remove(c);
                    }
                }
            }
        }
    }

    pub fn stop_tests(&mut self) {
        self.tests.queue.clear();
        self.tests.pending.clear();
        let Some(run) = &self.tests.run else { return };
        match run.pid {
            Some(pid) => {
                if let Some(p) = self.procs.get_mut(&pid) {
                    p.stopped = true;
                    p.handle.stop(Duration::from_secs(3));
                }
            }
            // The debugger runs them: ending its session ends them.
            None => self.finish_test_run(true),
        }
    }

    /// Starts a queued run under the debugger. .NET: `dotnet test` with the test host waiting for a
    /// debugger, which attaches once the host prints its process id. Vitest and Jest: Node started by
    /// js-debug, which follows into the workers.
    fn start_test_debug(&mut self, project: &hutaca_core::testing::TestProject, q: QueuedRun, dir: &Path, run: u64) {
        let forget = |app: &mut Self, q: &QueuedRun| {
            for c in &q.covers {
                app.tests.pending.remove(c);
            }
        };
        let plan = match testrun::debug_plan(project, &q.targets, dir, run) {
            Ok(plan) => plan,
            Err(e) => {
                self.error("debug", e);
                forget(self, &q);
                return;
            }
        };
        let label = format!("Tests: {}", project.name);
        self.build_problems.remove(&label);
        self.bottom_tab = BottomTab::Output;
        let started = Instant::now();
        match plan {
            testrun::DebugPlan::Attach { command, env } => {
                let Some(adapter) = self.netcoredbg.clone().or_else(hutaca_dap::find_netcoredbg) else {
                    self.error("debug", NETCOREDBG_MISSING.to_string());
                    forget(self, &q);
                    return;
                };
                if let Some(report) = &command.report {
                    let _ = std::fs::remove_file(report);
                }
                let env: BTreeMap<String, String> = env.into_iter().collect();
                let Some(pid) = self.spawn_process(&label, &command.command, command.cwd.clone(), env, ProcKind::Test)
                else {
                    forget(self, &q);
                    return;
                };
                self.debug = Some(DebugState::starting(&label));
                self.info("debug", "Waiting for the test host…");
                self.tests.run = Some(TestRun {
                    pid: Some(pid),
                    project: project.dir.clone(),
                    label,
                    debug: true,
                    attach: Some(adapter),
                    command,
                    covers: q.covers,
                    output: String::new(),
                    started,
                });
            }
            testrun::DebugPlan::Node { program, args, cwd, report } => {
                let Some(js_debug) = self.js_debug.clone().or_else(hutaca_dap::find_js_debug) else {
                    self.error("debug", JS_DEBUG_MISSING.to_string());
                    forget(self, &q);
                    return;
                };
                let _ = std::fs::remove_file(&report);
                let arguments = hutaca_dap::js_debug_node_launch(&label, &program, &args, &cwd, &BTreeMap::new());
                let shown = std::iter::once(program.display().to_string()).chain(args.iter().cloned());
                let command = TestCommand {
                    command: format!("node {}", shown.collect::<Vec<_>>().join(" ")),
                    cwd: cwd.clone(),
                    report: Some(report),
                };
                self.info(&label, format!("$ {} (js-debug)", command.command));
                let plan = LaunchPlan {
                    adapter: hutaca_dap::node_adapter(js_debug),
                    cwd,
                    request: "launch".into(),
                    arguments,
                    breakpoints: self.breakpoint_lines(),
                };
                self.debug = Some(DebugState::starting(&label));
                let (events, waker, name) = (self.debug_tx.clone(), self.waker.clone(), label.clone());
                self.spawn_job(move || Job::DebugStarted { name, result: DebugSession::start(plan, events, waker) });
                self.tests.run = Some(TestRun {
                    pid: None,
                    project: project.dir.clone(),
                    label,
                    debug: true,
                    attach: None,
                    command,
                    covers: q.covers,
                    output: String::new(),
                    started,
                });
            }
        }
    }

    /// The .NET test host is waiting: attach the debugger to it.
    fn attach_to_test_host(&mut self, host: u32) {
        let breakpoints = self.breakpoint_lines();
        let Some(run) = &mut self.tests.run else { return };
        let Some(adapter) = run.attach.take() else { return };
        let plan = LaunchPlan {
            adapter,
            cwd: run.command.cwd.clone(),
            request: "attach".into(),
            arguments: hutaca_dap::netcoredbg_attach(&run.label, host),
            breakpoints,
        };
        let name = run.label.clone();
        self.info("debug", format!("netcoredbg → test host (process {host})"));
        let (events, waker) = (self.debug_tx.clone(), self.waker.clone());
        self.spawn_job(move || Job::DebugStarted { name, result: DebugSession::start(plan, events, waker) });
    }

    /// The run's process exited: read its report and keep the results of the tests it was for.
    fn finish_test_run(&mut self, stopped: bool) {
        let Some(run) = self.tests.run.take() else { return };
        if run.debug && self.debug.as_ref().is_some_and(|d| d.name == run.label) {
            self.end_debug_session("Debug session ended");
        }
        if let Some(d) = &mut self.tests.last_duration {
            *d += run.started.elapsed();
        }
        for c in &run.covers {
            self.tests.pending.remove(c);
        }
        let project = self.tests.projects.iter().find(|p| p.project.dir == run.project).cloned();
        if stopped || project.is_none() {
            self.start_next_test_run();
            return;
        }
        let project = project.unwrap();
        let report = testrun::read_report(&project.project, &run.command, &run.output);
        if let Some(path) = &run.command.report {
            let _ = std::fs::remove_file(path);
        }
        match report {
            Ok(report) => {
                let mut found: HashMap<(PathBuf, String), Vec<TestResult>> = HashMap::new();
                for r in report.results {
                    if let Some(key) = testrun::locate(&project, &r) {
                        found.entry(key).or_default().push(r);
                    }
                }
                let skipped = |key: &(PathBuf, String)| {
                    project
                        .files
                        .iter()
                        .filter(|f| f.path == key.0)
                        .flat_map(|f| f.items.iter().flat_map(|i| i.tests()))
                        .any(|t| t.id == key.1 && t.skip)
                };
                for key in &run.covers {
                    let broken = report.broken.iter().find(|(f, _)| f == &key.0 || same_file(f, &key.0));
                    let outcome = match (found.remove(key), broken) {
                        (Some(runs), _) => {
                            let outcome = if runs.iter().any(|r| r.outcome == Outcome::Failed) {
                                Outcome::Failed
                            } else if runs.iter().any(|r| r.outcome == Outcome::Passed) {
                                Outcome::Passed
                            } else {
                                Outcome::Skipped
                            };
                            let ms: Vec<f64> = runs.iter().filter_map(|r| r.duration_ms).collect();
                            let duration_ms = (!ms.is_empty()).then(|| ms.iter().sum());
                            TestOutcome { outcome, duration_ms, runs }
                        }
                        (None, Some((file, why))) => TestOutcome {
                            outcome: Outcome::Failed,
                            duration_ms: None,
                            runs: vec![TestResult {
                                file: Some(file.clone()),
                                id: key.1.clone(),
                                name: key.1.clone(),
                                outcome: Outcome::Failed,
                                duration_ms: None,
                                message: Some(why.clone()),
                                location: None,
                            }],
                        },
                        // Karma names only failures; a test it skips is one written skipped.
                        (None, None) if report.rest_passed => TestOutcome {
                            outcome: if skipped(key) { Outcome::Skipped } else { Outcome::Passed },
                            duration_ms: None,
                            runs: Vec::new(),
                        },
                        // Not in the report: it didn't run (filtered out by the runner, or gone).
                        (None, None) => {
                            self.tests.results.remove(key);
                            continue;
                        }
                    };
                    self.tests.results.insert(key.clone(), outcome);
                }
            }
            Err(e) => {
                let problems = self.build_problems.get(&run.label).map_or(0, Vec::len);
                let why = if problems > 0 {
                    let plural = if problems == 1 { "problem" } else { "problems" };
                    format!("{}: the build failed ({problems} {plural}, see Problems)", project.project.name)
                } else {
                    format!("{}: {e}. See the Output panel.", project.project.name)
                };
                self.tests.error = Some(why);
            }
        }
        self.start_next_test_run();
    }

    /// Looks for tests again in the background; only files changed since the last look are read.
    pub fn find_tests(&mut self) {
        let Some(root) = self.root.clone() else { return };
        if self.tests.scanning {
            return;
        }
        self.tests.scanning = true;
        self.tests.last_scan = Some(Instant::now());
        let files = self.files.clone();
        let cache = self.tests.cache.clone();
        self.spawn_job(move || {
            let projects = cache.lock().map(|mut c| c.discover(&files)).unwrap_or_default();
            Job::Tests { root, projects }
        });
    }

    pub fn rescan(&self) {
        if let Some(root) = self.root.clone() {
            self.spawn_job(move || Job::Scanned { scan: workspace::scan(&root), root });
        }
    }

    pub fn refresh_git(&self) {
        if let Some(root) = self.root.clone() {
            self.spawn_job(move || Job::Git(hutaca_core::git::status(&root)));
        }
    }

    pub fn workspace_name(&self) -> String {
        self.root
            .as_ref()
            .and_then(|r| r.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "No folder".to_string())
    }

    // ----- Files -------------------------------------------------------------

    pub fn open_file(&mut self, path: &Path, goto: Option<(usize, usize)>) {
        let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        let index = match self.docs.iter().position(|d| d.path == path) {
            Some(i) => i,
            None => match Document::open(&path) {
                Ok(doc) => {
                    self.docs.push(doc);
                    let i = self.docs.len() - 1;
                    self.lsp_open(i);
                    i
                }
                Err(e) => {
                    self.toast(format!("{}: {e}", path.display()));
                    return;
                }
            },
        };
        self.active = Some(index);
        if let Some(g) = goto {
            self.docs[index].goto = Some(g);
        }
    }

    pub fn active_doc(&self) -> Option<&Document> {
        self.active.and_then(|i| self.docs.get(i))
    }

    pub fn save_active(&mut self) {
        if let Some(i) = self.active {
            self.save(i, false);
        }
    }

    /// Saves tab `i`. A file that changed on disk since it was read is only
    /// written over with `force` (the Overwrite button).
    pub fn save(&mut self, i: usize, force: bool) {
        match self.write_doc(i, force) {
            Ok(()) => {
                let name = self.docs[i].file_name();
                self.toast(format!("{} {name}", "Saved"));
                self.refresh_git();
                self.find_tests();
            }
            Err(e) => self.toast(e),
        }
    }

    /// Ctrl+Alt+S: every tab with unsaved edits.
    pub fn save_all(&mut self) {
        let (mut saved, mut failed) = (0, None);
        for i in 0..self.docs.len() {
            if self.docs[i].is_dirty() && self.formats_on_save(i) {
                self.format_doc(i, true); // saves when done
            } else if self.docs[i].is_dirty() {
                match self.write_doc(i, false) {
                    Ok(()) => saved += 1,
                    Err(e) => failed = Some(e),
                }
            }
        }
        if let Some(e) = failed {
            self.toast(e);
        } else {
            let msg = "Saved {n} files".replace("{n}", &saved.to_string());
            self.toast(msg);
        }
        if saved > 0 {
            self.refresh_git();
        }
    }

    fn write_doc(&mut self, i: usize, force: bool) -> Result<(), String> {
        let Some(doc) = self.docs.get(i) else { return Ok(()) };
        let name = doc.file_name();
        if doc.conflict == Some(Conflict::Changed) && !force {
            let msg = "{f} changed on disk: choose Reload or Overwrite";
            return Err(msg.replace("{f}", &name));
        }
        let recreated = doc.conflict == Some(Conflict::Deleted);
        if let Err(e) = self.docs[i].save() {
            return Err(format!("{} {name}: {e}", "Can't save"));
        }
        let path = self.docs[i].path.clone();
        if let Some(c) = self.lsp_client(Language::from_path(&path).family()) {
            self.flush_lsp(i, &c);
            let _ = c.did_save(&path);
        }
        if recreated
            || path.ends_with(config::LAUNCH_FILE)
            || path.ends_with(format::SETTINGS_FILE)
            || path.file_name().is_some_and(|n| n == "package.json" || n.to_string_lossy().ends_with(".csproj"))
        {
            self.rescan();
        }
        Ok(())
    }

    /// Picks up changes made outside to the open files (an AI agent, git, a
    /// formatter): a tab without edits reloads, a tab with edits is marked and
    /// not written over by Ctrl+S.
    pub fn check_disk(&mut self) {
        self.last_disk_check = Instant::now();
        for i in 0..self.docs.len() {
            match self.docs[i].check_disk() {
                None => {}
                Some(DiskChange::Deleted) => self.docs[i].conflict = Some(Conflict::Deleted),
                Some(DiskChange::Changed(text)) if !self.docs[i].is_dirty() => self.reload_doc(i, text),
                Some(DiskChange::Changed(_)) => self.docs[i].conflict = Some(Conflict::Changed),
            }
        }
    }

    fn reload_doc(&mut self, i: usize, text: String) {
        let old = self.docs[i].reload(text);
        let path = self.docs[i].path.clone();
        self.remap_breakpoints(&path, &old);
        if let Some(c) = self.lsp_client(self.docs[i].lang.family()) {
            self.flush_lsp(i, &c);
        }
    }

    /// The Reload button: the disk's text, dropping the tab's edits.
    pub fn reload_from_disk(&mut self, i: usize) {
        let Some(path) = self.docs.get(i).map(|d| d.path.clone()) else { return };
        match std::fs::read_to_string(&path) {
            Ok(text) => self.reload_doc(i, text),
            Err(e) => self.toast(format!("{}: {e}", path.display())),
        }
    }

    /// Replaces a tab's whole text as one edit; breakpoints follow their lines.
    fn edit_doc(&mut self, i: usize, text: String) {
        let old = self.docs[i].set_text(text);
        let path = self.docs[i].path.clone();
        self.remap_breakpoints(&path, &old);
    }

    // ----- Formatting ----------------------------------------------------------

    /// Ctrl+S: formats first when the settings say so.
    pub fn save_or_format(&mut self, i: usize) {
        if self.formats_on_save(i) {
            self.format_doc(i, true);
        } else {
            self.save(i, false);
        }
    }

    fn formats_on_save(&self, i: usize) -> bool {
        self.settings.format.on_save && self.docs.get(i).is_some_and(|d| format::Kind::of(d.lang).is_some())
    }

    /// Formats tab `i` with the project's formatter, in the background; the
    /// result lands in [`Job::Formatted`]. `then_save`: save afterwards, even
    /// when formatting fails.
    pub fn format_doc(&mut self, i: usize, then_save: bool) {
        let Some(doc) = self.docs.get(i) else { return };
        let path = doc.path.clone();
        if self.formatting.contains_key(&path) {
            return;
        }
        let root = self.root.clone().or_else(|| path.parent().map(Path::to_path_buf)).unwrap_or_default();
        let client = self.lsp_client(doc.lang.family());
        let lsp_can = client.as_ref().is_some_and(|c| c.supports_formatting());
        let which = hutaca_core::util::which;
        let picked = format::pick(&path, &self.settings.format, lsp_can, &Finder { root: &root, which: &which });
        let formatter = match picked {
            Pick::Use(f) => f,
            Pick::Missing(hint) if then_save => {
                if !self.format_hint_shown {
                    self.format_hint_shown = true;
                    let msg = "Not formatted, nothing installed: {h}";
                    self.toast(msg.replace("{h}", hint));
                }
                self.save(i, false);
                return;
            }
            Pick::Missing(hint) => {
                let msg = "No formatter installed. Install {h}";
                self.toast(msg.replace("{h}", hint));
                return;
            }
            _ if then_save => {
                self.save(i, false);
                return;
            }
            Pick::Off => {
                let msg = "Formatting is off for this kind of file ({f})";
                self.toast(msg.replace("{f}", format::SETTINGS_FILE));
                return;
            }
            Pick::Unsupported => {
                let msg = "Hutaca doesn't format {f} files";
                self.toast(msg.replace("{f}", self.docs[i].lang.name()));
                return;
            }
        };
        let (revision, text, tool) = (doc.revision, doc.text().to_string(), formatter.name());
        let (tab_size, spaces) = match doc.indent.as_str() {
            "\t" => (4, false),
            unit => (unit.len(), true),
        };
        self.formatting.insert(path.clone(), tool);
        match (formatter, client) {
            (Formatter::Lsp, Some(c)) => {
                self.flush_lsp(i, &c);
                self.spawn_job(move || {
                    let result = c.format(&path, &text, tab_size, spaces, Duration::from_secs(10));
                    Job::Formatted { path, revision, result: result.map_err(|e| e.to_string()), tool, then_save }
                });
            }
            (formatter, _) => self.spawn_job(move || {
                let result = hutaca_runner::format::run(&formatter, &path, &root, &text);
                Job::Formatted { path, revision, result, tool, then_save }
            }),
        }
    }

    fn formatted(&mut self, path: PathBuf, revision: u64, result: Result<String, String>, tool: &str, then_save: bool) {
        self.formatting.remove(&path);
        let Some(i) = self.docs.iter().position(|d| d.path == path) else { return };
        let name = self.docs[i].file_name();
        let message: Option<String> = match result {
            // Typed on while it ran: the result is out of date.
            Ok(_) if self.docs[i].revision != revision => Some("{f} changed while formatting: run it again".into()),
            Ok(text) if text != self.docs[i].text() => {
                self.apply_format(i, text);
                (!then_save).then(|| "Formatted {f} with {t}".into())
            }
            Ok(_) => (!then_save).then(|| "{f} is already formatted ({t})".into()),
            Err(e) => Some("{t} couldn't format {f}: {e}".replace("{e}", &e)),
        };
        if then_save {
            self.save(i, false);
        }
        // After "Saved": a problem is worth more than the confirmation.
        if let Some(m) = message {
            self.toast(m.replace("{f}", &name).replace("{t}", tool));
        }
    }

    /// One edit; breakpoints and the cursor follow their lines.
    fn apply_format(&mut self, i: usize, text: String) {
        let mapper = hutaca_core::follow::LineMap::new(self.docs[i].text(), &text);
        let (line, column) = self.docs[i].cursor;
        let old_line = self.docs[i].line_text(line).to_string();
        self.docs[i].set_text(text);
        let path = self.docs[i].path.clone();
        if let Some(set) = self.breakpoints.get(&path) {
            let moved = mapper.lines(set);
            if &moved != set {
                self.breakpoints.insert(path.clone(), moved.clone());
                if let Some(s) = self.debug.as_ref().and_then(|d| d.session.clone()) {
                    std::thread::spawn(move || s.set_breakpoints(&path, moved.into_iter().collect()));
                }
            }
        }
        if self.active == Some(i) {
            // Same place in the line's text when its indentation changed.
            let indent = |t: &str| t.chars().take_while(|c| c.is_whitespace()).count();
            let new_line = mapper.line(line);
            let (was, now) = (indent(&old_line), indent(&self.docs[i].line_text(new_line)));
            let column = if column >= was { column - was + now } else { column.min(now) };
            self.docs[i].goto = Some((new_line, column));
        }
    }

    pub fn toggle_format_on_save(&mut self) {
        let Some(root) = self.root.clone() else { return };
        if let Some(e) = self.settings_error.clone() {
            self.toast(e);
            return;
        }
        self.settings.format.on_save = !self.settings.format.on_save;
        match format::save_settings(&root, &self.settings) {
            Ok(_) => {
                let msg = match self.settings.format.on_save {
                    true => "Format on save: on",
                    false => "Format on save: off",
                };
                self.toast(msg);
            }
            Err(e) => {
                self.settings.format.on_save = !self.settings.format.on_save;
                self.toast(format!("{}: {e}", format::SETTINGS_FILE));
            }
        }
    }

    /// Writes the standard configuration files the workspace doesn't have yet.
    pub fn create_format_config(&mut self) {
        let Some(root) = self.root.clone() else { return };
        match format::write_standard_configs(&root, &self.files) {
            Ok((written, kept)) => {
                let mut msg = if written.is_empty() {
                    "Nothing written".to_string()
                } else {
                    format!("{} {}", "Created", written.join(", "))
                };
                if !kept.is_empty() {
                    msg += &format!("; {} {}", "kept", kept.join(", "));
                }
                self.toast(msg);
                self.rescan();
                self.refresh_git();
            }
            Err(e) => self.toast(e.to_string()),
        }
    }

    pub fn edit_settings(&mut self) {
        let Some(root) = self.root.clone() else { return };
        let path = root.join(format::SETTINGS_FILE);
        if !path.exists()
            && let Err(e) = format::save_settings(&root, &self.settings)
        {
            self.toast(e.to_string());
            return;
        }
        self.open_file(&path, None);
        self.rescan();
    }

    /// Every command the palette offers, the shortcut beside it.
    pub fn palette_commands(&self) -> Vec<PaletteCommand> {
        use Action as A;
        let doc = self.active_doc();
        let on_save = if self.settings.format.on_save { "on" } else { "off" };
        let mut rows: Vec<(String, &str, Action)> = Vec::new();
        let mut add = |label: &str, keys: &'static str, action: Action| {
            rows.push((label.to_string(), keys, action));
        };
        if let Some(d) = doc {
            add("Format Document", "Shift+Alt+F", A::FormatDocument);
            add("Save", "Mod+S", A::SaveActive);
            if let Some(t) = self.active {
                add("Close Tab", "Mod+W", A::CloseTab(t));
            }
            add("Go to Line…", "Ctrl+G", A::GoToLine);
            add("Find", "Mod+F", A::Find);
            let replace = if cfg!(target_os = "macos") { "Alt+Mod+F" } else { "Ctrl+H" };
            add("Replace", replace, A::FindReplace);
            add("Go to Definition", "F12", A::GoToDefinition);
            add("Show Callers", "Ctrl+F12", A::ShowCallers);
            add("Toggle Breakpoint", "F9", A::ToggleBreakpoint(d.path.clone(), d.cursor.0));
            if self.test_at(&d.path, d.cursor.0).is_some() {
                add("Test: Run Test at Cursor", "", A::RunTestAt(d.path.clone(), d.cursor.0));
                add("Test: Debug Test at Cursor", "", A::DebugTestAt(d.path.clone(), d.cursor.0));
            }
            for (label, keys, c) in [
                ("Toggle Line Comment", "Mod+/", Command::ToggleComment),
                ("Move Line Up", "Alt+↑", Command::MoveUp),
                ("Move Line Down", "Alt+↓", Command::MoveDown),
                ("Copy Line Up", "Shift+Alt+↑", Command::DuplicateUp),
                ("Copy Line Down", "Shift+Alt+↓", Command::DuplicateDown),
                ("Delete Line", "Mod+Shift+K", Command::DeleteLines),
                ("Insert Line Below", "Mod+Enter", Command::InsertLineBelow),
                ("Insert Line Above", "Mod+Shift+Enter", Command::InsertLineAbove),
                ("Select Line", "Mod+L", Command::SelectLine),
                ("Indent Line", "Mod+]", Command::IndentLines),
                ("Outdent Line", "Mod+[", Command::Outdent),
            ] {
                add(label, keys, A::EditorCommand(c));
            }
        }
        if self.docs.len() > 1 {
            add("Next Tab", "Ctrl+Tab", A::NextTab);
            add("Previous Tab", "Ctrl+Shift+Tab", A::PreviousTab);
        }
        if self.docs.iter().any(Document::is_dirty) {
            add("Save All", "Mod+Alt+S", A::SaveAll);
        }
        if self.root.is_some() {
            add(&format!("Toggle Format on Save ({on_save})"), "", A::ToggleFormatOnSave);
            add("Create Standard Format Config (.editorconfig, .prettierrc.json)", "", A::CreateFormatConfig);
            add("Open Settings (.hutaca/settings.toml)", "", A::EditSettings);
            add("Go to File…", "Mod+P", A::QuickOpen);
            add("Search in Files", "Mod+Shift+F", A::ShowActivity(Activity::Search));
            add("Run", "Ctrl+F5", A::Run(self.selected_config));
            add("Start Debugging", "F5", A::Debug(self.selected_config));
            add("Edit launch.json", "", A::EditLaunchFile);
            if self.tests.projects.iter().any(|p| p.count() > 0) {
                add("Test: Run All Tests", "", A::RunTests(TestScope::All));
                add("Test: Debug All Tests", "", A::DebugTests(TestScope::All));
            }
            add("Reload Workspace", "", A::Reload);
        }
        if self.debug.is_none() {
            add("Debug: Attach to Process…", "", A::PickProcess);
        }
        if !self.procs.is_empty() || self.debug.is_some() {
            add("Stop All", "Shift+F5", A::StopAll);
        }
        if self.debug.as_ref().is_some_and(|d| d.stopped.is_some()) {
            add("Continue", "F5", A::Continue);
            add("Step Over", "F10", A::StepOver);
            add("Step Into", "F11", A::StepInto);
            add("Step Out", "Shift+F11", A::StepOut);
        }
        add("Toggle Side Bar", "Mod+B", A::ToggleSidebar);
        add("Toggle Panel", "Mod+J", A::TogglePanel);
        add("Show Explorer", "Mod+Shift+E", A::ShowActivity(Activity::Explorer));
        add("Show Run", "Mod+Shift+D", A::ShowRunView(RunView::Run));
        add("Show Debug", "", A::ShowRunView(RunView::Debug));
        add("Show Source Control", "Mod+Shift+G", A::ShowActivity(Activity::Git));
        add("Show Terminal", "Ctrl+`", A::ShowBottom(BottomTab::Terminal));
        add("New Terminal", "", A::NewTerminal);
        add("Show Problems", "", A::ShowBottom(BottomTab::Problems));
        add("Open Folder…", "Mod+O", A::OpenFolderDialog);
        rows.into_iter().map(|(label, keys, action)| PaletteCommand { label, keys: key_label(keys), action }).collect()
    }

    /// The palette's rows for what was typed, best first.
    pub fn palette_matches(&self, query: &str) -> Vec<PaletteCommand> {
        use hutaca_core::search::{fold_accents, fuzzy_score};
        // Spaces and accents are ignored: "go line" finds "Go to Line…".
        let query: String = fold_accents(query).chars().filter(|c| !c.is_whitespace()).collect();
        let mut scored: Vec<(i64, usize, PaletteCommand)> = self
            .palette_commands()
            .into_iter()
            .enumerate()
            .filter_map(|(k, c)| {
                fuzzy_score(&fold_accents(&c.label).replace(['/', '\\'], " "), &query).map(|s| (s, k, c))
            })
            .collect();
        if !query.is_empty() {
            scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        }
        scored.into_iter().map(|(_, _, c)| c).collect()
    }

    fn switch_tab(&mut self, forward: bool) {
        let n = self.docs.len();
        if let Some(a) = self.active.filter(|_| n > 1) {
            self.active = Some(if forward { (a + 1) % n } else { (a + n - 1) % n });
            let d = &mut self.docs[self.active.unwrap_or(0)];
            d.goto = Some(d.cursor);
        }
    }

    pub fn close_tab(&mut self, i: usize, force: bool) {
        if i >= self.docs.len() {
            return;
        }
        if !force && self.docs[i].is_dirty() {
            self.confirm_close = Some(i);
            return;
        }
        let doc = self.docs.remove(i);
        if let Some(c) = self.lsp_client(doc.lang.family()) {
            let _ = c.did_close(&doc.path);
        }
        self.active = match self.active {
            _ if self.docs.is_empty() => None,
            Some(a) if a > i => Some(a - 1),
            Some(a) if a == i => Some(i.min(self.docs.len() - 1)),
            other => other,
        };
    }

    /// Closes the tabs `close` picks, from the right; tabs with unsaved edits stay open.
    fn close_many(&mut self, close: impl Fn(usize, &Document) -> bool) {
        let active = self.active_doc().map(|d| d.path.clone());
        let mut kept_dirty = 0;
        for i in (0..self.docs.len()).rev() {
            if !close(i, &self.docs[i]) {
                continue;
            }
            if self.docs[i].is_dirty() {
                kept_dirty += 1;
            } else {
                self.close_tab(i, true);
            }
        }
        if let Some(i) = active.and_then(|p| self.docs.iter().position(|d| d.path == p)) {
            self.active = Some(i);
        }
        if kept_dirty > 0 {
            let msg = "{n} tabs with unsaved changes stay open";
            self.toast(msg.replace("{n}", &kept_dirty.to_string()));
        }
    }

    /// Opens the Explorer on `path`, with the folders above it expanded.
    pub fn reveal(&mut self, path: &Path) {
        self.activity = Activity::Explorer;
        self.sidebar_open = true;
        self.expand_to(path);
    }

    fn expand_to(&mut self, path: &Path) {
        let Some(root) = self.root.clone() else { return };
        for dir in path.ancestors().skip(1).take_while(|d| d.starts_with(&root) && *d != root) {
            self.expanded.insert(dir.to_path_buf());
        }
    }

    // ----- Explorer: new, rename, delete -------------------------------------

    pub fn ask_name(&mut self, kind: PromptKind, target: PathBuf) {
        let text = match kind {
            PromptKind::Rename => target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            _ => String::new(),
        };
        self.prompt = Some(Prompt { kind, target, text, error: None, focus: true });
    }

    pub fn submit_prompt(&mut self) {
        let Some(mut p) = self.prompt.take() else { return };
        let result = match p.kind {
            PromptKind::NewFile => workspace::create_file(&p.target, &p.text).map(|path| {
                self.expand_to(&path);
                self.open_file(&path, Some((0, 0)));
            }),
            PromptKind::NewFolder => workspace::create_dir(&p.target, &p.text).map(|path| {
                self.expand_to(&path);
                self.expanded.insert(path);
            }),
            PromptKind::Rename => workspace::rename(&p.target, &p.text).map(|to| self.renamed(&p.target, &to)),
        };
        match result {
            Ok(()) => {
                self.rescan();
                self.refresh_git();
            }
            Err(e) => {
                p.error = Some(self.file_error(&e));
                p.focus = true;
                self.prompt = Some(p);
            }
        }
    }

    /// Tabs, breakpoints and expanded folders follow a rename.
    fn renamed(&mut self, from: &Path, to: &Path) {
        for i in 0..self.docs.len() {
            let Some(new) = workspace::moved_path(&self.docs[i].path, from, to) else { continue };
            if let Some(c) = self.lsp_client(self.docs[i].lang.family()) {
                let _ = c.did_close(&self.docs[i].path);
            }
            self.docs[i].set_path(new);
            self.lsp_open(i);
        }
        let follow = |set: Vec<PathBuf>| -> Vec<(PathBuf, PathBuf)> {
            set.into_iter().filter_map(|p| workspace::moved_path(&p, from, to).map(|n| (p, n))).collect()
        };
        for (old, new) in follow(self.breakpoints.keys().cloned().collect()) {
            if let Some(lines) = self.breakpoints.remove(&old) {
                self.breakpoints.insert(new, lines);
            }
        }
        for (old, new) in follow(self.expanded.iter().cloned().collect()) {
            self.expanded.remove(&old);
            self.expanded.insert(new);
        }
        self.expand_to(to);
    }

    /// Deletes a file or folder (after "Delete?"); its tabs close, its breakpoints go.
    pub fn delete_path(&mut self, path: &Path) {
        if let Err(e) = workspace::delete(path) {
            let msg = self.file_error(&e);
            self.toast(msg);
            return;
        }
        for i in (0..self.docs.len()).rev() {
            if self.docs[i].path.starts_with(path) {
                self.close_tab(i, true);
            }
        }
        self.breakpoints.retain(|p, _| !p.starts_with(path));
        self.expanded.retain(|p| !p.starts_with(path));
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        self.toast(format!("{} {name}", "Deleted"));
        self.rescan();
        self.refresh_git();
    }

    fn file_error(&self, e: &FileOpError) -> String {
        match e {
            FileOpError::EmptyName => "Type a name".to_string(),
            FileOpError::BadName(n) => format!("{}: {n}", "Not a valid name"),
            FileOpError::Separator => "A new name can't contain / or \\".to_string(),
            FileOpError::Exists(p) => {
                let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                format!("{name} {}", "already exists")
            }
            FileOpError::Io(e) => e.clone(),
        }
    }

    // ----- Language servers ------------------------------------------------

    fn lsp_client(&self, family: Family) -> Option<Arc<LspClient>> {
        match self.lsp.get(&family) {
            Some(LspSlot::Ready(c)) if c.is_alive() => Some(c.clone()),
            _ => None,
        }
    }

    fn lsp_open(&mut self, doc_index: usize) {
        let family = self.docs[doc_index].lang.family();
        if family == Family::Other {
            return;
        }
        if let Some(c) = self.lsp_client(family) {
            let d = &mut self.docs[doc_index];
            let _ = c.did_open(&d.path, d.lang.lsp_id(), d.text());
            d.lsp_revision = d.revision;
            return;
        }
        if self.lsp.contains_key(&family) {
            return;
        }
        let Some(root) = self.root.clone() else { return };
        match hutaca_lsp::find_server(family, &root) {
            None => {
                self.lsp.insert(family, LspSlot::Missing);
            }
            Some(spec) => {
                self.lsp.insert(family, LspSlot::Starting);
                let (events, waker) = (self.lsp_tx.clone(), self.waker.clone());
                self.spawn_job(move || Job::LspStarted {
                    family,
                    result: LspClient::start(&spec, &root, events, waker).map(Arc::new).map_err(|e| e.to_string()),
                });
            }
        }
    }

    fn flush_lsp(&mut self, i: usize, client: &LspClient) {
        let d = &mut self.docs[i];
        if d.lsp_revision != d.revision {
            if client.is_open(&d.path) {
                let _ = client.did_change(&d.path, d.text());
            } else {
                let _ = client.did_open(&d.path, d.lang.lsp_id(), d.text());
            }
            d.lsp_revision = d.revision;
        }
    }

    /// Sends edits to the language server once typing pauses.
    fn sync_lsp(&mut self) {
        for i in 0..self.docs.len() {
            let d = &self.docs[i];
            if d.lsp_revision == d.revision || d.last_edit.is_some_and(|t| t.elapsed() < LSP_SYNC_DELAY) {
                continue;
            }
            if let Some(c) = self.lsp_client(d.lang.family()) {
                self.flush_lsp(i, &c);
            }
        }
    }

    pub fn lsp_label(&self, family: Family) -> Option<(String, bool)> {
        let slot = self.lsp.get(&family)?;
        Some(match slot {
            LspSlot::Starting => ("starting…".to_string(), false),
            LspSlot::Ready(c) => (c.name.clone(), c.is_alive()),
            LspSlot::Missing => ("text search".to_string(), false),
            LspSlot::Failed(e) => (e.clone(), false),
        })
    }

    // ----- Callers and definitions (Ctrl+F12, F12) ----------------------

    /// Unsaved editor text wins over the file on disk.
    fn reader(&self) -> impl Fn(&Path) -> Option<String> + Send + Sync + 'static {
        let open: HashMap<PathBuf, String> = self.docs.iter().map(|d| (d.path.clone(), d.text().to_string())).collect();
        move |p: &Path| open.get(p).cloned().or_else(|| std::fs::read_to_string(p).ok())
    }

    pub fn find_symbol(&mut self, kind: ListKind) {
        let Some(i) = self.active else { return };
        if let Some(c) = self.lsp_client(self.docs[i].lang.family()) {
            self.flush_lsp(i, &c);
        }
        let doc = &self.docs[i];
        let offset = doc.cursor_offset();
        let Some((symbol, range)) = hutaca_core::text::word_at(doc.text(), offset) else {
            self.toast("Put the cursor on a function name");
            return;
        };
        if doc.lang.is_keyword(&symbol) {
            let text = "«{w}» is a keyword, not a function";
            self.toast(text.replace("{w}", &symbol));
            return;
        }
        let index = hutaca_core::LineIndex::new(doc.text());
        let (line, column) = index.position(doc.text(), range.start);
        let line_text = doc.line_text(line).to_string();
        let path = doc.path.clone();
        let family = doc.lang.family();
        let files = callers::same_family(&self.files, family);
        let mut files = if files.is_empty() { self.files.clone() } else { files };
        if !files.contains(&path) {
            files.push(path.clone());
        }
        let client = self.lsp_client(family);
        let read = self.reader();
        self.list = Some(ListPopup {
            kind,
            symbol: symbol.clone(),
            items: Vec::new(),
            loading: true,
            via: "",
            error: None,
            selected: 0,
        });
        self.spawn_job(move || {
            let timeout = Duration::from_secs(15);
            if let Some(client) = client {
                let answer = match kind {
                    ListKind::Callers if client.supports_call_hierarchy() => {
                        Some(client.incoming_calls(&path, line, column, &line_text, &read, timeout))
                    }
                    ListKind::Definitions => Some(client.definition(&path, line, column, &line_text, &read, timeout)),
                    _ => None,
                };
                if let Some(Ok(items)) = answer
                    && !items.is_empty()
                {
                    return Job::List { kind, symbol, result: Ok(items), via: "LSP" };
                }
            }
            let items = match kind {
                ListKind::Callers => callers::find_callers(&files, &symbol, &read),
                ListKind::Definitions => callers::find_definitions(&files, &symbol, &read),
            };
            Job::List { kind, symbol, result: Ok(items), via: "text" }
        });
    }

    // ----- Running -----------------------------------------------------------

    /// Configuration `i` runs, or (a compound) one of its members does.
    pub fn is_config_or_members_running(&self, i: usize) -> bool {
        let c = &self.configs[i];
        self.is_config_running(&c.name)
            || (c.kind == ConfigKind::Compound && c.members.iter().any(|m| self.is_config_running(m)))
    }

    pub fn is_config_running(&self, name: &str) -> bool {
        self.procs.values().any(|p| p.config == name) || self.debug.as_ref().is_some_and(|d| d.name == name)
    }

    fn spawn_process(
        &mut self,
        name: &str,
        command: &str,
        cwd: PathBuf,
        env: BTreeMap<String, String>,
        kind: ProcKind,
    ) -> Option<ProcessId> {
        let id = self.next_pid;
        self.next_pid += 1;
        let spec = RunSpec { id, name: name.to_string(), command: command.to_string(), cwd: cwd.clone(), env };
        match hutaca_runner::spawn(&spec, self.run_tx.clone(), self.waker.clone()) {
            Ok(handle) => {
                self.info(name, format!("$ {command}"));
                let (config, command) = (name.to_string(), command.to_string());
                self.procs.insert(id, Proc { handle, config, kind, cwd, command, stopped: false });
                Some(id)
            }
            Err(e) => {
                self.error(name, format!("{command}: {e}"));
                None
            }
        }
    }

    /// What to do when a command's program isn't installed (exit code 127).
    fn missing_program_hint(&self, program: &str) -> String {
        match program {
            "dotnet" => "dotnet isn't on PATH: install the .NET SDK.".into(),
            "ng" | "vite" | "next" | "react-scripts" => {
                "{p} isn't installed: run npm install in the project folder.".replace("{p}", program)
            }
            "npm" | "npx" | "node" | "pnpm" | "yarn" => "{p} isn't on PATH: install Node.js.".replace("{p}", program),
            _ => "{p} isn't on PATH.".replace("{p}", program),
        }
    }

    /// Configuration `index`, or a compound's members.
    fn config_and_members(&self, index: usize) -> Vec<RunConfig> {
        let Some(config) = self.configs.get(index) else { return Vec::new() };
        if config.kind != ConfigKind::Compound {
            return vec![config.clone()];
        }
        config
            .members
            .iter()
            .filter_map(|m| self.configs.iter().find(|c| &c.name == m && c.kind != ConfigKind::Compound))
            .cloned()
            .collect()
    }

    /// Run, after making sure the ports the configuration wants are free; asks first when one is taken.
    pub fn check_ports_then_run(&mut self, index: usize) {
        let Some(root) = self.root.clone() else { return };
        let starting: Vec<RunConfig> =
            self.config_and_members(index).into_iter().filter(|c| !self.is_config_running(&c.name)).collect();
        if self.settings.run.open_browser {
            let web = |c: &RunConfig| matches!(c.kind, ConfigKind::Angular | ConfigKind::React | ConfigKind::Vue);
            self.open_when_ready.extend(starting.iter().filter(|c| web(c)).map(|c| c.name.clone()));
        }
        let mut wanted: Vec<u16> = starting.iter().flat_map(|c| ports::expected_ports(&root, c)).collect();
        wanted.dedup();
        if wanted.is_empty() {
            self.run_config(index);
            return;
        }
        self.spawn_job(move || Job::PortsBusy {
            index,
            busy: wanted.into_iter().filter(|p| ports::is_listening(*p)).collect(),
        });
    }

    /// Tries the ports the running apps announced, off the UI thread.
    fn check_ports(&mut self) {
        if self.ports.is_empty() || self.ports_checking {
            return;
        }
        let every = if self.ports.iter().all(|o| o.open) { PORT_CHECK_OPEN } else { PORT_CHECK_WAITING };
        if self.last_port_check.elapsed() < every {
            return;
        }
        self.ports_checking = true;
        let ports: Vec<u16> = self.ports.iter().map(|o| o.port).collect();
        self.spawn_job(move || Job::PortsChecked(ports.into_iter().map(|p| (p, ports::is_listening(p))).collect()));
    }

    /// Opens a page in the default browser.
    pub fn open_url(&mut self, url: &str) {
        self.opened_urls.push(url.to_string());
        #[cfg(not(test))]
        if let Err(e) = open_in_browser(url) {
            self.toast(format!("Can't open {url}: {e}"));
        }
    }

    pub fn toggle_open_browser(&mut self) {
        let Some(root) = self.root.clone() else { return };
        if let Some(e) = self.settings_error.clone() {
            self.toast(e);
            return;
        }
        self.settings.run.open_browser = !self.settings.run.open_browser;
        if let Err(e) = format::save_settings(&root, &self.settings) {
            self.settings.run.open_browser = !self.settings.run.open_browser;
            self.toast(format!("{}: {e}", format::SETTINGS_FILE));
        }
    }

    pub fn run_config(&mut self, index: usize) {
        let Some(config) = self.configs.get(index).cloned() else { return };
        let Some(root) = self.root.clone() else { return };
        if config.kind == ConfigKind::Compound {
            for member in &config.members {
                if let Some(i) = self.configs.iter().position(|c| &c.name == member && c.kind != ConfigKind::Compound) {
                    self.run_config(i);
                }
            }
            return;
        }
        if self.procs.values().any(|p| p.config == config.name && p.kind == ProcKind::Run) {
            self.toast(format!("{} {}", config.name, "is already running"));
            return;
        }
        self.build_problems.remove(&config.name);
        self.bottom_tab = BottomTab::Output;
        self.spawn_process(&config.name, &config.command, config.cwd_in(&root), config.env.clone(), ProcKind::Run);
    }

    pub fn stop_config(&mut self, index: usize) {
        let Some(config) = self.configs.get(index).cloned() else { return };
        let names: Vec<String> =
            if config.kind == ConfigKind::Compound { config.members.clone() } else { vec![config.name.clone()] };
        let build = format!("{} (build)", config.name);
        for p in self.procs.values_mut().filter(|p| names.contains(&p.config) || p.config == build) {
            p.stopped = true;
            p.handle.stop(Duration::from_secs(3));
        }
        if self.debug.as_ref().is_some_and(|d| names.contains(&d.name) || d.name == config.name) {
            self.stop_debug();
        }
        if self.pending_debug.as_ref().is_some_and(|(_, c, _)| names.contains(&c.name)) {
            self.pending_debug = None;
        }
    }

    pub fn stop_all(&mut self) {
        for p in self.procs.values_mut() {
            p.stopped = true;
            p.handle.stop(Duration::from_secs(3));
        }
        self.pending_debug = None;
        self.stop_debug();
    }

    // ----- Terminals -----------------------------------------------------------

    /// Opens a new terminal in the workspace folder and shows it.
    pub fn new_terminal(&mut self) {
        let cwd = self.root.clone().or_else(hutaca_core::util::home_dir).unwrap_or_else(std::env::temp_dir);
        let mut spec = hutaca_term::ShellSpec::default_shell(cwd.clone());
        // node_modules/.bin, the .NET tools folder and Homebrew, as for Run.
        spec.env.push(("PATH".into(), hutaca_runner::path_for(&cwd).to_string_lossy().into_owned()));
        match hutaca_term::Terminal::spawn(&spec, 24, 80, self.waker.clone()) {
            Ok(term) => {
                self.terminal_count += 1;
                let base = spec.name();
                let name = if self.terminal_count == 1 { base } else { format!("{base} {}", self.terminal_count) };
                self.terminals.push(TermTab { term, name, selection: None, scroll_rem: 0.0 });
                self.active_terminal = self.terminals.len() - 1;
                self.bottom_tab = BottomTab::Terminal;
                self.focus_terminal = true;
            }
            Err(e) => {
                let msg = "Can't start {shell}: {e}";
                self.toast(msg.replace("{shell}", &spec.program).replace("{e}", &e.to_string()));
            }
        }
    }

    pub fn close_terminal(&mut self, i: usize) {
        if i < self.terminals.len() {
            // Dropping it ends the shell and what runs in it.
            self.terminals.remove(i);
            self.active_terminal = self.active_terminal.min(self.terminals.len().saturating_sub(1));
            if self.terminals.is_empty() {
                self.terminal_count = 0;
            }
        }
    }

    /// Replaces an exited terminal with a new shell in the same place.
    pub fn restart_terminal(&mut self, i: usize) {
        if i >= self.terminals.len() {
            return;
        }
        let name = self.terminals[i].name.clone();
        let count = self.terminal_count;
        self.new_terminal();
        if self.terminals.len() > i + 1 {
            let mut fresh = self.terminals.pop().expect("just pushed");
            fresh.name = name;
            self.terminals[i] = fresh;
            self.terminal_count = count;
            self.active_terminal = i;
        }
    }

    // ----- Debugging ---------------------------------------------------------

    pub fn start_debug(&mut self, index: usize) {
        if let Some(d) = &self.debug {
            if d.stopped.is_some() {
                self.debug_continue();
            } else {
                self.toast("A debug session is already running");
            }
            return;
        }
        let Some(config) = self.configs.get(index).cloned() else { return };
        let Some(root) = self.root.clone() else { return };
        self.bottom_tab = BottomTab::Output;
        match config.kind {
            ConfigKind::Compound => {
                // Debug the first .NET member, run the others.
                let mut debugged = false;
                for member in config.members.clone() {
                    let Some(i) = self.configs.iter().position(|c| c.name == member) else { continue };
                    if !debugged && self.configs[i].kind == ConfigKind::DotNet {
                        self.start_debug(i);
                        debugged = true;
                    } else {
                        self.run_config(i);
                    }
                }
                if !debugged {
                    self.toast("Nothing to debug in this compound");
                }
            }
            ConfigKind::DotNet => {
                let Some(adapter) = self.netcoredbg.clone().or_else(hutaca_dap::find_netcoredbg) else {
                    self.error("debug", NETCOREDBG_MISSING.to_string());
                    return;
                };
                let project = config.debug.as_ref().and_then(|d| d.project.clone()).unwrap_or_default();
                let build = if project.is_empty() {
                    "dotnet build -c Debug".to_string()
                } else {
                    format!("dotnet build \"{project}\" -c Debug")
                };
                let name = format!("{} (build)", config.name);
                if let Some(pid) = self.spawn_process(&name, &build, root, BTreeMap::new(), ProcKind::Build) {
                    self.build_problems.remove(&name);
                    self.debug = Some(DebugState::starting(&config.name));
                    self.pending_debug = Some((pid, config, adapter));
                }
            }
            kind if kind.is_web() => {
                let Some(adapter) = self.js_debug.clone().or_else(hutaca_dap::find_js_debug) else {
                    self.error("debug", JS_DEBUG_MISSING.to_string());
                    return;
                };
                if !self.procs.values().any(|p| p.config == config.name && p.kind == ProcKind::Run) {
                    self.run_config(index);
                }
                let url =
                    config.debug.as_ref().and_then(|d| d.url.clone()).unwrap_or_else(|| "http://localhost:4200".into());
                let web_root = root
                    .join(config.debug.as_ref().and_then(|d| d.web_root.clone()).unwrap_or_else(|| config.cwd.clone()));
                let plan = LaunchPlan {
                    adapter,
                    cwd: web_root.clone(),
                    request: "launch".into(),
                    arguments: hutaca_dap::js_debug_launch(&config.name, &url, &web_root),
                    breakpoints: self.breakpoint_lines(),
                };
                self.debug = Some(DebugState::starting(&config.name));
                self.info("debug", format!("{} {url}…", "Waiting for"));
                let (events, waker, name) = (self.debug_tx.clone(), self.waker.clone(), config.name.clone());
                self.spawn_job(move || {
                    if !wait_for_url(&url, Duration::from_secs(180)) {
                        return Job::DebugStarted {
                            name,
                            result: Err(format!("{url} didn't respond within 3 minutes")),
                        };
                    }
                    Job::DebugStarted { name, result: DebugSession::start(plan, events, waker) }
                });
            }
            _ => self.toast("This configuration has no debugger"),
        }
    }

    fn breakpoint_lines(&self) -> BTreeMap<PathBuf, Vec<usize>> {
        self.breakpoints.iter().map(|(p, l)| (p.clone(), l.iter().copied().collect())).collect()
    }

    fn launch_dotnet(&mut self, config: RunConfig, adapter: hutaca_dap::AdapterSpec) {
        let Some(root) = self.root.clone() else { return };
        let dbg = config.debug.clone().unwrap_or(hutaca_core::DebugConfig {
            adapter: hutaca_core::DebugAdapterKind::Netcoredbg,
            project: None,
            program: None,
            url: None,
            web_root: None,
            args: Vec::new(),
        });
        let csproj = dbg.project.as_ref().map(|p| root.join(p));
        let dll = dbg
            .program
            .as_ref()
            .map(|p| root.join(p))
            .or_else(|| csproj.as_deref().and_then(config::find_dotnet_output));
        let Some(dll) = dll else {
            self.error("debug", "Couldn't find the built .dll; set debug.program in .hutaca/launch.toml");
            self.debug = None;
            return;
        };
        let cwd = csproj.as_deref().and_then(Path::parent).map(Path::to_path_buf).unwrap_or(root);
        let plan = LaunchPlan {
            adapter,
            cwd: cwd.clone(),
            request: "launch".into(),
            arguments: hutaca_dap::netcoredbg_launch(&config.name, &dll, &cwd, &config.env, &dbg.args),
            breakpoints: self.breakpoint_lines(),
        };
        self.info("debug", format!("netcoredbg → {}", dll.display()));
        let (events, waker, name) = (self.debug_tx.clone(), self.waker.clone(), config.name.clone());
        self.spawn_job(move || Job::DebugStarted { name, result: DebugSession::start(plan, events, waker) });
    }

    fn with_session(&mut self, f: impl FnOnce(DebugSession, usize, i64) + Send + 'static) {
        let Some(d) = &mut self.debug else { return };
        let (Some(session), Some(stopped)) = (d.session.clone(), d.stopped.take()) else { return };
        d.frames.clear();
        d.scopes.clear();
        std::thread::spawn(move || f(session, stopped.client, stopped.thread_id));
    }

    pub fn debug_continue(&mut self) {
        self.with_session(|s, c, t| {
            let _ = s.continue_(c, t);
        });
    }
    pub fn debug_step(&mut self, action: &Action) {
        let a = action.clone();
        self.with_session(move |s, c, t| {
            let _ = match a {
                Action::StepOver => s.next(c, t),
                Action::StepInto => s.step_in(c, t),
                _ => s.step_out(c, t),
            };
        });
    }

    pub fn debug_pause(&mut self) {
        if let Some(session) = self.debug.as_ref().and_then(|d| d.session.clone()) {
            std::thread::spawn(move || {
                if let Ok(threads) = session.threads(0)
                    && let Some((id, _)) = threads.first()
                {
                    let _ = session.pause(0, *id);
                }
            });
        }
    }

    /// The user stops debugging: tests being debugged stop with it.
    pub fn stop_debug(&mut self) {
        if let Some(name) = self.end_debug_session("Debugging stopped")
            && self.tests.run.as_ref().is_some_and(|r| r.debug && r.label == name)
        {
            self.stop_tests();
        }
        self.pending_debug = None;
    }

    /// Ends the session (detaching from a process it attached to); its name.
    fn end_debug_session(&mut self, why: &str) -> Option<String> {
        let d = self.debug.take()?;
        if let Some(s) = d.session {
            if d.attached {
                std::thread::spawn(move || s.detach());
            } else {
                std::thread::spawn(move || s.stop());
            }
        }
        self.info("debug", if d.attached { "Detached" } else { why });
        Some(d.name)
    }

    /// Lists the processes a debugger can attach to, for the user to pick one.
    pub fn pick_process(&mut self) {
        if self.debug.is_some() {
            self.toast("A debug session is already running");
            return;
        }
        self.attach = Some(AttachPicker { query: String::new(), selected: 0, processes: None });
        self.spawn_job(|| Job::Processes(processes::list()));
    }

    /// Attaches netcoredbg (.NET) or js-debug (Node) to `process`.
    pub fn attach_to(&mut self, process: Process) {
        self.attach = None;
        if self.debug.is_some() {
            self.toast("A debug session is already running");
            return;
        }
        let name = format!("{} ({})", process.name, process.pid);
        let adapter = match process.runtime {
            Runtime::DotNet => self.netcoredbg.clone().or_else(hutaca_dap::find_netcoredbg).ok_or(NETCOREDBG_MISSING),
            Runtime::Node => self
                .js_debug
                .clone()
                .or_else(hutaca_dap::find_js_debug)
                .map(hutaca_dap::node_adapter)
                .ok_or(JS_DEBUG_MISSING),
        };
        let adapter = match adapter {
            Ok(a) => a,
            Err(e) => {
                self.error("debug", e.to_string());
                return;
            }
        };
        let cwd = self.root.clone().or_else(hutaca_core::util::home_dir).unwrap_or_else(std::env::temp_dir);
        let breakpoints = self.breakpoint_lines();
        self.bottom_tab = BottomTab::Output;
        self.run_view = RunView::Debug;
        self.run_open = true;
        self.debug = Some(DebugState { attached: true, ..DebugState::starting(&name) });
        self.info("debug", format!("Attaching to {} {name}…", process.runtime.label()));
        let (events, waker) = (self.debug_tx.clone(), self.waker.clone());
        self.spawn_job(move || {
            let arguments = match process.runtime {
                Runtime::DotNet => hutaca_dap::netcoredbg_attach(&name, process.pid),
                // js-debug on its own doesn't turn the inspector on: VS Code does, before attaching.
                Runtime::Node => match processes::open_node_inspector(&process) {
                    Ok(port) => hutaca_dap::js_debug_node_attach(&name, port),
                    Err(e) => return Job::DebugStarted { name, result: Err(e) },
                },
            };
            let plan = LaunchPlan { adapter, cwd, request: "attach".into(), arguments, breakpoints };
            Job::DebugStarted { name, result: DebugSession::start(plan, events, waker) }
        });
    }

    pub fn debug_location(&self) -> Option<(PathBuf, usize)> {
        let d = self.debug.as_ref()?;
        d.stopped.as_ref()?;
        let f = d.frames.get(d.selected_frame)?;
        Some((f.path.clone()?, f.line))
    }

    fn select_frame(&mut self, index: usize) {
        let Some(d) = &mut self.debug else { return };
        let Some(frame) = d.frames.get(index).cloned() else { return };
        d.selected_frame = index;
        d.scopes.clear();
        if let Some(path) = &frame.path
            && path.is_file()
        {
            let p = path.clone();
            self.open_file(&p, Some((frame.line, frame.column)));
        }
        let (Some(session), Some(client)) = (
            self.debug.as_ref().and_then(|d| d.session.clone()),
            self.debug.as_ref().and_then(|d| d.stopped.as_ref().map(|s| s.client)),
        ) else {
            return;
        };
        self.spawn_job(move || {
            let result = session.scopes(client, frame.id).map_err(|e| e.to_string());
            Job::Variables { path: Vec::new(), result }
        });
    }

    fn expand_variable(&mut self, path: Vec<usize>) {
        let Some(d) = &mut self.debug else { return };
        let Some(client) = d.stopped.as_ref().map(|s| s.client) else { return };
        let Some(session) = d.session.clone() else { return };
        let Some(node) = node_at(&mut d.scopes, &path) else { return };
        if node.children.is_some() || node.loading || node.var.reference == 0 {
            return;
        }
        node.loading = true;
        let reference = node.var.reference;
        self.spawn_job(move || Job::Variables {
            path,
            result: session.variables(client, reference).map_err(|e| e.to_string()),
        });
    }

    pub fn toggle_breakpoint(&mut self, path: PathBuf, line: usize) {
        let set = self.breakpoints.entry(path.clone()).or_default();
        if !set.remove(&line) {
            set.insert(line);
        }
        let lines: Vec<usize> = set.iter().copied().collect();
        if lines.is_empty() {
            self.breakpoints.remove(&path);
        }
        if let Some(s) = self.debug.as_ref().and_then(|d| d.session.clone()) {
            std::thread::spawn(move || s.set_breakpoints(&path, lines));
        }
    }

    pub fn open_find(&mut self) {
        let Some(d) = self.active_doc() else { return };
        if let Some((word, _)) = hutaca_core::text::word_at(d.text(), d.cursor_offset()) {
            self.find.query = word;
        }
        self.find.open = true;
        self.find.focus = true;
        self.find.key = None;
        self.refresh_find();
    }

    /// Recomputes the matches when the file, its text or the query changed;
    /// a new query selects the first match after the cursor.
    pub fn refresh_find(&mut self) {
        let Some(d) = self.active.and_then(|i| self.docs.get_mut(i)) else {
            self.find.matches.clear();
            self.find.current = None;
            return;
        };
        let key = (d.path.clone(), d.revision, self.find.query.clone(), self.find.case_sensitive);
        if !self.find.open || self.find.key.as_ref() == Some(&key) {
            return;
        }
        let query_changed = self.find.key.as_ref().is_none_or(|k| k.0 != key.0 || k.2 != key.2 || k.3 != key.3);
        self.find.matches = hutaca_core::text::find_all(d.text(), &key.2, key.3, FIND_LIMIT);
        self.find.key = Some(key);
        if self.find.matches.is_empty() {
            self.find.current = None;
        } else if query_changed {
            let cursor = d.char_index(d.cursor.0, d.cursor.1);
            let at = self.find.matches.partition_point(|m| m.end <= cursor) % self.find.matches.len();
            self.select_match(at);
        } else {
            self.find.current = self.find.current.map(|c| c.min(self.find.matches.len() - 1));
        }
    }

    fn select_match(&mut self, k: usize) {
        self.find.current = Some(k);
        let m = self.find.matches[k].clone();
        if let Some(d) = self.active.and_then(|i| self.docs.get_mut(i)) {
            d.goto = Some(d.position_of(m.start));
            d.goto_select = Some(m.end);
        }
    }

    pub fn find_step(&mut self, forward: bool) {
        self.refresh_find();
        let n = self.find.matches.len();
        if n == 0 {
            return;
        }
        let k = match self.find.current {
            Some(c) if forward => (c + 1) % n,
            Some(c) => (c + n - 1) % n,
            None => 0,
        };
        self.select_match(k);
    }

    pub fn open_replace(&mut self) {
        self.open_find();
        if self.find.open {
            self.find.replace_open = true;
        }
    }

    /// Replaces the current match, then selects the next one after the new text.
    pub fn replace_one(&mut self) {
        self.refresh_find();
        let (Some(k), Some(i)) = (self.find.current, self.active) else { return };
        let Some(m) = self.find.matches.get(k).cloned() else { return };
        let with = self.find.replace.clone();
        let text = hutaca_core::text::replace_ranges(self.docs[i].text(), std::slice::from_ref(&m), &with);
        self.edit_doc(i, text);
        self.refresh_find();
        let n = self.find.matches.len();
        if n == 0 {
            self.find.current = None;
            return;
        }
        let after = m.start + with.chars().count();
        self.select_match(self.find.matches.partition_point(|r| r.start < after) % n);
    }

    /// Replaces every match in one edit (one Ctrl+Z undoes it).
    pub fn replace_all(&mut self) {
        let Some(i) = self.active else { return };
        let ranges =
            hutaca_core::text::find_all(self.docs[i].text(), &self.find.query, self.find.case_sensitive, usize::MAX);
        if ranges.is_empty() {
            return;
        }
        let text = hutaca_core::text::replace_ranges(self.docs[i].text(), &ranges, &self.find.replace);
        self.edit_doc(i, text);
        self.refresh_find();
        let msg = "Replaced {n}".replace("{n}", &ranges.len().to_string());
        self.toast(msg);
    }

    /// Jumps in the active file; a line past the end goes to the last one.
    pub fn jump_to(&mut self, line: usize, column: usize) {
        if let Some(d) = self.active.and_then(|i| self.docs.get_mut(i)) {
            let last = d.line_count().saturating_sub(1);
            d.goto = Some((line.min(last), column));
        }
    }

    /// After an edit in the editor (typing, a line command, multi-cursor):
    /// the file's breakpoints and problems follow the code, moved as VS Code
    /// moves decorations.
    pub fn follow_edit(&mut self, path: &Path, old: &str) {
        self.move_breakpoints(path, old, hutaca_core::follow::follow_lines);
        let Some(doc) = self.docs.iter().find(|d| d.path == path) else { return };
        let new = doc.text();
        for list in self.build_problems.values_mut() {
            hutaca_core::follow::follow_problems(list, path, old, new);
        }
        if let Some(list) = self.lsp_problems.get_mut(path) {
            hutaca_core::follow::follow_problems(list, path, old, new);
        }
    }

    /// Same, after changes all over the file (format, reload, replace all).
    fn remap_breakpoints(&mut self, path: &Path, old: &str) {
        self.move_breakpoints(path, old, hutaca_core::follow::map_lines);
    }

    fn move_breakpoints(&mut self, path: &Path, old: &str, map: fn(&str, &str, &BTreeSet<usize>) -> BTreeSet<usize>) {
        let Some(set) = self.breakpoints.get(path) else { return };
        let Some(doc) = self.docs.iter().find(|d| d.path == path) else { return };
        let moved = map(old, doc.text(), set);
        if &moved == set {
            return;
        }
        let lines: Vec<usize> = moved.iter().copied().collect();
        self.breakpoints.insert(path.to_path_buf(), moved);
        if let Some(s) = self.debug.as_ref().and_then(|d| d.session.clone()) {
            let path = path.to_path_buf();
            std::thread::spawn(move || s.set_breakpoints(&path, lines));
        }
    }

    // ----- Events --------------------------------------------------------------

    pub fn poll(&mut self) {
        if self.focused && !self.docs.is_empty() && self.last_disk_check.elapsed() >= DISK_CHECK_EVERY {
            self.check_disk();
        }
        let mut finished_build = None;
        while let Ok(ev) = self.run_rx.try_recv() {
            match ev {
                RunEvent::Line { id, stream, text } => {
                    let Some(p) = self.procs.get(&id) else { continue };
                    let cwd = p.cwd.clone();
                    let err = stream == Stream::Stderr;
                    if p.kind == ProcKind::Run
                        && let Some(a) = ports::address_in_line(&text)
                        && !self.ports.iter().any(|o| o.port == a.port)
                    {
                        let config = p.config.clone();
                        self.ports.push(OpenPort { config, pid: id, url: a.url, port: a.port, open: false });
                    }
                    let mut host = None;
                    if let Some(run) = self.tests.run.as_mut().filter(|r| r.pid == Some(id)) {
                        run.output.push_str(&text);
                        run.output.push('\n');
                        if run.attach.is_some() {
                            host = testrun::testhost_pid(&text);
                        }
                    }
                    if let Some(host) = host {
                        self.attach_to_test_host(host);
                    }
                    let Some(p) = self.procs.get(&id) else { continue };
                    if let Some(problem) = problems::parse_line(&text, &cwd) {
                        let list = self.build_problems.entry(p.config.clone()).or_default();
                        list.push(problem);
                        problems::dedup(list);
                    }
                    let source: Arc<str> = p.config.as_str().into();
                    self.push_output(OutLine { source, text, err });
                }
                RunEvent::Exited { id, code } => {
                    self.ports.retain(|o| o.pid != id);
                    let Some(p) = self.procs.remove(&id) else { continue };
                    let code_text = code.map_or("—".to_string(), |c| c.to_string());
                    {
                        let (text, err) = if p.stopped {
                            ("stopped".to_string(), false)
                        } else if let Some(program) = missing_program(&p.command, &p.cwd, code) {
                            let hint = self.missing_program_hint(&program);
                            (format!("{} {code_text}. {hint}", "exited with code"), true)
                        } else {
                            (format!("{} {code_text}", "exited with code"), code != Some(0))
                        };
                        self.push_output(OutLine { source: p.config.as_str().into(), text, err });
                    }
                    if self.pending_debug.as_ref().is_some_and(|(pid, _, _)| *pid == id) {
                        finished_build = Some(code);
                    }
                    if self.tests.run.as_ref().is_some_and(|r| r.pid == Some(id)) {
                        self.finish_test_run(p.stopped);
                    }
                }
            }
        }
        self.check_ports();
        if self.run_open
            && self.run_view == RunView::Tests
            && self.tests.last_scan.is_none_or(|t| t.elapsed() >= TEST_SCAN_EVERY)
        {
            self.find_tests();
        }
        if let Some(name) = &self.restart
            && let Some(i) = self.configs.iter().position(|c| &c.name == name)
            && !self.is_config_or_members_running(i)
        {
            self.restart = None;
            self.run_config(i);
        }
        if let Some(code) = finished_build
            && let Some((_, config, adapter)) = self.pending_debug.take()
        {
            if code == Some(0) {
                self.launch_dotnet(config, adapter);
            } else {
                self.debug = None;
                self.bottom_tab = BottomTab::Problems;
                self.toast("Build failed — see Problems");
            }
        }

        while let Ok(ev) = self.lsp_rx.try_recv() {
            match ev {
                LspEvent::Diagnostics { path, problems } => {
                    if problems.is_empty() {
                        self.lsp_problems.remove(&path);
                    } else {
                        self.lsp_problems.insert(path, problems);
                    }
                }
                LspEvent::Log(_) => {}
                LspEvent::Exited => {
                    let dead: Vec<Family> = self
                        .lsp
                        .iter()
                        .filter(|(_, s)| matches!(s, LspSlot::Ready(c) if !c.is_alive()))
                        .map(|(f, _)| *f)
                        .collect();
                    for f in dead {
                        self.lsp.insert(f, LspSlot::Failed("language server stopped".into()));
                    }
                }
            }
        }

        while let Ok(job) = self.job_rx.try_recv() {
            self.handle_job(job);
        }
        while let Ok(ev) = self.debug_rx.try_recv() {
            self.handle_debug_event(ev);
        }
        self.sync_lsp();
    }

    fn handle_job(&mut self, job: Job) {
        match job {
            Job::Scanned { root, scan } => {
                if self.root.as_ref() == Some(&root) {
                    self.set_files(&root, scan);
                }
            }
            Job::LspStarted { family, result } => match result {
                Ok(client) => {
                    self.lsp.insert(family, LspSlot::Ready(client.clone()));
                    for i in 0..self.docs.len() {
                        if self.docs[i].lang.family() == family {
                            let d = &mut self.docs[i];
                            let _ = client.did_open(&d.path, d.lang.lsp_id(), d.text());
                            d.lsp_revision = d.revision;
                        }
                    }
                }
                Err(e) => {
                    self.lsp.insert(family, LspSlot::Failed(e));
                }
            },
            Job::List { kind, symbol, result, via } => {
                if let Some(list) = &mut self.list
                    && list.symbol == symbol
                    && list.kind == kind
                {
                    list.loading = false;
                    list.via = via;
                    match result {
                        Ok(items) => {
                            // A single definition: just go there.
                            if kind == ListKind::Definitions && items.len() == 1 {
                                let site = items[0].clone();
                                self.list = None;
                                self.open_file(&site.path, Some((site.line, site.column)));
                                return;
                            }
                            list.items = items;
                        }
                        Err(e) => list.error = Some(e),
                    }
                }
            }
            Job::Search { query, hits } => {
                self.search.hits = hits;
                self.search.searched = Some(query);
            }
            Job::Git(status) => self.git = status,
            Job::Tests { root, projects } => {
                self.tests.scanning = false;
                if self.root.as_ref() == Some(&root) {
                    self.tests.projects = projects;
                    self.tests.loaded = true;
                }
            }
            Job::PortsChecked(results) => {
                self.ports_checking = false;
                self.last_port_check = Instant::now();
                let mut ready = Vec::new();
                for (port, open) in results {
                    if let Some(o) = self.ports.iter_mut().find(|o| o.port == port) {
                        if open && !o.open && self.open_when_ready.remove(&o.config) {
                            ready.push(o.url.clone());
                        }
                        o.open = open;
                    }
                }
                for url in ready {
                    self.open_url(&url);
                }
            }
            Job::PortsBusy { index, busy } => {
                if busy.is_empty() {
                    self.run_config(index);
                } else {
                    let ports = busy
                        .into_iter()
                        .map(|p| (p, self.ports.iter().find(|o| o.port == p).map(|o| o.config.clone())))
                        .collect();
                    self.port_conflict = Some(PortConflict { index, ports });
                }
            }
            Job::DebugStarted { name, result } => match result {
                Ok(session) => {
                    if let Some(d) = &mut self.debug
                        && d.name == name
                    {
                        d.session = Some(session);
                        d.starting = false;
                        self.info("debug", format!("{} {name}", "Debugging"));
                    } else {
                        // Stopped while it was starting.
                        std::thread::spawn(move || session.stop());
                    }
                }
                Err(e) => {
                    self.error("debug", e);
                    if self.debug.as_ref().is_some_and(|d| d.name == name) {
                        self.debug = None;
                    }
                    if self.tests.run.as_ref().is_some_and(|r| r.debug && r.label == name) {
                        self.stop_tests();
                    }
                }
            },
            Job::Processes(list) => {
                if let Some(p) = &mut self.attach {
                    p.processes = Some(list);
                    p.selected = 0;
                }
            }
            Job::Frames { result } => match result {
                Ok(frames) => {
                    if let Some(d) = &mut self.debug {
                        d.frames = frames;
                        // The first frame with source the user owns.
                        let first =
                            d.frames.iter().position(|f| f.path.as_ref().is_some_and(|p| p.is_file())).unwrap_or(0);
                        self.select_frame(first);
                    }
                }
                Err(e) => self.error("debug", e),
            },
            Job::Formatted { path, revision, result, tool, then_save } => {
                self.formatted(path, revision, result, tool, then_save);
            }
            Job::Variables { path, result } => {
                let Some(d) = &mut self.debug else { return };
                let vars = match result {
                    Ok(v) => v,
                    Err(e) => {
                        self.error("debug", e);
                        return;
                    }
                };
                let nodes: Vec<VarNode> =
                    vars.into_iter().map(|var| VarNode { var, children: None, loading: false }).collect();
                if path.is_empty() {
                    d.scopes = nodes;
                    // Open the first (usually Locals) scope right away.
                    if !d.scopes.is_empty() {
                        self.expand_variable(vec![0]);
                    }
                } else if let Some(node) = node_at(&mut d.scopes, &path) {
                    node.children = Some(nodes);
                    node.loading = false;
                }
            }
        }
    }

    fn handle_debug_event(&mut self, ev: SessionEvent) {
        match ev {
            SessionEvent::Event { client, event } => match event {
                DapEvent::Output { category, output } => {
                    if category == "telemetry" {
                        return;
                    }
                    let name = self.debug.as_ref().map_or("debug".to_string(), |d| d.name.clone());
                    // Tests the debugger runs: their output is what Karma-less runners print around the report.
                    if let Some(run) = self.tests.run.as_mut().filter(|r| r.debug && r.pid.is_none()) {
                        run.output.push_str(&output);
                    }
                    for line in output.lines().filter(|l| !l.trim().is_empty()) {
                        let text = hutaca_runner::strip_ansi(line);
                        self.push_output(OutLine { source: name.as_str().into(), text, err: category == "stderr" });
                    }
                }
                DapEvent::Stopped { reason, thread_id, description, .. } => {
                    let Some(d) = &mut self.debug else { return };
                    let Some(session) = d.session.clone() else { return };
                    let thread_id = thread_id.unwrap_or(1);
                    d.stopped = Some(Stopped { client, thread_id, reason: description.unwrap_or(reason) });
                    d.frames.clear();
                    d.scopes.clear();
                    self.spawn_job(move || Job::Frames {
                        result: session.stack_trace(client, thread_id).map_err(|e| e.to_string()),
                    });
                }
                DapEvent::Continued { .. } => {
                    if let Some(d) = &mut self.debug {
                        d.stopped = None;
                        d.frames.clear();
                        d.scopes.clear();
                    }
                }
                DapEvent::Terminated if client == 0 => self.debug_ended(),
                _ => {}
            },
            SessionEvent::Launched => {}
            SessionEvent::Failed(e) => self.error("debug", e),
            SessionEvent::Ended => {
                if self.debug.as_ref().is_some_and(|d| d.session.as_ref().is_some_and(|s| !s.is_running())) {
                    if self.debugged_tests_by_debugger() {
                        self.finish_test_run(false);
                    }
                    self.debug = None;
                    self.info("debug", "Debug session ended");
                }
            }
        }
    }

    /// The tests running are run by the debugger session (Vitest, Jest): they end with it.
    fn debugged_tests_by_debugger(&self) -> bool {
        self.tests
            .run
            .as_ref()
            .is_some_and(|r| r.debug && r.pid.is_none() && self.debug.as_ref().is_some_and(|d| d.name == r.label))
    }

    /// The program being debugged ended (js-debug says so but keeps the connection open). Tests the
    /// debugger ran are over: read their report. A .NET test host ending leaves `dotnet test` to write
    /// its report and exit.
    fn debug_ended(&mut self) {
        if self.debugged_tests_by_debugger() {
            self.finish_test_run(false);
        }
        self.end_debug_session("Debug session ended");
        self.pending_debug = None;
    }

    // ----- Actions -------------------------------------------------------------

    pub fn apply_actions(&mut self) {
        let actions = std::mem::take(&mut self.actions);
        for a in actions {
            self.apply(a);
        }
    }

    pub fn apply(&mut self, action: Action) {
        if std::env::var_os("HUTACA_TRACE").is_some() {
            eprintln!("hutaca action: {action:?}");
        }
        match action {
            Action::OpenFile(p, goto) => self.open_file(&p, goto),
            Action::ActivateTab(i) => {
                if i < self.docs.len() {
                    self.active = Some(i);
                }
            }
            Action::CloseTab(i) => self.close_tab(i, false),
            Action::ForceCloseTab(i) => self.close_tab(i, true),
            Action::SelectConfig(i) => self.selected_config = i,
            Action::Run(i) => {
                self.selected_config = i;
                self.check_ports_then_run(i);
            }
            Action::RunAnyway(i) => {
                self.port_conflict = None;
                self.run_config(i);
            }
            Action::CancelRun => {
                if let Some(c) = self.port_conflict.take() {
                    for name in self.config_and_members(c.index).into_iter().map(|c| c.name) {
                        self.open_when_ready.remove(&name);
                    }
                }
            }
            Action::OpenUrl(url) => self.open_url(&url),
            Action::ToggleOpenBrowser => self.toggle_open_browser(),
            Action::SelectTest { path, id, line } => {
                self.tests.selected = Some((path.clone(), id));
                if let Some(line) = line {
                    self.open_file(&path, Some((line, 0)));
                }
            }
            Action::RunTests(scope) => self.run_tests(scope),
            Action::StopTests => self.stop_tests(),
            Action::RunTestAt(path, line) => {
                if let Some(id) = self.test_at(&path, line) {
                    self.tests.selected = Some((path.clone(), id.clone()));
                    self.run_tests(TestScope::Node { path, id });
                }
            }
            Action::DebugTests(scope) => {
                self.run_view = RunView::Debug;
                self.run_open = true;
                self.debug_tests(scope);
            }
            Action::DebugTestAt(path, line) => {
                if let Some(id) = self.test_at(&path, line) {
                    self.tests.selected = Some((path.clone(), id.clone()));
                    self.run_view = RunView::Debug;
                    self.run_open = true;
                    self.debug_tests(TestScope::Node { path, id });
                }
            }
            Action::PickProcess => self.pick_process(),
            Action::AttachTo(process) => self.attach_to(process),
            Action::ToggleTestRow(key) => {
                if !self.tests.collapsed.remove(&key) {
                    self.tests.collapsed.insert(key);
                }
            }
            Action::Debug(i) => {
                self.selected_config = i;
                self.run_view = RunView::Debug;
                self.run_open = true;
                self.start_debug(i);
            }
            Action::StopConfig(i) => self.stop_config(i),
            Action::Restart(i) => {
                if let Some(c) = self.configs.get(i) {
                    self.restart = Some(c.name.clone());
                    self.selected_config = i;
                    self.stop_config(i);
                }
            }
            Action::StopAll => self.stop_all(),
            Action::Continue => self.debug_continue(),
            a @ (Action::StepOver | Action::StepInto | Action::StepOut) => self.debug_step(&a),
            Action::Pause => self.debug_pause(),
            Action::ToggleBreakpoint(p, l) | Action::RemoveBreakpoint(p, l) => self.toggle_breakpoint(p, l),
            Action::Edited(p, old) => self.follow_edit(&p, &old),
            Action::Find => self.open_find(),
            Action::FindNext => self.find_step(true),
            Action::FindPrevious => self.find_step(false),
            Action::CloseFind => {
                self.find.open = false;
                self.find.replace_open = false;
                if let Some(d) = self.active.and_then(|i| self.docs.get_mut(i)) {
                    // Back to the editor, cursor where the last match was.
                    d.goto = Some(d.cursor);
                }
            }
            Action::ShowCallers => self.find_symbol(ListKind::Callers),
            Action::GoToDefinition => self.find_symbol(ListKind::Definitions),
            Action::OpenFolder(path) => {
                let text = path.to_string_lossy();
                let path = match (text.strip_prefix("~/"), hutaca_core::util::home_dir()) {
                    (Some(rest), Some(home)) => home.join(rest),
                    _ => path.clone(),
                };
                if path.is_dir() {
                    self.open_folder(path);
                } else {
                    let msg = "Not a folder: {p}";
                    self.toast(msg.replace("{p}", &path.display().to_string()));
                }
            }
            Action::OpenFolderDialog => {
                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                    self.open_folder(dir);
                }
            }
            Action::Reload => {
                self.rescan();
                self.refresh_git();
                self.netcoredbg = hutaca_dap::find_netcoredbg();
                self.js_debug = hutaca_dap::find_js_debug();
            }
            Action::EditLaunchFile => self.edit_launch_file(),
            Action::SelectFrame(i) => self.select_frame(i),
            Action::ExpandVariable(path) => self.expand_variable(path),
            Action::Search => self.run_search(),
            Action::ClearOutput => {
                if self.bottom_tab == BottomTab::Terminal {
                    if let Some(t) = self.terminals.get(self.active_terminal) {
                        t.term.clear();
                    }
                } else {
                    self.output.clear();
                }
            }
            Action::NewTerminal => self.new_terminal(),
            Action::CloseTerminal(i) => self.close_terminal(i),
            Action::RestartTerminal(i) => self.restart_terminal(i),
            Action::ActivateTerminal(i) => {
                self.active_terminal = i.min(self.terminals.len().saturating_sub(1));
                self.focus_terminal = true;
            }
            Action::SaveActive => {
                if let Some(i) = self.active {
                    self.save_or_format(i);
                }
            }
            Action::QuickOpen => self.quick_open = Some(QuickOpen { query: String::new(), selected: 0 }),
            Action::ShowBottom(tab) => {
                self.bottom_tab = tab;
                self.panel_open = true;
                if tab == BottomTab::Terminal {
                    if self.terminals.is_empty() {
                        self.new_terminal();
                    }
                    self.focus_terminal = true;
                }
            }
            Action::FindReplace => self.open_replace(),
            Action::ReplaceOne => self.replace_one(),
            Action::ReplaceAll => self.replace_all(),
            Action::GoToLine => {
                if self.active.is_some() {
                    self.goto_line = Some(String::new());
                }
            }
            Action::JumpTo(line, column) => {
                self.goto_line = None;
                self.jump_to(line, column);
            }
            Action::SaveAll => self.save_all(),
            Action::CloseOthers(keep) => self.close_many(|i, _| i != keep),
            Action::CloseToRight(from) => self.close_many(|i, _| i > from),
            Action::CloseSaved => self.close_many(|_, d| !d.is_dirty()),
            Action::Reveal(path) => self.reveal(&path),
            Action::NewFile(dir) => self.ask_name(PromptKind::NewFile, dir),
            Action::NewFolder(dir) => self.ask_name(PromptKind::NewFolder, dir),
            Action::Rename(path) => self.ask_name(PromptKind::Rename, path),
            Action::Delete(path) => self.confirm_delete = Some(path),
            Action::SubmitPrompt => self.submit_prompt(),
            Action::DeleteConfirmed(path) => {
                self.confirm_delete = None;
                self.delete_path(&path);
            }
            Action::ReloadFromDisk(i) => self.reload_from_disk(i),
            Action::OverwriteDisk(i) => self.save(i, true),
            Action::FormatDocument => {
                if let Some(i) = self.active {
                    self.format_doc(i, false);
                }
            }
            Action::ToggleFormatOnSave => self.toggle_format_on_save(),
            Action::CreateFormatConfig => self.create_format_config(),
            Action::EditSettings => self.edit_settings(),
            Action::CommandPalette => self.palette = Some(QuickOpen { query: String::new(), selected: 0 }),
            Action::ToggleSidebar => self.sidebar_open = !self.sidebar_open,
            Action::TogglePanel => self.panel_open = !self.panel_open,
            Action::ShowActivity(activity) => {
                self.activity = activity;
                self.sidebar_open = true;
                self.focus_search = activity == Activity::Search;
            }
            Action::ShowRunView(view) => {
                self.run_view = view;
                self.run_open = true;
            }
            Action::NextTab => self.switch_tab(true),
            Action::PreviousTab => self.switch_tab(false),
            Action::EditorCommand(c) => {
                if let Some(d) = self.active.and_then(|i| self.docs.get_mut(i)) {
                    d.pending_command = Some(c);
                }
            }
        }
    }

    fn edit_launch_file(&mut self) {
        let Some(root) = self.root.clone() else { return };
        let path = root.join(config::LAUNCH_FILE);
        if !path.exists()
            && let Err(e) = config::save(&root, &self.configs)
        {
            self.toast(e.to_string());
            return;
        }
        self.config_source = ConfigSource::LaunchFile;
        self.open_file(&path, Some((0, 0)));
        self.rescan();
    }

    pub fn run_search(&mut self) {
        let query = self.search.query.clone();
        if query.trim().is_empty() {
            return;
        }
        let files = self.files.clone();
        let case = self.search.case_sensitive;
        let read = self.reader();
        self.spawn_job(move || Job::Search {
            hits: hutaca_core::search::search(&files, &query, case, 2000, read),
            query,
        });
    }

    /// Problems for the Problems tab: build output, then language servers.
    pub fn has_errors(&self) -> bool {
        self.all_problems().iter().any(|p| matches!(p.severity, hutaca_core::Severity::Error))
    }

    pub fn all_problems(&self) -> Vec<&Problem> {
        let mut v: Vec<&Problem> =
            self.build_problems.values().flatten().chain(self.lsp_problems.values().flatten()).collect();
        problems::dedup_refs(&mut v);
        v.sort_by(|a, b| a.severity.cmp(&b.severity).then(a.path.cmp(&b.path)).then(a.line.cmp(&b.line)));
        v
    }

    pub fn problems_for(&self, path: &Path) -> Vec<&Problem> {
        self.build_problems
            .values()
            .flatten()
            .chain(self.lsp_problems.get(path).into_iter().flatten())
            .filter(|p| p.path == path)
            .collect()
    }

    pub fn on_focus_change(&mut self, focused: bool) {
        if focused && !self.focused {
            // Files may have changed outside (an AI agent, git): pick that up.
            self.rescan();
            self.refresh_git();
            self.check_disk();
        }
        self.focused = focused;
    }

    pub fn save_state(&self, storage: &mut dyn eframe::Storage) {
        let p = Persisted {
            root: self.root.clone(),
            selected_config: self.configs.get(self.selected_config).map(|c| c.name.clone()),
            breakpoints: self.breakpoints.iter().map(|(p, l)| (p.clone(), l.iter().copied().collect())).collect(),
            open_files: self.docs.iter().map(|d| d.path.clone()).collect(),
        };
        eframe::set_value(storage, STORAGE_KEY, &p);
    }

    pub fn shutdown(&mut self) {
        self.stop_all();
        self.terminals.clear();
        for slot in self.lsp.values() {
            if let LspSlot::Ready(c) = slot {
                c.shutdown();
            }
        }
    }
}

impl DebugState {
    fn starting(name: &str) -> Self {
        Self {
            session: None,
            name: name.to_string(),
            attached: false,
            starting: true,
            stopped: None,
            frames: Vec::new(),
            selected_frame: 0,
            scopes: Vec::new(),
        }
    }
}

/// `src/a.cs:18` → (`src/a.cs`, Some(18)).
/// What was typed in Go to line: `42` or `42:7` (1-based) → 0-based (line, column).
pub fn parse_line_col(text: &str) -> Option<(usize, usize)> {
    let mut parts = text.trim().splitn(2, [':', ',']);
    let line: usize = parts.next()?.trim().parse().ok()?;
    let column: usize = match parts.next() {
        Some(c) => c.trim().parse().ok()?,
        None => 1,
    };
    Some((line.saturating_sub(1), column.saturating_sub(1)))
}

pub fn split_line_suffix(arg: &str) -> (PathBuf, Option<usize>) {
    if let Some((path, line)) = arg.rsplit_once(':')
        && let Ok(n) = line.parse::<usize>()
        && !path.is_empty()
    {
        return (PathBuf::from(path), Some(n));
    }
    (PathBuf::from(arg), None)
}

pub fn node_at<'a>(nodes: &'a mut [VarNode], path: &[usize]) -> Option<&'a mut VarNode> {
    let (first, rest) = path.split_first()?;
    let node = nodes.get_mut(*first)?;
    if rest.is_empty() { Some(node) } else { node_at(node.children.as_mut()?, rest) }
}

/// Waits until something listens on the URL's host and port.
/// The program a failed command couldn't start, if that is why it failed.
/// Unix shells exit with 127. `cmd /C` exits with 1 and a message in the
/// system's language, so on Windows the program is looked up on the PATH the
/// command ran with.
fn missing_program(command: &str, cwd: &Path, code: Option<i32>) -> Option<String> {
    let program = command.split_whitespace().next()?.trim_matches('"').to_string();
    let missing = match code {
        Some(127) => true,
        Some(0) | None => false,
        Some(_) => {
            // cmd's own commands aren't files on the PATH.
            const CMD_BUILTINS: &[&str] = &[
                "assoc", "call", "cd", "chdir", "cls", "copy", "date", "del", "dir", "echo", "erase", "exit", "for",
                "ftype", "goto", "if", "md", "mkdir", "mklink", "move", "path", "pause", "popd", "prompt", "pushd",
                "rd", "rem", "ren", "rename", "rmdir", "set", "setlocal", "shift", "start", "time", "title", "type",
                "ver", "verify", "vol",
            ];
            cfg!(windows)
                && !CMD_BUILTINS.contains(&program.to_ascii_lowercase().as_str())
                && hutaca_core::util::which_in(&program, &hutaca_runner::path_for(cwd)).is_none()
        }
    };
    missing.then_some(program)
}

/// The item `id` among `items` and their children.
fn find_item<'a>(items: &'a [TestItem], id: &str) -> Option<&'a TestItem> {
    items.iter().find_map(|i| if i.id == id { Some(i) } else { find_item(&i.children, id) })
}

fn same_file(a: &Path, b: &Path) -> bool {
    a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(x), Ok(y)) if x == y)
}

/// Opens `url` with the system's handler for web pages.
#[cfg(not(test))]
fn open_in_browser(url: &str) -> std::io::Result<()> {
    use std::process::{Command, Stdio};
    let mut cmd = if cfg!(target_os = "macos") {
        Command::new("open")
    } else if cfg!(windows) {
        // Not `cmd /C start`: `&` in a query string would end the command.
        let mut c = Command::new("rundll32");
        c.arg("url.dll,FileProtocolHandler");
        c
    } else {
        Command::new("xdg-open")
    };
    cmd.arg(url).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map(drop)
}

fn wait_for_url(url: &str, within: Duration) -> bool {
    let rest = url.split("://").nth(1).unwrap_or(url);
    let host_port = rest.split('/').next().unwrap_or(rest);
    let (host, port) = match host_port.rsplit_once(':') {
        Some((h, p)) => (h.to_string(), p.parse().unwrap_or(80)),
        None => (host_port.to_string(), if url.starts_with("https") { 443 } else { 80 }),
    };
    let local = matches!(host.as_str(), "localhost" | "127.0.0.1" | "[::1]");
    let start = Instant::now();
    while start.elapsed() < within {
        // `localhost` may be served on IPv6 only (Vite on recent Node).
        if local && ports::is_listening(port) {
            return true;
        }
        if !local
            && let Ok(mut addrs) = std::net::ToSocketAddrs::to_socket_addrs(&(host.as_str(), port))
            && let Some(addr) = addrs.next()
            && std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(500)).is_ok()
        {
            return true;
        }
        std::thread::sleep(Duration::from_millis(400));
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/onetech").canonicalize().unwrap()
    }

    fn app() -> HutacaApp {
        let mut app = HutacaApp::with_waker(Arc::new(|| {}));
        app.open_folder(example());
        app
    }

    /// Polls until `done` or 10 s.
    fn wait(app: &mut HutacaApp, done: impl Fn(&HutacaApp) -> bool) {
        let start = Instant::now();
        while !done(app) {
            assert!(start.elapsed() < Duration::from_secs(10), "timed out");
            std::thread::sleep(Duration::from_millis(20));
            app.poll();
        }
    }

    #[test]
    fn opens_the_example_like_the_mock_up() {
        let app = app();
        let names: Vec<_> = app.configs.iter().map(|c| (c.name.as_str(), c.kind.label())).collect();
        assert_eq!(
            names,
            vec![("OneApi", ".NET"), ("web-admin", "Angular"), ("web-shop", "React"), ("Full stack", "Compound")]
        );
        assert_eq!(app.workspace_name(), "onetech");
        assert!(app.rel_files.contains(&"backend/OneApi/Controllers/OrdersController.cs".to_string()));
    }

    #[test]
    fn ctrl_f12_lists_callers() {
        let mut app = app();
        let file = example().join("backend/OneApi/Controllers/OrdersController.cs");
        app.open_file(&file, None);
        let line = app.docs[0].text().lines().position(|l| l.contains("Task<IActionResult> GetOrders(")).unwrap();
        let col = app.docs[0].line_text(line).find("GetOrders").unwrap() + 3;
        app.docs[0].cursor = (line, col);
        app.apply(Action::ShowCallers);
        wait(&mut app, |a| a.list.as_ref().is_some_and(|l| !l.loading));
        let list = app.list.as_ref().unwrap();
        assert_eq!(list.symbol, "GetOrders");
        assert_eq!(list.items.len(), 1, "{:?}", list.items);
        assert_eq!(list.items[0].caller.split(' ').next(), Some("Latest"));
    }

    #[test]
    fn f12_jumps_to_a_single_definition() {
        let mut app = app();
        let file = example().join("web-admin/src/app/orders/orders.component.ts");
        app.open_file(&file, None);
        let line = app.docs[0].text().lines().position(|l| l.contains("this.load();")).unwrap();
        app.docs[0].cursor = (line, app.docs[0].line_text(line).find("load").unwrap());
        app.apply(Action::GoToDefinition);
        wait(&mut app, |a| a.list.is_none() && a.docs[0].goto.is_some());
        let def = app.docs[0].text().lines().position(|l| l.trim_start().starts_with("load()")).unwrap();
        assert_eq!(app.docs[0].goto.map(|g| g.0), Some(def));
    }

    #[test]
    fn breakpoints_toggle_and_persist_per_file() {
        let mut app = app();
        let file = example().join("backend/OneApi/Program.cs");
        app.apply(Action::ToggleBreakpoint(file.clone(), 3));
        app.apply(Action::ToggleBreakpoint(file.clone(), 5));
        assert_eq!(app.breakpoint_lines().get(&file), Some(&vec![3, 5]));
        app.apply(Action::ToggleBreakpoint(file.clone(), 3));
        app.apply(Action::RemoveBreakpoint(file.clone(), 5));
        assert!(app.breakpoints.is_empty());
    }

    #[test]
    fn breakpoints_follow_inserted_lines() {
        let mut app = app();
        let file = example().join("backend/OneApi/Program.cs");
        app.open_file(&file, None);
        app.apply(Action::ToggleBreakpoint(file.clone(), 0));
        app.apply(Action::ToggleBreakpoint(file.clone(), 3));
        let old = app.docs[0].text().to_string();
        let at = app.docs[0].text().find('\n').unwrap() + 1;
        let mut new = old.clone();
        new.insert_str(at, "// one\n// two\n");
        app.docs[0].set_text(new);
        app.apply(Action::Edited(file.clone(), old));
        assert_eq!(app.breakpoint_lines().get(&file), Some(&vec![0, 5]));
    }

    #[test]
    fn problems_follow_edits_until_reported_again() {
        let mut app = app();
        let file = example().join("backend/OneApi/Program.cs");
        app.open_file(&file, None);
        let problem = |line, column| Problem {
            severity: hutaca_core::Severity::Error,
            path: file.clone(),
            line,
            column,
            code: "CS0103".into(),
            message: "The name does not exist".into(),
            source: "csharp".into(),
        };
        app.lsp_problems.insert(file.clone(), vec![problem(3, 2)]);
        app.build_problems.insert("build".into(), vec![problem(0, 0)]);
        let old = app.docs[0].text().to_string();
        let at = app.docs[0].text().find('\n').unwrap() + 1;
        let mut new = old.clone();
        new.insert_str(at, "// one\n// two\n");
        app.docs[0].set_text(new);
        app.apply(Action::Edited(file.clone(), old));
        let lsp = &app.lsp_problems[&file][0];
        assert_eq!((lsp.line, lsp.column), (5, 2));
        let build = &app.build_problems["build"][0];
        assert_eq!((build.line, build.column), (0, 0), "above the edit");
    }

    #[test]
    fn find_in_file_cycles_through_matches() {
        let mut app = app();
        let file = example().join("backend/OneApi/Controllers/OrdersController.cs");
        app.open_file(&file, None);
        let line = app.docs[0].text().lines().position(|l| l.contains("Latest(")).unwrap();
        let col = app.docs[0].line_text(line).find("GetOrders").unwrap();
        app.docs[0].cursor = (line, col + 2);
        app.apply(Action::Find);
        assert!(app.find.open);
        assert_eq!(app.find.query, "GetOrders", "starts with the word under the cursor");
        assert_eq!(app.find.matches.len(), 2);
        // The first match at or after the cursor is the call on the Latest line.
        assert_eq!(app.find.current, Some(1));
        assert_eq!(app.docs[0].goto.map(|g| g.0), Some(line));
        app.apply(Action::FindNext);
        assert_eq!(app.find.current, Some(0), "wraps around");
        app.apply(Action::FindPrevious);
        assert_eq!(app.find.current, Some(1));
        app.find.query = "getorders".into();
        app.find.case_sensitive = true;
        app.refresh_find();
        assert!(app.find.matches.is_empty());
        app.apply(Action::CloseFind);
        assert!(!app.find.open);
    }

    #[test]
    fn terminal_runs_a_real_shell_in_the_workspace() {
        let mut app = app();
        app.apply(Action::ShowBottom(BottomTab::Terminal));
        assert_eq!(app.terminals.len(), 1, "opening the panel starts a shell");
        let t = &app.terminals[0].term;
        let cmd = if cfg!(windows) { "Write-Output \"hutaca-$(40+2)\"\r" } else { "echo hutaca-$((40+2)); pwd\r" };
        t.write(cmd.as_bytes()).unwrap();
        let start = Instant::now();
        while !t.screen(|s| s.contents()).contains("hutaca-42") {
            assert!(start.elapsed() < Duration::from_secs(15), "{}", t.screen(|s| s.contents()));
            std::thread::sleep(Duration::from_millis(30));
        }
        if cfg!(unix) {
            assert!(t.screen(|s| s.contents()).contains("onetech"), "starts in the workspace folder");
        }
        app.apply(Action::NewTerminal);
        assert_eq!((app.terminals.len(), app.active_terminal), (2, 1));
        app.apply(Action::CloseTerminal(0));
        assert_eq!((app.terminals.len(), app.active_terminal), (1, 0));
    }

    #[test]
    fn run_streams_output_and_parses_problems() {
        let mut app = app();
        let script = if cfg!(windows) {
            "echo Controllers\\OrdersController.cs(25,13): error CS0103: The name 'x' does not exist"
        } else {
            "echo 'Controllers/OrdersController.cs(25,13): error CS0103: The name x does not exist'"
        };
        app.configs.push(RunConfig {
            name: "check".into(),
            kind: ConfigKind::Custom,
            command: script.into(),
            cwd: "backend/OneApi".into(),
            env: BTreeMap::new(),
            members: Vec::new(),
            debug: None,
        });
        let i = app.configs.len() - 1;
        app.apply(Action::Run(i));
        assert!(app.is_config_running("check"));
        wait(&mut app, |a| !a.is_config_running("check"));
        assert!(app.output.iter().any(|l| l.text.contains("CS0103")));
        let problems = app.all_problems();
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].line, 24);
        assert!(problems[0].path.ends_with("Controllers/OrdersController.cs"));
    }

    fn custom(app: &mut HutacaApp, name: &str, command: &str) -> usize {
        app.configs.push(RunConfig {
            name: name.into(),
            kind: ConfigKind::Custom,
            command: command.into(),
            cwd: ".".into(),
            env: BTreeMap::new(),
            members: Vec::new(),
            debug: None,
        });
        app.configs.len() - 1
    }

    #[test]
    fn running_one_configuration_keeps_the_others_problems() {
        let mut app = app();
        let a = custom(&mut app, "a", "echo src/app/x.ts:3:5 - error TS2304: Cannot find name 'y'.");
        let b = custom(&mut app, "b", "echo ok");
        app.apply(Action::Run(a));
        wait(&mut app, |s| !s.is_config_running("a"));
        assert_eq!(app.all_problems().len(), 1);
        // Both run from the workspace root; b's run must not clear a's errors.
        app.apply(Action::Run(b));
        wait(&mut app, |s| !s.is_config_running("b"));
        assert_eq!(app.all_problems().len(), 1);
        // Running a again replaces its own.
        app.apply(Action::Run(a));
        wait(&mut app, |s| !s.is_config_running("a"));
        assert_eq!(app.all_problems().len(), 1);
    }

    #[test]
    fn a_stopped_run_is_not_a_failure() {
        let mut app = app();
        let cmd = if cfg!(windows) { "echo up& ping -n 30 127.0.0.1 >NUL" } else { "echo up; sleep 30" };
        let i = custom(&mut app, "slow", cmd);
        app.apply(Action::Run(i));
        wait(&mut app, |s| s.output.iter().any(|l| l.text.trim() == "up"));
        app.apply(Action::StopConfig(i));
        wait(&mut app, |s| !s.is_config_running("slow"));
        let last = app.output.back().unwrap();
        assert_eq!(last.text, "stopped");
        assert!(!last.err);
    }

    /// Runs `print`, then sleeps: an app that says where it listens.
    fn announcer(print: &str) -> String {
        if cfg!(windows) {
            format!("echo {print}& ping -n 30 127.0.0.1 >NUL")
        } else {
            format!("echo '{print}'; sleep 30")
        }
    }

    #[test]
    fn the_ports_view_lists_what_running_apps_listen_on() {
        let mut app = app();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let url = format!("http://localhost:{port}");
        let i = custom(&mut app, "api", &announcer(&format!("Now listening on: {url}")));
        app.open_when_ready.insert("api".into());
        app.apply(Action::Run(i));
        wait(&mut app, |s| s.ports.first().is_some_and(|p| p.open));
        assert_eq!(app.ports.len(), 1);
        assert_eq!(
            (app.ports[0].url.as_str(), app.ports[0].port, app.ports[0].config.as_str()),
            (url.as_str(), port, "api")
        );
        assert_eq!(app.opened_urls, vec![url.clone()], "opened once it answered");
        app.apply(Action::StopConfig(i));
        wait(&mut app, |s| !s.is_config_running("api"));
        assert!(app.ports.is_empty());
        assert_eq!(app.opened_urls.len(), 1);
    }

    #[test]
    fn a_taken_port_is_asked_about_before_running() {
        let mut app = app();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let cmd = format!("echo serving --port {port}");
        let i = custom(&mut app, "web", &cmd);
        app.apply(Action::Run(i));
        wait(&mut app, |s| s.port_conflict.is_some());
        assert_eq!(app.port_conflict, Some(PortConflict { index: i, ports: vec![(port, None)] }));
        assert!(!app.is_config_running("web"), "nothing started before the answer");
        app.apply(Action::CancelRun);
        assert!(app.port_conflict.is_none());
        assert!(!app.is_config_running("web"));
        app.apply(Action::Run(i));
        wait(&mut app, |s| s.port_conflict.is_some());
        app.apply(Action::RunAnyway(i));
        assert!(app.port_conflict.is_none());
        wait(&mut app, |s| s.output.iter().any(|l| l.text.contains("serving")));
        // A free port runs straight away.
        drop(listener);
        wait(&mut app, |s| !s.is_config_running("web"));
        app.apply(Action::Run(i));
        wait(&mut app, |s| s.is_config_running("web") || s.port_conflict.is_some());
        assert!(app.port_conflict.is_none());
    }

    #[test]
    fn a_missing_program_says_what_to_install() {
        let mut app = app();
        let i = custom(&mut app, "tool", "hutaca-no-such-tool --version");
        app.apply(Action::Run(i));
        wait(&mut app, |s| !s.is_config_running("tool"));
        let last = app.output.back().unwrap();
        assert!(last.err);
        assert!(last.text.contains("hutaca-no-such-tool isn't on PATH"), "{}", last.text);
        assert!(app.missing_program_hint("ng").contains("npm install"));
        assert!(app.missing_program_hint("dotnet").contains(".NET SDK"));
    }

    #[test]
    fn missing_programs_are_recognised() {
        let cwd = example();
        assert_eq!(missing_program("hutaca-no-such-tool -v", &cwd, Some(127)).as_deref(), Some("hutaca-no-such-tool"));
        assert_eq!(missing_program("hutaca-no-such-tool", &cwd, Some(0)), None);
        assert_eq!(missing_program("echo hi", &cwd, Some(1)), None, "a shell builtin that failed");
        // cmd /C reports an unknown program with exit code 1.
        let windows = missing_program("hutaca-no-such-tool", &cwd, Some(1));
        assert_eq!(windows.is_some(), cfg!(windows));
    }

    #[test]
    fn keywords_are_not_looked_up() {
        let mut app = app();
        let file = example().join("backend/OneApi/Controllers/OrdersController.cs");
        app.open_file(&file, None);
        let line = app.docs[0].text().lines().position(|l| l.contains("var orders")).unwrap();
        let col = app.docs[0].line_text(line).find("var").unwrap();
        app.docs[0].cursor = (line, col);
        app.apply(Action::GoToDefinition);
        assert!(app.list.is_none());
        assert!(app.status.as_ref().is_some_and(|(t, _)| t.contains("keyword")));
    }

    #[test]
    fn dirty_tabs_ask_before_closing() {
        let mut app = app();
        app.open_file(&example().join("README.md"), None);
        let text = format!("{}x", app.docs[0].text());
        app.docs[0].set_text(text);
        app.apply(Action::CloseTab(0));
        assert_eq!(app.confirm_close, Some(0));
        app.apply(Action::ForceCloseTab(0));
        assert!(app.docs.is_empty());
        assert_eq!(app.active, None);
    }

    /// An app on a fresh folder holding `files` (path, text).
    fn scratch(files: &[(&str, &str)]) -> (tempfile::TempDir, HutacaApp) {
        let dir = tempfile::tempdir().unwrap();
        for (path, text) in files {
            let p = dir.path().join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        let mut app = HutacaApp::with_waker(Arc::new(|| {}));
        app.open_folder(dir.path().to_path_buf());
        (dir, app)
    }

    fn root(app: &HutacaApp) -> PathBuf {
        app.root.clone().unwrap()
    }

    fn labels(app: &HutacaApp) -> Vec<String> {
        crate::ui::test_rows(app).iter().map(|r| format!("{}{} [{}]", "  ".repeat(r.depth), r.label, r.meta)).collect()
    }

    #[test]
    fn the_test_explorer_shows_the_example_tests() {
        let mut app = app();
        wait(&mut app, |a| a.tests.loaded);
        assert_eq!(
            labels(&app),
            vec![
                "OneApi.Tests [.NET · 7 tests]",
                "  OrderDtoTests [1]",
                "    Orders_with_the_same_values_are_equal []",
                "  OrderTotalsTests [6]",
                "    Empty_order_costs_nothing []",
                "    Line_is_quantity_times_price []",
                "    Sum rounds half away from zero []",
                "    Vat_rate_from_settings [skipped]",
                "    WithVat [2]",
                "      Adds_ten_percent []",
                "      Rounds_to_whole_dong []",
                "web-admin [Karma · 2 tests]",
                "  src/app/orders/orders.api.spec.ts [2]",
                "    OrdersApi [2]",
                "      gets the orders of a distributor []",
                "      pages through long lists [skipped]",
                "web-shop [Vitest · 5 tests]",
                "  src/cart.test.ts [5]",
                "    cart [4]",
                "      is empty at first []",
                "      adds price times quantity []",
                "      discount [2]",
                "        %i less %i%% is %i [each]",
                "        caps at 50% [skipped]",
                "    a single line is its own total []",
            ]
        );

        // Filter by runner and words; groups on the way stay.
        app.tests.filter = "@vitest discount".into();
        assert_eq!(
            labels(&app),
            vec![
                "web-shop [Vitest · 2 tests]",
                "  src/cart.test.ts [2]",
                "    cart [2]",
                "      discount [2]",
                "        %i less %i%% is %i [each]",
                "        caps at 50% [skipped]",
            ]
        );
        app.tests.filter = "@failed".into();
        assert!(labels(&app).is_empty(), "nothing has failed yet");
        app.tests.filter.clear();

        // Folding a project hides its rows.
        let rows = crate::ui::test_rows(&app);
        let crate::ui::RowTarget::Fold(key) = rows[0].target.clone() else { panic!() };
        app.apply(Action::ToggleTestRow(key.clone()));
        assert_eq!(
            labels(&app)[..2],
            ["OneApi.Tests [.NET · 7 tests]".to_string(), "web-admin [Karma · 2 tests]".into()]
        );
        app.apply(Action::ToggleTestRow(key));

        // Choosing a test opens its file at its line.
        let row = crate::ui::test_rows(&app).into_iter().find(|r| r.label == "Adds_ten_percent").unwrap();
        let crate::ui::RowTarget::Test { path, id, line } = row.target else { panic!() };
        app.apply(Action::SelectTest { path: path.clone(), id: id.clone(), line: Some(line) });
        let doc = app.active_doc().unwrap();
        assert!(doc.path.ends_with("OneApi.Tests/OrderTotalsTests.cs"));
        assert_eq!(doc.goto, Some((35, 0)));
        assert_eq!(
            app.tests.selected,
            Some((doc.path.clone(), "OneApi.Tests.OrderTotalsTests+WithVat.Adds_ten_percent".into()))
        );
    }

    #[test]
    fn runs_tests_and_shows_what_the_report_says() {
        let (dir, mut app) = scratch(&[
            ("shop/package.json", r#"{"devDependencies":{"vitest":"^3.0.0"}}"#),
            (
                "shop/a.test.ts",
                "describe('g', () => {\n  it('ok', () => {});\n  it('bad', () => { throw new Error('nope'); });\n  \
                 it.each([1, 2])('n %i', () => {});\n  it.skip('later', () => {});\n});\n",
            ),
        ]);
        wait(&mut app, |a| a.tests.loaded);
        let file = root(&app).join("shop/a.test.ts");
        // The report Vitest would write.
        let a = |title: &str, status: &str, failure: &str| {
            serde_json::json!({"ancestorTitles": ["g"], "title": title, "status": status, "duration": 3.0,
                "failureMessages": if failure.is_empty() { vec![] } else { vec![failure.to_string()] }})
        };
        let report = serde_json::json!({"testResults": [{"name": file.to_string_lossy(), "status": "failed", "message": "",
        "assertionResults": [
            a("ok", "passed", ""),
            a("bad", "failed", &format!("Error: nope\n    at {}:3:28\n    at node_modules/x.js:1:1", file.display())),
            a("n 1", "passed", ""),
            a("n 2", "failed", "AssertionError: expected 2 to be 1"),
            a("later", "skipped", ""),
        ]}]});
        let saved = dir.path().join("report.json");
        std::fs::write(&saved, report.to_string()).unwrap();
        app.tests.fake_command = Some(if cfg!(windows) {
            format!("copy /Y \"{}\" \"{{report}}\" >NUL", saved.display())
        } else {
            format!("cp '{}' '{{report}}'", saved.display())
        });

        app.apply(Action::RunTests(TestScope::All));
        assert!(app.tests.is_pending(&file, "g > ok"));
        wait(&mut app, |a| a.tests.run.is_none());
        assert_eq!(app.tests.error, None);
        let outcome = |app: &HutacaApp, id: &str| app.tests.outcome(&file, id);
        assert_eq!(outcome(&app, "g > ok"), Some(Outcome::Passed));
        assert_eq!(outcome(&app, "g > bad"), Some(Outcome::Failed));
        assert_eq!(outcome(&app, "g > n %i"), Some(Outcome::Failed), "one row of the each failed");
        assert_eq!(outcome(&app, "g > later"), Some(Outcome::Skipped));
        assert_eq!(app.tests.counts(), (1, 2, 1));
        let bad = &app.tests.results[&(file.clone(), "g > bad".to_string())];
        assert_eq!(bad.runs[0].message.as_deref(), Some("Error: nope"));
        assert_eq!(bad.runs[0].location, Some((file.clone(), 2)));
        assert_eq!(app.tests.results[&(file.clone(), "g > n %i".to_string())].runs.len(), 2);

        // The tree and the gutter show it.
        let rows = crate::ui::test_rows(&app);
        let status = |label: &str| rows.iter().find(|r| r.label == label).unwrap().status;
        use crate::ui::RowStatus;
        assert_eq!(
            (status("shop"), status("g"), status("ok"), status("later")),
            (RowStatus::Failed, RowStatus::Failed, RowStatus::Passed, RowStatus::Skipped)
        );
        let marks = app.test_marks(&file);
        assert_eq!(marks.get(&1), Some(&RowStatus::Passed));
        assert_eq!(marks.get(&2), Some(&RowStatus::Failed));
        app.tests.filter = "@failed".into();
        let failed: Vec<String> = crate::ui::test_rows(&app)
            .iter()
            .filter(|r| r.style == crate::ui::RowStyle::Test)
            .map(|r| r.label.clone())
            .collect();
        assert_eq!(failed, vec!["bad", "n %i"]);
        app.tests.filter.clear();

        // Run failed: only those two are run again; the others keep their results.
        app.apply(Action::RunTests(TestScope::Failed));
        assert!(app.tests.is_pending(&file, "g > bad") && !app.tests.is_pending(&file, "g > ok"));
        wait(&mut app, |a| a.tests.run.is_none());
        assert_eq!(app.tests.counts(), (1, 2, 1));

        // The gutter's mark runs the test at its line.
        app.apply(Action::RunTestAt(file.clone(), 1));
        assert_eq!(app.tests.selected, Some((file.clone(), "g > ok".to_string())));
        assert!(app.tests.is_pending(&file, "g > ok"));
        wait(&mut app, |a| a.tests.run.is_none());
        assert_eq!(outcome(&app, "g > ok"), Some(Outcome::Passed));
    }

    #[test]
    fn a_test_build_that_fails_says_so_and_fills_problems() {
        let (_dir, mut app) = scratch(&[
            (
                "T/T.csproj",
                r#"<Project Sdk="Microsoft.NET.Sdk"><ItemGroup><PackageReference Include="Microsoft.NET.Test.Sdk" Version="17.11.1" /></ItemGroup></Project>"#,
            ),
            ("T/ATests.cs", "namespace T;\npublic class ATests\n{\n    [Fact] public void A() { }\n}\n"),
        ]);
        wait(&mut app, |a| a.tests.loaded);
        let cs = root(&app).join("T/ATests.cs");
        let line = format!("{}(4,12): error CS1002: ; expected [T.csproj]", cs.display());
        app.tests.fake_command =
            Some(if cfg!(windows) { format!("echo {line}& exit /b 1") } else { format!("echo '{line}'; exit 1") });
        app.apply(Action::RunTests(TestScope::All));
        wait(&mut app, |a| a.tests.run.is_none());
        assert_eq!(app.tests.error.as_deref(), Some("T: the build failed (1 problem, see Problems)"));
        assert!(app.tests.results.is_empty());
        let problems = app.all_problems();
        assert_eq!(problems.len(), 1);
        assert_eq!((problems[0].line, problems[0].path.clone()), (3, cs));
    }

    #[test]
    fn the_test_explorer_follows_file_changes() {
        let (_dir, mut app) = scratch(&[
            ("shop/package.json", r#"{"devDependencies":{"vitest":"^3.0.0"}}"#),
            ("shop/a.test.ts", "it('one', () => {});\n"),
        ]);
        wait(&mut app, |a| a.tests.loaded);
        assert_eq!(labels(&app), vec!["shop [Vitest · 1 test]", "  a.test.ts [1]", "    one []"]);
        // Saved in Hutaca: looked at again at once.
        let file = root(&app).join("shop/a.test.ts");
        app.open_file(&file, None);
        app.docs[0].set_text("it('one', () => {});\nit('two', () => {});\n".into());
        app.save(0, false);
        wait(&mut app, |a| a.tests.projects.first().is_some_and(|p| p.count() == 2));
        // Changed outside while the Test Explorer shows: picked up within a few seconds.
        app.run_open = true;
        app.run_view = RunView::Tests;
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(&file, "describe('g', () => { it('x', () => {}); it('y', () => {}); it('z', () => {}); });\n")
            .unwrap();
        let start = Instant::now();
        while app.tests.projects[0].count() != 3 {
            assert!(start.elapsed() < Duration::from_secs(10), "timed out");
            std::thread::sleep(Duration::from_millis(50));
            app.poll();
        }
        assert_eq!(labels(&app)[2], "    g [3]");
    }

    #[test]
    fn open_files_follow_the_disk() {
        let (_dir, mut app) = scratch(&[("A.cs", "a\nb\nc\n")]);
        let file = root(&app).join("A.cs");
        app.open_file(&file, None);
        app.apply(Action::ToggleBreakpoint(file.clone(), 2));

        // Changed outside while the tab has no edits: it reloads, breakpoints follow.
        std::fs::write(&file, "new\na\nb\nc\n").unwrap();
        app.check_disk();
        assert_eq!(app.docs[0].text(), "new\na\nb\nc\n");
        assert!(!app.docs[0].is_dirty());
        assert_eq!(app.breakpoints[&file].iter().copied().collect::<Vec<_>>(), vec![3]);
        app.check_disk();
        assert_eq!(app.docs[0].conflict, None, "a change is reported once");

        // Changed outside while the tab has edits: marked, and Ctrl+S doesn't write over it.
        app.edit_doc(0, "mine\n".into());
        std::fs::write(&file, "theirs, longer\n").unwrap();
        app.check_disk();
        assert_eq!(app.docs[0].conflict, Some(Conflict::Changed));
        assert_eq!(app.docs[0].text(), "mine\n");
        app.apply(Action::SaveActive);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "theirs, longer\n");
        app.apply(Action::OverwriteDisk(0));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "mine\n");
        assert_eq!(app.docs[0].conflict, None);
        assert!(!app.docs[0].is_dirty());

        // Reload drops the tab's edits.
        app.edit_doc(0, "edit\n".into());
        std::fs::write(&file, "disk text\n").unwrap();
        app.check_disk();
        app.apply(Action::ReloadFromDisk(0));
        assert_eq!(app.docs[0].text(), "disk text\n");
        assert_eq!(app.docs[0].conflict, None);

        // Deleted outside: marked; saving writes it again.
        std::fs::remove_file(&file).unwrap();
        app.check_disk();
        assert_eq!(app.docs[0].conflict, Some(Conflict::Deleted));
        app.apply(Action::SaveActive);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "disk text\n");
        assert_eq!(app.docs[0].conflict, None);

        // The same text written outside (the agent saved what the tab has): nothing to do.
        app.edit_doc(0, "same\n".into());
        std::fs::write(&file, "same\n").unwrap();
        app.check_disk();
        assert_eq!(app.docs[0].conflict, None);
        assert!(!app.docs[0].is_dirty());
    }

    #[test]
    fn replace_in_file() {
        let (_dir, mut app) = scratch(&[("a.ts", "order(); Order();\norder();\n")]);
        let file = root(&app).join("a.ts");
        app.open_file(&file, None);
        app.apply(Action::FindReplace);
        assert!(app.find.open && app.find.replace_open);
        app.find.query = "order".into();
        app.find.replace = "orders".into();
        app.refresh_find();
        assert_eq!(app.find.matches.len(), 3);
        app.apply(Action::ReplaceOne);
        assert_eq!(app.docs[0].text(), "orders(); Order();\norder();\n");
        assert_eq!(app.find.current, Some(1), "on to the next match, not the replaced text");
        app.find.case_sensitive = true;
        app.apply(Action::ReplaceAll);
        assert_eq!(app.docs[0].text(), "orderss(); Order();\norders();\n");
        assert!(app.docs[0].is_dirty());
        app.apply(Action::CloseFind);
        assert!(!app.find.replace_open);
    }

    #[test]
    fn explorer_creates_renames_and_deletes() {
        let (_dir, mut app) = scratch(&[("src/a.ts", "x\n"), ("other.ts", "")]);
        let root = root(&app);

        app.apply(Action::NewFile(root.join("src")));
        app.prompt.as_mut().unwrap().text = "app/b.ts".into();
        app.apply(Action::SubmitPrompt);
        let b = root.join("src/app/b.ts");
        assert!(b.is_file() && app.prompt.is_none());
        assert_eq!(app.active_doc().unwrap().path, b, "the new file opens");
        assert!(app.expanded.contains(&root.join("src/app")));
        wait(&mut app, |a| a.rel_files.contains(&"src/app/b.ts".to_string()));

        app.apply(Action::NewFolder(root.clone()));
        app.prompt.as_mut().unwrap().text = "empty".into();
        app.apply(Action::SubmitPrompt);
        wait(&mut app, |a| a.tree.as_ref().unwrap().children.iter().any(|c| c.name == "empty" && c.is_dir));

        // A name taken: the prompt stays open with the reason.
        app.apply(Action::Rename(root.join("src")));
        assert_eq!(app.prompt.as_ref().unwrap().text, "src");
        app.prompt.as_mut().unwrap().text = "empty".into();
        app.apply(Action::SubmitPrompt);
        assert_eq!(app.prompt.as_ref().unwrap().error.as_deref(), Some("empty already exists"));

        // Renaming a folder moves its open tabs and breakpoints along.
        app.open_file(&root.join("src/a.ts"), None);
        app.apply(Action::ToggleBreakpoint(root.join("src/a.ts"), 0));
        app.prompt.as_mut().unwrap().text = "lib".into();
        app.apply(Action::SubmitPrompt);
        assert!(app.prompt.is_none());
        let paths: Vec<_> = app.docs.iter().map(|d| d.path.clone()).collect();
        assert_eq!(paths, vec![root.join("lib/app/b.ts"), root.join("lib/a.ts")]);
        assert!(app.breakpoints.contains_key(&root.join("lib/a.ts")));
        wait(&mut app, |a| a.rel_files.contains(&"lib/a.ts".to_string()));

        // Renaming a file can change its language.
        app.apply(Action::Rename(root.join("lib/a.ts")));
        app.prompt.as_mut().unwrap().text = "a.cs".into();
        app.apply(Action::SubmitPrompt);
        assert_eq!(app.docs[1].lang, Language::CSharp);

        // Deleting asks first, then closes the tabs inside.
        app.apply(Action::Delete(root.join("lib")));
        assert_eq!(app.confirm_delete, Some(root.join("lib")));
        app.apply(Action::DeleteConfirmed(root.join("lib")));
        assert!(!root.join("lib").exists());
        assert!(app.docs.is_empty() && app.breakpoints.is_empty() && app.confirm_delete.is_none());
        wait(&mut app, |a| a.rel_files == vec!["other.ts".to_string()]);
    }

    #[test]
    fn tabs_go_to_line_and_save_all() {
        let (_dir, mut app) = scratch(&[("a.ts", "1\n2\n3\n"), ("b.ts", "b"), ("c.ts", "c"), ("d.ts", "d")]);
        let root = root(&app);
        for f in ["a.ts", "b.ts", "c.ts", "d.ts"] {
            app.open_file(&root.join(f), None);
        }
        app.apply(Action::ActivateTab(0));
        app.apply(Action::GoToLine);
        assert_eq!(app.goto_line.as_deref(), Some(""));
        app.apply(Action::JumpTo(99, 0));
        assert_eq!((app.goto_line.clone(), app.docs[0].goto), (None, Some((3, 0))), "clamped to the last line");

        app.edit_doc(2, "c2".into());
        app.apply(Action::CloseOthers(1));
        let names: Vec<_> = app.docs.iter().map(|d| d.file_name()).collect();
        assert_eq!(names, vec!["b.ts", "c.ts"], "the unsaved tab stays");
        assert_eq!(app.active_doc().unwrap().file_name(), "b.ts");

        app.open_file(&root.join("d.ts"), None);
        app.apply(Action::CloseToRight(1));
        assert_eq!(app.docs.len(), 2);

        app.edit_doc(0, "b2".into());
        app.apply(Action::SaveAll);
        assert_eq!(std::fs::read_to_string(root.join("b.ts")).unwrap(), "b2");
        assert_eq!(std::fs::read_to_string(root.join("c.ts")).unwrap(), "c2");
        app.apply(Action::CloseSaved);
        assert!(app.docs.is_empty());

        app.apply(Action::Reveal(root.join("src/x/y.ts")));
        assert_eq!(app.activity, Activity::Explorer);
        assert!(app.expanded.contains(&root.join("src/x")) && !app.expanded.contains(&root));

        assert_eq!(parse_line_col(" 42 "), Some((41, 0)));
        assert_eq!(parse_line_col("42:7"), Some((41, 6)));
        assert_eq!(parse_line_col("0"), Some((0, 0)));
        assert_eq!(parse_line_col("x"), None);
        assert_eq!(parse_line_col(""), None);
    }

    /// A workspace whose `prettier` (a shell script) adds a first line and
    /// re-indents every line by two spaces.
    #[cfg(unix)]
    fn with_fake_prettier(files: &[(&str, &str)]) -> (tempfile::TempDir, HutacaApp) {
        use std::os::unix::fs::PermissionsExt;
        let script = ("node_modules/.bin/prettier", "#!/bin/sh\necho '// formatted'\nsed 's/^[[:space:]]*/  /'\n");
        let (dir, mut app) = scratch(&[files, &[script]].concat());
        let bin = dir.path().join(script.0);
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        app.lsp.insert(Family::Web, LspSlot::Missing); // no language server in the way
        (dir, app)
    }

    #[cfg(unix)]
    #[test]
    fn format_keeps_breakpoints_and_formats_on_save() {
        let (_dir, mut app) = with_fake_prettier(&[("a.ts", "a();\n\tb();\nc();\n")]);
        let (root, file) = (root(&app), root(&app).join("a.ts"));
        app.open_file(&file, None);
        let path = app.docs[0].path.clone();
        app.toggle_breakpoint(path.clone(), 1);
        app.docs[0].cursor = (1, 3); // after "\tb("
        app.apply(Action::FormatDocument);
        assert_eq!(app.formatting.get(&path), Some(&"Prettier"));
        wait(&mut app, |a| a.formatting.is_empty());
        assert_eq!(app.docs[0].text(), "// formatted\n  a();\n  b();\n  c();\n");
        assert_eq!(app.breakpoints[&path], BTreeSet::from([2]), "the breakpoint follows b()");
        assert_eq!(app.docs[0].goto, Some((2, 4)), "so does the cursor, after \"  b(\"");
        assert!(app.docs[0].is_dirty(), "formatting doesn't save");
        assert!(app.status.as_ref().unwrap().0.contains("Formatted a.ts with Prettier"));

        // Typed while the formatter ran: its output is dropped.
        app.apply(Action::FormatDocument);
        app.edit_doc(0, "typed();\n".into());
        wait(&mut app, |a| a.formatting.is_empty());
        assert_eq!(app.docs[0].text(), "typed();\n");
        assert!(app.status.as_ref().unwrap().0.contains("changed while formatting"));

        // Format on save: written to .hutaca/settings.toml, then Ctrl+S formats first.
        app.apply(Action::ToggleFormatOnSave);
        assert!(app.settings.format.on_save);
        assert!(format::load_settings(&root).unwrap().format.on_save);
        app.apply(Action::SaveActive);
        wait(&mut app, |a| a.formatting.is_empty());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "// formatted\n  typed();\n");
        assert!(!app.docs[0].is_dirty());

        // Save all does the same; a file no formatter knows is just saved.
        std::fs::write(root.join("notes.txt"), "").unwrap();
        app.open_file(&root.join("notes.txt"), None);
        let notes = app.docs.iter().position(|d| d.file_name() == "notes.txt").unwrap();
        app.edit_doc(0, "x();\n".into());
        app.edit_doc(notes, "plain".into());
        app.apply(Action::SaveAll);
        wait(&mut app, |a| a.formatting.is_empty());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "// formatted\n  x();\n");
        assert_eq!(std::fs::read_to_string(root.join("notes.txt")).unwrap(), "plain");
    }

    #[test]
    fn standard_format_config_is_written_once() {
        let (_dir, mut app) = scratch(&[("angular.json", "{}"), (".editorconfig", "root = true\n")]);
        let root = root(&app);
        app.apply(Action::CreateFormatConfig);
        let status = app.status.clone().unwrap().0;
        assert!(status.contains("Created .prettierrc.json") && status.contains("kept .editorconfig"), "{status}");
        assert_eq!(std::fs::read_to_string(root.join(".editorconfig")).unwrap(), "root = true\n");
        assert!(std::fs::read_to_string(root.join(".prettierrc.json")).unwrap().contains("angular"));
        assert!(root.join(format::SETTINGS_FILE).is_file());
        app.apply(Action::CreateFormatConfig);
        assert!(app.status.clone().unwrap().0.starts_with("Nothing written"));

        // A broken settings file is reported and not written over.
        std::fs::write(root.join(format::SETTINGS_FILE), "[format]\non_save = maybe\n").unwrap();
        app.open_folder(root.clone());
        assert!(app.settings_error.is_some());
        app.apply(Action::ToggleFormatOnSave);
        assert!(std::fs::read_to_string(root.join(format::SETTINGS_FILE)).unwrap().contains("maybe"));
    }

    #[test]
    fn command_palette_lists_and_runs_commands() {
        let (_dir, mut app) = scratch(&[("a.ts", "a\n"), ("b.ts", "b\n")]);
        let root = root(&app);
        app.apply(Action::CommandPalette);
        assert!(app.palette.is_some());
        let labels =
            |app: &HutacaApp, q: &str| -> Vec<String> { app.palette_matches(q).into_iter().map(|c| c.label).collect() };
        assert!(!labels(&app, "").contains(&"Format Document".to_string()), "no file open: no editor commands");
        app.open_file(&root.join("a.ts"), None);
        app.open_file(&root.join("b.ts"), None);
        assert_eq!(labels(&app, "fmt doc")[0], "Format Document");
        assert_eq!(labels(&app, "format on save")[0], "Toggle Format on Save (off)");
        let palette = app.palette_matches("");
        let keys = |label: &str| palette.iter().find(|c| c.label == label).map(|c| c.keys.clone());
        if !cfg!(target_os = "macos") {
            assert_eq!(keys("Format Document").as_deref(), Some("Shift+Alt+F"));
            assert_eq!(keys("Show Explorer").as_deref(), Some("Ctrl+Shift+E"));
        }
        assert!(labels(&app, "zzzz").is_empty());
        assert_eq!(
            labels(&app, "standard format")[0],
            "Create Standard Format Config (.editorconfig, .prettierrc.json)"
        );
        assert_eq!(labels(&app, "go line")[0], "Go to Line…");

        app.apply(Action::EditorCommand(Command::SelectLine));
        assert_eq!(app.docs[1].pending_command, Some(Command::SelectLine), "runs in the editor next frame");
        app.apply(Action::NextTab);
        assert_eq!(app.active, Some(0), "wraps around");
        app.apply(Action::PreviousTab);
        assert_eq!(app.active, Some(1));
        app.apply(Action::TogglePanel);
        assert!(!app.panel_open);
        app.apply(Action::ShowBottom(BottomTab::Problems));
        assert!(app.panel_open);
        app.apply(Action::ToggleSidebar);
        app.apply(Action::ShowActivity(Activity::Git));
        assert!(app.sidebar_open && app.activity == Activity::Git);
        app.run_open = false;
        app.apply(Action::ShowRunView(RunView::Debug));
        assert!(app.run_open && app.run_view == RunView::Debug, "the run panel on the right");
        assert!(app.sidebar_open, "and the side bar on the left stays");
    }

    #[test]
    fn mac_key_labels() {
        if cfg!(target_os = "macos") {
            assert_eq!(key_label("Mod+Shift+P"), "⇧⌘P");
            assert_eq!(key_label("Ctrl+G"), "⌃G");
        } else {
            assert_eq!(key_label("Mod+Shift+P"), "Ctrl+Shift+P");
            assert_eq!(key_label("Ctrl+G"), "Ctrl+G");
        }
        assert_eq!(key_label(""), "");
    }

    #[test]
    fn line_suffixes() {
        assert_eq!(split_line_suffix("src/a.cs:18"), (PathBuf::from("src/a.cs"), Some(18)));
        assert_eq!(split_line_suffix("src/a.cs"), (PathBuf::from("src/a.cs"), None));
        assert_eq!(split_line_suffix("C:\\x\\a.cs"), (PathBuf::from("C:\\x\\a.cs"), None));
    }

    #[test]
    fn karma_tests_are_not_debugged_and_the_palette_offers_debugging() {
        let mut app = app();
        wait(&mut app, |a| a.tests.loaded);
        app.apply(Action::DebugTests(TestScope::Project(example().join("web-admin"))));
        assert!(app.tests.run.is_none() && app.debug.is_none());
        assert!(app.status.as_ref().is_some_and(|(t, _)| t.contains("Karma")), "{:?}", app.status);
        let rows = crate::ui::test_rows(&app);
        assert!(rows.iter().filter(|r| r.label.starts_with("web-admin")).all(|r| r.karma));
        assert!(rows.iter().filter(|r| r.label.starts_with("OneApi")).all(|r| !r.karma));

        let labels: Vec<String> = app.palette_commands().into_iter().map(|c| c.label).collect();
        for want in ["Debug: Attach to Process…", "Test: Debug All Tests"] {
            assert!(labels.iter().any(|l| l == want), "{want} in {labels:?}");
        }
        let test = example().join("backend/OneApi.Tests/OrderTotalsTests.cs");
        let line = app.tests.projects[0].files.iter().find(|f| f.path == test).unwrap().items[0].tests()[0].line;
        app.open_file(&test, None);
        app.docs[0].cursor = (line, 0); // The editor keeps it in step with the caret.
        let labels: Vec<String> = app.palette_commands().into_iter().map(|c| c.label).collect();
        assert!(labels.iter().any(|l| l == "Test: Debug Test at Cursor"), "{labels:?}");
    }

    #[test]
    fn the_attach_picker_lists_node_processes() {
        let Some(node) = hutaca_core::util::which("node") else { return };
        let mut child = std::process::Command::new(node).args(["-e", "setTimeout(() => {}, 30000)"]).spawn().unwrap();
        let mut app = HutacaApp::with_waker(Arc::new(|| {}));
        app.apply(Action::PickProcess);
        assert!(app.attach.as_ref().is_some_and(|p| p.processes.is_none()));
        wait(&mut app, |a| a.attach.as_ref().is_some_and(|p| p.processes.is_some()));
        let listed = app.attach.as_ref().unwrap().processes.clone().unwrap();
        let _ = child.kill();
        let _ = child.wait();
        let found = listed.iter().find(|p| p.pid == child.id()).expect("the node process");
        assert_eq!(found.runtime, Runtime::Node);
    }

    // ----- The real debuggers (HUTACA_DEBUG_TESTS, as CI sets on Linux) -----

    fn debuggers_wanted() -> bool {
        std::env::var_os("HUTACA_DEBUG_TESTS").is_some_and(|v| !v.is_empty())
    }

    /// Polls until `done`, or panics after `secs`.
    fn wait_for(app: &mut HutacaApp, secs: u64, what: &str, done: impl Fn(&HutacaApp) -> bool) {
        let start = Instant::now();
        while !done(app) {
            if start.elapsed() > Duration::from_secs(secs) {
                let output: Vec<String> =
                    app.output.iter().rev().take(30).rev().map(|l| format!("[{}] {}", l.source, l.text)).collect();
                panic!("timed out waiting for {what}; output:\n{}", output.join("\n"));
            }
            std::thread::sleep(Duration::from_millis(20));
            app.poll();
        }
    }

    /// A copy of example `part` without build output and packages, opened.
    fn opened_copy(part: &str) -> (tempfile::TempDir, HutacaApp) {
        fn copy(from: &Path, to: &Path) {
            for entry in std::fs::read_dir(from).unwrap().flatten() {
                let name = entry.file_name();
                if ["bin", "obj", "node_modules"].contains(&name.to_string_lossy().as_ref()) {
                    continue;
                }
                let target = to.join(&name);
                if entry.file_type().unwrap().is_dir() {
                    std::fs::create_dir_all(&target).unwrap();
                    copy(&entry.path(), &target);
                } else {
                    std::fs::copy(entry.path(), target).unwrap();
                }
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        copy(&example().join(part), &root);
        if root.join("package.json").is_file() {
            let npm = hutaca_runner::shell_command("npm install --no-audit --no-fund --ignore-scripts vitest@^3")
                .current_dir(&root)
                .status()
                .unwrap();
            assert!(npm.success());
        }
        let mut app = HutacaApp::with_waker(Arc::new(|| {}));
        app.open_folder(root);
        wait_for(&mut app, 30, "the tests", |a| a.tests.loaded);
        (dir, app)
    }

    /// Stopped at `at`: the variables of the first scope, once loaded.
    fn stopped_at(app: &mut HutacaApp, at: (&Path, usize)) -> Vec<String> {
        wait_for(app, 240, "the breakpoint", |a| a.debug.as_ref().is_some_and(|d| d.stopped.is_some()));
        wait_for(app, 30, "the variables", |a| {
            a.debug.as_ref().is_some_and(|d| d.scopes.first().is_some_and(|s| s.children.is_some()))
        });
        let loc = app.debug_location().expect("a location");
        assert_eq!((loc.0.as_path(), loc.1), at);
        let d = app.debug.as_ref().unwrap();
        d.scopes[0].children.as_ref().unwrap().iter().map(|v| format!("{} = {}", v.var.name, v.var.value)).collect()
    }

    /// Runs on to the end of the test run, past any stop left.
    fn run_to_the_end(app: &mut HutacaApp) {
        let start = Instant::now();
        while app.tests.run.is_some() {
            assert!(start.elapsed() < Duration::from_secs(120), "the run didn't end");
            if app.debug.as_ref().is_some_and(|d| d.stopped.is_some()) {
                app.apply(Action::Continue);
            }
            std::thread::sleep(Duration::from_millis(20));
            app.poll();
        }
    }

    #[test]
    fn debugs_an_xunit_test() {
        if !debuggers_wanted() {
            return;
        }
        assert!(app().netcoredbg.is_some(), "netcoredbg (scripts/install-debuggers.sh)");
        let (_dir, mut app) = opened_copy("backend");
        let root = root(&app);
        let source = root.join("OneApi/Data/OrderTotals.cs");
        let test = root.join("OneApi.Tests/OrderTotalsTests.cs");
        let id = "OneApi.Tests.OrderTotalsTests.Line_is_quantity_times_price".to_string();
        app.breakpoints.entry(source.clone()).or_default().insert(5);
        app.apply(Action::DebugTests(TestScope::Node { path: test.clone(), id: id.clone() }));
        assert!(app.tests.run.as_ref().is_some_and(|r| r.debug), "{:?}", app.output.back());
        let vars = stopped_at(&mut app, (&source, 5));
        assert!(vars.iter().any(|v| v.starts_with("quantity = ")), "{vars:?}");
        assert!(vars.iter().any(|v| v.starts_with("price = ")), "{vars:?}");
        app.apply(Action::ToggleBreakpoint(source.clone(), 5));
        run_to_the_end(&mut app);
        assert_eq!(app.tests.outcome(&test, &id), Some(Outcome::Passed), "{:?}", app.tests.error);
        wait_for(&mut app, 10, "the session to end", |a| a.debug.is_none());
    }

    #[test]
    fn debugs_a_vitest_test() {
        if !debuggers_wanted() {
            return;
        }
        assert!(app().js_debug.is_some(), "js-debug (scripts/install-debuggers.sh)");
        let (_dir, mut app) = opened_copy("web-shop");
        let root = root(&app);
        let source = root.join("src/cart.ts");
        let test = root.join("src/cart.test.ts");
        let id = "cart > adds price times quantity".to_string();
        app.breakpoints.entry(source.clone()).or_default().insert(3);
        // From the editor gutter's menu.
        let line = app.tests.projects[0].files[0].items[0].children[1].line;
        app.apply(Action::DebugTestAt(test.clone(), line));
        assert_eq!(app.tests.selected, Some((test.clone(), id.clone())));
        let vars = stopped_at(&mut app, (&source, 3));
        assert!(vars.iter().any(|v| v.starts_with("lines = ")), "{vars:?}");
        run_to_the_end(&mut app);
        assert_eq!(app.tests.outcome(&test, &id), Some(Outcome::Passed), "{:?}", app.tests.error);
        assert_eq!(app.tests.outcome(&test, "cart > is empty at first"), None, "only the chosen test");
        wait_for(&mut app, 10, "the session to end", |a| a.debug.is_none());
    }

    #[test]
    fn attaches_to_a_node_process_and_detaches() {
        if !debuggers_wanted() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().canonicalize().unwrap().join("tick.js");
        std::fs::write(&script, "let n = 0;\nsetInterval(() => {\n  n += 1;\n  console.log(n);\n}, 200);\n").unwrap();
        let node = hutaca_core::util::which("node").expect("node");
        struct Killed(std::process::Child);
        impl Drop for Killed {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
        let mut child = Killed(
            std::process::Command::new(node)
                .arg(&script)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .unwrap(),
        );
        let mut app = HutacaApp::with_waker(Arc::new(|| {}));
        app.breakpoints.entry(script.clone()).or_default().insert(2);
        app.apply(Action::PickProcess);
        wait_for(&mut app, 10, "the processes", |a| a.attach.as_ref().is_some_and(|p| p.processes.is_some()));
        let process = app.attach.as_ref().unwrap().processes.iter().flatten().find(|p| p.pid == child.0.id()).cloned();
        app.apply(Action::AttachTo(process.expect("the node process")));
        assert!(app.attach.is_none() && app.debug.as_ref().is_some_and(|d| d.attached));
        stopped_at(&mut app, (&script, 2));
        app.apply(Action::StopAll);
        wait_for(&mut app, 5, "detaching", |a| a.debug.is_none());
        std::thread::sleep(Duration::from_millis(1500));
        assert!(child.0.try_wait().unwrap().is_none(), "detaching leaves the program running");
    }
}
