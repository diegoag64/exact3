//! Units and their selection by changed path (LLP 1172.025 B1).
//!
//! A unit is a shell command. It is declared as a `[[unit]]` row of
//! `loop/tables/units.toml`, or as any table with a `check` key in
//! `copied/*.toml`; a workspace package no unit names gets `cargo test -p`.
use crate::process::{capture, shell, tail};
use crate::{under, validate_path};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Instant;

const UNITS: &str = "loop/tables/units.toml";
pub(crate) const KEYS: [&str; 9] = [
    "check",
    "gate",
    "paths",
    "package",
    "block_on_dependency_change",
    "prepare",
    "reason",
    "requires",
    "unavailable_exit",
];

/// The keys the gate reads; other keys of a copy table are measurements.
#[derive(Clone, Debug, Deserialize)]
pub struct Unit {
    #[serde(skip)]
    pub id: String,
    pub check: String,
    pub prepare: Option<String>,
    gate: Option<bool>,
    #[serde(default)]
    pub paths: Vec<String>,
    #[serde(default)]
    pub requires: Vec<String>,
    pub unavailable_exit: Option<i32>,
    pub package: Option<String>,
    #[serde(default)]
    pub block_on_dependency_change: bool,
    pub reason: Option<String>,
    /// The copy table file that declares the unit, if any.
    #[serde(skip)]
    source: Option<String>,
}

impl Unit {
    /// True blocks; false is hourly. Discovery refuses a unit without one.
    pub fn gate(&self) -> bool {
        self.gate == Some(true)
    }

    pub(crate) fn missing(&self, root: &Path, deadline: Instant) -> Result<Vec<String>, String> {
        let mut missing = Vec::new();
        for command in &self.requires {
            let output = shell(root, command, deadline)?;
            if !output.success {
                missing.push(format!("{command}: {}", tail(output.log.trim(), 2000)));
            }
        }
        Ok(missing)
    }
}

/// A local package: a workspace member, path dependency or patch.
pub(crate) struct Package {
    pub(crate) directory: String,
    pub(crate) member: bool,
    pub(crate) targets: Vec<Target>,
    dependencies: BTreeSet<String>,
}

#[derive(Clone, Deserialize)]
pub(crate) struct Target {
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) name: String,
    pub(crate) kind: Vec<String>,
    pub(crate) src_path: String,
    /// Whether `cargo test` compiles a harness for it.
    #[cfg_attr(not(test), allow(dead_code))]
    #[serde(default)]
    pub(crate) test: bool,
}

pub(crate) struct Units {
    pub(crate) units: Vec<Unit>,
    pub(crate) packages: BTreeMap<String, Package>,
    pub(crate) metadata_seconds: f64,
    /// Paths declared by any unit naming a package; they select all its units.
    pub(crate) inputs: BTreeMap<String, BTreeSet<String>>,
}

pub(crate) struct Selection {
    pub(crate) gate: Vec<usize>,
    pub(crate) hourly: Vec<(usize, String)>,
    /// Why every gate unit was selected, when the change is not attributable.
    pub(crate) widened: Option<String>,
}

#[derive(Deserialize)]
struct Metadata {
    packages: Vec<MetadataPackage>,
    workspace_members: Vec<String>,
    resolve: Resolve,
}
#[derive(Deserialize)]
struct MetadataPackage {
    id: String,
    name: String,
    source: Option<String>,
    manifest_path: String,
    targets: Vec<Target>,
}
#[derive(Deserialize)]
struct Resolve {
    nodes: Vec<Node>,
}
#[derive(Deserialize)]
struct Node {
    id: String,
    dependencies: Vec<String>,
}

impl Units {
    pub(crate) fn load(root: &Path, deadline: Option<Instant>) -> Result<Self, String> {
        let root = &root.canonicalize().map_err(|e| format!("{}: {e}", root.display()))?;
        let start = Instant::now();
        let packages = packages(root, deadline)?;
        let metadata_seconds = start.elapsed().as_secs_f64();
        let mut units = Vec::new();
        let rows = read(root, UNITS)?.unwrap_or_default();
        let rows: toml::Table = toml::from_str(&rows).map_err(|e| format!("{UNITS}: {e}"))?;
        if let Some(key) = rows.keys().find(|k| *k != "unit") {
            return Err(format!("{UNITS}: unknown key {key:?}; declare units as [[unit]]"));
        }
        if rows.get("unit").is_some_and(|u| !u.is_array()) {
            return Err(format!("{UNITS}: unit must be an array; use [[unit]]"));
        }
        let rows = rows.get("unit").and_then(|u| u.as_array()).into_iter().flatten();
        for (index, row) in rows.enumerate() {
            let at = format!("unit[{index}]");
            let keys = row.as_table().into_iter().flat_map(|t| t.keys());
            if let Some(key) = keys.into_iter().find(|k| !KEYS.contains(&k.as_str())) {
                let keys = KEYS.join(", ");
                return Err(format!("{UNITS}#{at}: unknown key {key:?}; the keys are {keys}"));
            }
            units.push(unit(UNITS, &at, row)?);
        }
        let mut copies = Vec::new();
        if let Ok(entries) = std::fs::read_dir(root.join("copied")) {
            for entry in entries {
                let name = entry.map_err(|e| format!("copied: {e}"))?.file_name();
                let toml = name.to_str().filter(|n| n.ends_with(".toml"));
                copies.extend(toml.map(|n| format!("copied/{n}")));
            }
        }
        copies.sort();
        for file in copies {
            let text = read(root, &file)?.unwrap_or_default();
            let table: toml::Value = toml::from_str(&text).map_err(|e| format!("{file}: {e}"))?;
            visit(&file, "", &table, &mut units)?;
        }
        let named: BTreeSet<_> = units.iter().filter_map(|u| u.package.clone()).collect();
        for (name, _) in packages.iter().filter(|(n, p)| p.member && !named.contains(*n)) {
            units.push(Unit {
                id: format!("default:{name}"),
                check: format!("cargo test -p {name}"),
                prepare: None,
                requires: Vec::new(),
                unavailable_exit: None,
                gate: Some(true),
                paths: Vec::new(),
                package: Some(name.clone()),
                block_on_dependency_change: false,
                reason: Some("A package no unit names runs its whole suite.".into()),
                source: None,
            });
        }
        let mut inputs: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for unit in &units {
            if let Some(path) = unit.paths.iter().find(|p| *p != "." && !root.join(p).exists()) {
                return Err(format!(
                    "{}: path {path:?} does not exist; correct or remove it",
                    unit.id
                ));
            }
            if let Some(package) = &unit.package {
                if !packages.contains_key(package) {
                    return Err(format!("{}: {package:?} is not a local Cargo package", unit.id));
                }
                inputs.entry(package.clone()).or_default().extend(unit.paths.iter().cloned());
            }
        }
        Ok(Self { units, packages, inputs, metadata_seconds })
    }

    /// The local package whose directory most closely contains `path`.
    pub(crate) fn owner(&self, path: &str) -> Option<&str> {
        let containing = self.packages.iter().filter(|(_, p)| under(path, &p.directory));
        containing.max_by_key(|(_, p)| p.directory.len()).map(|(name, _)| name.as_str())
    }

    fn closure(&self, name: &str) -> BTreeSet<&str> {
        let mut seen = BTreeSet::new();
        let mut stack = vec![name];
        while let Some(next) = stack.pop() {
            for dependency in self.packages.get(next).into_iter().flat_map(|p| &p.dependencies) {
                if seen.insert(dependency.as_str()) {
                    stack.push(dependency);
                }
            }
        }
        seen
    }

    pub(crate) fn select(
        &self,
        changed: &BTreeSet<String>,
        prose: impl Fn(&str) -> bool,
        all: bool,
    ) -> Selection {
        let owners: BTreeMap<&str, Option<&str>> =
            changed.iter().map(|c| (c.as_str(), self.owner(c))).collect();
        let named: BTreeSet<&str> =
            self.units.iter().filter_map(|u| u.package.as_deref()).collect();
        let covered = |path: &str| {
            owners[path].is_some_and(|p| named.contains(p))
                || self.units.iter().any(|u| {
                    u.source.as_deref() == Some(path)
                        || u.paths.iter().any(|p| p != "." && under(path, p))
                })
        };
        let widened = if all {
            Some("--all selects every gate unit".to_string())
        } else if let Some(path) = changed.iter().find(|p| control(p)) {
            Some(format!("{path} is a workspace control file"))
        } else {
            let unknown = changed.iter().find(|p| !covered(p) && !prose(p));
            unknown.map(|path| {
                format!("{path} is in no unit's paths and is not prose; declare its reader")
            })
        };
        let mut selection = Selection { gate: Vec::new(), hourly: Vec::new(), widened };
        for (index, unit) in self.units.iter().enumerate() {
            // A unit is selected by its paths, its package and its blocking
            // closure, each with the paths declared for those packages.
            let mut packages = BTreeSet::new();
            if let Some(package) = &unit.package {
                packages.insert(package.as_str());
                if unit.block_on_dependency_change {
                    packages.extend(self.closure(package));
                }
            }
            let declared = packages.iter().flat_map(|p| self.inputs.get(*p).into_iter().flatten());
            let paths: BTreeSet<&String> = unit.paths.iter().chain(declared).collect();
            let hit = changed.iter().any(|c| {
                unit.source.as_deref() == Some(c.as_str())
                    || paths.iter().any(|p| *p == "." || under(c, p))
                    || owners[c.as_str()].is_some_and(|o| packages.contains(o))
            });
            if unit.gate() && (hit || selection.widened.is_some()) {
                selection.gate.push(index);
            } else if hit || all {
                selection.hourly.push((index, "declared gate = false".into()));
            } else if let Some(package) = &unit.package {
                let closure = self.closure(package);
                if let Some(changed) = owners.values().flatten().find(|o| closure.contains(**o)) {
                    let reason =
                        format!("depends on changed package {changed}; it does not block on that");
                    selection.hourly.push((index, reason));
                }
            }
        }
        selection
    }
}

fn read(root: &Path, file: &str) -> Result<Option<String>, String> {
    match std::fs::read_to_string(root.join(file)) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{file}: {e}")),
    }
}

fn visit(file: &str, at: &str, value: &toml::Value, units: &mut Vec<Unit>) -> Result<(), String> {
    let join = |key: &str| {
        if at.is_empty() {
            key.to_string()
        } else {
            format!("{at}.{key}")
        }
    };
    match value {
        toml::Value::Table(table) => {
            // `[[check]]` names an array of unit tables, not a command.
            if table.get("check").is_some_and(|c| !c.is_array() && !c.is_table()) {
                units.push(unit(file, at, value)?);
            }
            for (key, value) in table {
                visit(file, &join(key), value, units)?;
            }
        }
        toml::Value::Array(array) => {
            for (index, value) in array.iter().enumerate() {
                visit(file, &format!("{at}[{index}]"), value, units)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn unit(file: &str, at: &str, table: &toml::Value) -> Result<Unit, String> {
    let id = format!("{file}#{at}");
    let mut unit: Unit = table.clone().try_into().map_err(|e| format!("{id}: {e}"))?;
    unit.id = id.clone();
    unit.source = file.starts_with("copied/").then(|| file.to_string());
    for path in unit.paths.iter_mut().filter(|p| *p != ".") {
        validate_path(path).map_err(|e| format!("{id}: {e}"))?;
        *path = path.trim_end_matches('/').to_string();
    }
    let refusal = match (unit.gate, &unit.package) {
        _ if unit.check.trim().is_empty() => Some("check is empty"),
        (Some(true), _) if table.get("requires").is_some() || unit.unavailable_exit.is_some() => {
            Some("a blocking unit may not declare requires or unavailable_exit; install its tools everywhere or declare it hourly")
        }
        _ if unit.requires.iter().any(|r| r.trim().is_empty()) => Some("requires must contain nonempty commands"),
        _ if unit.unavailable_exit.is_some_and(|c| !(1..=255).contains(&c)) => Some("unavailable_exit must be a nonzero shell exit code (1..255)"),
        (None, _) => {
            Some("has check and no gate; add gate = true (blocks) or gate = false (hourly)")
        }
        (_, None) if unit.paths.is_empty() => Some("a unit needs paths or package"),
        (_, None) if unit.block_on_dependency_change => {
            Some("block_on_dependency_change needs package")
        }
        _ => None,
    };
    match refusal {
        Some(refusal) => Err(format!("{id}: {refusal}")),
        None => Ok(unit),
    }
}

fn packages(root: &Path, deadline: Option<Instant>) -> Result<BTreeMap<String, Package>, String> {
    if !root.join("Cargo.toml").exists() {
        return Ok(BTreeMap::new());
    }
    let text =
        capture(root, &["cargo", "metadata", "--format-version", "1", "--offline"], &[], deadline)?;
    let metadata: Metadata =
        serde_json::from_str(&text).map_err(|e| format!("cargo metadata: {e}"))?;
    let edges: BTreeMap<_, _> =
        metadata.resolve.nodes.into_iter().map(|n| (n.id, n.dependencies)).collect();
    let local = metadata.packages.into_iter().filter(|p| p.source.is_none());
    let local: BTreeMap<_, _> = local.map(|p| (p.id.clone(), p)).collect();
    let relative = |path: &Path| path.strip_prefix(root).map(|p| p.to_string_lossy().into_owned());
    let mut packages = BTreeMap::new();
    for (id, package) in &local {
        let directory = relative(Path::new(&package.manifest_path).parent().unwrap())
            .map_err(|_| format!("{}: a local package outside the repository", package.name))?;
        let mut targets = package.targets.clone();
        for target in &mut targets {
            target.src_path =
                relative(Path::new(&target.src_path)).unwrap_or(target.src_path.clone());
        }
        let dependencies = edges.get(id).into_iter().flatten();
        let dependencies =
            dependencies.filter_map(|d| local.get(d).map(|p| p.name.clone())).collect();
        let member = metadata.workspace_members.contains(id);
        packages.insert(package.name.clone(), Package { directory, member, targets, dependencies });
    }
    Ok(packages)
}

/// A change to one of these can affect any unit.
fn control(path: &str) -> bool {
    let files = [
        "Cargo.toml",
        "Cargo.lock",
        "rust-toolchain",
        "rust-toolchain.toml",
        "package.json",
        "bun.lock",
    ];
    files.contains(&path) || path.starts_with(".cargo/") || path.starts_with("loop/tables/")
}
