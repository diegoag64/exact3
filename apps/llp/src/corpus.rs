//! Corpus indexing, search, and cross-reference resolution over an LLP or Markdown directory.

use std::path::{Path, PathBuf};

/// One indexed document in the corpus.
#[derive(Clone, Debug)]
pub struct Entry {
    pub id: String,
    pub number: String,
    pub number_lower: String,
    pub sort_key: Vec<u32>,
    pub title: String,
    pub title_lower: String,
    pub path: PathBuf,
    pub kind: String,
    pub status: String,
    pub depth: usize,
    pub body: String,
    pub body_lower: String,
}

/// Find the nearest `llp/` directory above `cwd` when the user invokes `llp` with no args.
pub fn discover_default_root(cwd: &Path) -> PathBuf {
    let mut cur = cwd;
    loop {
        let candidate = cur.join("llp");
        if candidate.is_dir() {
            return candidate;
        }
        match cur.parent() {
            Some(p) => cur = p,
            None => return cwd.to_path_buf(),
        }
    }
}

/// Parse an LLP number prefix like `1172.005` from a filename (`1172.005-slug.rfc.md`).
pub fn parse_llp_number(filename: &str) -> (String, Vec<u32>) {
    let prefix = filename.split('-').next().unwrap_or("");
    let parts: Option<Vec<u32>> = prefix
        .split('.')
        .map(|seg| {
            (!seg.is_empty() && seg.chars().all(|c| c.is_ascii_digit()))
                .then(|| seg.parse::<u32>().ok())
                .flatten()
        })
        .collect();
    match parts {
        Some(nums) if !nums.is_empty() => (prefix.to_string(), nums),
        _ => (String::new(), Vec::new()),
    }
}

fn extract_header_meta(content: &str) -> (String, String, String) {
    let mut title = String::new();
    let mut kind = String::new();
    let mut status = String::new();
    for line in content.lines().take(20) {
        let t = line.trim();
        if title.is_empty() {
            if let Some(rest) = t.strip_prefix("# ") {
                title = rest.trim().to_string();
                continue;
            }
        }
        if let Some(rest) = t.strip_prefix("**Type:**") {
            kind = rest.trim().to_string();
        } else if let Some(rest) = t.strip_prefix("**Status:**") {
            status = rest.trim().to_string();
        }
    }
    (title, kind, status)
}

/// Scan all top-level `.md` files in `dir`, sorted by LLP number then filename.
pub fn scan_corpus(dir: &Path) -> Vec<Entry> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    for item in rd.flatten() {
        let path = item.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if !name.ends_with(".md") || name.eq_ignore_ascii_case("AGENTS.md") {
            continue;
        }
        let body = std::fs::read_to_string(&path).unwrap_or_default();
        let (number, sort_key) = parse_llp_number(name);
        let (mut title, kind, status) = extract_header_meta(&body);
        if title.is_empty() {
            title = name.to_string();
        }
        let depth = sort_key.len().saturating_sub(1);
        let id = if number.is_empty() {
            name.trim_end_matches(".md").to_string()
        } else {
            number.replace('.', "-")
        };
        let number_lower = number.to_ascii_lowercase();
        let title_lower = title.to_ascii_lowercase();
        let body_lower = body.to_ascii_lowercase();
        entries.push(Entry {
            id,
            number,
            number_lower,
            sort_key,
            title,
            title_lower,
            path,
            kind,
            status,
            depth,
            body,
            body_lower,
        });
    }
    entries.sort_by(|a, b| {
        let has_a = !a.sort_key.is_empty();
        let has_b = !b.sort_key.is_empty();
        has_b
            .cmp(&has_a)
            .then_with(|| a.sort_key.cmp(&b.sort_key))
            .then_with(|| a.path.cmp(&b.path))
    });
    entries
}

/// Count case-insensitive occurrences of `needle` in `haystack`.
pub fn count_ci(haystack: &str, needle: &str) -> usize {
    if needle.is_empty() {
        return 0;
    }
    let h = haystack.to_ascii_lowercase();
    let n = needle.to_ascii_lowercase();
    h.match_indices(&n).count()
}
