//! The repository a command runs in: its root, a path in it, and its files.

use std::path::{Component, Path, PathBuf};
use std::process::Command;

use serde::Serialize;

/// The nearest directory at or above `cwd` with an entry named `llp`: the
/// repository whose design record answers.
pub fn find_root(cwd: &Path) -> Option<PathBuf> {
    cwd.ancestors()
        .find(|dir| dir.join("llp").exists())
        .map(Path::to_path_buf)
}

/// A path's components with `.` and `..` resolved lexically.
fn normal(path: &Path) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    for c in path.components() {
        match c {
            Component::Prefix(p) => parts = vec![p.as_os_str().to_string_lossy().into_owned()],
            Component::RootDir => parts.push(String::new()),
            Component::CurDir => {}
            Component::ParentDir => {
                if parts.len() > 1 {
                    parts.pop();
                }
            }
            Component::Normal(s) => parts.push(s.to_string_lossy().into_owned()),
        }
    }
    parts
}

/// `arg`, read from `cwd`, as a path from `root` with `/` separators, no
/// trailing slash, and `""` for the root itself; `None` when it lies outside
/// `root`. Read lexically, so a path that does not exist has an answer.
pub fn relative(root: &Path, cwd: &Path, arg: &str) -> Option<String> {
    let parts = normal(&cwd.join(arg));
    let rest = parts.strip_prefix(normal(root).as_slice())?;
    Some(rest.join("/"))
}

/// The entry names a walk skips, where git does not answer: every name
/// beginning with `.`, and the root `.gitignore`'s lines of the forms
/// `name`, `name/` and `*.suffix`. Its other lines (paths, negations, `**`)
/// are not read.
pub struct Ignore {
    names: Vec<String>,
    suffixes: Vec<String>,
}

impl Ignore {
    pub fn read(root: &Path) -> Ignore {
        let text = std::fs::read_to_string(root.join(".gitignore")).unwrap_or_default();
        let mut ignore = Ignore {
            names: Vec::new(),
            suffixes: Vec::new(),
        };
        for line in text.lines().map(str::trim) {
            let name = line.strip_suffix('/').unwrap_or(line);
            if let Some(suffix) = name.strip_prefix('*') {
                if !suffix.contains(['*', '/', '?', '[']) {
                    ignore.suffixes.push(suffix.to_string());
                }
            } else if !name.is_empty() && !name.contains(['*', '/', '?', '[', '!', '#']) {
                ignore.names.push(name.to_string());
            }
        }
        ignore
    }

    fn skips(&self, name: &str) -> bool {
        name.starts_with('.')
            || self.names.iter().any(|n| n == name)
            || self.suffixes.iter().any(|s| name.ends_with(s.as_str()))
    }
}

/// What is at a path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Directory,
    Absent,
}

impl Kind {
    pub fn of(root: &Path, rel: &str) -> Kind {
        let path = root.join(rel);
        if path.is_dir() {
            Kind::Directory
        } else if path.exists() {
            Kind::File
        } else {
            Kind::Absent
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Kind::File => "file",
            Kind::Directory => "directory",
            Kind::Absent => "absent",
        }
    }
}

/// Where a directory's file list came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Source {
    /// Git: the files it tracks, and the untracked files it does not ignore.
    Git,
    /// A walk of the directory, where the root is in no git work tree or
    /// lies in an ignored part of one.
    Walk,
}

impl Source {
    pub fn word(self) -> &'static str {
        match self {
            Source::Git => "git",
            Source::Walk => "walk",
        }
    }
}

/// The files at or under a path, and where the list came from.
pub struct Listing {
    pub files: Vec<String>,
    pub source: Source,
}

fn git(root: &Path, args: &[&str]) -> Option<std::process::Output> {
    Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .ok()
}

/// Whether git answers for the files under `root`: it lies in a work tree,
/// and not in an ignored part of it. A root holding `.git` is a work tree's
/// top, and needs no question.
fn in_git(root: &Path) -> bool {
    if root.join(".git").exists() {
        return true;
    }
    let Some(prefix) = git(root, &["rev-parse", "--show-prefix"]).filter(|o| o.status.success())
    else {
        return false;
    };
    if prefix.stdout.trim_ascii().is_empty() {
        return true;
    }
    git(root, &["check-ignore", "-q", "."]).is_some_and(|o| o.status.code() == Some(1))
}

fn git_files(root: &Path, rel: &str) -> Option<Vec<String>> {
    let spec = if rel.is_empty() { "." } else { rel };
    let out = git(
        root,
        &[
            "--literal-pathspecs",
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
            "--",
            spec,
        ],
    )
    .filter(|o| o.status.success())?;
    Some(
        String::from_utf8_lossy(&out.stdout)
            .split('\0')
            .filter(|p| !p.is_empty() && root.join(p).is_file())
            .map(str::to_string)
            .collect(),
    )
}

fn walk(root: &Path, rel: &str, ignore: &Ignore) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![rel.to_string()];
    while let Some(dir) = stack.pop() {
        let Ok(read) = std::fs::read_dir(root.join(&dir)) else {
            continue;
        };
        for entry in read.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if ignore.skips(&name) {
                continue;
            }
            let path = if dir.is_empty() {
                name
            } else {
                format!("{dir}/{name}")
            };
            match entry.file_type() {
                Ok(t) if t.is_dir() => stack.push(path),
                Ok(t) if t.is_file() => out.push(path),
                _ => {}
            }
        }
    }
    out
}

/// The files at or under `rel`, from the root, sorted: the path itself when
/// it is a file, and nothing when it is absent. Inside a git work tree a
/// directory's files are git's; elsewhere they are walked.
pub fn files(root: &Path, rel: &str) -> Listing {
    let source = if in_git(root) {
        Source::Git
    } else {
        Source::Walk
    };
    let mut listing = Listing {
        files: Vec::new(),
        source,
    };
    match Kind::of(root, rel) {
        Kind::Absent => {}
        Kind::File => listing.files.push(rel.to_string()),
        Kind::Directory => match source
            .eq(&Source::Git)
            .then(|| git_files(root, rel))
            .flatten()
        {
            Some(files) => listing.files = files,
            None => {
                listing.source = Source::Walk;
                listing.files = walk(root, rel, &Ignore::read(root));
            }
        },
    }
    listing.files.sort();
    listing
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_read_from_the_root_lexically() {
        let root = Path::new("/r/repo");
        let rel = |cwd: &str, arg: &str| relative(root, Path::new(cwd), arg);
        assert_eq!(rel("/r/repo", "kernel/src/"), Some("kernel/src".into()));
        assert_eq!(rel("/r/repo/cli", "../kernel/./x"), Some("kernel/x".into()));
        assert_eq!(rel("/r/repo/cli", ".."), Some("".into()));
        assert_eq!(rel("/r/repo", "/r/repo/llp"), Some("llp".into()));
        assert_eq!(rel("/r/repo", "../other"), None);
        assert_eq!(rel("/r/repo", "/elsewhere"), None);
    }

    #[test]
    fn a_work_tree_lists_tracked_dot_files_and_honours_its_ignores() {
        let root = std::env::temp_dir().join(format!("exact-governs-tree-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for (path, text) in [
            (".gitignore", "build/\n/cli/*.tmp\n"),
            ("cli/.config", "a tracked dot-file\n"),
            ("cli/a.rs", ""),
            ("cli/new.rs", ""),
            ("cli/x.tmp", ""),
            ("build/out.rs", ""),
        ] {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let walked = files(&root, "cli");
        assert_eq!(walked.source, Source::Walk);
        assert!(!walked.files.contains(&"cli/.config".to_string()));

        let run = |args: &[&str]| assert!(git(&root, args).unwrap().status.success(), "{args:?}");
        run(&["init", "-q"]);
        run(&["add", ".gitignore", "cli/.config", "cli/a.rs"]);
        let listed = files(&root, "cli");
        assert_eq!(listed.source, Source::Git);
        assert_eq!(listed.files, ["cli/.config", "cli/a.rs", "cli/new.rs"]);
        assert_eq!(files(&root, "build").files, Vec::<String>::new());
        assert_eq!(files(&root, "build/out.rs").files, ["build/out.rs"]);
        assert_eq!(files(&root.join("build"), "").source, Source::Walk);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn ignore_reads_names_directories_and_suffixes() {
        let ignore = Ignore {
            names: vec!["target".into(), "LANE-REPORT.md".into()],
            suffixes: vec![".log".into()],
        };
        assert!(ignore.skips("target") && ignore.skips(".git") && ignore.skips("a.log"));
        assert!(!ignore.skips("kernel") && !ignore.skips("log"));
    }
}
