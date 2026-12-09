//! The tests Hutaca finds without building, against what the runners themselves list for the example
//! workspace (`vitest list`, `dotnet test --list-tests`), and real runs of them read back from the runners'
//! reports. Slow (npm install, a .NET build), so only when `HUTACA_LIST_TESTS` is set, as CI does on Linux.

use std::path::{Path, PathBuf};
use std::process::Command;

use hutaca_core::testing::{ItemKind, ProjectTests, Runner, TestCache, TestItem, title_matches};
use hutaca_core::testrun::{self, Outcome, Target};

fn wanted() -> bool {
    std::env::var_os("HUTACA_LIST_TESTS").is_some_and(|v| !v.is_empty())
}

fn example() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/onetech").canonicalize().unwrap()
}

fn discovered(runner: Runner) -> ProjectTests {
    let files = hutaca_core::workspace::scan_files(&example());
    TestCache::default().discover(&files).into_iter().find(|p| p.project.runner == runner).expect("test project")
}

/// `line` for the shell, as `hutaca_runner::shell_command` builds it.
fn shell_command(line: &str) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut c = Command::new("cmd");
        c.raw_arg("/D /S /C").raw_arg(format!("\"{line}\""));
        c
    }
    #[cfg(not(windows))]
    {
        let mut c = Command::new("sh");
        c.arg("-c").arg(line);
        c
    }
}

/// Runs `line` in a shell in `dir`; its standard output.
fn shell(dir: &Path, line: &str) -> String {
    let out = shell_command(line).current_dir(dir).output().unwrap();
    assert!(
        out.status.success(),
        "{line}: {}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Copies `from` into `to`, as the runners write into the project folder.
fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().map(Result::unwrap) {
        let target = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &target);
        } else {
            std::fs::copy(e.path(), target).unwrap();
        }
    }
}

/// Every listed name is one Hutaca found, and every test Hutaca found that the runner runs is listed.
fn compare(listed: &[String], ours: &[(&TestItem, String)]) {
    for name in listed {
        assert!(ours.iter().any(|(_, o)| title_matches(o, name)), "listed but not found: {name}\nfound: {ours:#?}");
    }
    for (item, o) in ours {
        if !item.skip {
            assert!(listed.iter().any(|l| title_matches(o, l)), "found but not listed: {o}\nlisted: {listed:#?}");
        }
    }
}

/// (project, file, test id, 1-based line) of every test in the example workspace.
#[test]
fn the_example_workspace_has_these_tests() {
    let root = example();
    let files = hutaca_core::workspace::scan_files(&root);
    let mut rows = Vec::new();
    for p in TestCache::default().discover(&files) {
        for f in &p.files {
            let rel = f.path.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
            for t in f.items.iter().flat_map(TestItem::tests) {
                rows.push(format!(
                    "{} {rel}:{} {}{}",
                    p.project.name,
                    t.line + 1,
                    t.id,
                    if t.skip { " (skipped)" } else { "" }
                ));
            }
        }
    }
    assert_eq!(
        rows,
        vec![
            "OneApi.Tests backend/OneApi.Tests/OrderDtoTests.cs:9 OneApi.Tests.OrderDtoTests.Orders_with_the_same_values_are_equal",
            "OneApi.Tests backend/OneApi.Tests/OrderTotalsTests.cs:9 OneApi.Tests.OrderTotalsTests.Empty_order_costs_nothing",
            "OneApi.Tests backend/OneApi.Tests/OrderTotalsTests.cs:17 OneApi.Tests.OrderTotalsTests.Line_is_quantity_times_price",
            "OneApi.Tests backend/OneApi.Tests/OrderTotalsTests.cs:23 OneApi.Tests.OrderTotalsTests.Sum_rounds",
            "OneApi.Tests backend/OneApi.Tests/OrderTotalsTests.cs:29 OneApi.Tests.OrderTotalsTests.Vat_rate_from_settings (skipped)",
            "OneApi.Tests backend/OneApi.Tests/OrderTotalsTests.cs:36 OneApi.Tests.OrderTotalsTests+WithVat.Adds_ten_percent",
            "OneApi.Tests backend/OneApi.Tests/OrderTotalsTests.cs:39 OneApi.Tests.OrderTotalsTests+WithVat.Rounds_to_whole_dong",
            "web-admin web-admin/src/app/orders/orders.api.spec.ts:18 OrdersApi > gets the orders of a distributor",
            "web-admin web-admin/src/app/orders/orders.api.spec.ts:23 OrdersApi > pages through long lists (skipped)",
            "web-shop web-shop/src/cart.test.ts:5 cart > is empty at first",
            "web-shop web-shop/src/cart.test.ts:9 cart > adds price times quantity",
            "web-shop web-shop/src/cart.test.ts:14 cart > discount > %i less %i%% is %i",
            "web-shop web-shop/src/cart.test.ts:21 cart > discount > caps at 50% (skipped)",
            "web-shop web-shop/src/cart.test.ts:25 a single line is its own total",
        ]
    );
}

#[test]
fn vitest_lists_what_hutaca_finds() {
    if !wanted() {
        return;
    }
    let project = discovered(Runner::Vitest);
    let dir = tempfile::tempdir().unwrap();
    copy_dir(&project.project.dir, dir.path());
    shell(dir.path(), "npm install --no-audit --no-fund --ignore-scripts vitest@^3");
    let json: serde_json::Value = serde_json::from_str(&shell(dir.path(), "npx vitest list --json")).unwrap();
    let listed: Vec<String> = json
        .as_array()
        .unwrap()
        .iter()
        .map(|t| {
            let file = Path::new(t["file"].as_str().unwrap())
                .strip_prefix(dir.path().canonicalize().unwrap())
                .unwrap()
                .to_path_buf();
            format!("{} > {}", file.to_string_lossy().replace('\\', "/"), t["name"].as_str().unwrap())
        })
        .collect();
    let ours: Vec<(&TestItem, String)> = project
        .files
        .iter()
        .flat_map(|f| {
            let rel = f.path.strip_prefix(&project.project.dir).unwrap().to_string_lossy().replace('\\', "/");
            f.items.iter().flat_map(TestItem::tests).map(move |t| (t, format!("{rel} > {}", t.id)))
        })
        .collect();
    assert_eq!(ours.len(), 5);
    compare(&listed, &ours);
}

#[test]
fn dotnet_lists_what_hutaca_finds() {
    if !wanted() {
        return;
    }
    let project = discovered(Runner::Dotnet);
    let out = shell(&project.project.dir, "dotnet test --list-tests --nologo");
    let listed: Vec<String> = out
        .lines()
        .skip_while(|l| !l.contains("The following Tests are available"))
        .skip(1)
        .map(str::trim)
        .filter(|l| !l.is_empty())
        // A theory's data rows: `Name(a: 1, b: 2)`.
        .map(|l| l.split_once('(').map_or(l, |(name, _)| name).to_string())
        .collect();
    let ours: Vec<(&TestItem, String)> = project
        .files
        .iter()
        .flat_map(|f| f.items.iter().flat_map(TestItem::tests))
        // xUnit lists a test by its DisplayName when it has one.
        .map(|t| (t, if t.id.ends_with(&format!(".{}", t.name)) { t.id.clone() } else { t.name.clone() }))
        .collect();
    assert_eq!(ours.len(), 7);
    compare(&listed, &ours);
}

/// Runs `targets` of `project` with the command Hutaca would use; (test id, outcome) of each result, sorted.
fn run(project: &ProjectTests, targets: &[Target], out: &Path) -> Vec<(String, Outcome)> {
    let dir = tempfile::tempdir().unwrap();
    let cmd = testrun::command(&project.project, targets, dir.path(), 1);
    let output = shell_command(&cmd.command).current_dir(out).output().unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    let report = testrun::read_report(&project.project, &cmd, &text).unwrap_or_else(|e| panic!("{e}\n{text}"));
    let mut rows: Vec<(String, Outcome)> = report
        .results
        .iter()
        .map(|r| (testrun::locate(project, r).map_or_else(|| format!("? {}", r.id), |(_, id)| id), r.outcome))
        .collect();
    rows.sort();
    rows
}

fn rows(list: &[(&str, Outcome)]) -> Vec<(String, Outcome)> {
    list.iter().map(|(id, o)| (id.to_string(), *o)).collect()
}

#[test]
fn vitest_runs_the_example() {
    if !wanted() {
        return;
    }
    use Outcome::*;
    let found = discovered(Runner::Vitest);
    let dir = tempfile::tempdir().unwrap();
    copy_dir(&found.project.dir, dir.path());
    shell(dir.path(), "npm install --no-audit --no-fund --ignore-scripts vitest@^3");
    // Point the project at the copy, which has node_modules.
    let root = dir.path().canonicalize().unwrap();
    let mut project = found.clone();
    project.project.dir = root.clone();
    for f in &mut project.files {
        f.path = root.join(f.path.strip_prefix(&found.project.dir).unwrap());
    }
    assert_eq!(
        run(&project, &[], &root),
        rows(&[
            ("a single line is its own total", Passed),
            ("cart > adds price times quantity", Passed),
            ("cart > discount > %i less %i%% is %i", Passed),
            ("cart > discount > %i less %i%% is %i", Passed),
            ("cart > discount > caps at 50%", Skipped),
            ("cart > is empty at first", Passed),
        ])
    );
    // One `each` test, then one group, by name.
    let file = project.files[0].path.clone();
    let t = |id: &str, kind| Target { file: file.clone(), id: id.into(), kind };
    assert_eq!(
        run(&project, &[t("cart > discount > %i less %i%% is %i", ItemKind::Test)], &root),
        rows(&[
            ("a single line is its own total", Skipped),
            ("cart > adds price times quantity", Skipped),
            ("cart > discount > %i less %i%% is %i", Passed),
            ("cart > discount > %i less %i%% is %i", Passed),
            ("cart > discount > caps at 50%", Skipped),
            ("cart > is empty at first", Skipped),
        ])
    );
    let group = run(&project, &[t("cart > discount", ItemKind::Group)], &root);
    assert_eq!(group.iter().filter(|(_, o)| *o == Passed).count(), 2, "{group:?}");
}

#[test]
fn dotnet_runs_the_example() {
    if !wanted() {
        return;
    }
    use Outcome::*;
    let project = discovered(Runner::Dotnet);
    let all = run(&project, &[], &project.project.dir);
    assert_eq!(
        all,
        rows(&[
            ("OneApi.Tests.OrderDtoTests.Orders_with_the_same_values_are_equal", Passed),
            ("OneApi.Tests.OrderTotalsTests+WithVat.Adds_ten_percent", Passed),
            ("OneApi.Tests.OrderTotalsTests+WithVat.Rounds_to_whole_dong", Passed),
            ("OneApi.Tests.OrderTotalsTests.Empty_order_costs_nothing", Passed),
            ("OneApi.Tests.OrderTotalsTests.Line_is_quantity_times_price", Passed),
            ("OneApi.Tests.OrderTotalsTests.Line_is_quantity_times_price", Passed),
            ("OneApi.Tests.OrderTotalsTests.Sum_rounds", Passed),
            ("OneApi.Tests.OrderTotalsTests.Vat_rate_from_settings", Skipped),
        ])
    );
    let file = project.files.iter().find(|f| f.path.ends_with("OrderTotalsTests.cs")).unwrap().path.clone();
    let t = |id: &str, kind| Target { file: file.clone(), id: id.into(), kind };
    assert_eq!(
        run(&project, &[t("OneApi.Tests.OrderTotalsTests.Sum_rounds", ItemKind::Test)], &project.project.dir),
        rows(&[("OneApi.Tests.OrderTotalsTests.Sum_rounds", Passed)])
    );
    // A class runs its nested classes too.
    let class = run(&project, &[t("OneApi.Tests.OrderTotalsTests", ItemKind::Group)], &project.project.dir);
    assert_eq!(class.len(), 7, "{class:?}");
}
