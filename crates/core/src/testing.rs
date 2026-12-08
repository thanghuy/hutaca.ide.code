//! Tests found without building, as VS Code's C# Dev Kit and Vitest extension do before a first run: the
//! test projects of a workspace (`.csproj` referencing `Microsoft.NET.Test.Sdk`, `package.json` depending
//! on Vitest, Jest, or Karma with Jasmine) and the tests in their source files, read with the tokenizer so
//! a test inside a comment or a string is never listed.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::Language;
use crate::highlight::{Token, TokenKind, tokenize};
use crate::text::LineIndex;

/// What runs a project's tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Runner {
    Dotnet,
    Vitest,
    Jest,
    Karma,
}

impl Runner {
    pub fn label(self) -> &'static str {
        match self {
            Runner::Dotnet => ".NET",
            Runner::Vitest => "Vitest",
            Runner::Jest => "Jest",
            Runner::Karma => "Karma",
        }
    }

    /// The word of the Test Explorer's `@` filter.
    pub fn tag(self) -> &'static str {
        match self {
            Runner::Dotnet => "dotnet",
            Runner::Vitest => "vitest",
            Runner::Jest => "jest",
            Runner::Karma => "karma",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestProject {
    /// The `.csproj` file's name, or `package.json`'s `name`.
    pub name: String,
    pub runner: Runner,
    /// The folder of the project file.
    pub dir: PathBuf,
    pub file: PathBuf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemKind {
    /// A test class, or a `describe` block.
    Group,
    Test,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestItem {
    pub kind: ItemKind,
    /// As shown: the method name (or xUnit's `DisplayName`), the class name, the `describe` / `it` title.
    pub name: String,
    /// What the runner calls it: `Namespace.Class.Method` (nested classes joined by `+`) for .NET, the
    /// titles joined by ` > ` for JavaScript.
    pub id: String,
    /// Zero-based line of the method name or of the `describe` / `it` call.
    pub line: usize,
    /// `[Fact(Skip = …)]`, `[Ignore]`, `it.skip`, `xit`, `it.todo`, or inside a skipped group.
    pub skip: bool,
    /// `it.only`, `fit`, `describe.only`.
    pub only: bool,
    /// The title is made when the test runs: `it.each` with `%s` / `$name`, or a template with `${…}`.
    pub dynamic: bool,
    pub children: Vec<TestItem>,
}

impl TestItem {
    /// Tests in this item, itself included.
    pub fn count(&self) -> usize {
        match self.kind {
            ItemKind::Test => 1,
            ItemKind::Group => self.children.iter().map(TestItem::count).sum(),
        }
    }

    /// Every test under this item, depth first.
    pub fn tests(&self) -> Vec<&TestItem> {
        let mut out = Vec::new();
        self.collect(&mut out);
        out
    }

    fn collect<'a>(&'a self, out: &mut Vec<&'a TestItem>) {
        match self.kind {
            ItemKind::Test => out.push(self),
            ItemKind::Group => self.children.iter().for_each(|c| c.collect(out)),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestFile {
    pub path: PathBuf,
    pub items: Vec<TestItem>,
}

impl TestFile {
    pub fn count(&self) -> usize {
        self.items.iter().map(TestItem::count).sum()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectTests {
    pub project: TestProject,
    /// Files with at least one test, sorted by path.
    pub files: Vec<TestFile>,
}

impl ProjectTests {
    pub fn count(&self) -> usize {
        self.files.iter().map(TestFile::count).sum()
    }
}

// ----- Projects ---------------------------------------------------------------

/// The test projects among the workspace's files.
pub fn find_projects(files: &[PathBuf]) -> Vec<TestProject> {
    let mut out = Vec::new();
    for f in files {
        let Some(name) = f.file_name().and_then(|n| n.to_str()) else { continue };
        let Some(dir) = f.parent() else { continue };
        let Ok(text) = std::fs::read_to_string(f) else { continue };
        let found = if name.ends_with(".csproj") {
            dotnet_project(&text).then(|| (name.trim_end_matches(".csproj").to_string(), Runner::Dotnet))
        } else if name == "package.json" {
            js_runner(&text).map(|r| (package_name(&text).unwrap_or_else(|| dir_name(dir)), r))
        } else {
            None
        };
        if let Some((name, runner)) = found {
            out.push(TestProject { name, runner, dir: dir.to_path_buf(), file: f.clone() });
        }
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.dir.cmp(&b.dir)));
    out
}

/// A project `dotnet test` runs: it references the test SDK (directly, as every xUnit, NUnit and MSTest
/// template does) or uses the MSTest SDK.
fn dotnet_project(csproj: &str) -> bool {
    csproj.contains("Microsoft.NET.Test.Sdk") || csproj.contains("MSTest.Sdk") || csproj.contains("<IsTestProject>true")
}

/// The test runner a `package.json` depends on: Vitest first (Angular's newer unit-test builder runs it),
/// then Jest, then Karma with Jasmine.
fn js_runner(package: &str) -> Option<Runner> {
    let json: serde_json::Value = serde_json::from_str(package).ok()?;
    let has =
        |dep: &str| ["dependencies", "devDependencies"].iter().any(|k| json.get(k).and_then(|d| d.get(dep)).is_some());
    if has("vitest") {
        Some(Runner::Vitest)
    } else if has("jest") || has("jest-preset-angular") {
        Some(Runner::Jest)
    } else if has("karma") && has("jasmine-core") {
        Some(Runner::Karma)
    } else {
        None
    }
}

fn package_name(package: &str) -> Option<String> {
    let json: serde_json::Value = serde_json::from_str(package).ok()?;
    json.get("name")?.as_str().filter(|n| !n.is_empty()).map(str::to_string)
}

fn dir_name(dir: &Path) -> String {
    dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

const JS_EXTENSIONS: [&str; 8] = ["ts", "tsx", "js", "jsx", "mts", "cts", "mjs", "cjs"];

/// Whether `path` is a file the project's runner reads tests from, by the runner's default pattern:
/// Vitest `**/*.{test,spec}.?(c|m)[jt]s?(x)`, Jest that and `**/__tests__/**`, Angular's Karma `**/*.spec.ts`.
pub fn is_test_file(runner: Runner, path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else { return false };
    let Some((stem, ext)) = name.rsplit_once('.') else { return false };
    match runner {
        Runner::Dotnet => ext == "cs",
        Runner::Karma => name.ends_with(".spec.ts"),
        Runner::Vitest | Runner::Jest => {
            if !JS_EXTENSIONS.contains(&ext) {
                return false;
            }
            let named = stem.ends_with(".test") || stem.ends_with(".spec");
            named || (runner == Runner::Jest && path.components().any(|c| c.as_os_str() == "__tests__"))
        }
    }
}

/// The project a file belongs to: the nearest folder above it with a project file of the file's kind
/// (a `.cs` file to a `.csproj`, a script to a `package.json`), when that project is a test project.
fn owner<'a>(projects: &'a [TestProject], all_projects: &[(PathBuf, bool)], path: &Path) -> Option<&'a TestProject> {
    let cs = path.extension().is_some_and(|e| e == "cs");
    let dir = all_projects
        .iter()
        .filter(|(d, is_cs)| *is_cs == cs && path.starts_with(d))
        .max_by_key(|(d, _)| d.components().count())?;
    projects.iter().find(|p| p.dir == dir.0 && (p.runner == Runner::Dotnet) == cs)
}

// ----- Discovery ----------------------------------------------------------------

/// What was read from each test file, so a new look only reads the files that changed.
#[derive(Default)]
pub struct TestCache {
    files: HashMap<PathBuf, (Option<SystemTime>, u64, Runner, Vec<TestItem>)>,
}

impl TestCache {
    /// The workspace's test projects and their tests. Reads a file again only when its size or time changed.
    pub fn discover(&mut self, files: &[PathBuf]) -> Vec<ProjectTests> {
        let projects = find_projects(files);
        let all_projects: Vec<(PathBuf, bool)> = files
            .iter()
            .filter_map(|f| {
                let name = f.file_name()?.to_str()?;
                let cs = name.ends_with(".csproj");
                if cs || name == "package.json" { Some((f.parent()?.to_path_buf(), cs)) } else { None }
            })
            .collect();
        let mut out: Vec<ProjectTests> =
            projects.iter().map(|p| ProjectTests { project: p.clone(), files: Vec::new() }).collect();
        let mut seen = HashMap::new();
        for f in files {
            let Some(project) = owner(&projects, &all_projects, f) else { continue };
            if !is_test_file(project.runner, f) {
                continue;
            }
            let items = self.items(f, project.runner);
            seen.insert(f.clone(), ());
            if items.is_empty() {
                continue;
            }
            if let Some(p) = out.iter_mut().find(|p| &p.project == project) {
                p.files.push(TestFile { path: f.clone(), items });
            }
        }
        self.files.retain(|p, _| seen.contains_key(p));
        for p in &mut out {
            p.files.sort_by(|a, b| a.path.cmp(&b.path));
        }
        out
    }

    fn items(&mut self, path: &Path, runner: Runner) -> Vec<TestItem> {
        let meta = std::fs::metadata(path).ok();
        let stamp = (meta.as_ref().and_then(|m| m.modified().ok()), meta.as_ref().map_or(0, |m| m.len()));
        if let Some((time, len, r, items)) = self.files.get(path)
            && (*time, *len, *r) == (stamp.0, stamp.1, runner)
            && time.is_some()
        {
            return items.clone();
        }
        let items = std::fs::read_to_string(path).map(|t| scan_file(runner, path, &t)).unwrap_or_default();
        self.files.insert(path.to_path_buf(), (stamp.0, stamp.1, runner, items.clone()));
        items
    }
}

/// The tests in one file.
pub fn scan_file(runner: Runner, path: &Path, text: &str) -> Vec<TestItem> {
    match runner {
        Runner::Dotnet => scan_csharp(text),
        _ => scan_js(text, Language::from_path(path)),
    }
}

/// Tokens without whitespace and comments.
fn significant(text: &str, lang: Language) -> Vec<Token> {
    tokenize(text, lang).into_iter().filter(|t| !t.is_trivia()).collect()
}

/// A string literal's text: quotes removed, simple escapes read; C# verbatim and raw strings as written.
fn unquote(s: &str) -> String {
    let s = s.trim_start_matches(['@', '$']);
    let q = s.chars().next().unwrap_or('"');
    let quotes = s.chars().take_while(|c| *c == q).count();
    if quotes >= 3 {
        return s[quotes..s.len().saturating_sub(quotes)].to_string();
    }
    let inner = s.strip_prefix(q).unwrap_or(s);
    let inner = inner.strip_suffix(q).unwrap_or(inner);
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

// ----- C# -------------------------------------------------------------------------

/// Attributes that make a method a test in xUnit, NUnit and MSTest.
const CS_TEST_ATTRIBUTES: [&str; 12] = [
    "Fact",
    "Theory",
    "SkippableFact",
    "SkippableTheory",
    "StaFact",
    "StaTheory",
    "Test",
    "TestCase",
    "TestCaseSource",
    "TestMethod",
    "DataTestMethod",
    "UITestMethod",
];

enum Scope {
    Namespace(String),
    Class(String),
    Other,
}

/// The tests of a C# file: one group per class holding tests (nested classes inside their parent).
pub fn scan_csharp(text: &str) -> Vec<TestItem> {
    let lines = LineIndex::new(text);
    let toks = significant(text, Language::CSharp);
    let word = |i: usize| toks.get(i).map_or("", |t| t.text(text));
    let mut file_ns: Option<String> = None;
    let mut scopes: Vec<Scope> = Vec::new();
    // Classes opened so far, as paths of indexes into `roots` / children.
    let mut roots: Vec<TestItem> = Vec::new();
    let mut class_path: Vec<usize> = Vec::new();
    let mut pending_class: Option<(String, usize)> = None;
    let mut attrs = Attributes::default();
    let mut parens = 0usize;
    let mut i = 0;
    while i < toks.len() {
        let t = toks[i];
        let w = t.text(text);
        let in_class = matches!(scopes.last(), Some(Scope::Class(_)));
        match (t.kind, w) {
            (TokenKind::Keyword, "namespace") => {
                let mut name = String::new();
                let mut j = i + 1;
                while j < toks.len() && (toks[j].is_word() || word(j) == ".") {
                    name.push_str(word(j));
                    j += 1;
                }
                if word(j) == ";" {
                    file_ns = Some(name);
                    i = j + 1;
                } else {
                    // The `{` that follows opens it.
                    scopes.push(Scope::Namespace(name));
                    i = j + 1;
                }
                continue;
            }
            (TokenKind::Keyword | TokenKind::Ident | TokenKind::Type, "class" | "struct" | "record")
                if parens == 0 && word(i.wrapping_sub(1)) != "." =>
            {
                let mut j = i + 1;
                if matches!(word(j), "class" | "struct") {
                    j += 1;
                }
                if toks.get(j).is_some_and(Token::is_word) {
                    pending_class = Some((word(j).to_string(), j));
                }
                i = j + 1;
                continue;
            }
            (TokenKind::Punct, "{") => {
                match pending_class.take() {
                    Some((name, at)) => {
                        let item = TestItem {
                            kind: ItemKind::Group,
                            id: String::new(),
                            line: lines.line_of(toks[at].start),
                            skip: attrs.skip,
                            only: false,
                            dynamic: false,
                            children: Vec::new(),
                            name: name.clone(),
                        };
                        let siblings = children_at(&mut roots, &class_path);
                        siblings.push(item);
                        class_path.push(siblings.len() - 1);
                        scopes.push(Scope::Class(name));
                    }
                    None => scopes.push(Scope::Other),
                }
                attrs = Attributes::default();
            }
            (TokenKind::Punct, "}") => {
                if let Some(Scope::Class(_)) = scopes.pop() {
                    class_path.pop();
                }
                attrs = Attributes::default();
            }
            (TokenKind::Punct, ";") if parens == 0 => {
                pending_class = None;
                attrs = Attributes::default();
            }
            (TokenKind::Punct, "(") => parens += 1,
            (TokenKind::Punct, ")") => parens = parens.saturating_sub(1),
            (TokenKind::Punct, "[") if parens == 0 && (in_class || pending_class.is_none()) => {
                i = read_attributes(text, &toks, i, &mut attrs);
                continue;
            }
            (TokenKind::Function, _) if in_class && parens == 0 && attrs.test => {
                let mut names: Vec<&str> = Vec::new();
                let mut namespace = file_ns.clone();
                for s in &scopes {
                    match s {
                        Scope::Namespace(n) => {
                            namespace = Some(match namespace {
                                Some(outer) if file_ns.is_none() => format!("{outer}.{n}"),
                                _ => n.clone(),
                            })
                        }
                        Scope::Class(c) => names.push(c),
                        Scope::Other => {}
                    }
                }
                let class = names.join("+");
                let class_id = match &namespace {
                    Some(ns) if !ns.is_empty() => format!("{ns}.{class}"),
                    _ => class,
                };
                let parent = children_at(&mut roots, &class_path[..class_path.len() - 1]);
                let group = &mut parent[*class_path.last().expect("in a class")];
                group.id = class_id.clone();
                group.children.push(TestItem {
                    kind: ItemKind::Test,
                    name: attrs.display_name.take().unwrap_or_else(|| w.to_string()),
                    id: format!("{class_id}.{w}"),
                    line: lines.line_of(t.start),
                    skip: attrs.skip || group.skip,
                    only: false,
                    dynamic: false,
                    children: Vec::new(),
                });
                attrs = Attributes::default();
            }
            _ => {}
        }
        i += 1;
    }
    prune(&mut roots);
    roots
}

/// The children of the class at `path` (the file's top-level classes for an empty path).
fn children_at<'a>(roots: &'a mut Vec<TestItem>, path: &[usize]) -> &'a mut Vec<TestItem> {
    let mut list = roots;
    for &k in path {
        list = &mut list[k].children;
    }
    list
}

/// Drops classes without tests, keeping a nested class's tests.
fn prune(items: &mut Vec<TestItem>) {
    for it in items.iter_mut() {
        prune(&mut it.children);
    }
    items.retain(|it| it.kind == ItemKind::Test || !it.children.is_empty());
    // A group whose tests are all in nested classes has no id of its own yet.
    for it in items.iter_mut().filter(|it| it.kind == ItemKind::Group && it.id.is_empty()) {
        it.id = it.children.iter().find(|c| c.kind == ItemKind::Group).map_or(String::new(), |c| {
            c.id.rsplit_once('+').map_or_else(|| c.id.clone(), |(outer, _)| outer.to_string())
        });
    }
}

#[derive(Default)]
struct Attributes {
    test: bool,
    skip: bool,
    display_name: Option<String>,
}

/// Reads `[A, B(x, Name = "y")]` starting at the `[`; returns the index after the `]`.
fn read_attributes(text: &str, toks: &[Token], start: usize, out: &mut Attributes) -> usize {
    let mut i = start + 1;
    let mut depth = 0usize;
    let mut expect_name = true;
    let mut current = "";
    while i < toks.len() {
        let w = toks[i].text(text);
        match w {
            "]" if depth == 0 => return i + 1,
            "(" => depth += 1,
            ")" => depth = depth.saturating_sub(1),
            "," if depth == 0 => expect_name = true,
            _ if depth == 0 && expect_name && toks[i].is_word() => {
                // The last part of a qualified name (`Xunit.Fact`), without `Attribute`; a target such as
                // `[return: X]` is not a name.
                if toks.get(i + 1).is_some_and(|t| t.text(text) == ".") {
                    i += 2;
                    continue;
                }
                if toks.get(i + 1).is_some_and(|t| t.text(text) == ":") {
                    i += 2;
                    continue;
                }
                current = w.strip_suffix("Attribute").filter(|s| !s.is_empty()).unwrap_or(w);
                expect_name = false;
                if CS_TEST_ATTRIBUTES.contains(&current) {
                    out.test = true;
                }
                if current == "Ignore" {
                    out.skip = true;
                }
            }
            _ if depth == 1 && toks[i].is_word() && toks.get(i + 1).is_some_and(|t| t.text(text) == "=") => {
                let value = toks.get(i + 2).filter(|t| t.kind == TokenKind::String).map(|t| unquote(t.text(text)));
                match (current, w) {
                    (_, "Skip") if value.as_deref().is_some_and(|v| !v.is_empty()) => out.skip = true,
                    ("Fact" | "Theory" | "SkippableFact" | "SkippableTheory", "DisplayName") => {
                        out.display_name = value;
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        i += 1;
    }
    i
}

// ----- JavaScript / TypeScript -------------------------------------------------

const JS_GROUPS: [&str; 4] = ["describe", "suite", "fdescribe", "xdescribe"];
const JS_TESTS: [&str; 4] = ["it", "test", "fit", "xit"];

/// The `describe` / `it` / `test` blocks of a Jasmine, Jest or Vitest file, nested as written.
pub fn scan_js(text: &str, lang: Language) -> Vec<TestItem> {
    let lang = if matches!(lang, Language::TypeScript | Language::Tsx | Language::JavaScript | Language::Jsx) {
        lang
    } else {
        Language::TypeScript
    };
    let lines = LineIndex::new(text);
    let toks = significant(text, lang);
    let word = |i: usize| toks.get(i).map_or("", |t| t.text(text));
    let mut roots: Vec<TestItem> = Vec::new();
    // Open calls: (paren depth inside the call, path to the item).
    let mut open: Vec<(usize, Vec<usize>)> = Vec::new();
    let mut depth = 0usize;
    let mut i = 0;
    while i < toks.len() {
        let w = word(i);
        match w {
            "(" => depth += 1,
            ")" => {
                depth = depth.saturating_sub(1);
                while open.last().is_some_and(|(d, _)| *d > depth) {
                    open.pop();
                }
            }
            _ => {}
        }
        let group = JS_GROUPS.contains(&w);
        if !(group || JS_TESTS.contains(&w)) || !toks[i].is_word() || matches!(word(i.wrapping_sub(1)), "." | "?.") {
            i += 1;
            continue;
        }
        let Some((call, mods)) = call_start(text, &toks, i) else {
            i += 1;
            continue;
        };
        let each = mods.iter().any(|m| matches!(*m, "each" | "for"));
        let skip = w.starts_with('x') || mods.iter().any(|m| matches!(*m, "skip" | "todo"));
        let only = w.starts_with('f') || mods.contains(&"only");
        let (name, dynamic) = match title(text, &toks, call + 1) {
            Some((name, dynamic)) => {
                let pattern = each && (name.contains('%') || name.contains('$'));
                (name, dynamic || pattern)
            }
            None => {
                i = call;
                continue;
            }
        };
        let parent_path = open.last().map(|(_, p)| p.clone()).unwrap_or_default();
        let (parent_id, parent_skip) =
            item_at(&roots, &parent_path).map_or((String::new(), false), |p| (p.id.clone(), p.skip));
        let item = TestItem {
            kind: if group { ItemKind::Group } else { ItemKind::Test },
            id: if parent_id.is_empty() { name.clone() } else { format!("{parent_id} > {name}") },
            name,
            line: lines.line_of(toks[i].start),
            skip: skip || parent_skip,
            only,
            dynamic,
            children: Vec::new(),
        };
        let siblings = children_at(&mut roots, &parent_path);
        siblings.push(item);
        let mut path = parent_path;
        path.push(siblings.len() - 1);
        depth += 1;
        open.push((depth, path));
        i = call + 1;
    }
    roots
}

fn item_at<'a>(roots: &'a [TestItem], path: &[usize]) -> Option<&'a TestItem> {
    let (first, rest) = path.split_first()?;
    let mut item = roots.get(*first)?;
    for &k in rest {
        item = item.children.get(k)?;
    }
    Some(item)
}

/// For `it`, `it.skip`, `test.each([...])`, `describe.each\`table\``: the index of the call's `(` and the
/// modifiers on the way.
fn call_start<'t>(text: &'t str, toks: &[Token], at: usize) -> Option<(usize, Vec<&'t str>)> {
    let mut mods = Vec::new();
    let mut i = at + 1;
    loop {
        let w = toks.get(i)?.text(text);
        match w {
            "." => {
                let m = toks.get(i + 1)?;
                if !m.is_word() {
                    return None;
                }
                mods.push(m.text(text));
                i += 2;
                // `.each(table)` or `.each\`table\`` comes before the call itself.
                if matches!(m.text(text), "each" | "for") {
                    match toks.get(i)?.text(text) {
                        "(" => i = matching(text, toks, i)? + 1,
                        t if t.starts_with('`') => i += 1,
                        _ => return None,
                    }
                }
            }
            "(" => return Some((i, mods)),
            _ => return None,
        }
    }
}

/// The index of the `)` closing the `(` at `open`.
fn matching(text: &str, toks: &[Token], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (k, t) in toks.iter().enumerate().skip(open) {
        match t.text(text) {
            "(" => depth += 1,
            ")" => {
                depth -= 1;
                if depth == 0 {
                    return Some(k);
                }
            }
            _ => {}
        }
    }
    None
}

/// A block's title, the call's first argument: a string, a template (dynamic when it has `${`), or a class
/// or function (`describe(OrdersComponent, …)`, `describe(OrdersComponent.name, …)`) whose name it takes.
fn title(text: &str, toks: &[Token], at: usize) -> Option<(String, bool)> {
    let t = toks.get(at)?;
    let next = toks.get(at + 1).map_or("", |n| n.text(text));
    match t.kind {
        TokenKind::String => {
            let raw = t.text(text);
            Some((unquote(raw), raw.starts_with('`') && raw.contains("${")))
        }
        _ if t.is_word() && matches!(next, "," | ")") => Some((t.text(text).to_string(), false)),
        _ if t.is_word() && next == "." && toks.get(at + 2).is_some_and(|n| n.text(text) == "name") => {
            Some((t.text(text).to_string(), false))
        }
        _ => None,
    }
}

/// What the Test Explorer's filter box asks for: words to find in a test's title, its id or its file, and
/// `@dotnet`, `@vitest`, `@jest`, `@karma` (any of them), `@failed`, `@skipped`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TestFilter {
    pub words: Vec<String>,
    pub runners: Vec<Runner>,
    pub failed: bool,
    pub skipped: bool,
}

impl TestFilter {
    pub fn parse(text: &str) -> Self {
        let mut f = TestFilter::default();
        for w in text.split_whitespace() {
            let lower = w.to_lowercase();
            let runner = [Runner::Dotnet, Runner::Vitest, Runner::Jest, Runner::Karma]
                .into_iter()
                .find(|r| lower.strip_prefix('@') == Some(r.tag()));
            match (lower.as_str(), runner) {
                (_, Some(r)) => f.runners.push(r),
                ("@failed", _) => f.failed = true,
                ("@skipped", _) => f.skipped = true,
                _ => f.words.push(lower),
            }
        }
        f
    }

    pub fn is_empty(&self) -> bool {
        *self == TestFilter::default()
    }

    pub fn allows_runner(&self, runner: Runner) -> bool {
        self.runners.is_empty() || self.runners.contains(&runner)
    }

    /// Whether test `item` of `file` is shown; `failed` says whether its last run failed.
    pub fn allows(&self, item: &TestItem, file: &Path, failed: bool) -> bool {
        if (self.failed && !failed) || (self.skipped && !item.skip) {
            return false;
        }
        let file = file.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        let (name, id) = (item.name.to_lowercase(), item.id.to_lowercase());
        self.words.iter().all(|w| name.contains(w) || id.contains(w) || file.contains(w))
    }
}

/// Whether a title the runner reports was made from `pattern`: a static title is itself, an `each` title
/// has `%s`, `%i`, `%d`, `%f`, `%j`, `%o`, `%#`, `$name` or `${…}` in place of the values (`%%` is `%`).
pub fn title_matches(pattern: &str, title: &str) -> bool {
    let parts = title_parts(pattern);
    if parts.len() == 1 {
        return pattern == title || parts[0] == title;
    }
    let (first, rest) = parts.split_first().unwrap();
    let Some(mut left) = title.strip_prefix(first.as_str()) else { return false };
    let (last, middle) = rest.split_last().unwrap();
    for p in middle {
        match left.find(p.as_str()) {
            Some(k) if !p.is_empty() => left = &left[k + p.len()..],
            _ if p.is_empty() => {}
            _ => return false,
        }
    }
    left.ends_with(last.as_str())
}

/// A title pattern as its literal parts, with a value in between each two.
pub fn title_parts(pattern: &str) -> Vec<String> {
    let mut parts: Vec<String> = vec![String::new()];
    let mut chars = pattern.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, chars.peek().copied()) {
            ('%', Some('%')) => {
                chars.next();
                parts.last_mut().unwrap().push('%');
            }
            ('%', Some('s' | 'i' | 'd' | 'f' | 'j' | 'o' | 'O' | '#' | 'p' | '$')) => {
                chars.next();
                parts.push(String::new());
            }
            ('$', Some('{')) => {
                for c in chars.by_ref() {
                    if c == '}' {
                        break;
                    }
                }
                parts.push(String::new());
            }
            ('$', Some(n)) if n.is_alphabetic() || n == '_' => {
                while chars.peek().is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | '.')) {
                    chars.next();
                }
                parts.push(String::new());
            }
            _ => parts.last_mut().unwrap().push(c),
        }
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (depth, name, id, 1-based line) of each item, in order.
    fn flat(items: &[TestItem]) -> Vec<(usize, String, String, usize)> {
        fn go(items: &[TestItem], depth: usize, out: &mut Vec<(usize, String, String, usize)>) {
            for it in items {
                out.push((depth, it.name.clone(), it.id.clone(), it.line + 1));
                go(&it.children, depth + 1, out);
            }
        }
        let mut out = Vec::new();
        go(items, 0, &mut out);
        out
    }

    fn row(depth: usize, name: &str, id: &str, line: usize) -> (usize, String, String, usize) {
        (depth, name.into(), id.into(), line)
    }

    #[test]
    fn finds_xunit_nunit_and_mstest_tests() {
        let src = r#"using Xunit;
namespace Shop.Tests
{
    public class OrderTests
    {
        [Fact]
        public void Empty_order_costs_nothing() { }

        [Theory]
        [InlineData(1, 2)]
        [InlineData(3, 4)]
        public async Task Adds(int a, int b) { await Task.Yield(); }

        // [Fact] public void Commented() {}
        private static string Text = "[Fact] public void InAString() {}";

        [Fact(Skip = "flaky")]
        public void Later() { }

        [Fact(DisplayName = "Totals round half up")]
        public void Rounds() { }

        public void Helper() { }

        public class Nested
        {
            [Xunit.FactAttribute]
            public void Inner() { }
        }
    }

    public class NoTests { public void Run() { } }
}
"#;
        let items = scan_csharp(src);
        assert_eq!(
            flat(&items),
            vec![
                row(0, "OrderTests", "Shop.Tests.OrderTests", 4),
                row(1, "Empty_order_costs_nothing", "Shop.Tests.OrderTests.Empty_order_costs_nothing", 7),
                row(1, "Adds", "Shop.Tests.OrderTests.Adds", 12),
                row(1, "Later", "Shop.Tests.OrderTests.Later", 18),
                row(1, "Totals round half up", "Shop.Tests.OrderTests.Rounds", 21),
                row(1, "Nested", "Shop.Tests.OrderTests+Nested", 25),
                row(2, "Inner", "Shop.Tests.OrderTests+Nested.Inner", 28),
            ]
        );
        assert!(items[0].children[2].skip);
        assert!(!items[0].children[0].skip);
        assert_eq!(items[0].count(), 5);
    }

    #[test]
    fn reads_file_scoped_namespaces_and_other_frameworks() {
        let src = r#"namespace Shop.Tests;

[TestFixture]
public sealed class PriceTests
{
    [SetUp] public void Init() { }
    [Test] public void Zero() { }
    [TestCase(1)][TestCase(2)] public void Many(int n) { }
    [Test, Ignore("later")] public void Skipped() { }
}

[TestClass]
public class MsTests
{
    [TestMethod] public void One() { }
    [DataTestMethod, DataRow(1)] public void Two(int x) { }
}

public record Money(decimal Amount);
"#;
        let items = scan_csharp(src);
        let ids: Vec<String> = items.iter().flat_map(|c| c.tests()).map(|t| t.id.clone()).collect();
        assert_eq!(
            ids,
            vec![
                "Shop.Tests.PriceTests.Zero",
                "Shop.Tests.PriceTests.Many",
                "Shop.Tests.PriceTests.Skipped",
                "Shop.Tests.MsTests.One",
                "Shop.Tests.MsTests.Two",
            ]
        );
        assert!(items[0].children[2].skip);
        assert_eq!(items[0].line, 3);
    }

    #[test]
    fn finds_nested_describe_and_it_blocks() {
        let src = r#"import { describe, it, expect } from 'vitest';

describe('cart', () => {
  it('starts empty', () => {
    expect(cart()).toEqual([]);
    // it('commented out', () => {});
    const s = "it('in a string', () => {})";
  });

  describe.skip('discounts', () => {
    test('ten percent', () => {});
  });

  it.each([1, 2])('adds %i', (n) => {});
  test.each`
    a | b
    ${1} | ${2}
  `('sums $a and $b', ({ a, b }) => {});
  it.only(`total for ${'EUR'}`, () => {});
  it.todo('refunds');
});

describe(CartComponent.name, () => {
  fit("renders", async () => { await render(); });
  xit('hides', () => {});
});

test('top level', () => {});
foo.it('not a test', () => {});
"#;
        let items = scan_js(src, Language::TypeScript);
        assert_eq!(
            flat(&items),
            vec![
                row(0, "cart", "cart", 3),
                row(1, "starts empty", "cart > starts empty", 4),
                row(1, "discounts", "cart > discounts", 10),
                row(2, "ten percent", "cart > discounts > ten percent", 11),
                row(1, "adds %i", "cart > adds %i", 14),
                row(1, "sums $a and $b", "cart > sums $a and $b", 15),
                row(1, "total for ${'EUR'}", "cart > total for ${'EUR'}", 19),
                row(1, "refunds", "cart > refunds", 20),
                row(0, "CartComponent", "CartComponent", 23),
                row(1, "renders", "CartComponent > renders", 24),
                row(1, "hides", "CartComponent > hides", 25),
                row(0, "top level", "top level", 28),
            ]
        );
        let cart = &items[0];
        assert!(cart.children[1].children[0].skip, "inside describe.skip");
        assert!(cart.children[2].dynamic && cart.children[3].dynamic && cart.children[4].dynamic);
        assert!(!cart.children[0].dynamic);
        assert!(cart.children[4].only && cart.children[5].skip);
        assert!(items[1].children[0].only && items[1].children[1].skip);
        assert_eq!(items.iter().map(TestItem::count).sum::<usize>(), 9);
    }

    #[test]
    fn matches_the_titles_each_makes() {
        assert!(title_matches("%i less %i%% is %i", "100000 less 10% is 90000"));
        assert!(title_matches("sums $a and $b", "sums 1 and 2"));
        assert!(title_matches("total for ${'EUR'}", "total for EUR"));
        assert!(title_matches("adds", "adds"));
        assert!(!title_matches("adds", "adds 2"));
        assert!(!title_matches("%i less", "5 more"));
        assert!(title_matches("case %#", "case 0"));
    }

    #[test]
    fn filters_by_words_and_tags() {
        let item = |name: &str, skip| TestItem {
            kind: ItemKind::Test,
            name: name.into(),
            id: format!("Shop.CartTests.{name}"),
            line: 0,
            skip,
            only: false,
            dynamic: false,
            children: Vec::new(),
        };
        let file = Path::new("tests/CartTests.cs");
        let f = TestFilter::parse("  total  @dotnet ");
        assert_eq!((f.words.clone(), f.runners.clone()), (vec!["total".to_string()], vec![Runner::Dotnet]));
        assert!(f.allows(&item("Totals_add_up", false), file, false));
        assert!(!f.allows(&item("Empty", false), file, false));
        assert!(TestFilter::parse("carttests").allows(&item("Empty", false), file, false), "by class or file");
        assert!(f.allows_runner(Runner::Dotnet) && !f.allows_runner(Runner::Vitest));
        assert!(!TestFilter::parse("@failed").allows(&item("Empty", false), file, false));
        assert!(TestFilter::parse("@failed").allows(&item("Empty", false), file, true));
        assert!(TestFilter::parse("@skipped").allows(&item("Later", true), file, false));
        assert!(TestFilter::parse("").is_empty());
    }

    #[test]
    fn knows_test_files_by_runner() {
        let p = Path::new;
        assert!(is_test_file(Runner::Vitest, p("src/a.test.ts")));
        assert!(is_test_file(Runner::Vitest, p("src/a.spec.tsx")));
        assert!(is_test_file(Runner::Vitest, p("src/a.test.mjs")));
        assert!(!is_test_file(Runner::Vitest, p("src/a.ts")));
        assert!(!is_test_file(Runner::Vitest, p("src/__tests__/a.ts")));
        assert!(is_test_file(Runner::Jest, p("src/__tests__/a.ts")));
        assert!(is_test_file(Runner::Karma, p("src/app/a.component.spec.ts")));
        assert!(!is_test_file(Runner::Karma, p("src/app/a.test.ts")));
        assert!(!is_test_file(Runner::Vitest, p("src/a.test.css")));
    }

    #[test]
    fn discovers_projects_and_follows_changes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let write = |rel: &str, text: &str| {
            let p = root.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, text).unwrap();
            p
        };
        let mut files = vec![
            write("api/Api.csproj", r#"<Project Sdk="Microsoft.NET.Sdk.Web"></Project>"#),
            write("api/Program.cs", "class P { [Fact] void NotATestProject() {} }"),
            write(
                "api.tests/Api.Tests.csproj",
                r#"<Project Sdk="Microsoft.NET.Sdk"><ItemGroup><PackageReference Include="Microsoft.NET.Test.Sdk" Version="17.11.1" /></ItemGroup></Project>"#,
            ),
            write(
                "api.tests/OrderTests.cs",
                "namespace Api.Tests;\npublic class OrderTests { [Fact] public void A() {} }",
            ),
            write("api.tests/Helpers.cs", "namespace Api.Tests;\npublic static class Helpers {}"),
            write("shop/package.json", r#"{"name":"shop","devDependencies":{"vitest":"^3.0.0"}}"#),
            write("shop/src/cart.test.ts", "it('a', () => {});\nit('b', () => {});"),
            write("shop/src/cart.ts", "it('not a test file', () => {});"),
            write("admin/package.json", r#"{"devDependencies":{"karma":"~6.4.0","jasmine-core":"~5.1.0"}}"#),
            write("admin/src/app.spec.ts", "describe('App', () => { it('works', () => {}); });"),
            write("site/package.json", r#"{"name":"site","devDependencies":{"vite":"^5.0.0"}}"#),
            write("site/src/x.test.ts", "it('no runner', () => {});"),
        ];
        files.sort();
        let mut cache = TestCache::default();
        let found = cache.discover(&files);
        let summary: Vec<(String, Runner, usize, usize)> =
            found.iter().map(|p| (p.project.name.clone(), p.project.runner, p.files.len(), p.count())).collect();
        assert_eq!(
            summary,
            vec![
                ("admin".into(), Runner::Karma, 1, 1),
                ("Api.Tests".into(), Runner::Dotnet, 1, 1),
                ("shop".into(), Runner::Vitest, 1, 2),
            ]
        );
        // A changed file is read again; the others come from the cache.
        let cart = root.join("shop/src/cart.test.ts");
        std::fs::write(&cart, "it('a', () => {});\nit('b', () => {});\nit('c', () => {});").unwrap();
        let found = cache.discover(&files);
        assert_eq!(found[2].count(), 3);
        std::fs::remove_file(&cart).unwrap();
        assert_eq!(cache.discover(&files)[2].count(), 0);
    }
}
