//! Units and their selection by changed path (LLP 1172.025 B1).
//!
//! A unit is a shell command. It is declared as a `[[unit]]` row of
//! `loop/tables/units.toml`, or as any table with a `check` key in
//! `copied/*.toml`; a workspace package no unit names gets `cargo test -p`.
use crate::process::{capture, shell, tail};
use crate::{under, validate_path};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

const UNITS: &str = "loop/tables/units.toml";
pub(crate) const KEYS: &str = "whole_tables cargo_inputs check gate paths package block_on_dependency_change prepare reason requires unavailable_exit awaited budget_ms measured_ms max_format_files exclusive quiet warm builds build_prepare hourly_seconds tool_build";

/// The keys the gate reads; other keys of a copy table are measurements.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Unit {
    #[serde(skip)]
    pub id: String,
    #[serde(default)]
    pub(crate) whole_tables: bool,
    /// Read all repository manifests and locks, including full workspace controls.
    #[serde(default)]
    pub(crate) cargo_inputs: bool,
    pub check: String,
    pub prepare: Option<String>,
    /// Compilation completed before admission; never generates check inputs.
    pub build_prepare: Option<String>,
    pub tool_build: Option<String>,
    pub hourly_seconds: Option<f64>,
    pub budget_ms: Option<u64>,
    pub measured_ms: Option<u64>,
    pub max_format_files: Option<usize>,
    /// Hourly names held exclusively; `checkout` excludes every other command.
    #[serde(default)]
    pub exclusive: Vec<String>,
    /// Hourly admission with no other command running.
    #[serde(default)]
    pub quiet: bool,
    /// An hourly Cargo build completed in the shared compiler phase.
    #[serde(default)]
    pub warm: bool,
    /// Reason this row builds; its named resources govern overlap.
    pub builds: Option<String>,
    gate: Option<bool>,
    #[serde(default)]
    pub paths: Vec<String>,
    #[serde(default)]
    pub requires: Vec<String>,
    pub unavailable_exit: Option<i32>,
    pub awaited: Option<Awaited>,
    pub package: Option<String>,
    #[serde(default)]
    pub block_on_dependency_change: bool,
    /// The copy table file that declares the unit, if any.
    #[serde(skip)]
    pub(crate) source: Option<String>,
}

/// An hourly row red for a recorded reason until a named event.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Awaited {
    pub reason: String,
    pub until: String,
}

impl Unit {
    pub(crate) fn hard_over(&self, cpu: u64, wall: u64) -> bool {
        let bound = self.measured_ms.or(self.budget_ms).unwrap().saturating_mul(10);
        wall > 120000 || cpu > 5000 && cpu > bound
    }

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
    pub(crate) edition: String,
    pub(crate) targets: Vec<Target>,
    dependencies: BTreeSet<String>,
    pub(crate) workspace_keys: BTreeSet<String>,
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
    pub(crate) exception: Option<BudgetException>,
    pub(crate) selection_margin_ms: u64,
    pub(crate) simulator_limit: usize,
    pub(crate) packages: BTreeMap<String, Package>,
    pub(crate) metadata_seconds: f64,
    /// Cargo's build directory; every compiler a check starts lists its `<profile>/deps`.
    pub(crate) build: PathBuf,
    pub(crate) copy_rows: BTreeMap<String, Vec<(String, toml::Value)>>,
    /// Paths declared by any unit naming a package; they select all its units.
    pub(crate) inputs: BTreeMap<String, BTreeSet<String>>,
}

/// The `loop` path's rule: the blocking rows it selects that not every path selects (its own
/// correctness rows) sum to at most `measured_ms` plus `headroom_percent`; the rows every path
/// selects keep the ordinary bound.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BudgetException {
    pub(crate) name: String,
    /// The loop's own rows' sum when the bound was stated.
    pub(crate) measured_ms: u64,
    pub(crate) headroom_percent: u64,
    pub(crate) reason: String,
}
impl BudgetException {
    pub(crate) fn bound_ms(&self) -> u64 {
        (self.measured_ms * (100 + self.headroom_percent)).div_ceil(100)
    }
}
/// A row every path selects may measure a tenth of the per-path bound: every change pays it.
const EVERY_PATH_MS: u64 = 3000;
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Settings {
    selection_margin_ms: Option<u64>,
    loop_exception: Option<BudgetException>,
    hourly_builds: BTreeMap<String, String>,
    hourly_resources: BTreeMap<String, Vec<String>>,
    hourly_tools: BTreeMap<String, String>,
    simulator_limit: Option<usize>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Declarations {
    #[serde(default)]
    settings: Settings,
    #[serde(default)]
    unit: Vec<toml::Value>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct BudgetDistribution {
    pub largest: Vec<(String, u64)>,
    pub median_ms: f64,
    pub count: usize,
    pub wide_ms: u64,
}

pub(crate) struct Selection {
    pub(crate) gate: Vec<usize>,
    pub(crate) hourly: Vec<(usize, String)>,
    /// Why every gate unit was selected, when the change is not attributable.
    pub(crate) widened: Option<String>,
}

#[derive(Deserialize)]
struct Metadata {
    target_directory: PathBuf,
    build_directory: Option<PathBuf>,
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
    edition: String,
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
        Self::load_for(root, deadline, false)
    }

    pub(crate) fn load_for(
        root: &Path,
        deadline: Option<Instant>,
        measuring: bool,
    ) -> Result<Self, String> {
        let root = &root.canonicalize().map_err(|e| format!("{}: {e}", root.display()))?;
        let start = Instant::now();
        let (packages, build) = packages(root, deadline)?;
        let metadata_seconds = start.elapsed().as_secs_f64();
        let mut units = Vec::new();
        let rows = read(root, UNITS)?.unwrap_or_default();
        let rows: Declarations = toml::from_str(&rows)
            .map_err(|e| format!("{UNITS}: {e}").replace("unknown field", "unknown key"))?;
        let settings = rows.settings;
        let selection_margin_ms = settings.selection_margin_ms.unwrap_or(30000);
        let simulator_limit =
            settings.simulator_limit.unwrap_or_else(crate::hourly::schedule::default_simulators);
        if simulator_limit == 0 {
            return Err("settings.simulator_limit must be positive".into());
        }
        if !(1..=30000).contains(&selection_margin_ms) {
            return Err("selection_margin_ms must be within 1..30000".into());
        }
        if settings.loop_exception.as_ref().is_some_and(|e| {
            e.name.trim().is_empty()
                || e.reason.trim().is_empty()
                || e.measured_ms <= 30000
                || !(1..=25).contains(&e.headroom_percent)
        }) {
            return Err(format!("{UNITS}: settings need a named loop exception with reason, measured_ms over 30000 and headroom_percent within 1..=25"));
        }
        for (index, row) in rows.unit.iter().enumerate() {
            let at = format!("unit[{index}]");
            let keys = row.as_table().into_iter().flat_map(|t| t.keys());
            if let Some(key) = keys
                .into_iter()
                .find(|k| !KEYS.split_whitespace().any(|allowed| allowed == k.as_str()))
            {
                let keys = KEYS.replace(' ', ", ");
                return Err(format!("{UNITS}#{at}: unknown key {key:?}; the keys are {keys}"));
            }
            units.push(unit(UNITS, &at, row, measuring, &settings)?);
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
        let mut copy_rows = BTreeMap::new();
        for file in copies {
            let text = read(root, &file)?.unwrap_or_default();
            let table: toml::Value = toml::from_str(&text).map_err(|e| format!("{file}: {e}"))?;
            let mut rows = Vec::new();
            visit("", &table, &mut rows);
            for (at, row) in &rows {
                units.push(unit(&file, at, row, measuring, &settings)?);
            }
            copy_rows.insert(file, rows);
        }
        if settings.hourly_tools.keys().any(|c| !units.iter().any(|u| &u.check == c)) {
            return Err("settings.hourly_tools: name an existing command".into());
        }
        for (command, reason) in &settings.hourly_builds {
            if reason.trim().is_empty() || !units.iter().any(|u| &u.check == command) {
                return Err(
                    "settings.hourly_builds: each command needs a row and a nonempty reason".into(),
                );
            }
            for u in units.iter_mut().filter(|u| &u.check == command) {
                u.builds = Some(reason.clone());
                u.quiet |= u.gate();
                u.exclusive.push("build-directory".into());
            }
        }
        for (command, resources) in &settings.hourly_resources {
            if resources.iter().any(|r| r.trim().is_empty())
                || !units.iter().any(|u| &u.check == command)
            {
                return Err(
                    "settings.hourly_resources: name an existing command and nonempty resource names"
                        .into(),
                );
            }
            for u in units.iter_mut().filter(|u| &u.check == command) {
                u.exclusive = resources.clone();
                u.quiet |= u.gate() && u.builds.is_some();
            }
        }
        for u in &mut units {
            if crate::hourly::artifacts::shared_writer(u)
                && !u.exclusive.iter().any(|r| r == "build-directory")
            {
                u.exclusive.push("build-directory".into());
            }
        }
        let named: BTreeSet<_> = units.iter().filter_map(|u| u.package.clone()).collect();
        for (name, _) in packages.iter().filter(|(n, p)| p.member && !named.contains(*n)) {
            units.push(Unit {
                id: format!("default:{name}"),
                check: format!("cargo test -p {name}"),
                budget_ms: Some(1000),
                gate: Some(true),
                package: Some(name.clone()),
                ..Unit::default()
            });
        }
        if units.iter().any(|u| u.cargo_inputs) {
            let listing = capture(
                root,
                &[
                    "git",
                    "ls-files",
                    "--cached",
                    "--others",
                    "--exclude-standard",
                    "-z",
                    "--",
                    ":(glob)**/Cargo.toml",
                    ":(glob)**/Cargo.lock",
                ],
                &[],
                deadline,
            )?;
            let paths: BTreeSet<_> = listing
                .split('\0')
                .filter(|p| crate::lockfiles::input(p) && root.join(p).is_file())
                .collect();
            for unit in units.iter_mut().filter(|u| u.cargo_inputs) {
                let extra: Vec<_> = paths
                    .iter()
                    .filter(|p| !unit.paths.iter().any(|prefix| under(p, prefix)))
                    .map(|p| p.to_string())
                    .collect();
                unit.paths.extend(extra);
            }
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
        Ok(Self {
            units,
            packages,
            inputs,
            metadata_seconds,
            build,
            copy_rows,
            exception: settings.loop_exception,
            selection_margin_ms,
            simulator_limit,
        })
    }

    pub(crate) fn budget_sum(&self, selected: &[usize]) -> u64 {
        selected
            .iter()
            .map(|&i| &self.units[i])
            .map(|u| ((&u.prepare, &u.check), u.measured_ms.unwrap_or(u.budget_ms.unwrap())))
            .collect::<BTreeMap<_, _>>()
            .values()
            .sum()
    }

    pub(crate) fn path_selections(&self) -> Vec<(Vec<usize>, String)> {
        self.packages
            .values()
            .map(|p| p.directory.clone())
            .chain(self.units.iter().flat_map(|u| u.paths.clone()))
            .filter(|p| {
                ![".", "owners.toml", "pieces.toml"].contains(&p.as_str())
                    && !crate::receipt::partial(p)
            })
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter(|p| !control(p) && !self.undeclared(p, &|_| false))
            .map(|p| {
                let rows = self.units.iter().enumerate().filter(|(_, u)| u.gate());
                let rows = rows.filter_map(|(i, u)| self.reads(u, &p, None).map(|_| i)).collect();
                (rows, p)
            })
            .collect()
    }

    pub(crate) fn budget_report(&self) -> (BudgetDistribution, Vec<String>) {
        let mut commands = BTreeMap::new();
        let mut errors = Vec::new();
        for u in self.units.iter().filter(|u| u.gate()) {
            if commands
                .insert((&u.prepare, &u.check), (u.measured_ms, u.budget_ms))
                .is_some_and(|b| b != (u.measured_ms, u.budget_ms))
            {
                errors.push(format!(
                    "{}: identical commands need identical measured_ms and budget_ms",
                    u.id
                ));
            }
        }
        let selections = self.path_selections();
        // The rows every path selects: by `"."`, by a package input or through dependencies.
        let everywhere = selections
            .iter()
            .map(|(s, _)| s.iter().copied().collect::<BTreeSet<_>>())
            .reduce(|a, b| &a & &b)
            .unwrap_or_default();
        for (u, ms) in everywhere
            .iter()
            .map(|&i| &self.units[i])
            .filter_map(|u| Some(u).zip(u.measured_ms.filter(|&ms| ms > EVERY_PATH_MS)))
        {
            errors.push(format!("{} {:?}: every path selects it and it measures {ms} ms, over {EVERY_PATH_MS} ms; declare it gate = false and its blocking subset as its own row", u.id, u.check));
        }
        let mut cases = Vec::new();
        for (selected, path) in selections {
            let rule = self.exception.as_ref().filter(|_| path == "loop");
            let (own, every): (Vec<usize>, Vec<usize>) =
                selected.iter().partition(|&i| rule.is_some() && !everywhere.contains(i));
            let own_ms = self.budget_sum(&own);
            if let Some(e) = rule.filter(|e| own_ms > e.bound_ms()) {
                errors.push(format!("loop: its own rows sum to {own_ms} ms; bound {} ms ({} ms + {}%); move a partition hourly, or restate measured_ms with a reason", e.bound_ms(), e.measured_ms, e.headroom_percent));
            }
            let sum = self.budget_sum(&every);
            if sum > self.selection_margin_ms {
                let units: Vec<_> = every.iter().map(|&i| &self.units[i].check).collect();
                errors.push(format!("{path}: blocking measurements sum to {sum} ms; ceiling 30000 ms; margin {} ms; units: {units:?}; move dependent checks hourly or split the blocking subset", self.selection_margin_ms));
            }
            cases.push((path, sum + own_ms));
        }
        for u in self.units.iter().filter(|u| u.source.is_some()) {
            let selected = self
                .units
                .iter()
                .enumerate()
                .filter(|(_, v)| {
                    v.gate()
                        && (v.whole_tables
                            || Self::declaration_rows(
                                v,
                                &self.copy_rows[u.source.as_ref().unwrap()],
                            )
                            .any(|(at, _)| {
                                let ancestor = format!("{}#{at}", u.source.as_ref().unwrap());
                                u.id == ancestor
                                    || u.id
                                        .strip_prefix(&ancestor)
                                        .is_some_and(|tail| at.is_empty() || tail.starts_with('.'))
                            }))
                })
                .map(|(i, _)| i)
                .collect::<Vec<_>>();
            let sum = self.budget_sum(&selected);
            if sum > self.selection_margin_ms {
                errors.push(format!("{}: copied declaration selects {sum} measured ms; ceiling 30000 ms; margin {} ms; split its blocking subset", u.id, self.selection_margin_ms));
            }
            cases.push((u.id.clone(), sum));
        }
        cases.sort_by_key(|(p, sum)| (std::cmp::Reverse(*sum), p.clone()));
        let count = cases.len();
        let median_ms = cases
            .get(count / 2)
            .map_or(0.0, |(_, hi)| (hi + cases[(count - 1) / 2].1) as f64 / 2.0);
        let wide_ms = commands.values().map(|(m, b)| m.or(*b).unwrap()).sum();
        cases.truncate(5);
        (BudgetDistribution { largest: cases, median_ms, count, wide_ms }, errors)
    }

    /// The local package whose directory most closely contains `path`.
    pub(crate) fn owner(&self, path: &str) -> Option<&str> {
        let containing = self.packages.iter().filter(|(_, p)| under(path, &p.directory));
        containing.max_by_key(|(_, p)| p.directory.len()).map(|(name, _)| name.as_str())
    }

    pub(crate) fn closure(&self, name: &str) -> BTreeSet<&str> {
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

    pub(crate) fn undeclared(&self, path: &str, prose: &impl Fn(&str) -> bool) -> bool {
        !crate::receipt::partial(path)
            && !["pieces.toml", "owners.toml"].contains(&path)
            && !self
                .owner(path)
                .is_some_and(|p| self.units.iter().any(|u| u.package.as_deref() == Some(p)))
            && !self.units.iter().any(|u| {
                u.source.as_deref() == Some(path)
                    || u.paths.iter().any(|p| p != "." && under(path, p))
            })
            && !prose(path)
    }

    pub(crate) fn select(
        &self,
        changed: &BTreeSet<String>,
        prose: impl Fn(&str) -> bool,
        all: bool,
        controls: Option<&BTreeMap<String, Vec<bool>>>,
    ) -> Selection {
        let owners: BTreeMap<&str, Option<&str>> =
            changed.iter().map(|c| (c.as_str(), self.owner(c))).collect();
        let widened = if all {
            Some("--all selects every gate unit".to_string())
        } else if let Some(path) = changed.iter().find(|p| {
            control(p)
                && controls
                    .and_then(|m| m.get(*p))
                    .is_none_or(|hit| p.as_str() == "Cargo.lock" && hit.iter().all(|r| *r))
        }) {
            Some(format!("{path} is a workspace control file"))
        } else {
            let unknown = changed.iter().find(|p| self.undeclared(p, &prose));
            unknown.map(|path| {
                format!("{path} is in no unit's paths and is not prose; declare its reader")
            })
        };
        let mut selection = Selection { gate: Vec::new(), hourly: Vec::new(), widened };
        for (index, unit) in self.units.iter().enumerate() {
            let hit = changed.iter().any(|c| {
                controls
                    .and_then(|m| m.get(c))
                    .map_or_else(|| self.reads(unit, c, None).is_some(), |hit| hit[index])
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

pub(crate) fn read(root: &Path, file: &str) -> Result<Option<String>, String> {
    match std::fs::read_to_string(root.join(file)) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{file}: {e}")),
    }
}

pub(crate) fn visit(at: &str, value: &toml::Value, rows: &mut Vec<(String, toml::Value)>) {
    let separator = if at.is_empty() { "" } else { "." };
    match value {
        toml::Value::Table(table) => {
            if table.get("check").is_some_and(|c| !c.is_array() && !c.is_table()) {
                rows.push((at.into(), value.clone()));
            }
            for (key, value) in table {
                visit(&format!("{at}{separator}{key}"), value, rows);
            }
        }
        toml::Value::Array(array) => {
            for (index, value) in array.iter().enumerate() {
                visit(&format!("{at}[{index}]"), value, rows);
            }
        }
        _ => {}
    }
}

fn unit(
    file: &str,
    at: &str,
    table: &toml::Value,
    measuring: bool,
    settings: &Settings,
) -> Result<Unit, String> {
    let id = format!("{file}#{at}");
    let mut unit: Unit = table.clone().try_into().map_err(|e| format!("{id}: {e}"))?;
    unit.tool_build = unit.tool_build.or_else(|| settings.hourly_tools.get(&unit.check).cloned());
    unit.id = id.clone();
    unit.source = file.starts_with("copied/").then(|| file.to_string());
    for path in unit.paths.iter_mut().filter(|p| *p != ".") {
        validate_path(path).map_err(|e| format!("{id}: {e}"))?;
        *path = path.trim_end_matches('/').to_string();
    }
    let refusal = match (unit.gate, &unit.package) {
        _ if unit.tool_build.as_ref().is_some_and(|t| !t.starts_with("cargo build ") || crate::hourly::artifacts::Plan::key(t).is_none() || unit.build_prepare.is_some() || unit.gate() || unit.builds.is_none() && !settings.hourly_builds.contains_key(&unit.check)) => Some("tool_build requires a parsed hourly cargo build, a builds reason and no build_prepare"),
        _ if unit.prepare.is_some() && unit.build_prepare.is_some() => Some("prepare and build_prepare cannot be combined; move the ordered preparation into one command"),
        _ if unit.hourly_seconds.is_some_and(|s| !s.is_finite() || s <= 0.0) => Some("hourly_seconds needs a positive finite scheduling estimate"),
        _ if unit.build_prepare.as_ref().is_some_and(|p| p.trim().is_empty() || unit.builds.is_none() || unit.gate()) => Some("hourly build_prepare needs a command and a builds reason"),
        _ if unit.warm && (unit.gate() || unit.prepare.is_some() || crate::gate::build_command(&unit.check).as_deref() != Some(unit.check.as_str())) => Some("warm requires a nonblocking Cargo build without prepare; declare its build command"),
        _ if unit.max_format_files.is_some() && (unit.gate() || unit.check != "cargo fmt --all -- --check") => Some("max_format_files requires the hourly cargo fmt --all -- --check row"),
        _ if unit.exclusive.iter().any(|r| r.trim().is_empty()) => Some("exclusive resources need nonempty names"),
        _ if unit.check.trim().is_empty() => Some("check is empty"),
        (Some(true), _) if !measuring && unit.budget_ms.is_none_or(|b| b == 0 || b > 60000 && unit.package.as_deref() != Some("exact-loop")) => Some("a blocking row needs budget_ms within 1..60000, or exact-loop under its named exception"),
        (Some(true), _) if !measuring && unit.measured_ms.is_none() => Some("a blocking row needs measured_ms; run scripts/gate measure <row id>"),
        (Some(true), _) if table.get("requires").is_some() || unit.unavailable_exit.is_some() => {
            Some("a blocking unit may not declare requires or unavailable_exit; install its tools everywhere or declare it hourly")
        }
        (Some(true), _) if unit.awaited.is_some() => {
            Some("a blocking unit may not be awaited; fix it or declare it hourly")
        }
        _ if unit.awaited.as_ref().is_some_and(|a| a.reason.trim().is_empty() || a.until.trim().is_empty()) => {
            Some("awaited needs a nonempty reason and until: the recorded cause and the event that ends it")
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

type Packages = (BTreeMap<String, Package>, PathBuf);
fn packages(root: &Path, deadline: Option<Instant>) -> Result<Packages, String> {
    if !root.join("Cargo.toml").exists() {
        return Ok((BTreeMap::new(), PathBuf::new()));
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
        let manifest: toml::Value = toml::from_str(
            &std::fs::read_to_string(&package.manifest_path).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        let mut workspace_keys = BTreeSet::new();
        inherited(&manifest, &mut workspace_keys);
        let edition = package.edition.clone();
        packages.insert(
            package.name.clone(),
            Package { directory, member, edition, targets, dependencies, workspace_keys },
        );
    }
    Ok((packages, metadata.build_directory.unwrap_or(metadata.target_directory)))
}

/// A change to one of these can affect any unit.
pub(crate) fn control(path: &str) -> bool {
    let files = ["Cargo.lock", "rust-toolchain", "rust-toolchain.toml", "package.json", "bun.lock"];
    files.contains(&path)
        || path.starts_with(".cargo/")
        || ["scripts/gate", "scripts/hourly", "scripts/queue"].contains(&path)
        || (path.starts_with("loop/tables/") && path != UNITS)
}

fn inherited(value: &toml::Value, keys: &mut BTreeSet<String>) {
    if let Some(table) = value.as_table() {
        for (key, value) in table {
            if key.ends_with("dependencies") {
                keys.extend(
                    value
                        .as_table()
                        .into_iter()
                        .flat_map(|t| t.iter())
                        .filter(|(_, v)| v.get("workspace").and_then(|v| v.as_bool()) == Some(true))
                        .map(|(k, _)| k.clone()),
                );
            } else {
                inherited(value, keys);
            }
        }
    }
}

#[cfg(test)]
#[path = "table_tests.rs"]
pub(crate) mod table_checks;
