//! Find in files (Ctrl+Shift+F) and quick open (Ctrl+P).

use std::path::{Path, PathBuf};
use std::thread;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchHit {
    pub path: PathBuf,
    /// 0-based.
    pub line: usize,
    /// 0-based, in chars.
    pub column: usize,
    pub text: String,
}

/// Lines containing `query`, at most `limit` of them. Binary and huge files
/// are skipped.
pub fn search<F>(files: &[PathBuf], query: &str, case_sensitive: bool, limit: usize, read: F) -> Vec<SearchHit>
where
    F: Fn(&Path) -> Option<String> + Sync,
{
    if query.is_empty() {
        return Vec::new();
    }
    let needle = if case_sensitive { query.to_string() } else { query.to_lowercase() };
    let workers = thread::available_parallelism().map_or(4, |n| n.get()).min(8);
    let chunk = files.len().div_ceil(workers).max(1);
    let mut hits: Vec<SearchHit> = thread::scope(|s| {
        let handles: Vec<_> = files
            .chunks(chunk)
            .map(|part| {
                let (read, needle) = (&read, &needle);
                s.spawn(move || {
                    let mut found = Vec::new();
                    for path in part {
                        let Some(text) = read(path) else { continue };
                        if text.len() > 4 * 1024 * 1024 || text.contains('\0') {
                            continue;
                        }
                        for (line_no, line) in text.lines().enumerate() {
                            let hay = if case_sensitive { line.to_string() } else { line.to_lowercase() };
                            if let Some(byte) = hay.find(needle.as_str()) {
                                // Lowercasing can change byte lengths; count chars on the lowered copy.
                                let column = hay[..byte].chars().count();
                                found.push(SearchHit {
                                    path: path.clone(),
                                    line: line_no,
                                    column,
                                    text: line.trim().chars().take(200).collect(),
                                });
                                if found.len() >= limit {
                                    return found;
                                }
                            }
                        }
                    }
                    found
                })
            })
            .collect();
        handles.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
    });
    hits.sort_by(|a, b| a.path.cmp(&b.path).then(a.line.cmp(&b.line)));
    hits.truncate(limit);
    hits
}

/// `text` in lower case without Vietnamese accents ("Tạo cấu hình" → "tao cau hinh"),
/// so a command can be found by typing without them.
pub fn fold_accents(text: &str) -> String {
    const GROUPS: [(char, &str); 6] = [
        ('a', "àáạảãâầấậẩẫăằắặẳẵ"),
        ('e', "èéẹẻẽêềếệểễ"),
        ('i', "ìíịỉĩ"),
        ('o', "òóọỏõôồốộổỗơờớợởỡ"),
        ('u', "ùúụủũưừứựửữ"),
        ('y', "ỳýỵỷỹ"),
    ];
    text.to_lowercase()
        .chars()
        .map(|c| match c {
            'đ' => 'd',
            c if c.is_ascii() => c,
            c => GROUPS.iter().find(|(_, all)| all.contains(c)).map_or(c, |(base, _)| *base),
        })
        .collect()
}

/// Fuzzy file-name match score for quick open; `None` if not all query
/// chars appear in order. Higher is better.
pub fn fuzzy_score(candidate: &str, query: &str) -> Option<i64> {
    if query.is_empty() {
        return Some(0);
    }
    let cand: Vec<char> = candidate.to_lowercase().chars().collect();
    let name_start = candidate.rfind(['/', '\\']).map_or(0, |i| candidate[..=i].chars().count());
    let mut score = 0i64;
    let mut pos = 0usize;
    let mut prev: Option<usize> = None;
    for q in query.to_lowercase().chars() {
        let found = (pos..cand.len()).find(|&i| cand[i] == q)?;
        score += 10;
        if prev.is_some_and(|p| p + 1 == found) {
            score += 15; // consecutive
        }
        if found >= name_start {
            score += 10; // in the file name, not the folders
        }
        if found == name_start || found > 0 && matches!(cand[found - 1], '/' | '\\' | '.' | '-' | '_') {
            score += 8; // word start
        }
        prev = Some(found);
        pos = found + 1;
    }
    Some(score - cand.len() as i64 / 4)
}

/// The best `limit` matches for `query` among `paths` (relative, `/`-joined).
pub fn quick_open<'a>(paths: &'a [String], query: &str, limit: usize) -> Vec<&'a String> {
    let mut scored: Vec<(i64, &String)> = paths.iter().filter_map(|p| fuzzy_score(p, query).map(|s| (s, p))).collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.len().cmp(&b.1.len())));
    scored.into_iter().take(limit).map(|(_, p)| p).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_lines() {
        let files = vec![PathBuf::from("a.cs"), PathBuf::from("b.ts")];
        let read = |p: &Path| {
            Some(if p.ends_with("a.cs") { "class A {\n  GetOrders();\n}" } else { "getorders()\nnothing" }.to_string())
        };
        let hits = search(&files, "GetOrders", false, 100, read);
        assert_eq!(hits.len(), 2);
        assert_eq!((hits[0].line, hits[0].column, hits[0].text.as_str()), (1, 2, "GetOrders();"));
        assert_eq!(search(&files, "GetOrders", true, 100, read).len(), 1);
        assert_eq!(search(&files, "GetOrders", false, 1, read).len(), 1);
        assert!(search(&files, "", false, 10, read).is_empty());
    }

    #[test]
    fn folds_vietnamese_accents() {
        assert_eq!(fold_accents("Tạo cấu hình format chuẩn, Đi tới dòng"), "tao cau hinh format chuan, di toi dong");
        assert_eq!(fold_accents("Bật/tắt ỹ"), "bat/tat y");
    }

    #[test]
    fn quick_open_ranks_file_names() {
        let paths: Vec<String> = [
            "backend/OneApi/Controllers/OrdersController.cs",
            "web-admin/src/app/orders/orders.component.ts",
            "backend/OneApi/Program.cs",
            "docs/order-notes.md",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let top = quick_open(&paths, "ordctrl", 10);
        assert_eq!(quick_open(&paths, "orders.comp", 10)[0], "web-admin/src/app/orders/orders.component.ts");
        assert_eq!(top[0], "backend/OneApi/Controllers/OrdersController.cs");
        assert_eq!(quick_open(&paths, "prog", 10), vec!["backend/OneApi/Program.cs"]);
        assert!(quick_open(&paths, "zzz", 10).is_empty());
        assert_eq!(quick_open(&paths, "", 2).len(), 2);
    }
}
