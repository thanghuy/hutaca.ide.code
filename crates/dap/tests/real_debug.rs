//! The real debuggers on the example workspace: stop at a breakpoint inside code a test calls, read the
//! variables, let the run finish and read its report. netcoredbg attaches to the .NET test host
//! (`VSTEST_HOST_DEBUG`); js-debug launches Vitest under Node and follows its worker.
//!
//! Slow (a .NET build, npm install) and needs both debuggers (`scripts/install-debuggers.sh`), so only
//! when `HUTACA_DEBUG_TESTS` is set, as CI does on Linux. Set, a missing tool fails the test.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, unbounded};
use hutaca_core::testing::{ItemKind, Runner, TestProject};
use hutaca_core::testrun::{self, DebugPlan, Outcome, Target};
use hutaca_dap::{DapEvent, DebugSession, LaunchPlan, SessionEvent};

fn wanted() -> bool {
    std::env::var_os("HUTACA_DEBUG_TESTS").is_some_and(|v| !v.is_empty())
}

fn example(part: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/onetech").join(part).canonicalize().unwrap()
}

/// A copy of `from` without build output and packages.
fn copy_dir(from: &Path, to: &Path) {
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        if ["bin", "obj", "node_modules"].contains(&name.to_string_lossy().as_ref()) {
            continue;
        }
        let target = to.join(&name);
        if entry.file_type().unwrap().is_dir() {
            std::fs::create_dir_all(&target).unwrap();
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// The next stop, skipping every other event; panics after `within`.
fn stopped(events: &Receiver<SessionEvent>, within: Duration) -> (usize, i64) {
    let end = Instant::now() + within;
    loop {
        let left = end.saturating_duration_since(Instant::now());
        match events.recv_timeout(left) {
            Ok(SessionEvent::Event { client, event: DapEvent::Stopped { thread_id, .. } }) => {
                return (client, thread_id.unwrap_or(1));
            }
            Ok(SessionEvent::Failed(e)) => panic!("debugger: {e}"),
            Ok(SessionEvent::Ended) => panic!("the session ended before stopping"),
            Ok(_) => {}
            Err(_) => panic!("no stop within {within:?}"),
        }
    }
}

/// Where it stopped and the first scope's variables, `name = value`.
fn look(session: &DebugSession, client: usize, thread: i64) -> (PathBuf, usize, Vec<String>) {
    let frames = session.stack_trace(client, thread).unwrap();
    let top = &frames[0];
    let scopes = session.scopes(client, top.id).unwrap();
    let vars = session.variables(client, scopes[0].reference).unwrap();
    (
        top.path.clone().expect("a source file"),
        top.line,
        vars.iter().map(|v| format!("{} = {}", v.name, v.value)).collect(),
    )
}

fn breakpoint(file: &Path, line: usize) -> BTreeMap<PathBuf, Vec<usize>> {
    BTreeMap::from([(file.to_path_buf(), vec![line])])
}

#[test]
fn stops_in_an_xunit_test() {
    if !wanted() {
        return;
    }
    let adapter = hutaca_dap::find_netcoredbg().expect("netcoredbg (scripts/install-debuggers.sh)");
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    copy_dir(&example("backend"), &root);
    let project = TestProject {
        name: "OneApi.Tests".into(),
        runner: Runner::Dotnet,
        dir: root.join("OneApi.Tests"),
        file: root.join("OneApi.Tests/OneApi.Tests.csproj"),
    };
    let target = Target {
        file: root.join("OneApi.Tests/OrderTotalsTests.cs"),
        id: "OneApi.Tests.OrderTotalsTests.Line_is_quantity_times_price".into(),
        kind: ItemKind::Test,
    };
    let reports = tempfile::tempdir().unwrap();
    let DebugPlan::Attach { command, env } = testrun::debug_plan(&project, &[target], reports.path(), 1).unwrap()
    else {
        panic!("attach")
    };
    let mut child = hutaca_runner::shell_command(&command.command)
        .current_dir(&command.cwd)
        .envs(env)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let pid = lines
        .by_ref()
        .map_while(Result::ok)
        .inspect(|l| eprintln!("dotnet test: {l}"))
        .find_map(|l| testrun::testhost_pid(&l))
        .expect("the test host's process id");
    // Keep reading, or a full pipe would stop the run.
    let rest = std::thread::spawn(move || lines.map_while(Result::ok).collect::<Vec<_>>());

    let source = root.join("OneApi/Data/OrderTotals.cs");
    let (tx, events) = unbounded();
    let plan = LaunchPlan {
        adapter,
        cwd: project.dir.clone(),
        request: "attach".into(),
        arguments: hutaca_dap::netcoredbg_attach("OneApi.Tests", pid),
        // `Line(int quantity, decimal price) => quantity * price;`
        breakpoints: breakpoint(&source, 5),
    };
    let session = DebugSession::start(plan, tx, Arc::new(|| {})).unwrap();
    let (client, thread) = stopped(&events, Duration::from_secs(120));
    let (path, line, vars) = look(&session, client, thread);
    assert_eq!((path.as_path(), line), (source.as_path(), 5));
    assert!(vars.iter().any(|v| v.starts_with("quantity = ")), "{vars:?}");
    assert!(vars.iter().any(|v| v.starts_with("price = ")), "{vars:?}");

    // Each row of the theory stops once; then the run ends and writes its report.
    session.set_breakpoints(&source, Vec::new());
    session.continue_(client, thread).unwrap();
    assert!(child.wait().unwrap().success(), "{:?}", rest.join().unwrap());
    let report = testrun::read_report(&project, &command, "").unwrap();
    assert!(!report.results.is_empty());
    assert!(report.results.iter().all(|r| r.outcome == Outcome::Passed), "{:?}", report.results);
    session.stop();
}

#[test]
fn stops_in_a_vitest_test() {
    if !wanted() {
        return;
    }
    let adapter =
        hutaca_dap::node_adapter(hutaca_dap::find_js_debug().expect("js-debug (scripts/install-debuggers.sh)"));
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    copy_dir(&example("web-shop"), &root);
    let npm = hutaca_runner::shell_command("npm install --no-audit --no-fund --ignore-scripts vitest@^3")
        .current_dir(&root)
        .status()
        .unwrap();
    assert!(npm.success());
    let project = TestProject {
        name: "web-shop".into(),
        runner: Runner::Vitest,
        dir: root.clone(),
        file: root.join("package.json"),
    };
    let target = Target {
        file: root.join("src/cart.test.ts"),
        id: "cart > adds price times quantity".into(),
        kind: ItemKind::Test,
    };
    let reports = tempfile::tempdir().unwrap();
    let DebugPlan::Node { program, args, cwd, report } =
        testrun::debug_plan(&project, &[target], reports.path(), 2).unwrap()
    else {
        panic!("node")
    };

    let source = root.join("src/cart.ts");
    let (tx, events) = unbounded();
    let plan = LaunchPlan {
        adapter,
        cwd: cwd.clone(),
        request: "launch".into(),
        arguments: hutaca_dap::js_debug_node_launch("web-shop", &program, &args, &cwd, &BTreeMap::new()),
        // `return lines.reduce((sum, l) => sum + l.price * l.quantity, 0);`
        breakpoints: breakpoint(&source, 3),
    };
    let session = DebugSession::start(plan, tx, Arc::new(|| {})).unwrap();
    let (client, thread) = stopped(&events, Duration::from_secs(120));
    assert!(client > 0, "in the worker's child session");
    let (path, line, vars) = look(&session, client, thread);
    assert_eq!((path.as_path(), line), (source.as_path(), 3), "the TypeScript source, through its source map");
    assert!(vars.iter().any(|v| v.starts_with("lines = ")), "{vars:?}");

    session.continue_(client, thread).unwrap();
    // js-debug says the program ended on the first connection, and leaves closing it to us.
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        match events.recv_deadline(end) {
            Ok(SessionEvent::Event { client: 0, event: DapEvent::Terminated }) => break,
            Ok(_) => {}
            Err(_) => panic!("the run didn't end"),
        }
    }
    session.stop();
    let command = testrun::TestCommand { command: String::new(), cwd, report: Some(report) };
    let results = testrun::read_report(&project, &command, "").unwrap().results;
    // Vitest lists the tests it filtered out as skipped.
    let ran: Vec<_> =
        results.iter().filter(|r| r.outcome != Outcome::Skipped).map(|r| (r.id.as_str(), r.outcome)).collect();
    assert_eq!(ran, [("cart > adds price times quantity", Outcome::Passed)], "only the chosen test ran");
}
