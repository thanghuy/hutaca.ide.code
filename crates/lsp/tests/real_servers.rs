//! Ctrl+F12 and F12 against real language servers, on the example
//! workspace. Each test skips (passes with a note) when its server isn't
//! installed; CI installs typescript-language-server so the web one runs.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crossbeam_channel::unbounded;
use hutaca_core::lang::Family;
use hutaca_lsp::{LspClient, LspError, find_server};

fn example(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/onetech").join(rel).canonicalize().unwrap()
}

fn read(p: &Path) -> Option<String> {
    std::fs::read_to_string(p).ok()
}

/// Servers index lazily: retry until the answer is non-empty.
fn retry<T>(mut f: impl FnMut() -> Result<Vec<T>, LspError>) -> Vec<T> {
    let start = Instant::now();
    loop {
        match f() {
            Ok(v) if !v.is_empty() => return v,
            other if start.elapsed() > Duration::from_secs(60) => panic!("no answer: {:?}", other.map(|v| v.len())),
            _ => std::thread::sleep(Duration::from_millis(500)),
        }
    }
}

#[test]
fn typescript_callers_and_definition() {
    let root = example("web-admin");
    let Some(spec) = find_server(Family::Web, &root) else {
        eprintln!("skipped: no TypeScript language server on PATH");
        return;
    };
    eprintln!("using {} ({})", spec.name, spec.program.display());
    let (tx, _rx) = unbounded();
    let client = LspClient::start(&spec, &root, tx, Arc::new(|| {})).expect("start");
    assert!(client.supports_call_hierarchy(), "{} has no call hierarchy", spec.name);

    let file = example("web-admin/src/app/orders/orders.component.ts");
    let text = read(&file).unwrap();
    client.did_open(&file, "typescript", &text).unwrap();

    // Ctrl+F12 on the definition of load().
    let line = text.lines().position(|l| l.trim_start().starts_with("load()")).unwrap();
    let line_text = text.lines().nth(line).unwrap();
    let col = line_text.find("load").unwrap();
    let calls = retry(|| client.incoming_calls(&file, line, col, line_text, &read, Duration::from_secs(20)));
    let mut callers: Vec<_> = calls.iter().map(|c| c.caller.split(" · ").next().unwrap().to_string()).collect();
    callers.sort();
    assert_eq!(callers, vec!["ngOnInit", "refresh"], "{calls:?}");
    assert!(calls.iter().all(|c| c.text == "this.load();"), "{calls:?}");

    // F12 on a call of getOrders() goes to orders.api.ts.
    let call_line = text.lines().position(|l| l.contains("getOrders(")).unwrap();
    let call_text = text.lines().nth(call_line).unwrap();
    let defs = retry(|| {
        client.definition(
            &file,
            call_line,
            call_text.find("getOrders").unwrap(),
            call_text,
            &read,
            Duration::from_secs(20),
        )
    });
    assert!(defs[0].path.ends_with("orders.api.ts"), "{defs:?}");
    assert!(defs[0].text.starts_with("getOrders("), "{defs:?}");
    client.shutdown();
}

#[test]
fn csharp_callers() {
    let root = example("backend/OneApi");
    let Some(spec) = find_server(Family::CSharp, &root) else {
        eprintln!("skipped: no C# language server on PATH");
        return;
    };
    let (tx, _rx) = unbounded();
    let client = LspClient::start(&spec, &root, tx, Arc::new(|| {})).expect("start");
    let file = example("backend/OneApi/Controllers/OrdersController.cs");
    let text = read(&file).unwrap();
    client.did_open(&file, "csharp", &text).unwrap();
    let line = text.lines().position(|l| l.contains("Task<IActionResult> GetOrders(")).unwrap();
    let line_text = text.lines().nth(line).unwrap();
    let calls = retry(|| {
        client.incoming_calls(
            &file,
            line,
            line_text.find("GetOrders").unwrap(),
            line_text,
            &read,
            Duration::from_secs(30),
        )
    });
    assert!(calls.iter().any(|c| c.caller.starts_with("Latest")), "{calls:?}");
    client.shutdown();
}
