//! Formatting with each ecosystem's standard tool: which one a file gets
//! (Prettier for the web, CSharpier / the language server / `dotnet format`
//! for C#), the workspace's `.hutaca/settings.toml`, and the standard
//! configuration files Hutaca can write. Running the tools is in
//! `hutaca-runner`; nothing here starts a process.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::Language;

pub const SETTINGS_FILE: &str = ".hutaca/settings.toml";

/// Which tool formats a family of files.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Choice {
    /// The first available, in the standard order.
    #[default]
    Auto,
    Prettier,
    Csharpier,
    /// `dotnet format whitespace` (Roslyn, reads `.editorconfig`).
    Dotnet,
    /// The language server's `textDocument/formatting`.
    Lsp,
    Off,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FormatSettings {
    /// Format a file when it is saved.
    pub on_save: bool,
    /// JS, TS, JSON, CSS/SCSS, HTML, Markdown, YAML.
    pub web: Choice,
    pub csharp: Choice,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub format: FormatSettings,
    pub run: RunSettings,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RunSettings {
    /// Open the page of a web app (Angular, React, Vue) in the browser once Run has it listening.
    pub open_browser: bool,
}

/// `.hutaca/settings.toml`, or the defaults when there is none.
pub fn load_settings(root: &Path) -> Result<Settings, String> {
    match fs::read_to_string(root.join(SETTINGS_FILE)) {
        Ok(text) => toml::from_str(&text).map_err(|e| format!("{SETTINGS_FILE}: {e}")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Settings::default()),
        Err(e) => Err(format!("{SETTINGS_FILE}: {e}")),
    }
}

pub fn save_settings(root: &Path, settings: &Settings) -> io::Result<PathBuf> {
    let path = root.join(SETTINGS_FILE);
    fs::create_dir_all(path.parent().unwrap_or(root))?;
    let text = format!("{SETTINGS_HEADER}{}", toml::to_string(settings).map_err(io::Error::other)?);
    fs::write(&path, text)?;
    Ok(path)
}

const SETTINGS_HEADER: &str = "\
# Hutaca IDE settings for this workspace.
# [format] on_save: format when saving (Ctrl+S).
#   web    (JS, TS, JSON, CSS, HTML, Markdown, YAML): \"auto\" | \"prettier\" | \"lsp\" | \"off\"
#   csharp: \"auto\" | \"csharpier\" | \"dotnet\" | \"lsp\" | \"off\"
#   auto = Prettier for the web; for C#, CSharpier when the project uses it,
#   else the language server, else `dotnet format`. All read .editorconfig.
# [run] open_browser: open a web app's page once Run has it listening.

";

/// The files a formatter family covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Web,
    CSharp,
}

impl Kind {
    pub fn of(lang: Language) -> Option<Self> {
        use Language::*;
        match lang {
            TypeScript | Tsx | JavaScript | Jsx | Json | Css | Scss | Html | Markdown | Yaml => Some(Self::Web),
            CSharp => Some(Self::CSharp),
            _ => None,
        }
    }
}

/// A formatter to run on one file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Formatter {
    /// `program --stdin-filepath <file>`
    Prettier(PathBuf),
    /// `program [args…] --write-stdout`, text on stdin (args: `csharpier format` for
    /// `dotnet csharpier` 1.x, `format` for the `csharpier` tool…).
    Csharpier {
        program: PathBuf,
        args: Vec<String>,
    },
    /// `dotnet format whitespace <dir> --folder` on a copy.
    Dotnet(PathBuf),
    Lsp,
}

impl Formatter {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Prettier(_) => "Prettier",
            Self::Csharpier { .. } => "CSharpier",
            Self::Dotnet(_) => "dotnet format",
            Self::Lsp => "language server",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pick {
    Use(Formatter),
    /// Turned off in the settings.
    Off,
    /// Nothing installed that could do it; what to install.
    Missing(&'static str),
    /// Not a language Hutaca formats.
    Unsupported,
}

/// Where to look for programs: the file's `node_modules/.bin` up to the
/// workspace, and the PATH (a function, so tests can fake it).
pub struct Finder<'a> {
    pub root: &'a Path,
    pub which: &'a dyn Fn(&str) -> Option<PathBuf>,
}

impl Finder<'_> {
    /// Folders from the file's up to the workspace root.
    fn dirs<'p>(&self, file: &'p Path) -> impl Iterator<Item = &'p Path> {
        let root = self.root.to_path_buf();
        file.ancestors().skip(1).take_while(move |d| d.starts_with(&root))
    }

    fn node_bin(&self, file: &Path, name: &str) -> Option<PathBuf> {
        let exe = if cfg!(windows) { format!("{name}.cmd") } else { name.to_string() };
        self.dirs(file).map(|d| d.join("node_modules").join(".bin").join(&exe)).find(|p| p.is_file())
    }

    /// The project chose CSharpier: a local tool manifest lists it (run through
    /// `dotnet`), or there is a `.csharpierrc*` (run the global tool).
    fn csharpier(&self, file: &Path, opted_in_only: bool) -> Option<Formatter> {
        let mut rc = false;
        for d in self.dirs(file) {
            let manifest = d.join(".config").join("dotnet-tools.json");
            let version = fs::read_to_string(&manifest)
                .ok()
                .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
                .and_then(|v| v.pointer("/tools/csharpier/version").and_then(|v| v.as_str()).map(str::to_owned));
            if let Some(version) = version
                && let Some(dotnet) = (self.which)("dotnet")
            {
                // 1.0 added the `format` command; 0.x formats without it.
                let mut args = vec!["csharpier".to_string()];
                if !version.starts_with("0.") {
                    args.push("format".into());
                }
                return Some(Formatter::Csharpier { program: dotnet, args });
            }
            rc |= [".csharpierrc", ".csharpierrc.json", ".csharpierrc.yaml"].iter().any(|n| d.join(n).is_file());
        }
        if opted_in_only && !rc {
            return None;
        }
        // `csharpier` is the 1.x global tool, `dotnet-csharpier` the 0.x one.
        let (name, args): (&str, &[&str]) = [("csharpier", &["format"][..]), ("dotnet-csharpier", &[][..])]
            .into_iter()
            .find(|(n, _)| (self.which)(n).is_some())?;
        Some(Formatter::Csharpier { program: (self.which)(name)?, args: args.iter().map(|a| a.to_string()).collect() })
    }
}

/// The formatter for `file`: the settings' choice, else the standard order.
pub fn pick(file: &Path, settings: &FormatSettings, lsp_can_format: bool, finder: &Finder<'_>) -> Pick {
    let Some(kind) = Kind::of(Language::from_path(file)) else { return Pick::Unsupported };
    let choice = match kind {
        Kind::Web => settings.web,
        Kind::CSharp => settings.csharp,
    };
    let prettier = || finder.node_bin(file, "prettier").or_else(|| (finder.which)("prettier")).map(Formatter::Prettier);
    let lsp = || lsp_can_format.then_some(Formatter::Lsp);
    let dotnet = || (finder.which)("dotnet").map(Formatter::Dotnet);
    let found = match (kind, choice) {
        (_, Choice::Off) => return Pick::Off,
        (_, Choice::Lsp) => lsp(),
        (Kind::Web, Choice::Prettier | Choice::Auto) => {
            prettier().or_else(|| if choice == Choice::Auto { lsp() } else { None })
        }
        (Kind::CSharp, Choice::Csharpier) => finder.csharpier(file, false),
        (Kind::CSharp, Choice::Dotnet) => dotnet(),
        (Kind::CSharp, Choice::Auto) => finder.csharpier(file, true).or_else(lsp).or_else(dotnet),
        // A choice for the other family (prettier for C#…) does nothing.
        _ => return Pick::Off,
    };
    match (found, kind) {
        (Some(f), _) => Pick::Use(f),
        (None, Kind::Web) => Pick::Missing("Prettier: npm install --save-dev prettier"),
        (None, Kind::CSharp) => Pick::Missing(".NET SDK (dotnet format), or: dotnet tool install -g csharpier"),
    }
}

/// The `.editorconfig` files that apply to `file`, outermost first, up to one with `root = true`.
pub fn editorconfig_chain(file: &Path) -> Vec<PathBuf> {
    let mut chain = Vec::new();
    for dir in file.ancestors().skip(1) {
        let path = dir.join(".editorconfig");
        let Ok(text) = fs::read_to_string(&path) else { continue };
        chain.push(path);
        if text.lines().any(|l| l.split('#').next().unwrap_or("").replace(' ', "").eq_ignore_ascii_case("root=true")) {
            break;
        }
    }
    chain.reverse();
    chain
}

/// One `.editorconfig` with the rules of `chain`, for a copy of the file in
/// another folder (`dotnet format` can't read stdin). Later files win, as
/// they would in place.
pub fn merged_editorconfig(chain: &[PathBuf]) -> String {
    let mut out = String::from("root = true\n");
    for path in chain {
        let Ok(text) = fs::read_to_string(path) else { continue };
        out.push('\n');
        for line in text.lines() {
            let bare = line.split('#').next().unwrap_or("").replace(' ', "");
            if !bare.eq_ignore_ascii_case("root=true") {
                out.push_str(line);
                out.push('\n');
            }
        }
    }
    out
}

// ----- Standard configuration --------------------------------------------------

/// `.editorconfig`: what both Prettier and `dotnet format` / Roslyn read.
pub const EDITORCONFIG: &str = r#"# Standard formatting, read by Prettier, dotnet format, csharp-ls / OmniSharp and most editors.
# https://editorconfig.org · https://learn.microsoft.com/dotnet/fundamentals/code-analysis/code-style-rule-options
root = true

[*]
charset = utf-8
indent_style = space
indent_size = 4
insert_final_newline = true
trim_trailing_whitespace = true

[*.{js,jsx,mjs,cjs,ts,tsx,mts,cts,json,jsonc,css,scss,html,yml,yaml,md}]
indent_size = 2

[*.md]
trim_trailing_whitespace = false

[*.{csproj,props,targets,xml,config,resx}]
indent_size = 2

[*.{cs,csx}]
# Usings
dotnet_sort_system_directives_first = true
dotnet_separate_import_directive_groups = false
csharp_using_directive_placement = outside_namespace:suggestion

# New lines: braces on their own line (Allman), the .NET default
csharp_new_line_before_open_brace = all
csharp_new_line_before_else = true
csharp_new_line_before_catch = true
csharp_new_line_before_finally = true
csharp_new_line_before_members_in_object_initializers = true
csharp_new_line_before_members_in_anonymous_types = true
csharp_new_line_between_query_expression_clauses = true

# Indentation
csharp_indent_block_contents = true
csharp_indent_braces = false
csharp_indent_case_contents = true
csharp_indent_case_contents_when_block = true
csharp_indent_switch_labels = true
csharp_indent_labels = one_less_than_current

# Spaces
csharp_space_after_cast = false
csharp_space_after_keywords_in_control_flow_statements = true
csharp_space_around_binary_operators = before_and_after
csharp_space_before_colon_in_inheritance_clause = true
csharp_space_after_colon_in_inheritance_clause = true
csharp_space_after_comma = true
csharp_space_between_method_call_parameter_list_parentheses = false
csharp_space_between_method_declaration_parameter_list_parentheses = false
csharp_space_between_parentheses = false

# Wrapping
csharp_preserve_single_line_blocks = true
csharp_preserve_single_line_statements = false

# Style (shown as suggestions, not applied by whitespace formatting)
csharp_style_namespace_declarations = file_scoped:suggestion
csharp_prefer_braces = true:suggestion
csharp_style_var_for_built_in_types = true:suggestion
csharp_style_var_when_type_is_apparent = true:suggestion
dotnet_style_qualification_for_field = false:suggestion
dotnet_style_qualification_for_property = false:suggestion
dotnet_style_qualification_for_method = false:suggestion
dotnet_style_predefined_type_for_locals_parameters_members = true:suggestion

# Naming: private fields are _camelCase
dotnet_naming_rule.private_fields_underscore.severity = suggestion
dotnet_naming_rule.private_fields_underscore.symbols = private_fields
dotnet_naming_rule.private_fields_underscore.style = underscore_camel_case
dotnet_naming_symbols.private_fields.applicable_kinds = field
dotnet_naming_symbols.private_fields.applicable_accessibilities = private
dotnet_naming_style.underscore_camel_case.required_prefix = _
dotnet_naming_style.underscore_camel_case.capitalization = camel_case
"#;

/// `.prettierrc.json`: Prettier's defaults plus the common Angular/React choices.
pub fn prettierrc(angular: bool) -> String {
    let overrides = if angular {
        ",\n  \"overrides\": [{ \"files\": \"*.html\", \"options\": { \"parser\": \"angular\" } }]"
    } else {
        ""
    };
    format!("{{\n  \"printWidth\": 100,\n  \"singleQuote\": true{overrides}\n}}\n")
}

/// The standard configuration for this workspace: (path relative to the root, content).
pub fn standard_configs(files: &[PathBuf]) -> Vec<(&'static str, String)> {
    let angular = files.iter().any(|f| f.file_name().is_some_and(|n| n == "angular.json"));
    let settings = format!("{SETTINGS_HEADER}{}", toml::to_string(&Settings::default()).unwrap_or_default());
    vec![
        (".editorconfig", EDITORCONFIG.to_string()),
        (".prettierrc.json", prettierrc(angular)),
        (SETTINGS_FILE, settings),
    ]
}

/// Writes the standard configuration files that don't exist yet; never
/// overwrites. Returns the files written and the ones already there.
pub fn write_standard_configs(root: &Path, files: &[PathBuf]) -> io::Result<(Vec<String>, Vec<String>)> {
    let (mut written, mut kept) = (Vec::new(), Vec::new());
    let prettier_configured = [
        ".prettierrc",
        ".prettierrc.json",
        ".prettierrc.js",
        ".prettierrc.cjs",
        ".prettierrc.yaml",
        ".prettierrc.yml",
        "prettier.config.js",
        "prettier.config.mjs",
    ]
    .iter()
    .any(|n| root.join(n).exists())
        || fs::read_to_string(root.join("package.json")).is_ok_and(|t| t.contains("\"prettier\": {"));
    for (rel, content) in standard_configs(files) {
        let path = root.join(rel);
        if path.exists() || (rel == ".prettierrc.json" && prettier_configured) {
            kept.push(rel.to_string());
            continue;
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&path, content)?;
        written.push(rel.to_string());
    }
    Ok((written, kept))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    #[test]
    fn picks_the_standard_tool() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let ts = root.join("web/src/app.ts");
        let cs = root.join("api/Program.cs");
        let none = |_: &str| None;
        let global = |n: &str| ["prettier", "dotnet"].contains(&n).then(|| PathBuf::from(format!("/usr/bin/{n}")));
        fn f<'a>(root: &'a Path, which: &'a dyn Fn(&str) -> Option<PathBuf>) -> Finder<'a> {
            Finder { root, which }
        }
        let auto = FormatSettings::default();

        assert_eq!(
            pick(&ts, &auto, false, &f(root, &none)),
            Pick::Missing("Prettier: npm install --save-dev prettier")
        );
        assert_eq!(pick(&ts, &auto, true, &f(root, &none)), Pick::Use(Formatter::Lsp));
        assert_eq!(
            pick(&ts, &auto, true, &f(root, &global)),
            Pick::Use(Formatter::Prettier("/usr/bin/prettier".into()))
        );
        // The project's own Prettier wins over a global one.
        let bin = if cfg!(windows) { "prettier.cmd" } else { "prettier" };
        let local = root.join("web/node_modules/.bin").join(bin);
        touch(&local, "");
        assert_eq!(pick(&ts, &auto, true, &f(root, &global)), Pick::Use(Formatter::Prettier(local)));
        assert_eq!(
            pick(&root.join("README.md"), &auto, false, &f(root, &global)),
            Pick::Use(Formatter::Prettier("/usr/bin/prettier".into()))
        );
        assert_eq!(pick(&root.join("a.sql"), &auto, true, &f(root, &global)), Pick::Unsupported);

        // C#: language server, then dotnet format; CSharpier only when the project chose it.
        assert_eq!(pick(&cs, &auto, true, &f(root, &global)), Pick::Use(Formatter::Lsp));
        assert_eq!(pick(&cs, &auto, false, &f(root, &global)), Pick::Use(Formatter::Dotnet("/usr/bin/dotnet".into())));
        assert!(matches!(pick(&cs, &auto, false, &f(root, &none)), Pick::Missing(_)));
        touch(&root.join(".config/dotnet-tools.json"), r#"{"tools":{"csharpier":{"version":"1.0.0"}}}"#);
        assert_eq!(
            pick(&cs, &auto, true, &f(root, &global)),
            Pick::Use(Formatter::Csharpier {
                program: "/usr/bin/dotnet".into(),
                args: vec!["csharpier".into(), "format".into()]
            })
        );

        let off = FormatSettings { web: Choice::Off, csharp: Choice::Dotnet, ..Default::default() };
        assert_eq!(pick(&ts, &off, true, &f(root, &global)), Pick::Off);
        assert_eq!(pick(&cs, &off, true, &f(root, &global)), Pick::Use(Formatter::Dotnet("/usr/bin/dotnet".into())));
    }

    #[test]
    fn settings_and_standard_configs() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert_eq!(load_settings(root).unwrap(), Settings::default());
        touch(&root.join(SETTINGS_FILE), "[format]\non_save = true\ncsharp = \"dotnet\"\n");
        let s = load_settings(root).unwrap();
        assert!(s.format.on_save);
        assert_eq!((s.format.web, s.format.csharp), (Choice::Auto, Choice::Dotnet));
        touch(&root.join(SETTINGS_FILE), "[format]\nweb = \"black\"\n");
        assert!(load_settings(root).unwrap_err().contains("settings.toml"));

        fs::remove_file(root.join(SETTINGS_FILE)).unwrap();
        touch(&root.join(".editorconfig"), "root = true\n");
        let files = vec![root.join("web/angular.json")];
        let (written, kept) = write_standard_configs(root, &files).unwrap();
        assert_eq!(written, vec![".prettierrc.json", SETTINGS_FILE]);
        assert_eq!(kept, vec![".editorconfig"], "an existing file is never overwritten");
        assert_eq!(fs::read_to_string(root.join(".editorconfig")).unwrap(), "root = true\n");
        let rc: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(root.join(".prettierrc.json")).unwrap()).unwrap();
        assert_eq!(rc["overrides"][0]["options"]["parser"], "angular");
        assert_eq!(load_settings(root).unwrap(), Settings::default(), "the written settings load");
        let settings = Settings {
            format: FormatSettings { on_save: true, ..Default::default() },
            run: RunSettings { open_browser: true },
        };
        save_settings(root, &settings).unwrap();
        assert_eq!(load_settings(root).unwrap(), settings);
    }

    #[test]
    fn readme_settings_example_parses() {
        let readme = include_str!("../../../README.md");
        let section = readme.find("## Format code").expect("format section");
        let fence = section + readme[section..].find("```toml").expect("toml block");
        let start = fence + readme[fence..].find('\n').unwrap() + 1;
        let block = &readme[start..start + readme[start..].find("```").unwrap()];
        let dir = tempfile::tempdir().unwrap();
        touch(&dir.path().join(SETTINGS_FILE), block);
        let settings = load_settings(dir.path()).unwrap();
        assert!(settings.format.on_save);
        assert_eq!((settings.format.web, settings.format.csharp), (Choice::Auto, Choice::Auto));
    }

    #[test]
    fn editorconfig_chain_merges() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        touch(&root.join(".editorconfig"), "root = true\n[*.cs]\nindent_size = 4\n");
        touch(&root.join("api/.editorconfig"), "[*.cs]\nindent_size = 2 # nested\n");
        let file = root.join("api/sub/A.cs");
        let chain = editorconfig_chain(&file);
        assert_eq!(chain, vec![root.join(".editorconfig"), root.join("api/.editorconfig")]);
        let merged = merged_editorconfig(&chain);
        assert!(merged.starts_with("root = true\n"));
        assert_eq!(merged.matches("root").count(), 1);
        assert!(merged.find("indent_size = 4").unwrap() < merged.find("indent_size = 2").unwrap(), "inner rules last");
        assert!(EDITORCONFIG.contains("csharp_new_line_before_open_brace = all"));
    }
}
