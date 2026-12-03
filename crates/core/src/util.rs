//! Finding programs on the PATH, including the places GUI apps on macOS
//! don't see (Homebrew, the .NET global tools folder).

use std::env;
use std::path::{Path, PathBuf};

/// Folders searched after PATH.
pub fn extra_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(home) = home_dir() {
        dirs.push(home.join(".dotnet").join("tools"));
        dirs.push(home.join(".dotnet"));
        dirs.push(home.join(".local").join("bin"));
        dirs.push(home.join(".hutaca").join("tools"));
        dirs.push(home.join(".hutaca").join("tools").join("netcoredbg"));
    }
    if cfg!(target_os = "macos") {
        dirs.push("/opt/homebrew/bin".into());
        dirs.push("/usr/local/bin".into());
        dirs.push("/usr/local/share/dotnet".into());
    }
    if cfg!(target_os = "linux") {
        dirs.push("/usr/local/bin".into());
        dirs.push("/usr/share/dotnet".into());
    }
    if cfg!(windows)
        && let Some(pf) = env::var_os("ProgramFiles")
    {
        dirs.push(PathBuf::from(pf).join("dotnet"));
    }
    dirs
}

pub fn home_dir() -> Option<PathBuf> {
    env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

/// The PATH children inherit: the user's PATH plus [`extra_dirs`].
pub fn search_path() -> std::ffi::OsString {
    let mut dirs: Vec<PathBuf> = env::var_os("PATH").map(|p| env::split_paths(&p).collect()).unwrap_or_default();
    for d in extra_dirs() {
        if !dirs.contains(&d) && d.is_dir() {
            dirs.push(d);
        }
    }
    env::join_paths(dirs).unwrap_or_default()
}

/// Full path of `program`, or `None` when it isn't installed.
pub fn which(program: &str) -> Option<PathBuf> {
    which_in(program, &search_path())
}

pub fn which_in(program: &str, path: &std::ffi::OsStr) -> Option<PathBuf> {
    let candidate = Path::new(program);
    if candidate.components().count() > 1 {
        return candidate.is_file().then(|| candidate.to_path_buf());
    }
    let exts: Vec<String> = if cfg!(windows) {
        let pathext = env::var("PATHEXT").unwrap_or_else(|_| ".EXE;.CMD;.BAT;.COM".into());
        std::iter::once(String::new()).chain(pathext.split(';').map(|e| e.to_ascii_lowercase())).collect()
    } else {
        vec![String::new()]
    };
    env::split_paths(path)
        .find_map(|dir| exts.iter().map(|ext| dir.join(format!("{program}{ext}"))).find(|p| is_executable(p)))
}

fn is_executable(p: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        p.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        p.is_file()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_programs() {
        let dir = tempfile::tempdir().unwrap();
        let name = if cfg!(windows) { "tool.exe" } else { "tool" };
        let p = dir.path().join(name);
        std::fs::write(&p, "#!/bin/sh\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let path = env::join_paths([dir.path()]).unwrap();
        assert_eq!(which_in("tool", &path), Some(p));
        assert_eq!(which_in("missing-tool", &path), None);
    }
}
