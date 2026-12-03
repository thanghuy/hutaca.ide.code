//! The folder that is open: its files (respecting .gitignore) and the tree
//! the Explorer shows.

use std::path::{Path, PathBuf};

/// Folders never worth showing or searching.
pub const SKIPPED_DIRS: &[&str] =
    &["node_modules", "bin", "obj", ".git", "dist", ".angular", "target", ".vs", ".idea", ".next", "coverage", "out"];

/// At most this many files are listed, so a huge folder can't stall the app.
pub const MAX_FILES: usize = 50_000;

/// Every file under `root`, sorted, skipping ignored and build folders.
pub fn scan_files(root: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = ignore::WalkBuilder::new(root)
        .hidden(false)
        .git_ignore(true)
        .git_global(false)
        .require_git(false)
        .filter_entry(|e| {
            let name = e.file_name().to_string_lossy();
            !(e.file_type().is_some_and(|t| t.is_dir()) && SKIPPED_DIRS.contains(&name.as_ref()))
        })
        .build()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_some_and(|t| t.is_file()))
        .map(|e| e.into_path())
        .take(MAX_FILES)
        .collect();
    files.sort();
    files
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
    let mut tree = TreeNode {
        name: root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| root.display().to_string()),
        path: root.to_path_buf(),
        is_dir: true,
        children: Vec::new(),
    };
    for file in files {
        let Ok(rel) = file.strip_prefix(root) else { continue };
        let parts: Vec<_> = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
        let mut node = &mut tree;
        let mut path = root.to_path_buf();
        for (i, part) in parts.iter().enumerate() {
            path.push(part);
            let is_dir = i + 1 < parts.len();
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
    }
}
