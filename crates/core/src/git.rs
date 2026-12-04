//! The branch and changed files, from `git status`. Read-only on purpose:
//! committing is left to the user's git tool (or their AI agent).

use std::path::Path;
use std::process::Command;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GitStatus {
    pub branch: String,
    pub ahead: u32,
    pub behind: u32,
    /// (two-letter status, path)
    pub changes: Vec<(String, String)>,
}

pub fn status(root: &Path) -> Option<GitStatus> {
    let mut cmd = Command::new("git");
    // A cloned repository's .git/config can name programs git runs on
    // `status` (core.fsmonitor); merely opening a folder must not run them.
    cmd.arg("-C").arg(root).args(["-c", "core.fsmonitor=false", "status", "--porcelain=v1", "-b", "-uall"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let out = cmd.output().ok()?;
    out.status.success().then(|| parse(&String::from_utf8_lossy(&out.stdout)))
}

pub fn parse(text: &str) -> GitStatus {
    let mut status = GitStatus::default();
    for line in text.lines() {
        if let Some(head) = line.strip_prefix("## ") {
            let (names, tracking) = head.split_once(" [").unwrap_or((head, ""));
            let branch = names.split("...").next().unwrap_or(names);
            status.branch = branch.strip_prefix("No commits yet on ").unwrap_or(branch).to_string();
            for part in tracking.trim_end_matches(']').split(", ") {
                if let Some(n) = part.strip_prefix("ahead ") {
                    status.ahead = n.parse().unwrap_or(0);
                } else if let Some(n) = part.strip_prefix("behind ") {
                    status.behind = n.parse().unwrap_or(0);
                }
            }
        } else if line.len() > 3 {
            let path = &line[3..];
            let path = path.split(" -> ").last().unwrap_or(path).trim_matches('"');
            status.changes.push((line[..2].trim().to_string(), path.to_string()));
        }
    }
    status
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_porcelain() {
        let s =
            parse("## main...origin/main [ahead 2, behind 1]\n M backend/A.cs\n?? web/new.ts\nR  old.cs -> new.cs\n");
        assert_eq!(s.branch, "main");
        assert_eq!((s.ahead, s.behind), (2, 1));
        assert_eq!(
            s.changes,
            vec![
                ("M".into(), "backend/A.cs".into()),
                ("??".into(), "web/new.ts".into()),
                ("R".into(), "new.cs".into())
            ]
        );
        assert_eq!(parse("## No commits yet on main\n").branch, "main");
    }
}
