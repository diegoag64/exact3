//! The `#[test]` functions of a package's own targets, each by the name the
//! test harness gives it: its module path from the target's root, then the
//! function. Modules are followed from each target's root file through its
//! `mod` declarations, as the compiler finds them, so a file of a nested
//! package or a file no target declares is never read.
//!
//! The sources are read with a small lexer that skips comments, strings and
//! character literals. A test a macro generates is not found, so a check
//! that relies on one is refused rather than accepted unread.

use std::path::{Path, PathBuf};

/// A test function, by its harness name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Test {
    /// `module::path::function`, from the target's root.
    pub name: String,
    /// Marked `#[ignore]`: it runs only under `--ignored` or
    /// `--include-ignored`.
    pub ignored: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Lib,
    Bin,
    Test,
}

/// A target `cargo test` builds, with its tests.
#[derive(Clone, Debug)]
pub struct Target {
    pub kind: Kind,
    pub name: String,
    /// False for `harness = false`: its own `main` decides what runs.
    pub harness: bool,
    pub tests: Vec<Test>,
}

fn manifest(dir: &Path) -> Result<toml::Table, String> {
    let path = dir.join("Cargo.toml");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("`{}`: {e}", path.display()))?;
    toml::from_str(&text).map_err(|e| format!("`{}`: {}", path.display(), e.message()))
}

fn flag(table: Option<&toml::Value>, key: &str, default: bool) -> bool {
    table
        .and_then(|t| t.get(key))
        .and_then(toml::Value::as_bool)
        .unwrap_or(default)
}

/// The library, binary and integration-test targets of the package in
/// `dir`, as its manifest and Cargo's layout declare them.
pub fn targets(dir: &Path) -> Result<Vec<Target>, String> {
    let m = manifest(dir)?;
    let package = m.get("package");
    let package_name = package
        .and_then(|p| p.get("name"))
        .and_then(toml::Value::as_str)
        .ok_or("the manifest names no package")?;
    let mut roots: Vec<(Kind, String, PathBuf, bool)> = Vec::new();
    let mut add = |kind: Kind, name: String, root: PathBuf, harness: bool| {
        if !roots.iter().any(|(_, _, r, _)| *r == root) {
            roots.push((kind, name, root, harness));
        }
    };

    let lib = m.get("lib");
    let lib_root = lib
        .and_then(|l| l.get("path"))
        .and_then(toml::Value::as_str)
        .map(|p| dir.join(p))
        .or_else(|| Some(dir.join("src/lib.rs")).filter(|p| p.is_file()));
    if let Some(root) = lib_root {
        if flag(lib, "test", true) {
            add(
                Kind::Lib,
                package_name.replace('-', "_"),
                root,
                flag(lib, "harness", true),
            );
        }
    }

    let declared = |key: &str| -> Vec<toml::Value> {
        m.get(key)
            .and_then(toml::Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    for (key, kind, default_dir) in [("bin", Kind::Bin, "src/bin"), ("test", Kind::Test, "tests")] {
        for t in declared(key) {
            let Some(name) = t.get("name").and_then(toml::Value::as_str) else {
                continue;
            };
            let root = match t.get("path").and_then(toml::Value::as_str) {
                Some(p) => dir.join(p),
                None if kind == Kind::Bin && name == package_name => dir.join("src/main.rs"),
                None => dir.join(default_dir).join(format!("{name}.rs")),
            };
            if flag(Some(&t), "test", true) {
                add(
                    kind,
                    name.to_string(),
                    root,
                    flag(Some(&t), "harness", true),
                );
            }
        }
    }
    if flag(package, "autobins", true) {
        let main = dir.join("src/main.rs");
        if main.is_file() {
            add(Kind::Bin, package_name.to_string(), main, true);
        }
        for (name, root) in auto_targets(&dir.join("src/bin")) {
            add(Kind::Bin, name, root, true);
        }
    }
    if flag(package, "autotests", true) {
        for (name, root) in auto_targets(&dir.join("tests")) {
            add(Kind::Test, name, root, true);
        }
    }

    Ok(roots
        .into_iter()
        .map(|(kind, name, root, harness)| {
            let mut tests = Vec::new();
            read_module(&root, &[], None, &mut tests, 0);
            Target {
                kind,
                name,
                harness,
                tests,
            }
        })
        .collect())
}

/// Cargo's automatic targets in `dir`: each `<name>.rs`, and each
/// `<name>/main.rs`.
fn auto_targets(dir: &Path) -> Vec<(String, PathBuf)> {
    let Ok(read) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in read.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() && path.join("main.rs").is_file() {
            out.push((name, path.join("main.rs")));
        } else if let Some(stem) = name.strip_suffix(".rs") {
            out.push((stem.to_string(), path));
        }
    }
    out.sort();
    out
}

/// Modules nest no deeper than this; a cycle of `#[path]` attributes stops.
const MAX_DEPTH: usize = 32;

/// Reads the module in `file` at `prefix`. `children` is the directory its
/// `mod x;` declarations resolve in; `None` derives it from the file name,
/// as for a file the compiler found by its module's name.
fn read_module(
    file: &Path,
    prefix: &[String],
    children: Option<PathBuf>,
    out: &mut Vec<Test>,
    depth: usize,
) {
    if depth > MAX_DEPTH {
        return;
    }
    let Ok(text) = std::fs::read_to_string(file) else {
        return;
    };
    let parent = file.parent().unwrap_or(Path::new("")).to_path_buf();
    let children = children.unwrap_or_else(|| {
        let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        if depth == 0 || stem == "mod" {
            parent.clone()
        } else {
            parent.join(stem)
        }
    });
    let tokens = lex(&text);
    let mut inline: Vec<(String, usize)> = Vec::new();
    let mut attrs: Vec<String> = Vec::new();
    let mut braces = 0usize;
    let mut i = 0;
    while i < tokens.len() {
        match &tokens[i] {
            Token::Attr(a) => attrs.push(a.clone()),
            Token::Open => {
                braces += 1;
                attrs.clear();
            }
            Token::Close => {
                braces = braces.saturating_sub(1);
                while inline.last().is_some_and(|(_, at)| *at > braces) {
                    inline.pop();
                }
                attrs.clear();
            }
            Token::Semi | Token::Other => attrs.clear(),
            Token::Ident(word) if word == "mod" => {
                if let Some(Token::Ident(name)) = tokens.get(i + 1) {
                    let mut path: Vec<String> = prefix.to_vec();
                    path.extend(inline.iter().map(|(n, _)| n.clone()));
                    path.push(name.clone());
                    match tokens.get(i + 2) {
                        Some(Token::Open) => {
                            braces += 1;
                            inline.push((name.clone(), braces));
                            i += 2;
                        }
                        Some(Token::Semi) => {
                            let here = inline.iter().fold(children.clone(), |d, (n, _)| d.join(n));
                            match path_attribute(&attrs) {
                                Some(p) => {
                                    let base = if inline.is_empty() { &parent } else { &here };
                                    let target = base.join(p);
                                    let dir = target.parent().map(Path::to_path_buf);
                                    read_module(&target, &path, dir, out, depth + 1);
                                }
                                None => {
                                    let flat = here.join(format!("{name}.rs"));
                                    let nested = here.join(name).join("mod.rs");
                                    let found = if flat.is_file() { flat } else { nested };
                                    read_module(&found, &path, None, out, depth + 1);
                                }
                            }
                            i += 2;
                        }
                        _ => {}
                    }
                }
                attrs.clear();
            }
            Token::Ident(word) if word == "fn" => {
                if let Some(Token::Ident(name)) = tokens.get(i + 1) {
                    if attrs.iter().any(|a| is_test(a)) {
                        let mut path: Vec<String> = prefix.to_vec();
                        path.extend(inline.iter().map(|(n, _)| n.clone()));
                        path.push(name.clone());
                        out.push(Test {
                            name: path.join("::"),
                            ignored: attrs.iter().any(|a| attr_path(a) == "ignore"),
                        });
                    }
                }
                attrs.clear();
            }
            Token::Ident(_) => {}
        }
        i += 1;
    }
}

/// The path of an attribute's text (`test` in `#[test]`, `tokio::test` in
/// `#[tokio::test(flavor = "x")]`).
fn attr_path(attr: &str) -> &str {
    let end = attr.find(['(', '=', ']']).unwrap_or(attr.len());
    attr[..end].trim()
}

fn is_test(attr: &str) -> bool {
    let p = attr_path(attr);
    p == "test" || p.ends_with("::test")
}

/// The file a `#[path = "…"]` attribute names.
fn path_attribute(attrs: &[String]) -> Option<String> {
    attrs.iter().find_map(|a| {
        let rest = a
            .trim()
            .strip_prefix("path")?
            .trim_start()
            .strip_prefix('=')?;
        let quoted = rest.trim();
        let inner = quoted.strip_prefix('"')?;
        Some(inner[..inner.find('"')?].to_string())
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Token {
    Ident(String),
    /// An outer attribute's text, between `#[` and `]`.
    Attr(String),
    Open,
    Close,
    Semi,
    /// Any other punctuation that ends what an attribute applies to.
    Other,
}

/// The tokens of Rust source that decide modules and tests. Whitespace,
/// comments, literals, lifetimes and inner attributes are dropped.
fn lex(text: &str) -> Vec<Token> {
    let s: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        let next = s.get(i + 1).copied();
        if c.is_whitespace() {
            i += 1;
        } else if c == '/' && next == Some('/') {
            while i < s.len() && s[i] != '\n' {
                i += 1;
            }
        } else if c == '/' && next == Some('*') {
            i = skip_block_comment(&s, i);
        } else if c == '"' {
            i = skip_string(&s, i + 1);
        } else if c == '\'' {
            i = skip_quote(&s, i);
        } else if c == '#'
            && (next == Some('[') || (next == Some('!') && s.get(i + 2) == Some(&'[')))
        {
            let open = if next == Some('[') { i + 1 } else { i + 2 };
            let end = skip_brackets(&s, open);
            if next == Some('[') {
                let inner: String = s[open + 1..end.saturating_sub(1).max(open + 1)]
                    .iter()
                    .collect();
                out.push(Token::Attr(inner));
            }
            i = end;
        } else if c.is_alphabetic() || c == '_' {
            let start = i;
            while i < s.len() && (s[i].is_alphanumeric() || s[i] == '_') {
                i += 1;
            }
            let word: String = s[start..i].iter().collect();
            let raw_prefix = matches!(word.as_str(), "r" | "br" | "cr");
            if raw_prefix && (s.get(i) == Some(&'"') || s.get(i) == Some(&'#')) {
                let mut hashes = 0;
                let mut j = i;
                while s.get(j) == Some(&'#') {
                    hashes += 1;
                    j += 1;
                }
                if s.get(j) == Some(&'"') {
                    i = skip_raw_string(&s, j + 1, hashes);
                    continue;
                }
                if word == "r"
                    && hashes == 1
                    && s.get(j).is_some_and(|c| c.is_alphabetic() || *c == '_')
                {
                    let start = j;
                    i = j;
                    while i < s.len() && (s[i].is_alphanumeric() || s[i] == '_') {
                        i += 1;
                    }
                    out.push(Token::Ident(s[start..i].iter().collect()));
                    continue;
                }
            }
            if matches!(word.as_str(), "b" | "c") && s.get(i) == Some(&'"') {
                i = skip_string(&s, i + 1);
                continue;
            }
            if word == "b" && s.get(i) == Some(&'\'') {
                i = skip_quote(&s, i);
                continue;
            }
            out.push(Token::Ident(word));
        } else if c.is_ascii_digit() {
            while i < s.len() && (s[i].is_alphanumeric() || s[i] == '_') {
                i += 1;
            }
        } else {
            out.push(match c {
                '{' => Token::Open,
                '}' => Token::Close,
                ';' => Token::Semi,
                ':' | '<' | '>' | '(' | ')' | ',' | '!' | '-' | '&' | '*' | '.' => {
                    i += 1;
                    continue;
                }
                _ => Token::Other,
            });
            i += 1;
        }
    }
    out
}

fn skip_block_comment(s: &[char], mut i: usize) -> usize {
    let mut depth = 0;
    while i < s.len() {
        if s[i] == '/' && s.get(i + 1) == Some(&'*') {
            depth += 1;
            i += 2;
        } else if s[i] == '*' && s.get(i + 1) == Some(&'/') {
            depth -= 1;
            i += 2;
            if depth == 0 {
                return i;
            }
        } else {
            i += 1;
        }
    }
    i
}

/// From just after an opening `"`, to just after its closing one.
fn skip_string(s: &[char], mut i: usize) -> usize {
    while i < s.len() {
        match s[i] {
            '\\' => i += 2,
            '"' => return i + 1,
            _ => i += 1,
        }
    }
    i
}

fn skip_raw_string(s: &[char], mut i: usize, hashes: usize) -> usize {
    while i < s.len() {
        if s[i] == '"' && (1..=hashes).all(|k| s.get(i + k) == Some(&'#')) {
            return i + 1 + hashes;
        }
        i += 1;
    }
    i
}

/// At a `'`: a character literal is skipped whole, a lifetime's quote alone.
fn skip_quote(s: &[char], i: usize) -> usize {
    if s.get(i + 1) == Some(&'\\') {
        let mut j = i + 3;
        while j < s.len() && s[j] != '\'' {
            j += 1;
        }
        return j + 1;
    }
    if s.get(i + 2) == Some(&'\'') {
        return i + 3;
    }
    i + 1
}

/// From a `[`, to just after its matching `]`.
fn skip_brackets(s: &[char], mut i: usize) -> usize {
    let mut depth = 0;
    while i < s.len() {
        match s[i] {
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    return i + 1;
                }
            }
            '"' => {
                i = skip_string(s, i + 1);
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    i
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(files: &[(&str, &str)]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "exact-governs-discover-{}-{}",
            std::process::id(),
            files.len()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        for (path, text) in files {
            let path = dir.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        dir
    }

    fn names(targets: &[Target], kind: Kind) -> Vec<String> {
        targets
            .iter()
            .filter(|t| t.kind == kind)
            .flat_map(|t| t.tests.iter().map(|x| x.name.clone()))
            .collect()
    }

    #[test]
    fn tests_are_named_by_their_module_path_and_nested_packages_are_not_read() {
        let dir = scratch(&[
            ("Cargo.toml", "[package]\nname = \"p\"\n"),
            (
                "src/lib.rs",
                "mod a;\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn root_case() {}\n}\n\
                 /* #[test] fn commented() {} */\nconst S: &str = \"#[test] fn quoted() {}\";\n",
            ),
            (
                "src/a.rs",
                "mod b;\nmod inline { #[test] #[ignore] fn deep() {} }\n",
            ),
            (
                "src/a/b.rs",
                "#[tokio::test]\nasync fn waits() {}\nfn helper() {}\n",
            ),
            ("src/undeclared.rs", "#[test]\nfn never_compiled() {}\n"),
            ("tests/it/main.rs", "mod part;\n"),
            ("tests/it/part.rs", "#[test]\nfn integration() {}\n"),
            ("nested/Cargo.toml", "[package]\nname = \"q\"\n"),
            ("nested/src/lib.rs", "#[test]\nfn belongs_to_q() {}\n"),
        ]);
        let targets = targets(&dir).unwrap();
        let mut lib = names(&targets, Kind::Lib);
        lib.sort();
        assert_eq!(lib, ["a::b::waits", "a::inline::deep", "tests::root_case"]);
        assert_eq!(names(&targets, Kind::Test), ["part::integration"]);
        let deep = targets[0]
            .tests
            .iter()
            .find(|t| t.name.ends_with("deep"))
            .unwrap();
        assert!(deep.ignored);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_lexer_skips_literals_lifetimes_and_raw_strings() {
        let tokens = lex("fn f<'a>(x: &'a str) { let c = '}'; let r = r#\"}\"#; }");
        let opens = tokens.iter().filter(|t| **t == Token::Open).count();
        let closes = tokens.iter().filter(|t| **t == Token::Close).count();
        assert_eq!((opens, closes), (1, 1));
        assert_eq!(
            path_attribute(&["path = \"x/y.rs\"".into()]),
            Some("x/y.rs".into())
        );
    }
}
