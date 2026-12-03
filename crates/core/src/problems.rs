//! Errors and warnings read from build output (dotnet, tsc, Angular, Vite),
//! for the Problems tab. Language servers add theirs separately.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    Error,
    Warning,
    Info,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub severity: Severity,
    pub path: PathBuf,
    /// 0-based.
    pub line: usize,
    /// 0-based, in chars.
    pub column: usize,
    pub code: String,
    pub message: String,
    /// "dotnet", "tsc", or a language server's name.
    pub source: String,
}

fn msbuild() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    // backend/Foo.cs(25,13): error CS0103: The name 'x' does not exist [/x/Foo.csproj]
    RE.get_or_init(|| {
        Regex::new(r"^\s*(?P<file>[^\s(][^(]*?)\((?P<line>\d+),(?P<col>\d+)(?:,\d+,\d+)?\)\s*:\s*(?P<sev>error|warning|info)\s+(?P<code>[A-Za-z]+\d+)\s*:\s*(?P<msg>.*?)(?:\s+\[[^\]]+\])?\s*$").unwrap()
    })
}

fn colon_style() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    // Error: src/app/a.ts:12:5 - error TS2322: Type 'x' is not assignable
    RE.get_or_init(|| {
        Regex::new(r"(?:^|\s)(?P<file>[\w./\\@~-]+\.(?:ts|tsx|js|jsx|mjs|html|scss|css|vue)):(?P<line>\d+):(?P<col>\d+)\s+-\s+(?P<sev>error|warning)\s+(?P<code>[A-Z]+\d+):\s*(?P<msg>.*)$").unwrap()
    })
}

/// A problem on one line of build output; relative paths resolve from `cwd`.
pub fn parse_line(line: &str, cwd: &Path) -> Option<Problem> {
    let (caps, source) = if let Some(c) = msbuild().captures(line) {
        let source = if c["code"].starts_with("TS") { "tsc" } else { "dotnet" };
        (c, source)
    } else {
        (colon_style().captures(line)?, "tsc")
    };
    let severity = match &caps["sev"] {
        "error" => Severity::Error,
        "warning" => Severity::Warning,
        _ => Severity::Info,
    };
    let file = PathBuf::from(caps["file"].trim());
    let path = if file.is_absolute() { file } else { cwd.join(file) };
    Some(Problem {
        severity,
        path,
        line: caps["line"].parse::<usize>().ok()?.saturating_sub(1),
        column: caps["col"].parse::<usize>().ok()?.saturating_sub(1),
        code: caps["code"].to_string(),
        message: caps["msg"].trim().to_string(),
        source: source.into(),
    })
}

/// Problems keyed so a rebuild doesn't list the same one twice
/// (dotnet prints each error again in its summary).
pub fn dedup(problems: &mut Vec<Problem>) {
    let mut seen = std::collections::HashSet::new();
    problems.retain(|p| seen.insert((p.path.clone(), p.line, p.column, p.code.clone(), p.message.clone())));
}

/// [`dedup`] for a list gathered from several sources.
pub fn dedup_refs(problems: &mut Vec<&Problem>) {
    let mut seen = std::collections::HashSet::new();
    problems.retain(|p| seen.insert((&p.path, p.line, p.column, &p.code, &p.message)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dotnet_errors() {
        let cwd = Path::new("/w");
        let p = parse_line(
            "/w/backend/OneApi/Controllers/OrdersController.cs(25,13): error CS0103: The name 'orderz' does not exist in the current context [/w/backend/OneApi/OneApi.csproj]",
            cwd,
        )
        .unwrap();
        assert_eq!(p.severity, Severity::Error);
        assert_eq!(p.path, PathBuf::from("/w/backend/OneApi/Controllers/OrdersController.cs"));
        assert_eq!((p.line, p.column), (24, 12));
        assert_eq!(p.code, "CS0103");
        assert_eq!(p.message, "The name 'orderz' does not exist in the current context");
        assert_eq!(p.source, "dotnet");

        let w = parse_line("  Program.cs(3,1,3,9): warning CS8618: Non-nullable property", cwd).unwrap();
        assert_eq!(w.severity, Severity::Warning);
        assert_eq!(w.path, PathBuf::from("/w/Program.cs"));
    }

    #[test]
    fn typescript_errors() {
        let cwd = Path::new("/w/web-admin");
        let p = parse_line(
            "Error: src/app/orders.component.ts:12:5 - error TS2322: Type 'string' is not assignable to type 'number'.",
            cwd,
        )
        .unwrap();
        assert_eq!(p.path, PathBuf::from("/w/web-admin/src/app/orders.component.ts"));
        assert_eq!((p.line, p.column), (11, 4));
        assert_eq!(p.code, "TS2322");
        assert_eq!(p.source, "tsc");

        let p = parse_line("src/main.tsx(4,7): error TS2304: Cannot find name 'x'.", cwd).unwrap();
        assert_eq!(p.code, "TS2304");
        assert_eq!(p.source, "tsc");
    }

    #[test]
    fn ignores_ordinary_output() {
        let cwd = Path::new("/");
        for line in [
            "Building...",
            "info: Microsoft.Hosting.Lifetime[14]",
            "  Now listening on: http://localhost:5000",
            "✔ Compiled successfully.",
            "Build succeeded.",
            "    0 Error(s)",
        ] {
            assert!(parse_line(line, cwd).is_none(), "{line}");
        }
    }

    #[test]
    fn removes_duplicates() {
        let cwd = Path::new("/w");
        let line = "A.cs(1,1): error CS1002: ; expected";
        let mut v = vec![parse_line(line, cwd).unwrap(), parse_line(line, cwd).unwrap()];
        dedup(&mut v);
        assert_eq!(v.len(), 1);
    }
}
