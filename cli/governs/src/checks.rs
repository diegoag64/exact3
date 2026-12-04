//! Whether a property's check names something that runs. A `cargo` command's
//! packages are resolved in the workspace; a `cargo test` must select at
//! least one `#[test]` function of the targets it builds, read as the test
//! harness reads its filters, so a check that would run nothing and exit 0 is
//! refused. A command of another program is not resolved.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::discover::{self, Kind, Target, Test};

/// The workspace's packages by name, each with its directory.
pub struct Workspace {
    root: PathBuf,
    packages: BTreeMap<String, PathBuf>,
    /// Each package's targets, read once.
    targets: RefCell<BTreeMap<PathBuf, Vec<Target>>>,
}

fn manifest(path: &Path) -> Option<toml::Table> {
    toml::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

fn package_name(dir: &Path) -> Option<String> {
    let m = manifest(&dir.join("Cargo.toml"))?;
    Some(m.get("package")?.get("name")?.as_str()?.to_string())
}

/// Cargo's options that take a value, before `--`.
const CARGO_VALUED: &[&str] = &[
    "-p",
    "--package",
    "--manifest-path",
    "--test",
    "--bench",
    "--example",
    "--bin",
    "--target-dir",
    "--features",
    "-F",
    "--target",
    "--profile",
    "-j",
    "--jobs",
    "--color",
    "--message-format",
    "--config",
    "-Z",
    "--exclude",
];

/// The test harness's options that take a value, after `--`.
const HARNESS_VALUED: &[&str] = &[
    "--skip",
    "--test-threads",
    "--format",
    "--color",
    "--logfile",
    "-Z",
    "--shuffle-seed",
];

/// Which ignored tests run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ignored {
    Excluded,
    Only,
    Included,
}

/// A `cargo` command, read.
struct Cargo<'a> {
    sub: &'a str,
    packages: Vec<(String, PathBuf)>,
    lib: bool,
    bins: Vec<&'a str>,
    all_bins: bool,
    tests: Vec<&'a str>,
    all_tests: bool,
    runs_nothing: Option<&'a str>,
    filters: Vec<&'a str>,
    skips: Vec<&'a str>,
    exact: bool,
    ignored: Ignored,
}

/// `--name=value` as `(--name, Some(value))`.
fn split_eq(word: &str) -> (&str, Option<&str>) {
    match word.split_once('=') {
        Some((name, value)) if name.starts_with("--") => (name, Some(value)),
        _ => (word, None),
    }
}

impl Workspace {
    /// Reads the members of the root `Cargo.toml`.
    pub fn read(root: &Path) -> Result<Workspace, String> {
        let m = manifest(&root.join("Cargo.toml")).ok_or("the root Cargo.toml does not parse")?;
        let members = m
            .get("workspace")
            .and_then(|w| w.get("members"))
            .and_then(|m| m.as_array())
            .ok_or("the root Cargo.toml lists no workspace members")?;
        let mut packages = BTreeMap::new();
        for member in members.iter().filter_map(|m| m.as_str()) {
            let dir = root.join(member);
            let name =
                package_name(&dir).ok_or(format!("member `{member}` has no package name"))?;
            packages.insert(name, dir);
        }
        Ok(Workspace {
            root: root.to_path_buf(),
            packages,
            targets: RefCell::default(),
        })
    }

    pub fn package(&self, name: &str) -> Option<&Path> {
        self.packages.get(name).map(PathBuf::as_path)
    }

    /// Resolves every `cargo` command in `check` (commands joined by `&&`).
    pub fn resolve(&self, check: &str) -> Result<(), String> {
        for command in check.split("&&") {
            let words: Vec<&str> = command.split_whitespace().collect();
            if words.first() != Some(&"cargo") {
                continue;
            }
            let cargo = self.read_cargo(&words[1..])?;
            if cargo.sub == "test" {
                self.resolve_test(&cargo)?;
            }
        }
        Ok(())
    }

    /// A piece names one test command or a resolved binary target.
    pub fn resolve_piece(&self, command: &str) -> Result<(), String> {
        let words: Vec<&str> = command.split_whitespace().collect();
        if words.first() != Some(&"cargo") || command.contains(['&', '|', ';', '\n']) {
            return Err(
                "write one `cargo test -p <package>` or `cargo run -p <package>` command".into(),
            );
        }
        let c = self.read_cargo(&words[1..])?;
        match c.sub {
            "test" => self.resolve_test(&c),
            "run" if c.packages.len() == 1 => {
                let (name, dir) = &c.packages[0];
                let targets = discover::targets(dir)?;
                let bins: Vec<_> = targets.iter().filter(|t| t.kind == Kind::Bin).collect();
                let default = manifest(&dir.join("Cargo.toml")).and_then(|m| {
                    m.get("package")?
                        .get("default-run")?
                        .as_str()
                        .map(str::to_string)
                });
                let wanted = c.bins.first().copied().or(default.as_deref());
                if c.bins.len() <= 1
                    && match wanted {
                        Some(w) => bins.iter().any(|b| b.name == w),
                        None => bins.len() == 1,
                    }
                {
                    Ok(())
                } else {
                    Err(format!(
                        "{name}: name an existing binary target with `--bin <name>`"
                    ))
                }
            }
            _ => Err(
                "write `cargo test -p <package>` or `cargo run -p <package> --bin <name>`".into(),
            ),
        }
    }

    fn read_cargo<'a>(&self, words: &[&'a str]) -> Result<Cargo<'a>, String> {
        let mut c = Cargo {
            sub: words.first().copied().unwrap_or(""),
            packages: Vec::new(),
            lib: false,
            bins: Vec::new(),
            all_bins: false,
            tests: Vec::new(),
            all_tests: false,
            runs_nothing: None,
            filters: Vec::new(),
            skips: Vec::new(),
            exact: false,
            ignored: Ignored::Excluded,
        };
        let mut packages = Vec::new();
        let mut manifest_path = None;
        let mut i = 1;
        let mut harness = false;
        while i < words.len() {
            let (w, inline) = split_eq(words[i]);
            i += 1;
            if !harness && w == "--" {
                harness = true;
                continue;
            }
            let valued = if harness {
                HARNESS_VALUED
            } else {
                CARGO_VALUED
            };
            let value = if valued.contains(&w) {
                match inline {
                    Some(v) => Some(v),
                    None => {
                        let v = words.get(i).ok_or(format!("`{w}` has no value"))?;
                        i += 1;
                        Some(*v)
                    }
                }
            } else {
                None
            };
            match (harness, w, value) {
                (false, "-p" | "--package", Some(v)) => {
                    packages.push(v);
                }
                (false, "--manifest-path", Some(v)) => {
                    manifest_path = Some(v);
                }
                (false, "--test", Some(v)) => c.tests.push(v),
                (false, "--bin", Some(v)) => c.bins.push(v),
                (false, "--lib", _) => c.lib = true,
                (false, "--bins", _) => c.all_bins = true,
                (false, "--tests" | "--all-targets", _) => {
                    c.lib = true;
                    c.all_bins = true;
                    c.all_tests = true;
                }
                (
                    false,
                    "--no-run" | "--doc" | "--bench" | "--benches" | "--example" | "--examples",
                    _,
                ) => {
                    c.runs_nothing.get_or_insert(w);
                }
                (true, "--exact", _) => c.exact = true,
                (true, "--ignored", _) => c.ignored = Ignored::Only,
                (true, "--include-ignored", _) => c.ignored = Ignored::Included,
                (true, "--skip", Some(v)) => c.skips.push(v),
                (true, "--list" | "--bench", _) => {
                    c.runs_nothing.get_or_insert(w);
                }
                (_, _, None) if !w.starts_with('-') => c.filters.push(w),
                _ => {}
            }
        }
        let mut workspace = None;
        if let Some(path) = manifest_path {
            let path = self.root.join(path);
            let dir = path.parent().unwrap_or(&path);
            if let Some(name) = package_name(dir) {
                c.packages.push((name, dir.to_path_buf()));
            } else {
                workspace = Some(Self::read(dir).map_err(|why| {
                    format!(
                        "`--manifest-path {}`: {why}",
                        path.strip_prefix(&self.root).unwrap_or(&path).display()
                    )
                })?);
            }
        }
        let scope = workspace.as_ref().unwrap_or(self);
        for name in packages {
            c.packages.push((name.to_string(), scope.dir_of(name)?));
        }
        Ok(c)
    }

    fn dir_of(&self, name: &str) -> Result<PathBuf, String> {
        self.package(name)
            .map(Path::to_path_buf)
            .ok_or(format!("`{name}` is not a package of the workspace"))
    }
}

/// Whether the harness runs `test` under the command's filters.
fn runs(c: &Cargo, test: &Test) -> bool {
    let matches = |f: &str| {
        if c.exact {
            test.name == f
        } else {
            test.name.contains(f)
        }
    };
    let ignored_ok = match c.ignored {
        Ignored::Excluded => !test.ignored,
        Ignored::Only => test.ignored,
        Ignored::Included => true,
    };
    ignored_ok
        && (c.filters.is_empty() || c.filters.iter().any(|f| matches(f)))
        && !c.skips.iter().any(|s| matches(s))
}

/// The targets of a package the command builds and runs with the harness.
fn selected<'t>(c: &Cargo, name: &str, targets: &'t [Target]) -> Result<Vec<&'t Target>, String> {
    for (kind, wanted, word) in [(Kind::Test, &c.tests, "test"), (Kind::Bin, &c.bins, "bin")] {
        for w in wanted.iter() {
            match targets.iter().find(|t| t.kind == kind && t.name == *w) {
                None => return Err(format!("{name} has no {word} target `{w}`")),
                Some(t) if !t.harness => {
                    return Err(format!(
                    "{name}'s {word} target `{w}` sets `harness = false`; what it runs is not read"
                ))
                }
                Some(_) => {}
            }
        }
    }
    let narrowed = c.lib || c.all_bins || c.all_tests || !c.tests.is_empty() || !c.bins.is_empty();
    Ok(targets
        .iter()
        .filter(|t| t.harness)
        .filter(|t| {
            !narrowed
                || match t.kind {
                    Kind::Lib => c.lib,
                    Kind::Bin => c.all_bins || c.bins.contains(&t.name.as_str()),
                    Kind::Test => c.all_tests || c.tests.contains(&t.name.as_str()),
                }
        })
        .collect())
}

/// The names a filter may have meant: tests whose name ends in its last
/// segment.
fn near(filter: &str, tests: &[&Test]) -> Vec<String> {
    let last = filter.rsplit("::").next().unwrap_or(filter);
    let mut out: Vec<String> = tests
        .iter()
        .filter(|t| t.name.rsplit("::").next() == Some(last) || t.name.ends_with(filter))
        .map(|t| t.name.clone())
        .collect();
    out.sort();
    out.dedup();
    out.truncate(3);
    out
}

impl Workspace {
    /// Whether a `cargo test` runs at least one test.
    fn resolve_test(&self, c: &Cargo) -> Result<(), String> {
        if let Some(flag) = c.runs_nothing {
            return Err(format!(
                "`{flag}` runs no `#[test]` function this record can read; \
                 name tests the harness runs"
            ));
        }
        if c.packages.is_empty() {
            return Err("a test check names its packages with `-p`".into());
        }
        let mut all: Vec<Test> = Vec::new();
        let mut chosen = 0;
        for (name, dir) in &c.packages {
            let mut cache = self.targets.borrow_mut();
            if !cache.contains_key(dir) {
                cache.insert(dir.clone(), discover::targets(dir)?);
            }
            let targets = &cache[dir];
            let picked = selected(c, name, targets)?;
            let tests: Vec<&Test> = picked.iter().flat_map(|t| t.tests.iter()).collect();
            let run = tests.iter().filter(|t| runs(c, t)).count();
            if c.filters.is_empty() && run == 0 {
                return Err(format!("the command runs no `#[test]` function of {name}"));
            }
            chosen += run;
            all.extend(tests.into_iter().cloned());
        }
        if chosen > 0 {
            return Ok(());
        }
        let refs: Vec<&Test> = all.iter().collect();
        let filters = c
            .filters
            .iter()
            .map(|f| format!("`{f}`"))
            .collect::<Vec<_>>()
            .join(", ");
        let mut message = format!(
            "no `#[test]` function the command builds is selected by {filters}{}",
            if c.exact {
                " under `--exact`, which compares the whole name"
            } else {
                ""
            }
        );
        let candidates: Vec<String> = c.filters.iter().flat_map(|f| near(f, &refs)).collect();
        if !candidates.is_empty() {
            let named: Vec<String> = candidates.iter().map(|n| format!("`{n}`")).collect();
            message.push_str(&format!("; the harness names it {}", named.join(" or ")));
        }
        Err(message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test(name: &str, ignored: bool) -> Test {
        Test {
            name: name.into(),
            ignored,
        }
    }

    fn command(words: &'static str) -> Cargo<'static> {
        let ws = Workspace {
            root: PathBuf::new(),
            packages: BTreeMap::new(),
            targets: RefCell::default(),
        };
        let words: Vec<&'static str> = words.split_whitespace().collect();
        ws.read_cargo(&words).expect("reads")
    }

    #[test]
    fn a_filter_selects_as_the_harness_does() {
        let named = test("trial::comparison", false);
        let ignored = test("layout_equality::slow", true);
        let sel = |words: &'static str, t: &Test| runs(&command(words), t);
        assert!(sel("test trial::comparison -- --exact", &named));
        assert!(sel("test -- --exact trial::comparison", &named));
        assert!(sel("test compar", &named));
        assert!(sel("test -- compar", &named));
        assert!(!sel("test comparison -- --exact", &named));
        assert!(!sel("test -- --exact comparison", &named));
        assert!(!sel("test other::comparison", &named));
        assert!(!sel("test trial -- --skip comparison", &named));
        assert!(!sel("test layout_equality", &ignored));
        assert!(sel("test layout_equality -- --ignored", &ignored));
        assert!(sel("test -- --include-ignored", &ignored));
        assert!(!sel("test -- --ignored", &named));
    }

    #[test]
    fn options_with_values_are_not_filters() {
        let c = command("test --test it --features=x -- --test-threads 1 --skip slow name");
        assert_eq!(c.tests, ["it"]);
        assert_eq!(c.filters, ["name"]);
        assert_eq!(c.skips, ["slow"]);
    }
}
