//! Running tests and reading what happened from the runner's own structured report, not from its
//! console text: `dotnet test --logger trx` (a TRX file), Vitest and Jest `--json` reports. Karma has no
//! machine-readable report by default, so its output is read: the `FAILED` blocks and the `Executed` line.

use std::path::{Path, PathBuf};

use crate::ports::strip_ansi;
use crate::testing::{ItemKind, ProjectTests, Runner, TestItem, TestProject, title_matches, title_parts};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Outcome {
    Passed,
    Failed,
    Skipped,
}

/// One test that ran (a theory or `each` gives one per row of data).
#[derive(Clone, Debug, PartialEq)]
pub struct TestResult {
    /// The test file, for JavaScript runners.
    pub file: Option<PathBuf>,
    /// `Namespace.Class.Method` for .NET; the titles joined by ` > ` for Vitest and Jest; the full name
    /// (titles joined by spaces) for Karma.
    pub id: String,
    /// As the runner shows it: with a theory's arguments, xUnit's `DisplayName`, an `each` title filled in.
    pub name: String,
    pub outcome: Outcome,
    pub duration_ms: Option<f64>,
    /// Why it failed (or why it was skipped), without the stack.
    pub message: Option<String>,
    /// Where it failed: the first frame of the stack in the project's own code, zero-based line.
    pub location: Option<(PathBuf, usize)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub results: Vec<TestResult>,
    /// Test files that couldn't run at all (an import not found, a syntax error), and why.
    pub broken: Vec<(PathBuf, String)>,
    /// Karma names only the tests that failed: when it says it finished, every other test it ran passed.
    pub rest_passed: bool,
}

/// Part of a project to run: a test, or a group (a class, a `describe`, or with an empty id a whole file).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub file: PathBuf,
    pub id: String,
    pub kind: ItemKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestCommand {
    /// A shell command line.
    pub command: String,
    pub cwd: PathBuf,
    /// The report the runner writes; `None`: read its output (Karma).
    pub report: Option<PathBuf>,
}

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\\\""))
}

/// The command running `targets` of `project` (all of it when empty). Reports go into `dir`, named after
/// `run` so two runs never read each other's.
pub fn command(project: &TestProject, targets: &[Target], dir: &Path, run: u64) -> TestCommand {
    let cwd = project.dir.clone();
    match project.runner {
        Runner::Dotnet => {
            let name = format!("hutaca-{run}.trx");
            let mut command = format!(
                "dotnet test {} --nologo --results-directory {} --logger {}",
                quote(&project.file.to_string_lossy()),
                quote(&dir.to_string_lossy()),
                quote(&format!("trx;LogFileName={name}")),
            );
            let filter = dotnet_filter(targets);
            if !filter.is_empty() {
                command.push_str(&format!(" --filter {}", quote(&filter)));
            }
            TestCommand { command, cwd, report: Some(dir.join(name)) }
        }
        Runner::Vitest | Runner::Jest => {
            let report = dir.join(format!("hutaca-{run}.json"));
            let out = quote(&report.to_string_lossy());
            let mut command = if project.runner == Runner::Vitest {
                format!("npx vitest run --reporter=default --reporter=json --outputFile.json={out}")
            } else {
                format!("npx jest --json --outputFile={out} --testLocationInResults")
            };
            let (files, pattern) = js_selection(project, targets);
            for f in &files {
                command.push(' ');
                command.push_str(&quote(f));
            }
            if let Some(pattern) = pattern {
                command.push_str(&format!(" -t {}", quote(&pattern)));
            }
            TestCommand { command, cwd, report: Some(report) }
        }
        Runner::Karma => {
            let command = if project.dir.join("angular.json").exists() {
                "npx ng test --watch=false"
            } else {
                "npx karma start --single-run"
            };
            TestCommand { command: command.into(), cwd, report: None }
        }
    }
}

/// The files to give a JavaScript runner (relative, `/`-separated) and the `-t` name pattern.
fn js_selection(project: &TestProject, targets: &[Target]) -> (Vec<String>, Option<String>) {
    let mut files: Vec<String> = targets
        .iter()
        .map(|t| t.file.strip_prefix(&project.dir).unwrap_or(&t.file).to_string_lossy().replace('\\', "/"))
        .collect();
    files.dedup();
    // A whole file among the targets: its files are enough.
    let pattern = (!targets.is_empty() && targets.iter().all(|t| !t.id.is_empty())).then(|| {
        let names: Vec<String> = targets.iter().map(name_pattern).collect();
        if names.len() == 1 { names[0].clone() } else { format!("(?:{})", names.join("|")) }
    });
    (files, pattern)
}

/// How to run tests under a debugger.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DebugPlan {
    /// Run `command` with `env`; the test host waits, printing its process id (see [`testhost_pid`]),
    /// until a debugger attaches (.NET: `VSTEST_HOST_DEBUG`).
    Attach { command: TestCommand, env: Vec<(String, String)> },
    /// Start Node on `program` with `args` under the debugger (Vitest, Jest), one test file at a time
    /// and without timeouts, so a test stopped at a breakpoint doesn't fail.
    Node { program: PathBuf, args: Vec<String>, cwd: PathBuf, report: PathBuf },
}

/// How to debug `targets` of `project` (all of it when empty); reports go into `dir` as for [`command`].
pub fn debug_plan(project: &TestProject, targets: &[Target], dir: &Path, run: u64) -> Result<DebugPlan, String> {
    match project.runner {
        Runner::Dotnet => Ok(DebugPlan::Attach {
            command: command(project, targets, dir, run),
            env: vec![
                ("VSTEST_HOST_DEBUG".into(), "1".into()),
                // No `Debugger.Break()` once attached: stop at the user's breakpoints only.
                ("VSTEST_DEBUG_NOBP".into(), "1".into()),
            ],
        }),
        Runner::Vitest | Runner::Jest => {
            let vitest = project.runner == Runner::Vitest;
            let script = if vitest { "node_modules/vitest/vitest.mjs" } else { "node_modules/jest/bin/jest.js" };
            let program = project.dir.ancestors().map(|d| d.join(script)).find(|p| p.is_file()).ok_or_else(|| {
                format!("{}: {script} not found; install the project's packages (npm install)", project.name)
            })?;
            let report = dir.join(format!("hutaca-{run}.json"));
            let out = report.to_string_lossy();
            let mut args: Vec<String> = if vitest {
                vec![
                    "run".into(),
                    "--reporter=default".into(),
                    "--reporter=json".into(),
                    format!("--outputFile.json={out}"),
                    "--no-file-parallelism".into(),
                    "--testTimeout=0".into(),
                    "--hookTimeout=0".into(),
                ]
            } else {
                vec![
                    "--json".into(),
                    format!("--outputFile={out}"),
                    "--testLocationInResults".into(),
                    "--runInBand".into(),
                    // setTimeout's largest delay: Jest has no "no timeout".
                    "--testTimeout=2147483647".into(),
                ]
            };
            let (files, pattern) = js_selection(project, targets);
            args.extend(files);
            if let Some(pattern) = pattern {
                args.extend(["-t".into(), pattern]);
            }
            Ok(DebugPlan::Node { program, args, cwd: project.dir.clone(), report })
        }
        Runner::Karma => Err(format!(
            "{}: Karma tests run in a browser; debug them by attaching to the browser (Debug of a web configuration)",
            project.name
        )),
    }
}

/// The test host's process id in `dotnet test` output under `VSTEST_HOST_DEBUG`:
/// `Process Id: 6466, Name: dotnet`.
pub fn testhost_pid(line: &str) -> Option<u32> {
    let rest = line.trim_start().strip_prefix("Process Id:")?.trim_start();
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// vstest's `--filter`: a test by its full name, a class by its prefix (nested classes follow a `+`).
fn dotnet_filter(targets: &[Target]) -> String {
    let escape = |s: &str| {
        let mut out = String::new();
        for c in s.chars() {
            if matches!(c, '\\' | '(' | ')' | '&' | '|' | '=' | '!' | '~') {
                out.push('\\');
            }
            out.push(c);
        }
        out
    };
    let mut parts = Vec::new();
    for t in targets.iter().filter(|t| !t.id.is_empty()) {
        match t.kind {
            ItemKind::Test => parts.push(format!("FullyQualifiedName={}", escape(&t.id))),
            ItemKind::Group => {
                parts.push(format!("FullyQualifiedName~{}.", escape(&t.id)));
                parts.push(format!("FullyQualifiedName~{}+", escape(&t.id)));
            }
        }
    }
    parts.join("|")
}

/// The regular expression Vitest's and Jest's `-t` matches against a test's full name (its titles joined
/// by spaces): the whole name for a test, the start of it for a group. `each` values match anything.
fn name_pattern(t: &Target) -> String {
    let segments: Vec<String> =
        t.id.split(" > ")
            .map(|seg| title_parts(seg).iter().map(|p| regex::escape(p)).collect::<Vec<_>>().join(".*"))
            .collect();
    let joined = segments.join(" ");
    match t.kind {
        ItemKind::Test => format!("^{joined}$"),
        ItemKind::Group => format!("^{joined} "),
    }
}

// ----- Reports -------------------------------------------------------------------

/// A `dotnet test --logger trx` report.
pub fn parse_trx(xml: &str) -> Result<Report, String> {
    let xml = xml.trim_start_matches('\u{feff}');
    let doc = roxmltree::Document::parse(xml).map_err(|e| format!("TRX: {e}"))?;
    let named = |n: &roxmltree::Node, name: &str| n.is_element() && n.tag_name().name() == name;
    // testId → (class, method)
    let mut methods = std::collections::HashMap::new();
    for unit in doc.descendants().filter(|n| named(n, "UnitTest")) {
        if let (Some(id), Some(m)) = (unit.attribute("id"), unit.children().find(|c| named(c, "TestMethod"))) {
            methods.insert(id, (m.attribute("className").unwrap_or(""), m.attribute("name").unwrap_or("")));
        }
    }
    let mut report = Report::default();
    for r in doc.descendants().filter(|n| named(n, "UnitTestResult")) {
        let name = r.attribute("testName").unwrap_or("").to_string();
        let id = match r.attribute("testId").and_then(|id| methods.get(id)) {
            Some((class, method)) if !class.is_empty() => format!("{class}.{method}"),
            _ => name.split('(').next().unwrap_or(&name).to_string(),
        };
        let outcome = match r.attribute("outcome") {
            Some("Passed") => Outcome::Passed,
            Some("NotExecuted" | "Inconclusive" | "NotRunnable" | "Pending") => Outcome::Skipped,
            _ => Outcome::Failed,
        };
        let error = r.descendants().find(|n| named(n, "ErrorInfo"));
        let text_of = |tag: &str| {
            error
                .and_then(|e| e.children().find(|c| named(c, tag)))
                .and_then(|n| n.text())
                .map(|t| t.trim_end().to_string())
                .filter(|t| !t.is_empty())
        };
        let stack = text_of("StackTrace");
        report.results.push(TestResult {
            file: None,
            id,
            name,
            outcome,
            duration_ms: r.attribute("duration").and_then(parse_duration),
            message: text_of("Message"),
            location: stack.as_deref().and_then(dotnet_location),
        });
    }
    Ok(report)
}

/// `hh:mm:ss.fffffff` in milliseconds.
fn parse_duration(s: &str) -> Option<f64> {
    let mut parts = s.split(':');
    let (h, m, sec) = (parts.next()?, parts.next()?, parts.next()?);
    Some((h.parse::<f64>().ok()? * 3600.0 + m.parse::<f64>().ok()? * 60.0 + sec.parse::<f64>().ok()?) * 1000.0)
}

/// `   at Ns.Class.Method() in /src/Tests.cs:line 21`: the first frame with a file.
fn dotnet_location(stack: &str) -> Option<(PathBuf, usize)> {
    stack.lines().find_map(|l| {
        let (_, rest) = l.split_once(" in ")?;
        let (path, line) = rest.rsplit_once(":line ")?;
        Some((PathBuf::from(path.trim()), line.trim().parse::<usize>().ok()?.checked_sub(1)?))
    })
}

/// A Vitest `--reporter=json` or Jest `--json` report (Vitest writes Jest's format).
pub fn parse_json(json: &str) -> Result<Report, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| format!("test report: {e}"))?;
    let mut report = Report::default();
    for file in v["testResults"].as_array().into_iter().flatten() {
        let path = PathBuf::from(file["name"].as_str().unwrap_or(""));
        let assertions = file["assertionResults"].as_array().cloned().unwrap_or_default();
        if assertions.is_empty() && file["status"] == "failed" {
            let message = strip_ansi(file["message"].as_str().unwrap_or("")).trim().to_string();
            report.broken.push((path.clone(), message));
            continue;
        }
        for a in assertions {
            let title = a["title"].as_str().unwrap_or("").to_string();
            let mut titles: Vec<String> = a["ancestorTitles"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|t| t.as_str().map(String::from))
                .collect();
            titles.push(title.clone());
            let outcome = match a["status"].as_str() {
                Some("passed") => Outcome::Passed,
                Some("failed") => Outcome::Failed,
                _ => Outcome::Skipped,
            };
            let failures: Vec<String> = a["failureMessages"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|m| m.as_str().map(strip_ansi))
                .collect();
            let location = failures.iter().find_map(|f| js_location(f, &path));
            let message = failures.iter().map(|f| without_stack(f)).collect::<Vec<_>>().join("\n\n");
            report.results.push(TestResult {
                file: Some(path.clone()),
                id: titles.join(" > "),
                name: title,
                outcome,
                duration_ms: a["duration"].as_f64(),
                message: (!message.is_empty()).then_some(message),
                location,
            });
        }
    }
    Ok(report)
}

/// The lines of an error before its stack.
fn without_stack(text: &str) -> String {
    let lines: Vec<&str> = text.lines().take_while(|l| !l.trim_start().starts_with("at ")).collect();
    lines.join("\n").trim().to_string()
}

/// The frame of a JavaScript stack in `file` (else the first outside `node_modules`):
/// `at fn (/src/a.test.ts:10:5)`, `at /src/a.test.ts:10:5`, `at file:///src/a.test.ts:10:5`.
fn js_location(stack: &str, file: &Path) -> Option<(PathBuf, usize)> {
    let frames: Vec<(PathBuf, usize)> = stack
        .lines()
        .filter_map(|l| {
            let rest = l.trim_start().strip_prefix("at ")?;
            let place = match (rest.rfind('('), rest.ends_with(')')) {
                (Some(k), true) => &rest[k + 1..rest.len() - 1],
                _ => rest,
            };
            let place = place.strip_prefix("file://").unwrap_or(place);
            let mut it = place.rsplitn(3, ':');
            let (_col, line, path) = (it.next()?, it.next()?, it.next()?);
            let line = line.parse::<usize>().ok()?.checked_sub(1)?;
            (!path.contains("node_modules") && !path.starts_with("node:") && !path.starts_with('<'))
                .then(|| (PathBuf::from(path), line))
        })
        .collect();
    frames.iter().find(|(p, _)| p == file).or(frames.first()).cloned()
}

/// Karma's console output (the default `progress` reporter, as `ng test` prints it).
pub fn parse_karma(output: &str, dir: &Path) -> Report {
    let mut report = Report::default();
    let lines: Vec<String> = output.lines().map(strip_ansi).collect();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i].trim_end();
        if line.contains("): Executed ") {
            report.rest_passed = true;
        }
        let failed = line
            .strip_suffix(" FAILED")
            .filter(|_| !line.contains("): Executed "))
            .and_then(|l| l.split_once(") ").map(|(_, name)| name.to_string()));
        i += 1;
        let Some(name) = failed else { continue };
        let mut detail = Vec::new();
        while i < lines.len() && lines[i].starts_with('\t') {
            detail.push(lines[i].trim().to_string());
            i += 1;
        }
        let message: Vec<&str> = detail.iter().map(String::as_str).filter(|l| !l.starts_with("at ")).collect();
        let location = detail.iter().filter(|l| l.starts_with("at ")).find_map(|l| {
            let place = l.rsplit_once('(')?.1.strip_suffix(')')?;
            let place = place.strip_prefix("webpack:///").unwrap_or(place);
            let mut it = place.rsplitn(3, ':');
            let (_col, line, path) = (it.next()?, it.next()?, it.next()?);
            Some((dir.join(path), line.parse::<usize>().ok()?.checked_sub(1)?))
        });
        report.results.push(TestResult {
            file: None,
            id: name.clone(),
            name,
            outcome: Outcome::Failed,
            duration_ms: None,
            message: (!message.is_empty()).then(|| message.join("\n")),
            location,
        });
    }
    report
}

/// Reads the report a finished run left (or its output, for Karma).
pub fn read_report(project: &TestProject, command: &TestCommand, output: &str) -> Result<Report, String> {
    match &command.report {
        None => Ok(parse_karma(output, &project.dir)),
        Some(path) => {
            let text = std::fs::read_to_string(path)
                .map_err(|_| "no test report: the build or the runner failed".to_string())?;
            if project.runner == Runner::Dotnet { parse_trx(&text) } else { parse_json(&text) }
        }
    }
}

// ----- Results and tests ---------------------------------------------------------

fn same_file(a: &Path, b: &Path) -> bool {
    a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(x), Ok(y)) if x == y)
}

/// The test of `project` a result is about: its file and id.
pub fn locate(project: &ProjectTests, r: &TestResult) -> Option<(PathBuf, String)> {
    let tests = |f: &'_ crate::testing::TestFile| -> Vec<TestItem> {
        f.items.iter().flat_map(|i| i.tests()).cloned().collect()
    };
    match project.project.runner {
        Runner::Dotnet => project
            .files
            .iter()
            .find_map(|f| tests(f).into_iter().find(|t| t.id == r.id).map(|t| (f.path.clone(), t.id))),
        Runner::Vitest | Runner::Jest => {
            let file = r.file.as_deref()?;
            let f = project.files.iter().find(|f| same_file(&f.path, file))?;
            let got: Vec<&str> = r.id.split(" > ").collect();
            tests(f)
                .into_iter()
                .find(|t| {
                    let want: Vec<&str> = t.id.split(" > ").collect();
                    want.len() == got.len() && want.iter().zip(&got).all(|(w, g)| title_matches(w, g))
                })
                .map(|t| (f.path.clone(), t.id))
        }
        Runner::Karma => project.files.iter().find_map(|f| {
            tests(f)
                .into_iter()
                .find(|t| title_matches(&t.id.replace(" > ", " "), &r.id))
                .map(|t| (f.path.clone(), t.id))
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{TestFile, scan_file};

    fn fixture(name: &str) -> String {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/test-results").join(name);
        std::fs::read_to_string(path).unwrap()
    }

    /// A project whose test file is the fixture's source, at the path the report names.
    fn project(runner: Runner, dir: &str, file: &str, source: &str) -> ProjectTests {
        let path = PathBuf::from(dir).join(file);
        let items = scan_file(runner, &path, &fixture(&format!("src/{source}")));
        ProjectTests {
            project: TestProject {
                name: "fx".into(),
                runner,
                dir: dir.into(),
                file: PathBuf::from(dir).join("package.json"),
            },
            files: vec![TestFile { path, items }],
        }
    }

    /// (located test id or "?", outcome, name) of each result, sorted.
    fn summary(p: &ProjectTests, r: &Report) -> Vec<(String, Outcome, String)> {
        let mut out: Vec<_> = r
            .results
            .iter()
            .map(|x| (locate(p, x).map_or("?".into(), |(_, id)| id), x.outcome, x.name.clone()))
            .collect();
        out.sort_by(|a, b| (&a.0, &a.2).cmp(&(&b.0, &b.2)));
        out
    }

    fn row(id: &str, o: Outcome, name: &str) -> (String, Outcome, String) {
        (id.into(), o, name.into())
    }

    #[test]
    fn reads_trx_from_dotnet_8_and_10() {
        use Outcome::*;
        for name in ["dotnet8.trx", "dotnet10.trx"] {
            let p = project(Runner::Dotnet, "/work/cs", "MathTests.cs", "MathTests.cs");
            let r = parse_trx(&fixture(name)).unwrap();
            assert_eq!(
                summary(&p, &r),
                vec![
                    row("Fx.Tests.MathTests+Nested.Inner", Passed, "Fx.Tests.MathTests+Nested.Inner"),
                    row("Fx.Tests.MathTests.Adds", Passed, "Fx.Tests.MathTests.Adds"),
                    row("Fx.Tests.MathTests.Fails_on_purpose", Failed, "Fx.Tests.MathTests.Fails_on_purpose"),
                    row("Fx.Tests.MathTests.Skipped", Skipped, "Fx.Tests.MathTests.Skipped"),
                    row("Fx.Tests.MathTests.Sums", Passed, "Fx.Tests.MathTests.Sums(a: 1, b: 1, sum: 2)"),
                    row("Fx.Tests.MathTests.Sums", Failed, "Fx.Tests.MathTests.Sums(a: 2, b: 2, sum: 5)"),
                    row("Fx.Tests.MathTests.Throws", Failed, "Throws with a message"),
                ],
                "{name}"
            );
            let fail = r.results.iter().find(|x| x.name.ends_with("sum: 5)")).unwrap();
            assert_eq!(
                fail.message.as_deref(),
                Some("Assert.Equal() Failure: Values differ\nExpected: 5\nActual:   4")
            );
            assert_eq!(fail.location, Some((PathBuf::from("/work/cs/MathTests.cs"), 20)));
            let skipped = r.results.iter().find(|x| x.outcome == Skipped).unwrap();
            assert_eq!(skipped.message.as_deref(), Some("not today"));
            assert!(r.results.iter().all(|x| x.duration_ms.is_some()));
        }
    }

    #[test]
    fn reads_vitest_2_and_3_and_jest_29_reports() {
        use Outcome::*;
        for (name, dir) in [("vitest2.json", "/work/js"), ("vitest3.json", "/work/js"), ("jest29.json", "/work/jest")] {
            let (runner, src) = if name.starts_with("jest") {
                (Runner::Jest, "jest.math.test.js")
            } else {
                (Runner::Vitest, "vitest.math.test.js")
            };
            let p = project(runner, dir, "math.test.js", src);
            let r = parse_json(&fixture(name)).unwrap();
            assert_eq!(
                summary(&p, &r),
                vec![
                    row("add > %i + %i = %i", Passed, "1 + 1 = 2"),
                    row("add > %i + %i = %i", Failed, "2 + 2 = 5"),
                    row("add > adds two numbers", Passed, "adds two numbers"),
                    row("add > fails on purpose", Failed, "fails on purpose"),
                    row("add > nested > is skipped", Skipped, "is skipped"),
                    row("add > nested > is todo", Skipped, "is todo"),
                    row("add > nested > throws", Failed, "throws"),
                    row("top level passes", Passed, "top level passes"),
                ],
                "{name}"
            );
            let fail = r.results.iter().find(|x| x.name == "fails on purpose").unwrap();
            let line = if runner == Runner::Jest { 8 } else { 9 };
            assert_eq!(fail.location, Some((PathBuf::from(dir).join("math.test.js"), line)), "{name}");
            assert!(fail.message.as_deref().unwrap().contains('4'), "{name}: {:?}", fail.message);
            assert!(fail.message.as_deref().unwrap().contains("Object.is equality"), "{name}: {:?}", fail.message);
            assert!(!fail.message.as_deref().unwrap().contains("node_modules"));
            let throws = r.results.iter().find(|x| x.name == "throws").unwrap();
            assert_eq!(throws.message.as_deref(), Some("Error: boom"), "{name}");
            assert_eq!(r.broken.len(), 1, "{name}");
            assert!(r.broken[0].0.ends_with("broken.test.js"));
            assert!(r.broken[0].1.contains("does-not-exist"), "{name}: {}", r.broken[0].1);
        }
    }

    #[test]
    fn reads_karma_output() {
        let p = project(Runner::Karma, "/work/karma", "src/math.spec.js", "karma.math.spec.js");
        let r = parse_karma(&fixture("karma.txt"), Path::new("/work/karma"));
        assert!(r.rest_passed);
        assert_eq!(
            summary(&p, &r),
            vec![
                row("add > fails on purpose", Outcome::Failed, "add fails on purpose"),
                row("add > nested > throws", Outcome::Failed, "add nested throws"),
            ]
        );
        let fail = r.results.iter().find(|x| x.name == "add fails on purpose").unwrap();
        assert_eq!(fail.message.as_deref(), Some("Expected 3 to be 4."));
        assert_eq!(fail.location, Some((PathBuf::from("/work/karma/src/math.spec.js"), 8)));
    }

    #[test]
    fn a_failed_build_leaves_no_report_and_its_errors_are_problems() {
        let p = TestProject {
            name: "fx".into(),
            runner: Runner::Dotnet,
            dir: "/work/cs".into(),
            file: "/work/cs/Fx.Tests.csproj".into(),
        };
        let dir = tempfile::tempdir().unwrap();
        let cmd = command(&p, &[], dir.path(), 1);
        assert!(read_report(&p, &cmd, "").is_err());
        let problems: Vec<_> = fixture("dotnet8-build-error.txt")
            .lines()
            .filter_map(|l| crate::problems::parse_line(l, Path::new("/work/cs")))
            .collect();
        assert_eq!(problems.len(), 1);
        assert_eq!((problems[0].line, problems[0].message.as_str()), (9, "; expected"));
    }

    #[test]
    fn debug_plans() {
        let dir = Path::new("/tmp/r");
        let dotnet =
            TestProject { name: "T".into(), runner: Runner::Dotnet, dir: "/w/T".into(), file: "/w/T/T.csproj".into() };
        match debug_plan(&dotnet, &[], dir, 3).unwrap() {
            DebugPlan::Attach { command: c, env } => {
                assert_eq!(c, command(&dotnet, &[], dir, 3), "the same run, with the host waiting");
                assert!(env.contains(&("VSTEST_HOST_DEBUG".into(), "1".into())), "{env:?}");
            }
            p => panic!("{p:?}"),
        }

        // The runner from the project's node_modules, or a parent's (workspaces hoist them).
        let ws = tempfile::tempdir().unwrap();
        let web = ws.path().join("apps/web");
        std::fs::create_dir_all(web.join("src")).unwrap();
        let vitest = TestProject {
            name: "web".into(),
            runner: Runner::Vitest,
            dir: web.clone(),
            file: web.join("package.json"),
        };
        let missing = debug_plan(&vitest, &[], dir, 1).unwrap_err();
        assert!(missing.contains("npm install"), "{missing}");
        let script = ws.path().join("node_modules/vitest/vitest.mjs");
        std::fs::create_dir_all(script.parent().unwrap()).unwrap();
        std::fs::write(&script, "").unwrap();
        let t = Target { file: web.join("src/a.test.ts"), id: "cart > adds".into(), kind: ItemKind::Test };
        match debug_plan(&vitest, std::slice::from_ref(&t), dir, 4).unwrap() {
            DebugPlan::Node { program, args, cwd, report } => {
                assert_eq!(program, script);
                assert_eq!(cwd, web);
                assert_eq!(report, dir.join("hutaca-4.json"));
                assert_eq!(args[0], "run");
                for a in ["--no-file-parallelism", "--testTimeout=0", "src/a.test.ts", "-t", "^cart adds$"] {
                    assert!(args.iter().any(|x| x == a), "{a} in {args:?}");
                }
                assert!(args.contains(&format!("--outputFile.json={}", report.display())), "{args:?}");
            }
            p => panic!("{p:?}"),
        }

        let jest_script = ws.path().join("node_modules/jest/bin/jest.js");
        std::fs::create_dir_all(jest_script.parent().unwrap()).unwrap();
        std::fs::write(&jest_script, "").unwrap();
        let jest = TestProject { runner: Runner::Jest, ..vitest.clone() };
        match debug_plan(&jest, &[], dir, 5).unwrap() {
            DebugPlan::Node { program, args, .. } => {
                assert_eq!(program, jest_script);
                assert!(args.iter().any(|a| a == "--runInBand"), "{args:?}");
                assert!(!args.iter().any(|a| a == "-t"), "everything: {args:?}");
            }
            p => panic!("{p:?}"),
        }
        let karma = TestProject { runner: Runner::Karma, ..vitest };
        assert!(debug_plan(&karma, &[], dir, 6).unwrap_err().contains("browser"));
    }

    #[test]
    fn reads_the_test_hosts_process_id() {
        assert_eq!(testhost_pid("Process Id: 6466, Name: dotnet"), Some(6466));
        assert_eq!(testhost_pid("  Process Id: 12, Name: testhost"), Some(12));
        assert_eq!(
            testhost_pid("Host debugging is enabled. Please attach debugger to testhost process to continue."),
            None
        );
        assert_eq!(testhost_pid("Process Id: , Name: x"), None);
    }

    #[test]
    fn builds_the_runner_commands() {
        let dir = Path::new("/tmp/r");
        let dotnet =
            TestProject { name: "T".into(), runner: Runner::Dotnet, dir: "/w/T".into(), file: "/w/T/T.csproj".into() };
        let t = |id: &str, kind| Target { file: "/w/T/A.cs".into(), id: id.into(), kind };
        let c = command(&dotnet, &[t("Ns.A.B", ItemKind::Test), t("Ns.C", ItemKind::Group)], dir, 7);
        assert_eq!(
            c.command,
            "dotnet test \"/w/T/T.csproj\" --nologo --results-directory \"/tmp/r\" --logger \"trx;LogFileName=hutaca-7.trx\" \
             --filter \"FullyQualifiedName=Ns.A.B|FullyQualifiedName~Ns.C.|FullyQualifiedName~Ns.C+\""
        );
        assert_eq!(c.report, Some(dir.join("hutaca-7.trx")));
        assert!(!command(&dotnet, &[], dir, 1).command.contains("--filter"));

        let vitest = TestProject {
            name: "w".into(),
            runner: Runner::Vitest,
            dir: "/w/web".into(),
            file: "/w/web/package.json".into(),
        };
        let t = |file: &str, id: &str, kind| Target { file: PathBuf::from("/w/web").join(file), id: id.into(), kind };
        let c = command(&vitest, &[t("src/a.test.ts", "cart > adds %i (x)", ItemKind::Test)], dir, 2);
        assert_eq!(
            c.command,
            format!(
                "npx vitest run --reporter=default --reporter=json --outputFile.json=\"{}\" \"src/a.test.ts\" -t \"^cart adds .* \\(x\\)$\"",
                dir.join("hutaca-2.json").display()
            )
        );
        let c = command(
            &vitest,
            &[t("src/a.test.ts", "cart", ItemKind::Group), t("src/b.test.ts", "x", ItemKind::Test)],
            dir,
            3,
        );
        assert!(c.command.ends_with("\"src/a.test.ts\" \"src/b.test.ts\" -t \"(?:^cart |^x$)\""), "{}", c.command);
        let c = command(&vitest, &[t("src/a.test.ts", "", ItemKind::Group)], dir, 4);
        assert!(c.command.ends_with("\"src/a.test.ts\""), "a whole file: {}", c.command);

        let jest = TestProject { runner: Runner::Jest, ..vitest.clone() };
        assert_eq!(
            command(&jest, &[], dir, 5).command,
            format!("npx jest --json --outputFile=\"{}\" --testLocationInResults", dir.join("hutaca-5.json").display())
        );
        let karma = TestProject { runner: Runner::Karma, ..vitest };
        assert_eq!(
            command(&karma, &[], dir, 6),
            TestCommand { command: "npx karma start --single-run".into(), cwd: "/w/web".into(), report: None }
        );
    }
}
