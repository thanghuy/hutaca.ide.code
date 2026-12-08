//! The tests Hutaca finds without building, against what the runners themselves list for the example
//! workspace: `vitest list` and `dotnet test --list-tests`. Slow (npm install, a .NET build), so only when
//! `HUTACA_LIST_TESTS` is set, as CI does on Linux.

use std::path::{Path, PathBuf};
use std::process::Command;

use hutaca_core::testing::{ProjectTests, Runner, TestCache, TestItem, title_matches};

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

/// Runs `line` in a shell in `dir`; its standard output.
fn shell(dir: &Path, line: &str) -> String {
    let out = if cfg!(windows) {
        Command::new("cmd").args(["/C", line]).current_dir(dir).output()
    } else {
        Command::new("sh").args(["-c", line]).current_dir(dir).output()
    }
    .unwrap();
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
