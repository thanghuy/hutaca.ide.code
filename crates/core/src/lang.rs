//! Languages the editor knows by file extension.

use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Language {
    CSharp,
    Razor,
    TypeScript,
    Tsx,
    JavaScript,
    Jsx,
    Html,
    Css,
    Scss,
    Json,
    Xml,
    Markdown,
    Yaml,
    Toml,
    Sql,
    Plain,
}

/// Language servers are shared by a family: one C# server, one for the web.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Family {
    CSharp,
    Web,
    Other,
}

impl Language {
    pub fn from_path(path: &Path) -> Self {
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        match ext.as_str() {
            "cs" | "csx" => Self::CSharp,
            "razor" | "cshtml" => Self::Razor,
            "ts" | "mts" | "cts" => Self::TypeScript,
            "tsx" => Self::Tsx,
            "js" | "mjs" | "cjs" => Self::JavaScript,
            "jsx" => Self::Jsx,
            "html" | "htm" => Self::Html,
            "css" => Self::Css,
            "scss" | "sass" | "less" => Self::Scss,
            "json" | "jsonc" => Self::Json,
            "xml" | "csproj" | "props" | "targets" | "sln" | "slnx" | "config" | "resx" | "svg" => Self::Xml,
            "md" | "markdown" => Self::Markdown,
            "yml" | "yaml" => Self::Yaml,
            "toml" => Self::Toml,
            "sql" => Self::Sql,
            _ => Self::Plain,
        }
    }

    pub fn family(self) -> Family {
        match self {
            Self::CSharp | Self::Razor => Family::CSharp,
            Self::TypeScript | Self::Tsx | Self::JavaScript | Self::Jsx => Family::Web,
            _ => Family::Other,
        }
    }

    /// How a line is commented out: the opening token, and the closing one for
    /// languages with only block comments (HTML `<!-- -->`, CSS `/* */`).
    pub fn comment(self) -> Option<(&'static str, Option<&'static str>)> {
        match self {
            Self::CSharp | Self::TypeScript | Self::Tsx | Self::JavaScript | Self::Jsx | Self::Scss => {
                Some(("//", None))
            }
            Self::Razor => Some(("@*", Some("*@"))),
            Self::Html | Self::Xml | Self::Markdown => Some(("<!--", Some("-->"))),
            Self::Css => Some(("/*", Some("*/"))),
            Self::Yaml | Self::Toml => Some(("#", None)),
            Self::Sql => Some(("--", None)),
            Self::Json | Self::Plain => None,
        }
    }

    /// VS Code's `language-configuration.json` for the language, if it has one (`languages/`).
    pub fn configuration_json(self) -> Option<&'static str> {
        Some(match self {
            Self::CSharp => include_str!("../languages/csharp.json"),
            Self::Razor => include_str!("../languages/razor.json"),
            Self::TypeScript | Self::Tsx => include_str!("../languages/typescript.json"),
            Self::JavaScript | Self::Jsx => include_str!("../languages/javascript.json"),
            Self::Html => include_str!("../languages/html.json"),
            Self::Css => include_str!("../languages/css.json"),
            Self::Scss => include_str!("../languages/scss.json"),
            Self::Json => include_str!("../languages/json.json"),
            Self::Xml => include_str!("../languages/xml.json"),
            Self::Markdown => include_str!("../languages/markdown.json"),
            Self::Yaml => include_str!("../languages/yaml.json"),
            Self::Sql => include_str!("../languages/sql.json"),
            Self::Toml | Self::Plain => return None,
        })
    }

    /// What the editor does with brackets, quotes, Enter and indentation in this language.
    pub fn editor_config(self) -> hutaca_text::cursor::LanguageConfig {
        self.configuration_json()
            .and_then(|json| hutaca_text::cursor::LanguageConfig::from_json(json).ok())
            .unwrap_or_else(hutaca_text::cursor::LanguageConfig::plain_text)
    }

    /// The LSP `languageId`.
    pub fn lsp_id(self) -> &'static str {
        match self {
            Self::CSharp => "csharp",
            Self::Razor => "razor",
            Self::TypeScript => "typescript",
            Self::Tsx => "typescriptreact",
            Self::JavaScript => "javascript",
            Self::Jsx => "javascriptreact",
            Self::Html => "html",
            Self::Css => "css",
            Self::Scss => "scss",
            Self::Json => "json",
            Self::Xml => "xml",
            Self::Markdown => "markdown",
            Self::Yaml => "yaml",
            Self::Toml => "toml",
            Self::Sql => "sql",
            Self::Plain => "plaintext",
        }
    }

    /// The name shown in the status bar.
    pub fn name(self) -> &'static str {
        match self {
            Self::CSharp => "C#",
            Self::Razor => "Razor",
            Self::TypeScript => "TypeScript",
            Self::Tsx => "TypeScript JSX",
            Self::JavaScript => "JavaScript",
            Self::Jsx => "JavaScript JSX",
            Self::Html => "HTML",
            Self::Css => "CSS",
            Self::Scss => "SCSS",
            Self::Json => "JSON",
            Self::Xml => "XML",
            Self::Markdown => "Markdown",
            Self::Yaml => "YAML",
            Self::Toml => "TOML",
            Self::Sql => "SQL",
            Self::Plain => "Plain text",
        }
    }

    /// The short badge shown on editor tabs.
    pub fn badge(self) -> &'static str {
        match self {
            Self::CSharp => "C#",
            Self::Razor => "@",
            Self::TypeScript | Self::Tsx => "TS",
            Self::JavaScript | Self::Jsx => "JS",
            Self::Html => "<>",
            Self::Css | Self::Scss => "#",
            Self::Json => "{}",
            Self::Xml => "<>",
            Self::Markdown => "M",
            Self::Yaml | Self::Toml => "≡",
            Self::Sql => "DB",
            Self::Plain => "·",
        }
    }

    pub fn is_c_like(self) -> bool {
        matches!(
            self,
            Self::CSharp
                | Self::TypeScript
                | Self::Tsx
                | Self::JavaScript
                | Self::Jsx
                | Self::Json
                | Self::Css
                | Self::Scss
        )
    }

    pub fn is_csharp(self) -> bool {
        matches!(self, Self::CSharp | Self::Razor)
    }

    pub fn is_markup(self) -> bool {
        matches!(self, Self::Html | Self::Xml | Self::Razor)
    }

    pub fn keywords(self) -> &'static [&'static str] {
        match self {
            Self::CSharp | Self::Razor => CSHARP_KEYWORDS,
            Self::TypeScript | Self::Tsx | Self::JavaScript | Self::Jsx => TS_KEYWORDS,
            Self::Json => &["true", "false", "null"],
            Self::Sql => SQL_KEYWORDS,
            _ => &[],
        }
    }

    pub fn is_keyword(self, word: &str) -> bool {
        let kws = self.keywords();
        if matches!(self, Self::Sql) {
            kws.iter().any(|k| k.eq_ignore_ascii_case(word))
        } else {
            kws.binary_search(&word).is_ok()
        }
    }
}

// Sorted, for binary search (a test checks this).
pub const CSHARP_KEYWORDS: &[&str] = &[
    "abstract",
    "as",
    "async",
    "await",
    "base",
    "bool",
    "break",
    "byte",
    "case",
    "catch",
    "char",
    "checked",
    "class",
    "const",
    "continue",
    "decimal",
    "default",
    "delegate",
    "do",
    "double",
    "dynamic",
    "else",
    "enum",
    "event",
    "explicit",
    "extern",
    "false",
    "finally",
    "fixed",
    "float",
    "for",
    "foreach",
    "get",
    "global",
    "goto",
    "if",
    "implicit",
    "in",
    "init",
    "int",
    "interface",
    "internal",
    "is",
    "lock",
    "long",
    "nameof",
    "namespace",
    "new",
    "null",
    "object",
    "operator",
    "out",
    "override",
    "params",
    "partial",
    "private",
    "protected",
    "public",
    "readonly",
    "record",
    "ref",
    "required",
    "return",
    "sbyte",
    "sealed",
    "set",
    "short",
    "sizeof",
    "stackalloc",
    "static",
    "string",
    "struct",
    "switch",
    "this",
    "throw",
    "true",
    "try",
    "typeof",
    "uint",
    "ulong",
    "unchecked",
    "unsafe",
    "ushort",
    "using",
    "var",
    "virtual",
    "void",
    "volatile",
    "when",
    "where",
    "while",
    "with",
    "yield",
];

pub const TS_KEYWORDS: &[&str] = &[
    "abstract",
    "any",
    "as",
    "async",
    "await",
    "boolean",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "constructor",
    "continue",
    "debugger",
    "declare",
    "default",
    "delete",
    "do",
    "else",
    "enum",
    "export",
    "extends",
    "false",
    "finally",
    "for",
    "from",
    "function",
    "get",
    "if",
    "implements",
    "import",
    "in",
    "instanceof",
    "interface",
    "keyof",
    "let",
    "never",
    "new",
    "null",
    "number",
    "of",
    "override",
    "private",
    "protected",
    "public",
    "readonly",
    "return",
    "satisfies",
    "set",
    "static",
    "string",
    "super",
    "switch",
    "this",
    "throw",
    "true",
    "try",
    "type",
    "typeof",
    "undefined",
    "unknown",
    "var",
    "void",
    "while",
    "with",
    "yield",
];

pub const SQL_KEYWORDS: &[&str] = &[
    "and", "as", "asc", "by", "delete", "desc", "from", "group", "having", "insert", "into", "join", "left", "not",
    "null", "on", "or", "order", "right", "select", "set", "top", "update", "values", "where",
];

/// C# modifiers and built-in types: before `Name(` they make it a definition.
pub(crate) const CSHARP_DEF_PREFIX: &[&str] = &[
    "abstract",
    "async",
    "bool",
    "byte",
    "char",
    "decimal",
    "double",
    "dynamic",
    "explicit",
    "extern",
    "float",
    "implicit",
    "int",
    "internal",
    "long",
    "object",
    "override",
    "partial",
    "private",
    "protected",
    "public",
    "sbyte",
    "sealed",
    "short",
    "static",
    "string",
    "uint",
    "ulong",
    "unsafe",
    "ushort",
    "virtual",
    "void",
];

/// TypeScript modifiers: before `name(` they make it a method definition.
pub(crate) const TS_DEF_PREFIX: &[&str] = &[
    "abstract",
    "async",
    "declare",
    "function",
    "get",
    "override",
    "private",
    "protected",
    "public",
    "readonly",
    "set",
    "static",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_language_configuration_reads() {
        use Language::*;
        for lang in [CSharp, Razor, TypeScript, Tsx, JavaScript, Jsx, Html, Css, Scss, Json, Xml, Markdown, Yaml, Sql] {
            let json = lang.configuration_json().expect("a configuration");
            if let Err(e) = hutaca_text::cursor::LanguageConfig::from_json(json) {
                panic!("{lang:?}: {e}");
            }
        }
        assert!(Language::Toml.configuration_json().is_none());
        assert!(Language::CSharp.editor_config().is_open_bracket("{"));
    }

    #[test]
    fn keyword_lists_are_sorted() {
        for list in [CSHARP_KEYWORDS, TS_KEYWORDS, SQL_KEYWORDS, CSHARP_DEF_PREFIX, TS_DEF_PREFIX] {
            let mut sorted = list.to_vec();
            sorted.sort_unstable();
            assert_eq!(sorted, list);
        }
    }

    #[test]
    fn detects_languages() {
        assert_eq!(Language::from_path(Path::new("a/OrdersController.cs")), Language::CSharp);
        assert_eq!(Language::from_path(Path::new("orders.component.ts")), Language::TypeScript);
        assert_eq!(Language::from_path(Path::new("App.TSX")), Language::Tsx);
        assert_eq!(Language::from_path(Path::new("OneApi.csproj")), Language::Xml);
        assert_eq!(Language::from_path(Path::new("README")), Language::Plain);
        assert_eq!(Language::CSharp.family(), Family::CSharp);
        assert_eq!(Language::Jsx.family(), Family::Web);
        assert!(Language::CSharp.is_keyword("readonly"));
        assert!(!Language::CSharp.is_keyword("Dapper"));
        assert!(Language::Sql.is_keyword("SELECT"));
    }
}
