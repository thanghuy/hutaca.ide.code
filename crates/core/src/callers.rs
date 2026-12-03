//! Who calls this function? (Ctrl+F12) and where is it defined? (F12),
//! answered from the source text when no language server is running.
//!
//! The language server's call hierarchy is exact; this is the fallback that
//! always works, instantly, with no setup. It reads the tokens of each file
//! (so comments and strings never match), tells calls from definitions by the
//! tokens around the name, and names the function each call sits in by
//! tracking braces.

use std::path::{Path, PathBuf};
use std::thread;

use crate::highlight::{Token, TokenKind, tokenize};
use crate::lang::{CSHARP_DEF_PREFIX, Family, Language, TS_DEF_PREFIX};
use crate::text::LineIndex;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SymbolKind {
    Call,
    Definition,
}

/// One call (or definition) of a name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallSite {
    pub path: PathBuf,
    /// 0-based.
    pub line: usize,
    /// 0-based, in chars.
    pub column: usize,
    /// The function (or class) the call is written in; empty at file level.
    pub caller: String,
    /// The trimmed source line.
    pub text: String,
    pub kind: SymbolKind,
}

/// A name found in one file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Occurrence {
    pub name: String,
    pub offset: usize,
    pub container: String,
    pub kind: SymbolKind,
}

/// Every call and definition in `text`, optionally only of `only`.
pub fn analyze(text: &str, lang: Language, only: Option<&str>) -> Vec<Occurrence> {
    let csharp = lang.is_csharp();
    let all = tokenize(text, lang);
    // Significant tokens only: no whitespace or comments.
    let toks: Vec<Token> = all.into_iter().filter(|t| !t.is_trivia()).collect();
    let s = |i: usize| toks[i].text(text);

    let mut out = Vec::new();
    let mut stack: Vec<String> = Vec::new();
    let mut pending: Option<String> = None;
    let mut arrow_candidate: Option<String> = None;

    for i in 0..toks.len() {
        let t = toks[i];
        if t.kind == TokenKind::Punct {
            match s(i) {
                "{" => {
                    let name = pending.take().or_else(|| stack.last().cloned()).unwrap_or_default();
                    stack.push(name);
                    arrow_candidate = None;
                }
                "}" => {
                    stack.pop();
                    pending = None;
                }
                ";" => {
                    pending = None;
                    arrow_candidate = None;
                }
                "," => arrow_candidate = None,
                // `foo(` is a call: an arrow inside it belongs to the call, not to `x = foo(..)`.
                "(" if i > 0 && (toks[i - 1].is_word() || s(i - 1) == ">") => arrow_candidate = None,
                "=>" => {
                    if pending.is_none() {
                        pending = arrow_candidate.take();
                    }
                }
                "=" if i > 0 && toks[i - 1].is_word() && toks[i - 1].kind != TokenKind::Keyword => {
                    arrow_candidate = Some(s(i - 1).to_string());
                }
                _ => {}
            }
            continue;
        }
        if t.kind == TokenKind::Keyword {
            if matches!(s(i), "class" | "interface" | "struct" | "record" | "enum" | "namespace")
                && let Some(next) = toks.get(i + 1)
                && next.is_word()
            {
                pending = Some(s(i + 1).to_string());
            }
            continue;
        }
        if !t.is_word() {
            continue;
        }
        let name = s(i);
        // Must be followed by `(`, possibly after C# generic arguments.
        let Some(open) = call_paren(&toks, text, i + 1, csharp) else { continue };
        let kind = if is_definition(&toks, text, i, open, lang) { SymbolKind::Definition } else { SymbolKind::Call };
        // Every definition is tracked (it names the calls inside it); only matches are reported.
        if only.is_none_or(|o| o == name) {
            let container = pending.clone().or_else(|| stack.last().cloned()).unwrap_or_default();
            out.push(Occurrence { name: name.to_string(), offset: t.start, container, kind });
        }
        if kind == SymbolKind::Definition {
            pending = Some(name.to_string());
        }
    }
    out
}

/// Index of the `(` after a name at `i`, skipping `<T, U>` in C#.
fn call_paren(toks: &[Token], text: &str, i: usize, csharp: bool) -> Option<usize> {
    let t = toks.get(i)?;
    if t.kind == TokenKind::Punct && t.text(text) == "(" {
        return Some(i);
    }
    if csharp && t.kind == TokenKind::Punct && t.text(text) == "<" {
        let mut depth = 0;
        for (j, tok) in toks.iter().enumerate().skip(i).take(24) {
            match (tok.kind, tok.text(text)) {
                (TokenKind::Punct, "<") => depth += 1,
                (TokenKind::Punct, ">") => {
                    depth -= 1;
                    if depth == 0 {
                        let next = toks.get(j + 1)?;
                        return (next.kind == TokenKind::Punct && next.text(text) == "(").then_some(j + 1);
                    }
                }
                (TokenKind::Punct, "," | "." | "?" | "[" | "]") => {}
                (TokenKind::Type | TokenKind::Ident | TokenKind::Keyword | TokenKind::Function, _) => {}
                _ => return None,
            }
        }
    }
    None
}

fn is_definition(toks: &[Token], text: &str, i: usize, open: usize, lang: Language) -> bool {
    let csharp = lang.is_csharp();
    let Some(prev) = i.checked_sub(1).map(|p| toks[p]) else {
        return followed_by_body(toks, text, open, lang);
    };
    let ptext = prev.text(text);
    match prev.kind {
        TokenKind::Keyword => {
            if csharp {
                CSHARP_DEF_PREFIX.binary_search(&ptext).is_ok()
            } else {
                TS_DEF_PREFIX.binary_search(&ptext).is_ok()
            }
        }
        // A return type: `Task Foo(` / `OrderDto Map(`.
        TokenKind::Type | TokenKind::Ident | TokenKind::Function => csharp,
        TokenKind::Punct => match ptext {
            ">" if csharp => closes_generic_type(toks, text, i - 1),
            "]" if csharp => i >= 2 && toks[i - 2].text(text) == "[",
            "{" | "}" | ";" => followed_by_body(toks, text, open, lang),
            _ => false,
        },
        _ => false,
    }
}

/// After the `(` at `open`: `) {` (or `): Type {` in TypeScript) means a body.
fn followed_by_body(toks: &[Token], text: &str, open: usize, lang: Language) -> bool {
    let mut depth = 0;
    let mut close = None;
    for (j, t) in toks.iter().enumerate().skip(open) {
        if t.kind != TokenKind::Punct {
            continue;
        }
        match t.text(text) {
            "(" => depth += 1,
            ")" => {
                depth -= 1;
                if depth == 0 {
                    close = Some(j);
                    break;
                }
            }
            // `{` inside the parens is an object literal argument; keep going for those.
            ";" | "}" if depth <= 1 => return false,
            _ => {}
        }
    }
    let Some(close) = close else { return false };
    let Some(next) = toks.get(close + 1) else { return false };
    match (next.kind, next.text(text)) {
        (TokenKind::Punct, "{") => true,
        (TokenKind::Punct, ":") => !lang.is_csharp(),
        _ => false,
    }
}

/// `Task<IActionResult> Get(`: is the `>` at `gt` the end of a type?
fn closes_generic_type(toks: &[Token], text: &str, gt: usize) -> bool {
    let mut depth = 0;
    let mut j = gt;
    loop {
        let t = toks[j];
        match (t.kind, t.text(text)) {
            (TokenKind::Punct, ">") => depth += 1,
            (TokenKind::Punct, "<") => {
                depth -= 1;
                if depth == 0 {
                    return j > 0 && toks[j - 1].is_word();
                }
            }
            (TokenKind::Punct, "," | "." | "?" | "[" | "]") => {}
            (TokenKind::Type | TokenKind::Ident | TokenKind::Keyword | TokenKind::Function, _) => {}
            _ => return false,
        }
        if j == 0 || gt - j > 24 {
            return false;
        }
        j -= 1;
    }
}

fn sites_in(path: &Path, text: &str, name: &str, kind: SymbolKind) -> Vec<CallSite> {
    let lang = Language::from_path(path);
    let occurrences = analyze(text, lang, Some(name));
    if occurrences.is_empty() {
        return Vec::new();
    }
    let index = LineIndex::new(text);
    occurrences
        .into_iter()
        .filter(|o| o.kind == kind)
        .map(|o| {
            let (line, column) = index.position(text, o.offset);
            CallSite {
                path: path.to_path_buf(),
                line,
                column,
                caller: o.container,
                text: text[index.line_range(text, line)].trim().to_string(),
                kind,
            }
        })
        .collect()
}

/// Files a search for a name in a `family` file should read.
pub fn same_family(files: &[PathBuf], family: Family) -> Vec<PathBuf> {
    files.iter().filter(|p| Language::from_path(p).family() == family).cloned().collect()
}

/// Searches `files` in parallel. `read` returns a file's current text (the
/// editor passes unsaved buffers through it).
pub fn find<F>(files: &[PathBuf], name: &str, kind: SymbolKind, read: F) -> Vec<CallSite>
where
    F: Fn(&Path) -> Option<String> + Sync,
{
    if name.is_empty() {
        return Vec::new();
    }
    let workers = thread::available_parallelism().map_or(4, |n| n.get()).min(8);
    let chunk = files.len().div_ceil(workers).max(1);
    let mut results: Vec<CallSite> = thread::scope(|scope| {
        let handles: Vec<_> = files
            .chunks(chunk)
            .map(|part| {
                let read = &read;
                scope.spawn(move || {
                    let mut found = Vec::new();
                    for path in part {
                        if let Some(text) = read(path)
                            && text.contains(name)
                        {
                            found.extend(sites_in(path, &text, name, kind));
                        }
                    }
                    found
                })
            })
            .collect();
        handles.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
    });
    results.sort_by(|a, b| a.path.cmp(&b.path).then(a.line.cmp(&b.line)).then(a.column.cmp(&b.column)));
    results
}

/// Ctrl+F12 without a language server.
pub fn find_callers<F>(files: &[PathBuf], name: &str, read: F) -> Vec<CallSite>
where
    F: Fn(&Path) -> Option<String> + Sync,
{
    find(files, name, SymbolKind::Call, read)
}

/// F12 without a language server.
pub fn find_definitions<F>(files: &[PathBuf], name: &str, read: F) -> Vec<CallSite>
where
    F: Fn(&Path) -> Option<String> + Sync,
{
    find(files, name, SymbolKind::Definition, read)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONTROLLER: &str = r#"using Dapper;
namespace OneApi.Controllers;

[ApiController]
[Route("api/[controller]")]
public class OrdersController : ControllerBase
{
    private readonly IDbConnectionFactory _db;

    public OrdersController(IDbConnectionFactory db) => _db = db;

    [HttpGet("{distributorId:int}")]
    public async Task<IActionResult> GetOrders(int distributorId, int pageSize = 50)
    {
        using var conn = _db.Create();
        const string sql = @"SELECT TOP (@pageSize) Id
                             FROM dbo.SalesOrder // GetOrders( in a string
                             ORDER BY CreatedAt DESC";
        var orders = await conn.QueryAsync<OrderDto>(sql, new { distributorId, pageSize });
        var total = orders.Sum(o => o.Total);
        // GetOrders(1) in a comment
        return Ok(new { count = orders.Count(), total, orders });
    }

    public Task<IActionResult> Latest() => GetOrders(1);

    private static int[] Ids() { return Array.Empty<int>(); }
}

public class Report
{
    public async Task Run(OrdersController c)
    {
        if (true) { await c.GetOrders(7); }
    }
}
"#;

    const COMPONENT: &str = r#"import { Component } from '@angular/core';

@Component({ selector: 'app-orders', templateUrl: './orders.component.html' })
export class OrdersComponent {
  orders: Order[] = [];

  constructor(private api: OrdersApi) {}

  ngOnInit(): void {
    this.load();
  }

  load() {
    this.api.getOrders(1).subscribe(o => this.orders = o);
  }

  refresh = () => {
    this.load();
  };

  async save(order: Order): Promise<void> {
    await this.api.save(order);
    this.load();
  }
}

function helper() { return new OrdersComponent(null).load(); }
"#;

    fn names(occ: &[Occurrence], kind: SymbolKind) -> Vec<(String, String)> {
        occ.iter().filter(|o| o.kind == kind).map(|o| (o.name.clone(), o.container.clone())).collect()
    }

    #[test]
    fn csharp_calls_and_definitions() {
        let occ = analyze(CONTROLLER, Language::CSharp, None);
        let defs = names(&occ, SymbolKind::Definition);
        assert!(defs.contains(&("OrdersController".into(), "OrdersController".into())), "{defs:?}");
        assert!(defs.contains(&("GetOrders".into(), "OrdersController".into())), "{defs:?}");
        assert!(defs.contains(&("Latest".into(), "OrdersController".into())), "{defs:?}");
        assert!(defs.contains(&("Ids".into(), "OrdersController".into())), "{defs:?}");
        assert!(defs.contains(&("Run".into(), "Report".into())), "{defs:?}");

        let calls = names(&occ, SymbolKind::Call);
        assert!(calls.contains(&("Create".into(), "GetOrders".into())), "{calls:?}");
        assert!(calls.contains(&("QueryAsync".into(), "GetOrders".into())), "{calls:?}");
        assert!(calls.contains(&("Sum".into(), "GetOrders".into())), "{calls:?}");
        assert!(calls.contains(&("Ok".into(), "GetOrders".into())), "{calls:?}");
        assert!(calls.contains(&("Empty".into(), "Ids".into())), "{calls:?}");
        // Only the two real calls: not the definition, the comment or the string.
        let get_orders: Vec<_> = calls.iter().filter(|(n, _)| n == "GetOrders").collect();
        assert_eq!(get_orders, vec![&("GetOrders".into(), "Latest".into()), &("GetOrders".into(), "Run".into())]);
    }

    #[test]
    fn typescript_calls_and_definitions() {
        let occ = analyze(COMPONENT, Language::TypeScript, None);
        let defs = names(&occ, SymbolKind::Definition);
        for d in ["ngOnInit", "load", "save", "helper"] {
            assert!(defs.iter().any(|(n, _)| n == d), "{d} missing from {defs:?}");
        }
        let calls: Vec<_> = names(&occ, SymbolKind::Call).into_iter().filter(|(n, _)| n == "load").collect();
        assert_eq!(
            calls,
            vec![
                ("load".into(), "ngOnInit".into()),
                ("load".into(), "refresh".into()),
                ("load".into(), "save".into()),
                ("load".into(), "helper".into()),
            ]
        );
        let api_save = names(&occ, SymbolKind::Call).into_iter().filter(|(n, _)| n == "save").count();
        assert_eq!(api_save, 1, "this.api.save is a call, save(order) a definition");
    }

    #[test]
    fn workspace_search_reports_positions() {
        let dir = tempfile::tempdir().unwrap();
        let cs = dir.path().join("OrdersController.cs");
        let ts = dir.path().join("orders.component.ts");
        std::fs::write(&cs, CONTROLLER).unwrap();
        std::fs::write(&ts, COMPONENT).unwrap();
        let files = vec![cs.clone(), ts.clone()];
        let read = |p: &Path| std::fs::read_to_string(p).ok();

        let callers = find_callers(&same_family(&files, Family::CSharp), "GetOrders", read);
        assert_eq!(callers.len(), 2, "{callers:?}");
        assert_eq!(callers[0].caller, "Latest");
        assert_eq!(callers[0].text, "public Task<IActionResult> Latest() => GetOrders(1);");
        let line = CONTROLLER.lines().position(|l| l.contains("Latest()")).unwrap();
        assert_eq!(callers[0].line, line);
        assert_eq!(callers[0].column, CONTROLLER.lines().nth(line).unwrap().find("GetOrders").unwrap());
        assert_eq!(callers[1].caller, "Run");

        let defs = find_definitions(&files, "load", read);
        assert_eq!(defs.len(), 1);
        assert_eq!(defs[0].path, ts);

        let web = same_family(&files, Family::Web);
        assert_eq!(web, vec![ts]);
    }

    #[test]
    fn unsaved_buffers_win() {
        let files = vec![PathBuf::from("/virtual/a.ts")];
        let found = find_callers(&files, "go", |_| Some("function a() { go(); }".into()));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].caller, "a");
    }

    #[test]
    fn many_files_quickly() {
        let files: Vec<PathBuf> = (0..2000).map(|i| PathBuf::from(format!("/v/f{i}.cs"))).collect();
        let t = std::time::Instant::now();
        let found = find_callers(&files, "GetOrders", |_| Some(CONTROLLER.to_string()));
        assert_eq!(found.len(), 4000);
        assert!(t.elapsed().as_secs() < 5, "{:?}", t.elapsed());
    }
}
