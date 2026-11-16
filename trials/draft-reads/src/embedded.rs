//! Whole programs written inside the compiler's Rust sources.
//!
//! A string literal in a `.rs` file under `contract/` is a candidate when it
//! holds both `component ` and `action `. The literal is found by a lexer for
//! Rust's string forms; whether it is a program is decided by the compiler
//! (`population::accepted`), never here. A program assembled at run time
//! (`format!` with a hole, `push_str`) is not reached.

use std::collections::BTreeSet;
use std::path::Path;

/// (`file#line`, text) of every candidate literal, one per distinct text.
pub fn programs(dir: &Path) -> Vec<(String, String)> {
    let mut files = Vec::new();
    walk(dir, &mut files);
    files.sort();
    let root = crate::population::root();
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for f in files {
        let src = std::fs::read_to_string(&f).unwrap_or_default();
        let rel = f.strip_prefix(&root).unwrap_or(&f).display().to_string();
        for (line, text) in literals(&src) {
            if text.contains("component ") && text.contains("action ") && seen.insert(text.clone())
            {
                out.push((format!("{rel}#{line}"), text));
            }
        }
    }
    out
}

fn walk(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            if p.file_name().is_some_and(|n| n != "target") {
                walk(&p, out);
            }
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// Every string literal in Rust source `src`: its first line and its value.
pub fn literals(src: &str) -> Vec<(usize, String)> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    let line_at = |i: usize| src[..i].bytes().filter(|&c| c == b'\n').count() + 1;
    while i < b.len() {
        match b[i] {
            b'/' if b.get(i + 1) == Some(&b'/') => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                let mut depth = 1;
                i += 2;
                while i < b.len() && depth > 0 {
                    if b[i] == b'/' && b.get(i + 1) == Some(&b'*') {
                        depth += 1;
                        i += 1;
                    } else if b[i] == b'*' && b.get(i + 1) == Some(&b'/') {
                        depth -= 1;
                        i += 1;
                    }
                    i += 1;
                }
            }
            b'r' | b'b' if !ident_before(b, i) && raw_start(b, i).is_some() => {
                let (hashes, body) = raw_start(b, i).expect("raw");
                let close: Vec<u8> = std::iter::once(b'"')
                    .chain(std::iter::repeat_n(b'#', hashes))
                    .collect();
                let end = find(b, body, &close).unwrap_or(b.len());
                if b[i] == b'r' {
                    out.push((line_at(i), src[body..end].to_string()));
                }
                i = end + close.len();
            }
            b'"' => {
                let start = i;
                let (value, end) = cooked(src, i + 1);
                if start == 0 || b[start - 1] != b'b' {
                    out.push((line_at(start), value));
                }
                i = end + 1;
            }
            b'\'' => {
                // A char literal, or a lifetime.
                if b.get(i + 1) == Some(&b'\\') {
                    i += 2;
                    while i < b.len() && b[i] != b'\'' {
                        i += 1;
                    }
                    i += 1;
                } else if let Some(c) = src[i + 1..].chars().next() {
                    let n = c.len_utf8();
                    i += if b.get(i + 1 + n) == Some(&b'\'') {
                        n + 2
                    } else {
                        1
                    };
                } else {
                    i += 1;
                }
            }
            _ => i += 1,
        }
    }
    out
}

fn ident_before(b: &[u8], i: usize) -> bool {
    i > 0 && (b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_')
}

/// `r"`, `r#"`, `br"`…: the number of hashes and where the body starts.
fn raw_start(b: &[u8], i: usize) -> Option<(usize, usize)> {
    let mut j = i;
    if b[j] == b'b' {
        j += 1;
    }
    if b.get(j) != Some(&b'r') {
        return None;
    }
    j += 1;
    let mut hashes = 0;
    while b.get(j) == Some(&b'#') {
        hashes += 1;
        j += 1;
    }
    (b.get(j) == Some(&b'"')).then_some((hashes, j + 1))
}

fn find(b: &[u8], from: usize, pat: &[u8]) -> Option<usize> {
    (from..b.len().saturating_sub(pat.len() - 1)).find(|&k| &b[k..k + pat.len()] == pat)
}

/// A `"…"` literal's value from just after its quote, and the closing quote's index.
fn cooked(src: &str, mut i: usize) -> (String, usize) {
    let b = src.as_bytes();
    let mut out = String::new();
    while i < b.len() && b[i] != b'"' {
        if b[i] == b'\\' && i + 1 < b.len() {
            i += 1;
            match b[i] {
                b'n' => out.push('\n'),
                b't' => out.push('\t'),
                b'r' => out.push('\r'),
                b'0' => out.push('\0'),
                b'\\' => out.push('\\'),
                b'"' => out.push('"'),
                b'\'' => out.push('\''),
                b'x' => {
                    let v =
                        u8::from_str_radix(src.get(i + 1..i + 3).unwrap_or("0"), 16).unwrap_or(0);
                    out.push(v as char);
                    i += 2;
                }
                b'u' => {
                    let close = src[i..].find('}').map_or(i, |k| i + k);
                    let hex = src.get(i + 2..close).unwrap_or("");
                    if let Some(c) = u32::from_str_radix(hex, 16).ok().and_then(char::from_u32) {
                        out.push(c);
                    }
                    i = close;
                }
                b'\n' => {
                    while i + 1 < b.len() && (b[i + 1] as char).is_whitespace() {
                        i += 1;
                    }
                }
                other => out.push(other as char),
            }
            i += 1;
        } else {
            let c = src[i..].chars().next().expect("char");
            out.push(c);
            i += c.len_utf8();
        }
    }
    (out, i)
}
