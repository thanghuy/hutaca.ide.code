//! The folder that is open: its files (respecting .gitignore) and the tree
//! the Explorer shows.

use std::path::{Path, PathBuf};

/// Folders never worth showing or searching.
pub const SKIPPED_DIRS: &[&str] =
    &["node_modules", "bin", "obj", ".git", "dist", ".angular", "target", ".vs", ".idea", ".next", "coverage", "out"];

/// At most this many files are listed, so a huge folder can't stall the app.
pub const MAX_FILES: usize = 50_000;

/// The files and folders of a workspace.
#[derive(Clone, Debug, Default)]
pub struct Scan {
    pub files: Vec<PathBuf>,
    /// Every folder (so an empty one still shows in the Explorer).
    pub dirs: Vec<PathBuf>,
}

/// Every file and folder under `root`, sorted, skipping ignored and build folders.
pub fn scan(root: &Path) -> Scan {
    let mut out = Scan::default();
    let walk = ignore::WalkBuilder::new(root)
        .hidden(false)
        .git_ignore(true)
        .git_global(false)
        .require_git(false)
        .filter_entry(|e| {
            let name = e.file_name().to_string_lossy();
            !(e.file_type().is_some_and(|t| t.is_dir()) && SKIPPED_DIRS.contains(&name.as_ref()))
        })
        .build();
    for e in walk.filter_map(Result::ok) {
        match e.file_type() {
            Some(t) if t.is_file() => out.files.push(e.into_path()),
            Some(t) if t.is_dir() && e.depth() > 0 && out.dirs.len() < MAX_FILES => out.dirs.push(e.into_path()),
            _ => {}
        }
        if out.files.len() >= MAX_FILES {
            break;
        }
    }
    out.files.sort();
    out.dirs.sort();
    out
}

/// Every file under `root`, sorted, skipping ignored and build folders.
pub fn scan_files(root: &Path) -> Vec<PathBuf> {
    scan(root).files
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeNode {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub children: Vec<TreeNode>,
}

/// The Explorer tree: folders first, then files, each by name.
pub fn build_tree(root: &Path, files: &[PathBuf]) -> TreeNode {
    build_tree_with_dirs(root, files, &[])
}

/// [`build_tree`] that also shows `dirs` (folders without files in them).
pub fn build_tree_with_dirs(root: &Path, files: &[PathBuf], dirs: &[PathBuf]) -> TreeNode {
    let mut tree = TreeNode {
        name: root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| root.display().to_string()),
        path: root.to_path_buf(),
        is_dir: true,
        children: Vec::new(),
    };
    let entries = dirs.iter().map(|d| (d, true)).chain(files.iter().map(|f| (f, false)));
    for (entry, entry_is_dir) in entries {
        let Ok(rel) = entry.strip_prefix(root) else { continue };
        let parts: Vec<_> = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
        let mut node = &mut tree;
        let mut path = root.to_path_buf();
        for (i, part) in parts.iter().enumerate() {
            path.push(part);
            let is_dir = entry_is_dir || i + 1 < parts.len();
            let pos = match node.children.iter().position(|c| c.name == *part && c.is_dir == is_dir) {
                Some(p) => p,
                None => {
                    node.children.push(TreeNode {
                        name: part.clone(),
                        path: path.clone(),
                        is_dir,
                        children: Vec::new(),
                    });
                    node.children.len() - 1
                }
            };
            node = &mut node.children[pos];
        }
    }
    sort_tree(&mut tree);
    tree
}

fn sort_tree(node: &mut TreeNode) {
    node.children
        .sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    for c in &mut node.children {
        sort_tree(c);
    }
}

/// `backend › OneApi › Controllers › OrdersController.cs`
pub fn breadcrumb(root: &Path, file: &Path) -> Vec<String> {
    file.strip_prefix(root).unwrap_or(file).components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect()
}

/// A path relative to the workspace, with `/`, for display.
pub fn display_path(root: &Path, file: &Path) -> String {
    breadcrumb(root, file).join("/")
}

// ----- File operations (Explorer) -------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileOpError {
    /// Nothing typed.
    EmptyName,
    /// `.`/`..`, or a character no OS allows in a name (`<>:"|?*`, control chars).
    BadName(String),
    /// A rename with `/` or `\` (moving isn't renaming).
    Separator,
    Exists(PathBuf),
    Io(String),
}

impl From<std::io::Error> for FileOpError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e.to_string())
    }
}

/// The parts of a typed name: `src/app/new.ts` makes the folders on the way.
fn name_parts(name: &str) -> Result<Vec<&str>, FileOpError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(FileOpError::EmptyName);
    }
    let parts: Vec<&str> = name.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
    for p in &parts {
        // Windows drops a trailing space or dot, so the file would get another name.
        let trailing = p.ends_with(' ') || (cfg!(windows) && p.ends_with('.'));
        let bad = *p == "." || *p == ".." || trailing;
        if bad || p.chars().any(|c| c.is_control() || "<>:\"|?*".contains(c)) {
            return Err(FileOpError::BadName(p.to_string()));
        }
    }
    if parts.is_empty() {
        return Err(FileOpError::EmptyName);
    }
    Ok(parts)
}

fn target(dir: &Path, name: &str) -> Result<PathBuf, FileOpError> {
    let path = name_parts(name)?.iter().fold(dir.to_path_buf(), |p, part| p.join(part));
    if path.symlink_metadata().is_ok() {
        return Err(FileOpError::Exists(path));
    }
    Ok(path)
}

/// Creates an empty file named `name` (may hold folders: `a/b.ts`) in `dir`.
pub fn create_file(dir: &Path, name: &str) -> Result<PathBuf, FileOpError> {
    let path = target(dir, name)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::OpenOptions::new().write(true).create_new(true).open(&path)?;
    Ok(path)
}

/// Creates the folder `name` (and any on the way) in `dir`.
pub fn create_dir(dir: &Path, name: &str) -> Result<PathBuf, FileOpError> {
    let path = target(dir, name)?;
    std::fs::create_dir_all(&path)?;
    Ok(path)
}

/// Renames a file or folder in place; changing only the letter case works on
/// case-insensitive file systems too.
pub fn rename(path: &Path, new_name: &str) -> Result<PathBuf, FileOpError> {
    let parts = name_parts(new_name)?;
    if parts.len() != 1 {
        return Err(FileOpError::Separator);
    }
    let to = path.with_file_name(parts[0]);
    if to == path {
        return Ok(to);
    }
    let same_file = to.canonicalize().ok().is_some_and(|t| path.canonicalize().ok() == Some(t));
    if to.symlink_metadata().is_ok() && !same_file {
        return Err(FileOpError::Exists(to));
    }
    std::fs::rename(path, &to)?;
    Ok(to)
}

/// Deletes a file, or a folder with everything in it. A link is removed, never followed.
pub fn delete(path: &Path) -> Result<(), FileOpError> {
    let meta = path.symlink_metadata()?;
    if meta.is_dir() {
        std::fs::remove_dir_all(path)?;
    } else {
        std::fs::remove_file(path)?;
    }
    Ok(())
}

/// `path` after `from` was renamed or moved to `to` (for open tabs and breakpoints).
pub fn moved_path(path: &Path, from: &Path, to: &Path) -> Option<PathBuf> {
    path.strip_prefix(from).ok().map(|rest| if rest.as_os_str().is_empty() { to.to_path_buf() } else { to.join(rest) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn scans_and_skips() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for f in [
            "backend/OneApi/Program.cs",
            "web-admin/src/app.ts",
            "web-admin/node_modules/x/index.js",
            "backend/OneApi/bin/Debug/a.dll",
            "ignored.log",
            ".gitignore",
        ] {
            let p = root.join(f);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(&p, "x").unwrap();
        }
        fs::write(root.join(".gitignore"), "*.log\n").unwrap();
        let files = scan_files(root);
        let rel: Vec<_> = files.iter().map(|f| display_path(root, f)).collect();
        assert_eq!(rel, vec![".gitignore", "backend/OneApi/Program.cs", "web-admin/src/app.ts"]);

        let tree = build_tree(root, &files);
        let names: Vec<_> = tree.children.iter().map(|c| (c.name.as_str(), c.is_dir)).collect();
        assert_eq!(names, vec![("backend", true), ("web-admin", true), (".gitignore", false)]);
        assert_eq!(tree.children[0].children[0].children[0].path, root.join("backend/OneApi/Program.cs"));
        assert_eq!(breadcrumb(root, &files[1]), vec!["backend", "OneApi", "Program.cs"]);

        fs::create_dir_all(root.join("web-admin/empty")).unwrap();
        let scan = scan(root);
        assert_eq!(scan.files, files);
        assert!(!scan.dirs.iter().any(|d| d.ends_with("node_modules")));
        let tree = build_tree_with_dirs(root, &scan.files, &scan.dirs);
        let web: Vec<_> = tree.children[1].children.iter().map(|c| (c.name.as_str(), c.is_dir)).collect();
        assert_eq!(web, vec![("empty", true), ("src", true)], "an empty folder shows");
    }

    #[test]
    fn file_operations() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let f = create_file(root, "src/app/new.ts").unwrap();
        assert_eq!(f, root.join("src/app/new.ts"));
        assert!(f.is_file());
        assert_eq!(create_file(root, "src/app/new.ts"), Err(FileOpError::Exists(f.clone())));
        assert_eq!(create_file(root, "  "), Err(FileOpError::EmptyName));
        assert_eq!(create_file(root, "../x.ts"), Err(FileOpError::BadName("..".into())));
        assert_eq!(create_file(root, "a?.ts"), Err(FileOpError::BadName("a?.ts".into())));
        let d = create_dir(root, "lib").unwrap();
        assert!(d.is_dir());

        let renamed = rename(&root.join("src"), "source").unwrap();
        assert_eq!(renamed, root.join("source"));
        assert!(root.join("source/app/new.ts").is_file());
        assert_eq!(rename(&renamed, "lib"), Err(FileOpError::Exists(root.join("lib"))));
        assert_eq!(rename(&renamed, "a/b"), Err(FileOpError::Separator));
        let upper = rename(&root.join("source/app/new.ts"), "New.ts").unwrap();
        assert!(upper.is_file(), "a case-only rename");
        assert_eq!(
            moved_path(&root.join("src/app/x.ts"), &root.join("src"), &root.join("source")),
            Some(root.join("source/app/x.ts"))
        );
        assert_eq!(moved_path(&root.join("srcx/a"), &root.join("src"), &root.join("b")), None);
        assert_eq!(moved_path(&root.join("src"), &root.join("src"), &root.join("b")), Some(root.join("b")));

        delete(&renamed).unwrap();
        assert!(!renamed.exists());
        delete(&d).unwrap();
        assert!(matches!(delete(&d), Err(FileOpError::Io(_))));
    }
}
