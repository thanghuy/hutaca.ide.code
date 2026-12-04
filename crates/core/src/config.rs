//! Run configurations: what the Run & Debug panel lists.
//!
//! They are found automatically (a `.csproj` that builds a web app or an exe,
//! a `package.json` with Angular, React, Vue or a dev script) and can be
//! pinned and edited in `.hutaca/launch.toml`, which then wins.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const LAUNCH_FILE: &str = ".hutaca/launch.toml";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConfigKind {
    DotNet,
    Angular,
    React,
    Vue,
    Node,
    Compound,
    Custom,
}

impl ConfigKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::DotNet => ".NET",
            Self::Angular => "Angular",
            Self::React => "React",
            Self::Vue => "Vue",
            Self::Node => "Node",
            Self::Compound => "Compound",
            Self::Custom => "Custom",
        }
    }

    pub fn is_web(self) -> bool {
        matches!(self, Self::Angular | Self::React | Self::Vue | Self::Node)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DebugAdapterKind {
    /// Samsung's netcoredbg, the open-source .NET debugger (DAP over stdio).
    Netcoredbg,
    /// Microsoft's vscode-js-debug (DAP over TCP), debugging in Chrome/Edge.
    JsDebug,
}

impl DebugAdapterKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Netcoredbg => "netcoredbg",
            Self::JsDebug => "js-debug",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DebugConfig {
    pub adapter: DebugAdapterKind,
    /// The `.csproj` to build before debugging (relative to the workspace).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// The `.dll` to debug; found from the project's build output when empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
    /// The page the browser opens (web apps).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Where the web app's sources are (relative to the workspace).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub web_root: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunConfig {
    pub name: String,
    pub kind: ConfigKind,
    /// The shell command Run starts. Empty for compounds.
    #[serde(default)]
    pub command: String,
    /// Working folder, relative to the workspace ("" is the root).
    #[serde(default)]
    pub cwd: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    /// Names of the configurations a compound starts together.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub members: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub debug: Option<DebugConfig>,
}

impl RunConfig {
    /// The second line of a card: the command, or a compound's members.
    pub fn summary(&self) -> String {
        if self.kind == ConfigKind::Compound { self.members.join(" + ") } else { self.command.clone() }
    }

    pub fn cwd_in(&self, root: &Path) -> PathBuf {
        if self.cwd.is_empty() { root.to_path_buf() } else { root.join(&self.cwd) }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct LaunchFile {
    #[serde(default, rename = "config")]
    configs: Vec<RunConfig>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfigSource {
    Detected,
    LaunchFile,
}

/// The launch file's configurations, or detected ones when there is none.
pub fn load(root: &Path, files: &[PathBuf]) -> Result<(Vec<RunConfig>, ConfigSource), String> {
    let path = root.join(LAUNCH_FILE);
    match fs::read_to_string(&path) {
        Ok(text) => {
            let file: LaunchFile = toml::from_str(&text).map_err(|e| format!("{LAUNCH_FILE}: {e}"))?;
            Ok((file.configs, ConfigSource::LaunchFile))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok((detect(root, files), ConfigSource::Detected)),
        Err(e) => Err(format!("{LAUNCH_FILE}: {e}")),
    }
}

/// Writes `configs` to `.hutaca/launch.toml` so they can be edited.
pub fn save(root: &Path, configs: &[RunConfig]) -> io::Result<PathBuf> {
    let path = root.join(LAUNCH_FILE);
    fs::create_dir_all(path.parent().unwrap_or(root))?;
    let body = toml::to_string_pretty(&LaunchFile { configs: configs.to_vec() }).map_err(io::Error::other)?;
    let header = "# Hutaca IDE run configurations. Edit freely; delete this file to detect them again.\n\n";
    fs::write(&path, format!("{header}{body}"))?;
    Ok(path)
}

fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root)
        .unwrap_or(p)
        .components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

/// Configurations found in the workspace's project files.
pub fn detect(root: &Path, files: &[PathBuf]) -> Vec<RunConfig> {
    let mut dotnet = Vec::new();
    let mut web = Vec::new();
    for file in files {
        let name = file.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name.ends_with(".csproj") {
            if let Some(c) = detect_csproj(root, file) {
                dotnet.push(c);
            }
        } else if name == "package.json"
            && !file.components().any(|c| c.as_os_str() == "node_modules")
            && let Some(c) = detect_package_json(root, file)
        {
            web.push(c);
        }
    }
    let mut out = Vec::new();
    let compound = match (dotnet.first(), web.first()) {
        (Some(api), Some(site)) => Some(RunConfig {
            name: "Full stack".into(),
            kind: ConfigKind::Compound,
            command: String::new(),
            cwd: String::new(),
            env: BTreeMap::new(),
            members: vec![api.name.clone(), site.name.clone()],
            debug: None,
        }),
        _ => None,
    };
    out.extend(dotnet);
    out.extend(web);
    out.extend(compound);
    out
}

fn detect_csproj(root: &Path, file: &Path) -> Option<RunConfig> {
    let text = fs::read_to_string(file).ok()?;
    let stem = file.file_stem()?.to_string_lossy().into_owned();
    let is_test = text.contains("Microsoft.NET.Test.Sdk") || stem.ends_with(".Tests") || stem.ends_with("Tests");
    let is_web = text.contains("Microsoft.NET.Sdk.Web");
    let is_exe = text.contains("<OutputType>Exe</OutputType>") || text.contains("<OutputType>WinExe</OutputType>");
    if is_test || !(is_web || is_exe) {
        return None;
    }
    let project = rel(root, file);
    let mut env = BTreeMap::new();
    if is_web {
        env.insert("ASPNETCORE_ENVIRONMENT".into(), "Development".into());
    }
    Some(RunConfig {
        name: stem,
        kind: ConfigKind::DotNet,
        command: format!("dotnet watch run --project {}", quote_arg(&project)),
        cwd: String::new(),
        env,
        members: Vec::new(),
        debug: Some(DebugConfig {
            adapter: DebugAdapterKind::Netcoredbg,
            project: Some(project),
            program: None,
            url: None,
            web_root: None,
            args: Vec::new(),
        }),
    })
}

fn quote_arg(s: &str) -> String {
    if s.contains(' ') { format!("\"{s}\"") } else { s.to_string() }
}

fn detect_package_json(root: &Path, file: &Path) -> Option<RunConfig> {
    let text = fs::read_to_string(file).ok()?;
    let json: serde_json::Value = serde_json::from_str(&text).ok()?;
    let dir = file.parent()?;
    let has =
        |dep: &str| ["dependencies", "devDependencies"].iter().any(|k| json.get(k).and_then(|d| d.get(dep)).is_some());
    let script = |s: &str| json.get("scripts").and_then(|x| x.get(s)).and_then(|v| v.as_str()).map(str::to_owned);
    let (kind, command, port) = if has("@angular/core") {
        (ConfigKind::Angular, "ng serve --port 4200".to_string(), 4200)
    } else if has("next") {
        (ConfigKind::React, "npm run dev".into(), 3000)
    } else if has("react") {
        if script("dev").is_some() {
            (ConfigKind::React, "npm run dev".into(), if has("vite") { 5173 } else { 3000 })
        } else if script("start").is_some() {
            (ConfigKind::React, "npm start".into(), 3000)
        } else {
            return None;
        }
    } else if has("vue") {
        (ConfigKind::Vue, "npm run dev".into(), 5173)
    } else if script("dev").is_some() {
        (ConfigKind::Node, "npm run dev".into(), 3000)
    } else if script("start").is_some() {
        (ConfigKind::Node, "npm start".into(), 3000)
    } else {
        return None;
    };
    let name = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty() && dir != root)
        .or_else(|| json.get("name").and_then(|n| n.as_str()).map(str::to_owned))
        .unwrap_or_else(|| "web".into());
    let cwd = rel(root, dir);
    Some(RunConfig {
        name,
        kind,
        command,
        cwd: cwd.clone(),
        env: BTreeMap::new(),
        members: Vec::new(),
        debug: Some(DebugConfig {
            adapter: DebugAdapterKind::JsDebug,
            project: None,
            program: None,
            url: Some(format!("http://localhost:{port}")),
            web_root: Some(cwd),
            args: Vec::new(),
        }),
    })
}

/// The `.dll` a `dotnet build` of `csproj` produces (newest Debug build).
pub fn find_dotnet_output(csproj: &Path) -> Option<PathBuf> {
    let text = fs::read_to_string(csproj).ok()?;
    let tag = |t: &str| {
        let open = format!("<{t}>");
        let start = text.find(&open)? + open.len();
        let end = text[start..].find("</")? + start;
        Some(text[start..end].trim().to_string())
    };
    let assembly =
        tag("AssemblyName").unwrap_or_else(|| csproj.file_stem().unwrap_or_default().to_string_lossy().into_owned());
    let dir = csproj.parent()?.join("bin").join("Debug");
    let frameworks: Vec<String> = match tag("TargetFramework") {
        Some(f) => vec![f],
        None => tag("TargetFrameworks").map(|f| f.split(';').map(str::to_owned).collect()).unwrap_or_default(),
    };
    let mut candidates: Vec<PathBuf> = frameworks.iter().map(|f| dir.join(f).join(format!("{assembly}.dll"))).collect();
    // Fall back to any framework folder (e.g. RuntimeIdentifier sub-folders).
    if let Ok(entries) = fs::read_dir(&dir) {
        for e in entries.flatten() {
            candidates.push(e.path().join(format!("{assembly}.dll")));
        }
    }
    candidates.into_iter().filter(|p| p.is_file()).max_by_key(|p| p.metadata().and_then(|m| m.modified()).ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readme_example_parses() {
        let readme = include_str!("../../../README.md");
        // The block starts on the line after the fence (the checkout may use \r\n).
        let section = readme.find("## Cấu hình `.hutaca/launch.toml`").expect("launch.toml section");
        let fence = section + readme[section..].find("```toml").expect("toml block");
        let start = fence + readme[fence..].find('\n').unwrap() + 1;
        let block = &readme[start..start + readme[start..].find("```").unwrap()];
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), LAUNCH_FILE, block);
        let (configs, source) = load(dir.path(), &[]).unwrap();
        assert_eq!(source, ConfigSource::LaunchFile);
        let kinds: Vec<_> = configs.iter().map(|c| c.kind).collect();
        assert_eq!(kinds, [ConfigKind::DotNet, ConfigKind::Angular, ConfigKind::Compound]);
        assert_eq!(configs[1].debug.as_ref().unwrap().adapter, DebugAdapterKind::JsDebug);
        assert_eq!(configs[2].members, ["OneApi", "web-admin"]);
    }

    fn write(root: &Path, rel: &str, body: &str) -> PathBuf {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, body).unwrap();
        p
    }

    fn sample(root: &Path) -> Vec<PathBuf> {
        vec![
            write(
                root,
                "backend/OneApi/OneApi.csproj",
                r#"<Project Sdk="Microsoft.NET.Sdk.Web"><PropertyGroup><TargetFramework>net8.0</TargetFramework></PropertyGroup></Project>"#,
            ),
            write(
                root,
                "backend/OneApi.Tests/OneApi.Tests.csproj",
                r#"<Project Sdk="Microsoft.NET.Sdk"><ItemGroup><PackageReference Include="Microsoft.NET.Test.Sdk" /></ItemGroup></Project>"#,
            ),
            write(root, "backend/Lib/Lib.csproj", r#"<Project Sdk="Microsoft.NET.Sdk"></Project>"#),
            write(root, "web-admin/package.json", r#"{"name":"admin","dependencies":{"@angular/core":"^18"}}"#),
            write(
                root,
                "web-shop/package.json",
                r#"{"scripts":{"dev":"vite"},"dependencies":{"react":"^18"},"devDependencies":{"vite":"^5"}}"#,
            ),
            write(root, "web-shop/node_modules/x/package.json", r#"{"scripts":{"start":"x"}}"#),
            write(root, "docs/package.json", r#"{"name":"docs"}"#),
        ]
    }

    #[test]
    fn detects_the_screenshot_setup() {
        let dir = tempfile::tempdir().unwrap();
        let files = sample(dir.path());
        let configs = detect(dir.path(), &files);
        let summary: Vec<_> = configs.iter().map(|c| (c.name.as_str(), c.kind, c.summary())).collect();
        assert_eq!(
            summary,
            vec![
                ("OneApi", ConfigKind::DotNet, "dotnet watch run --project backend/OneApi/OneApi.csproj".to_string()),
                ("web-admin", ConfigKind::Angular, "ng serve --port 4200".to_string()),
                ("web-shop", ConfigKind::React, "npm run dev".to_string()),
                ("Full stack", ConfigKind::Compound, "OneApi + web-admin".to_string()),
            ]
        );
        assert_eq!(configs[0].debug.as_ref().unwrap().adapter, DebugAdapterKind::Netcoredbg);
        assert_eq!(configs[0].env.get("ASPNETCORE_ENVIRONMENT").map(String::as_str), Some("Development"));
        assert_eq!(configs[2].debug.as_ref().unwrap().url.as_deref(), Some("http://localhost:5173"));
        assert_eq!(configs[1].cwd_in(dir.path()), dir.path().join("web-admin"));
    }

    #[test]
    fn launch_file_round_trips_and_wins() {
        let dir = tempfile::tempdir().unwrap();
        let files = sample(dir.path());
        let (detected, source) = load(dir.path(), &files).unwrap();
        assert_eq!(source, ConfigSource::Detected);
        let mut edited = detected.clone();
        edited[1].command = "npx ng serve --port 4300".into();
        save(dir.path(), &edited).unwrap();
        let (loaded, source) = load(dir.path(), &files).unwrap();
        assert_eq!(source, ConfigSource::LaunchFile);
        assert_eq!(loaded, edited);
        let text = fs::read_to_string(dir.path().join(LAUNCH_FILE)).unwrap();
        assert!(text.contains("[[config]]"), "{text}");
        assert!(text.contains("kind = \"dotnet\""), "{text}");
    }

    #[test]
    fn broken_launch_file_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), LAUNCH_FILE, "[[config]]\nname = 1");
        assert!(load(dir.path(), &[]).unwrap_err().contains("launch.toml"));
    }

    #[test]
    fn finds_build_output() {
        let dir = tempfile::tempdir().unwrap();
        let csproj = write(
            dir.path(),
            "Api/Api.csproj",
            "<Project><PropertyGroup><TargetFramework>net8.0</TargetFramework><AssemblyName>My.Api</AssemblyName></PropertyGroup></Project>",
        );
        assert_eq!(find_dotnet_output(&csproj), None);
        let dll = write(dir.path(), "Api/bin/Debug/net8.0/My.Api.dll", "");
        assert_eq!(find_dotnet_output(&csproj), Some(dll));
    }
}
