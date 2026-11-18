//! Selected commands run in place, with receipts for declared inputs (LLP 1172.025 B1).
use crate::checks::{self, CheckReport};
use crate::owners::Owners;
use crate::process::{capture, tail, Output};
use crate::units::{Selection, Unit, Units};
use crate::{read_json, write_json};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub struct GateOptions {
    pub root: PathBuf,
    pub base: String,
    /// Receipts and timings, shared by worktrees.
    pub cache: PathBuf,
    pub budget: Duration,
    pub build_budget: Duration,
    pub deny: Option<PathBuf>,
    /// Select every gate unit, whatever changed.
    pub all: bool,
    /// Ignore matching receipts to obtain fresh processor readings.
    pub remeasure: Option<String>,
    /// A dependency directory with more entries is removed before units run ([`BUILD_FILES`]).
    pub build_files: usize,
}

/// Every compiler a check starts lists its whole dependency directory, about 2 µs of
/// processor per entry; past this, a fresh build's 10,000 grows the doctest rows past budget.
pub const BUILD_FILES: usize = 40_000;

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Verdict {
    pub schema: u32,
    pub passed: bool,
    pub wall_ms: u64,
    pub budget_ms: u64,
    pub build_budget_ms: u64,
    #[serde(default)]
    pub build_budget_exceeded: bool,
    pub base: String,
    pub tree: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record: Option<String>,
    pub changed: Vec<String>,
    pub widened: Option<String>,
    pub exceptions: Vec<String>,
    pub passed_units: Vec<Pass>,
    pub failures: Vec<Finding>,
    pub not_started: Vec<Finding>,
    pub hourly: Vec<Finding>,
    pub skipped: Vec<Finding>,
    #[cfg(debug_assertions)]
    #[serde(default)]
    pub work_counts: crate::work::Counts,
    pub overhead_seconds: BTreeMap<String, f64>,
    pub checks: Option<CheckReport>,
    pub cost: Cost,
    pub unit_times: Vec<UnitTime>,
    #[serde(default)]
    pub budget_misses: Vec<BudgetMiss>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BudgetMiss {
    pub unit: String,
    pub observed_ms: u64,
    pub measured_ms: u64,
    pub budget_ms: u64,
    #[serde(default)]
    pub deps_files: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Cost {
    pub build_seconds: f64,
    pub test_seconds: f64,
    pub units_run: usize,
    pub units_reused: usize,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct UnitTime {
    pub unit: String,
    pub build_seconds: f64,
    pub test_seconds: f64,
    #[serde(default)]
    pub measured_ms: u64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Finding {
    pub unit: String,
    pub command: String,
    pub reason: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Pass {
    pub unit: String,
    pub command: String,
    pub reused: bool,
    pub wall_ms: u64,
}

#[derive(Serialize, Deserialize)]
struct Receipt {
    key: String,
    command: String,
    wall_ms: u64,
}

/// One verdict, whatever fails. Revision checks and units both always run.
pub fn gate(options: &GateOptions) -> Verdict {
    let mut verdict = gate_with(options, |root, command, budget| {
        let start = Instant::now();
        crate::process::shell_until(root, command, || start.elapsed() >= budget)
    });
    if !verdict.passed {
        let paths = regex::Regex::new(
            r#"(?m)(^|[\s"'\x60=(:,\[<>])(?:https?://[^\s"'\x60<>]+|(?:file://)?(?:[a-zA-Z]:[\\/]|\\\\|/+|~[^/\s]*/)[^\s"'\x60<>()\[\]{},;:]*)"#,
        )
        .unwrap();
        let mut value = serde_json::to_value(&verdict).unwrap();
        remove_absolute_paths(&mut value, &paths);
        verdict = serde_json::from_value(value).unwrap();
        if let Err(error) = save_failure(&options.cache, &mut verdict) {
            verdict.record = None;
            verdict.failures.push(Finding {
                unit: "qualification-record".into(),
                command: format!("scripts/gate --base {}", verdict.base),
                reason: format!("check-failed: cannot save the gate verdict in failed-qualifications: {}; make the gate cache writable and retry", relative_diagnostic(&error.to_string(), &paths)),
            });
        }
    }
    verdict
}

fn relative_diagnostic(text: &str, paths: &regex::Regex) -> String {
    paths
        .replace_all(text, |hit: &regex::Captures<'_>| {
            let token = &hit[0][hit[1].len()..];
            if token.starts_with("https://") || token.starts_with("http://") {
                hit[0].to_string()
            } else {
                format!("{}<path>", &hit[1])
            }
        })
        .into_owned()
}

fn remove_absolute_paths(value: &mut serde_json::Value, paths: &regex::Regex) {
    match value {
        serde_json::Value::String(s) => *s = relative_diagnostic(s, paths),
        serde_json::Value::Array(items) => {
            items.iter_mut().for_each(|item| remove_absolute_paths(item, paths))
        }
        serde_json::Value::Object(fields) => {
            fields.values_mut().for_each(|value| remove_absolute_paths(value, paths))
        }
        _ => {}
    }
}

fn save_failure(cache: &Path, verdict: &mut Verdict) -> std::io::Result<()> {
    const DIRECTORY: &str = "failed-qualifications";
    const LIMIT: usize = 8;
    let directory = cache.join(DIRECTORY);
    fs::create_dir_all(&directory)?;
    let lock = fs::File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(directory.join(".lock"))?;
    lock.lock()?;
    let mut records = Vec::new();
    for entry in fs::read_dir(&directory)? {
        let entry = entry?;
        let name = entry.file_name();
        if name.to_str().is_some_and(|n| n.starts_with("gate-") && n.ends_with(".json"))
            && entry.file_type()?.is_file()
        {
            records.push((entry.metadata()?.modified()?, entry.path()));
        }
    }
    let mut file = tempfile::Builder::new().prefix("gate-").tempfile_in(&directory)?;
    let path = file.path().with_extension("json");
    verdict.record = Some(format!("{DIRECTORY}/{}", path.file_name().unwrap().to_string_lossy()));
    serde_json::to_writer(&mut file, verdict)?;
    records.sort_unstable();
    for (_, path) in records.iter().take((records.len() + 1).saturating_sub(LIMIT)) {
        fs::remove_file(path)?;
    }
    file.persist_noclobber(path)?;
    Ok(())
}

pub(crate) fn gate_with(
    options: &GateOptions,
    execute: impl FnMut(&Path, &str, Duration) -> Result<Output, String>,
) -> Verdict {
    gate_with_work(options, execute, std::rc::Rc::default())
}
pub(crate) fn gate_with_work(
    options: &GateOptions,
    mut execute: impl FnMut(&Path, &str, Duration) -> Result<Output, String>,
    work: std::rc::Rc<crate::work::Work>,
) -> Verdict {
    let start = Instant::now();
    let mut verdict = Verdict {
        schema: 1,
        budget_ms: options.budget.as_millis() as u64,
        build_budget_ms: options.build_budget.as_millis() as u64,
        base: options.base.clone(),
        ..Verdict::default()
    };
    let mut pending = None;
    if let Err(reason) = run(options, &mut execute, &mut verdict, work.clone(), &mut pending) {
        if let Some((units, selection)) = pending {
            let reported: HashSet<_> = verdict
                .passed_units
                .iter()
                .map(|unit| unit.unit.as_str())
                .chain(
                    [&verdict.failures, &verdict.not_started, &verdict.hourly, &verdict.skipped]
                        .into_iter()
                        .flatten()
                        .map(|unit| unit.unit.as_str()),
                )
                .collect();
            let unreported = selection
                .gate
                .into_iter()
                .chain(selection.hourly.into_iter().map(|(i, _)| i))
                .map(|i| &units.units[i])
                .filter(|u| !reported.contains(u.id.as_str()))
                .map(|u| finding(u, format!("gate stopped before recording this unit: {reason}")))
                .collect::<Vec<_>>();
            verdict.not_started.extend(unreported);
        }
        let command = format!("scripts/gate --base {}", options.base);
        verdict.failures.push(Finding { unit: "discovery".into(), command, reason });
    }
    #[cfg(debug_assertions)]
    {
        verdict.work_counts = work.counts();
    }
    verdict.wall_ms = start.elapsed().as_millis() as u64;
    for f in &mut verdict.failures {
        if f.reason.starts_with(crate::process::MACHINE_LIMIT) {
            f.unit = "machine".into();
            continue;
        }
        let kinds =
            "budget-exceeded: unit-budget-exceeded: unit-failed: check-failed: interrupted:";
        if !kinds.split_whitespace().any(|kind| f.reason.starts_with(kind)) {
            f.reason = format!("check-failed: {}", f.reason);
        }
    }
    verdict.passed = verdict.failures.is_empty();
    verdict
}

fn run(
    options: &GateOptions,
    execute: &mut impl FnMut(&Path, &str, Duration) -> Result<Output, String>,
    verdict: &mut Verdict,
    work: std::rc::Rc<crate::work::Work>,
    pending: &mut Option<(Units, Selection)>,
) -> Result<(), String> {
    if options.budget.is_zero() {
        return Err("budget-exceeded: set a positive run allowance".into());
    }
    let deadline = Instant::now() + Duration::from_secs(30);
    let root = options.root.canonicalize().map_err(|e| e.to_string())?;
    let discovery = Instant::now();
    let lock = crate::units::read(&root, "Cargo.lock")?;
    let units = Units::load(&root, Some(deadline));
    let after_lock = crate::units::read(&root, "Cargo.lock")?;
    work.add(|c| {
        c.file_content_reads += u64::from(lock.is_some()) + u64::from(after_lock.is_some())
    });
    if lock != after_lock {
        return Err("Cargo metadata changed Cargo.lock; regenerate and commit the lockfile before running the gate".into());
    }
    let discovered = discovery.elapsed().as_secs_f64();
    let start = Instant::now();
    let mut snapshot = Snapshot::new(&root, Some(deadline), work.clone())?;
    if let Ok(units) = &units {
        snapshot.extra = units.units.iter().flat_map(|u| u.paths.iter().cloned()).collect();
    }
    let before = snapshot.read(&root, Some(deadline))?;
    verdict.overhead_seconds.insert("tree_id".into(), start.elapsed().as_secs_f64());
    let start = Instant::now();
    verdict.tree = Some(before.0.clone());
    work.add(|c| c.git_subprocesses += 2);
    let base = format!("{}^{{commit}}", options.base);
    let base = git(&root, &["rev-parse", "--verify", &base], Some(deadline))
        .map_err(|e| format!("{e}; pass an existing --base revision"))?;
    let diff = git(
        &root,
        &["diff-tree", "-r", "-z", "--name-only", "--no-renames", &base, &before.0],
        Some(deadline),
    )?;
    verdict.changed = diff.split('\0').filter(|p| !p.is_empty()).map(str::to_string).collect();
    verdict.overhead_seconds.insert("discovery".into(), discovered + start.elapsed().as_secs_f64());
    if let Ok(units) = &units {
        verdict.overhead_seconds.insert("cargo_metadata".into(), units.metadata_seconds);
    }
    let start = Instant::now();
    let range = format!("{}..HEAD", options.base);
    let (report, failures) = checks::for_gate(
        &root,
        &range,
        (&base, &before.0),
        &options.deny,
        &options.cache,
        units.as_ref().ok(),
        Some(deadline),
        work.clone(),
    );
    verdict.overhead_seconds.insert("revision_checks".into(), start.elapsed().as_secs_f64());
    verdict.checks = report;
    verdict.failures.extend(failures);
    if verdict.failures.iter().any(|f| f.reason.starts_with("interrupted")) {
        return Err("interrupted: completed receipts remain; retry scripts/gate".into());
    }
    let units = units?;
    let owners =
        crate::units::read(&root, "owners.toml")?.map(|text| Owners::parse(&text)).transpose()?;
    let prose = |path: &str| {
        let row = owners.as_ref().map(|o| o.row(path));
        path.ends_with(".md") || row.is_some_and(|r| r.is_ok_and(|r| r.prose))
    };
    let start = Instant::now();
    let inputs = crate::receipt::Inputs::load_with(&root, &before, deadline, &base, &work)?;
    let controls = inputs.changed_readers(&units);
    verdict.overhead_seconds.insert("receipt_inputs".into(), start.elapsed().as_secs_f64());
    let selection = units.select(
        &verdict.changed.iter().cloned().collect(),
        prose,
        options.all,
        Some(&controls),
    );
    let (units, selection) = &*pending.insert((units, selection));
    let mut budget = options.budget;
    if verdict.changed.iter().any(|p| crate::under(p, "loop"))
        && units.budget_sum(&selection.gate) > 30000
    {
        if let Some(e) = &units.exception {
            verdict.exceptions.push(e.name.clone());
            // Twice the loop's bound and the ordinary bound, as a row's budget is twice its reading.
            budget = budget.max(Duration::from_millis(2 * (e.bound_ms() + 30000)));
            verdict.budget_ms = budget.as_millis() as u64;
        }
    }
    verdict.widened = selection.widened.clone();
    for (index, reason) in &selection.hourly {
        let unit = &units.units[*index];
        let missing = unit.missing(&root, deadline)?;
        if missing.is_empty() {
            verdict.hourly.push(finding(unit, reason.clone()));
        } else {
            verdict
                .skipped
                .push(finding(unit, format!("missing requirements: {}", missing.join(", "))));
        }
    }
    let mut selected: Vec<&Unit> = selection.gate.iter().map(|&i| &units.units[i]).collect();
    let receipts = options.cache.join("receipts");
    fs::create_dir_all(&receipts).map_err(|e| {
        format!(
            "cannot create the receipt directory {}: {e}; make the gate cache writable",
            receipts.display()
        )
    })?;
    selected.sort_by_key(|u| (u.price(), &u.id));
    let start = Instant::now();
    let tools = tools(&root, Some(deadline))?;
    verdict.overhead_seconds.insert("tools".into(), start.elapsed().as_secs_f64());
    let start = Instant::now();
    if let Err(reason) = deps_files(&units.build, options.build_files, deadline) {
        verdict.skipped.push(Finding {
            unit: "build-directory".into(),
            command: "scripts/gate".into(),
            reason,
        });
    }
    verdict.overhead_seconds.insert("build_directory".into(), start.elapsed().as_secs_f64());
    let mut outcomes = BTreeMap::<String, (String, String)>::new();
    let mut completed = BTreeMap::new();
    let mut stopped: Option<String> = None;
    let mut changed = false;
    for unit in selected {
        let command = text(unit);
        let key = inputs.key(units, unit, &command, &tools, &prose);
        let receipt_path = receipts.join(format!("{key}.json"));
        if changed || stopped.is_some() || verdict.cost.test_seconds >= budget.as_secs_f64() {
            let reason =
                stopped.as_deref().unwrap_or("the tree changed or the budget ran out first");
            verdict.not_started.push(finding(unit, reason.into()));
            continue;
        }
        if let Some(receipt) = read_json::<Receipt>(&receipt_path)?.filter(|_| {
            !options.remeasure.as_ref().is_some_and(|r| {
                r == "all" || unit.id == *r || units.command_packages(unit).contains(r.as_str())
            })
        }) {
            if receipt.key != key {
                return Err(format!("{receipt_path:?}: receipt does not match its key; remove it"));
            }
            verdict.cost.units_reused += 1;
            verdict.passed_units.push(pass(unit, true, receipt.wall_ms));
            continue;
        }
        if let Some(&wall_ms) = completed.get(&command) {
            record_pass(verdict, unit, &receipt_path, Receipt { key, command, wall_ms }, true);
            continue;
        }
        if let Some((command, reason)) = outcomes.get(&command) {
            verdict
                .failures
                .push(Finding { command: command.clone(), ..finding(unit, reason.clone()) });
            continue;
        }
        let (build_before, test_before) = (verdict.cost.build_seconds, verdict.cost.test_seconds);
        let (mut unit_ms, mut unit_wall_ms) = (0, 0);
        let mut step = unit.check.clone();
        let mut build_stop = None;
        let mut ran_step = false;
        let mut phase = "test";
        let output = crate::measure::reading(unit, |command, building| {
            step = command.into();
            phase = if building { "build" } else { "test" };
            let (limit, charged) = if building {
                (options.build_budget, &mut verdict.cost.build_seconds)
            } else {
                (budget, &mut verdict.cost.test_seconds)
            };
            let remaining = limit.saturating_sub(Duration::from_secs_f64(*charged));
            if remaining.is_zero() {
                if building {
                    build_stop = Some("before starting the build of");
                    return Ok(Output { timed_out: true, ..Output::default() });
                }
                return Err("budget-exceeded: no time to start a command".into());
            }
            let allowance = if building {
                remaining
            } else {
                remaining.min(Duration::from_millis(120000_u64.saturating_sub(unit_wall_ms)))
            };
            let mut output = crate::process::command_output(execute(&root, command, allowance))?;
            ran_step = true;
            *charged += output.elapsed_ms as f64 / 1000.0;
            if building {
                output.timed_out |=
                    output.success && Duration::from_millis(output.elapsed_ms) > allowance;
                if output.timed_out {
                    build_stop = Some("while building");
                }
            } else {
                unit_ms += output.cpu_ms;
                unit_wall_ms += output.elapsed_ms;
                output.timed_out |= verdict.cost.test_seconds >= budget.as_secs_f64();
            }
            output.success &= !unit.hard_over(unit_ms, unit_wall_ms) && !output.timed_out;
            Ok(output)
        });
        verdict.build_budget_exceeded |= build_stop.is_some();
        let build_seconds = verdict.cost.build_seconds - build_before;
        let test_seconds = verdict.cost.test_seconds - test_before;
        let machine_stop =
            output.as_ref().is_err_and(|reason| reason.starts_with(crate::process::MACHINE_LIMIT));
        if ran_step || !machine_stop {
            verdict.cost.units_run += 1;
            verdict.unit_times.push(UnitTime {
                unit: unit.id.clone(),
                build_seconds,
                test_seconds,
                measured_ms: unit_ms,
            });
        }
        let wall_ms = ((build_seconds + test_seconds) * 1000.0) as u64;
        let output = match output {
            Ok(output) => output,
            Err(reason) if machine_stop => {
                let unstarted = if ran_step {
                    format!("{phase} step unstarted: {reason}")
                } else {
                    reason.clone()
                };
                verdict.not_started.push(Finding { command: step, ..finding(unit, unstarted) });
                return Err(reason);
            }
            Err(reason) => {
                verdict
                    .failures
                    .push(Finding { command: step.clone(), ..finding(unit, reason.clone()) });
                stopped = Some(reason);
                continue;
            }
        };
        if unit_ms > unit.budget_ms.unwrap() {
            verdict.budget_misses.push(BudgetMiss {
                unit: unit.id.clone(),
                observed_ms: unit_ms,
                measured_ms: unit.measured_ms.unwrap_or(unit.budget_ms.unwrap()),
                budget_ms: unit.budget_ms.unwrap(),
                deps_files: deps_files(&units.build, usize::MAX, deadline)?,
            });
        }
        let failure = if unit.hard_over(unit_ms, unit_wall_ms) {
            let files = deps_files(&units.build, usize::MAX, deadline)?;
            Some(format!("unit-budget-exceeded: observed {unit_ms} ms processor, {unit_wall_ms} ms wall, beside {files} files in the fullest dependency directory; hard bound is ten times measured and over 5000 ms processor, or over 120000 ms wall; reduce this unit"))
        } else if output.timed_out {
            let reason = if let Some(activity) = build_stop {
                let allowance = options.build_budget.as_millis();
                let elapsed = (verdict.cost.build_seconds * 1000.0).round() as u64;
                format!("budget-exceeded: shared build budget of {allowance} ms exhausted after {elapsed} ms of build time {activity} {}; test result unavailable; increase --build-budget-ms or reduce this build", unit.id)
            } else {
                "budget-exceeded: the command exhausted its budget; reduce this step or declare an hourly suite with a blocking subset".into()
            };
            let log = tail(&output.log, 12000);
            Some(if log.is_empty() { reason } else { format!("{reason}\n{log}") })
        } else if !output.success {
            Some(format!("unit-failed: command exited nonzero:\n{}", tail(&output.log, 12000)))
        } else {
            None
        };
        if let Some(reason) = &failure {
            outcomes.insert(command.clone(), (step.to_string(), reason.clone()));
            verdict
                .failures
                .push(Finding { command: step.clone(), ..finding(unit, reason.clone()) });
        }
        if output.timed_out || verdict.cost.test_seconds >= budget.as_secs_f64() {
            stopped = failure.clone();
        }
        // Verification must finish even after a timeout, to retain earlier true passes.
        changed = !unchanged(&snapshot, &root, &before, &unit.check, verdict)?;
        if changed {
            continue;
        }
        if failure.is_none() {
            completed.insert(command.clone(), wall_ms);
            record_pass(verdict, unit, &receipt_path, Receipt { key, command, wall_ms }, false);
        }
    }
    if !changed {
        unchanged(&snapshot, &root, &before, "scripts/gate", verdict)?;
    }
    Ok(())
}

fn unchanged(
    snapshot: &Snapshot,
    root: &Path,
    before: &(String, String),
    command: &str,
    verdict: &mut Verdict,
) -> Result<bool, String> {
    let start = Instant::now();
    let deadline = Some(start + Duration::from_secs(30));
    let after = snapshot.read(root, deadline)?;
    *verdict.overhead_seconds.entry("verification".into()).or_default() +=
        start.elapsed().as_secs_f64();
    if after == *before {
        return Ok(true);
    }
    let files = [(&before.0, &after.0), (&before.1, &after.1)]
        .iter()
        .map(|(old, new)| {
            git(root, &["diff-tree", "-r", "--name-only", "--no-renames", old, new], deadline)
        })
        .collect::<Result<Vec<_>, _>>()?
        .join("\n");
    verdict.failures.push(Finding {
        unit: "tree-changed".into(),
        command: command.into(),
        reason: format!("the tree or index changed; commit or ignore: {files}"),
    });
    Ok(false)
}

/// Entries of the fullest `<build>/<profile>/deps`. Each past `limit` is removed first, under
/// Cargo's build lock; the next preparation rebuilds what the selected units link.
const LOCK: &str = ".cargo-build-lock";
pub(crate) fn deps_files(build: &Path, limit: usize, deadline: Instant) -> Result<usize, String> {
    let mut fullest = 0;
    for profile in std::fs::read_dir(build).into_iter().flatten().flatten().map(|p| p.path()) {
        let deps = profile.join("deps");
        let count = std::fs::read_dir(&deps).map_or(0, |d| d.take(limit.saturating_add(1)).count());
        if count > limit {
            let name = profile.file_name().unwrap().to_string_lossy();
            let refusal = |reason| {
                format!("prune-refused: {name}/{LOCK}: {reason}; retry when Cargo is idle")
            };
            let lock = fs::File::options()
                .append(true)
                .create(true)
                .open(profile.join(LOCK))
                .map_err(|e| refusal(e.to_string()))?;
            lock_until(&lock, deadline).map_err(|e| refusal(e.to_string()))?;
            fs::remove_dir_all(&deps)
                .map_err(|e| refusal(format!("cannot remove {name}/deps: {e}")))?;
        }
        fullest = fullest.max(count);
    }
    Ok(fullest)
}

fn lock_until(file: &fs::File, deadline: Instant) -> std::io::Result<()> {
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(()),
            Err(fs::TryLockError::Error(error)) => return Err(error),
            Err(fs::TryLockError::WouldBlock) => {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::TimedOut,
                        "lock is busy at the discovery deadline",
                    ));
                }
                std::thread::sleep(remaining.min(Duration::from_millis(20)));
            }
        }
    }
}

/// Cargo preparation preserves each command and omits test harness arguments.
pub(crate) fn build_command(check: &str) -> Option<String> {
    if check.contains(" && ") {
        return check
            .split(" && ")
            .map(build_command)
            .collect::<Option<Vec<_>>>()
            .map(|v| v.join(" && "));
    }
    if !check.bytes().all(|b| b.is_ascii_alphanumeric() || b" \t_-./:=,+".contains(&b)) {
        return None;
    }
    let words: Vec<_> = check.split_whitespace().collect();
    match words.get(..2) {
        Some(["cargo", "build"]) => return Some(check.into()),
        Some(["cargo", "test"]) => {}
        _ => return None,
    }
    let separator = regex::Regex::new(r"\s+--(?:\s|$)").unwrap();
    let cargo = separator.find(check).map_or(check, |m| &check[..m.start()]);
    let words: Vec<_> = cargo.split_whitespace().filter(|w| *w != "--doc").collect();
    if words.iter().any(|w| matches!(*w, "--no-run" | "--help" | "-h" | "--list")) {
        return None;
    }
    // A documentation row prepares the library and dev-dependencies its examples link.
    Some(words.join(" ") + " --no-run")
}

pub(crate) fn text(unit: &Unit) -> String {
    match &unit.prepare {
        Some(prepare) => format!("prepare: {prepare}\ncheck: {}", unit.check),
        None => unit.check.clone(),
    }
}

fn finding(unit: &Unit, reason: String) -> Finding {
    Finding { unit: unit.id.clone(), command: unit.check.clone(), reason }
}

fn pass(unit: &Unit, reused: bool, wall_ms: u64) -> Pass {
    Pass { unit: unit.id.clone(), command: unit.check.clone(), reused, wall_ms }
}

fn record_pass(verdict: &mut Verdict, unit: &Unit, path: &Path, receipt: Receipt, reused: bool) {
    if let Err(error) = write_json(path, &receipt) {
        verdict.failures.push(finding(
            unit,
            format!("check-failed: cannot write receipt: {error}; make the gate cache writable and retry"),
        ));
    } else {
        verdict.cost.units_reused += usize::from(reused);
        verdict.passed_units.push(pass(unit, reused, receipt.wall_ms));
    }
}

fn git(root: &Path, args: &[&str], deadline: Option<Instant>) -> Result<String, String> {
    let args: Vec<&str> = ["git"].iter().chain(args).copied().collect();
    Ok(capture(root, &args, &[], deadline)?.trim().to_string())
}

fn private_index(
    directory: &Path,
    deadline: Instant,
) -> std::io::Result<(tempfile::TempDir, fs::File)> {
    let lock = |path: &Path| fs::File::options().append(true).create(true).open(path);
    fs::create_dir_all(directory)?;
    let sweep = lock(&directory.join("sweep"))?;
    lock_until(&sweep, deadline)?;
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        if !entry.file_name().as_encoded_bytes().starts_with(b"run-")
            || !entry.file_type()?.is_dir()
        {
            continue;
        }
        let path = entry.path();
        let live = fs::File::options().append(true).open(path.join("live"));
        let live = match live {
            Ok(file) => Some(file),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        // The sweep lock covers creation. A directory without a live file never finished starting.
        if let Some(file) = &live {
            match file.try_lock() {
                Ok(()) => {}
                Err(fs::TryLockError::WouldBlock) => continue,
                Err(fs::TryLockError::Error(e)) => return Err(e),
            }
        }
        if let Err(e) = fs::remove_dir_all(path) {
            if e.kind() != std::io::ErrorKind::NotFound {
                return Err(e);
            }
        }
    }
    let temporary = tempfile::Builder::new().prefix("run-").tempdir_in(directory)?;
    let live = lock(&temporary.path().join("live"))?;
    live.try_lock().map_err(std::io::Error::from)?;
    Ok((temporary, live))
}

/// A private index keeps Git's full stat validation between verification reads.
/// Trust ctime and every stat field even if repository configuration weakens them.
/// Untracked unignored files and tracked ignored files retain their input meaning.
pub(crate) struct Snapshot {
    temporary: tempfile::TempDir,
    _live: fs::File,
    source_index: PathBuf,
    extra: Vec<String>,
    pub(crate) work: std::rc::Rc<crate::work::Work>,
}
impl Snapshot {
    pub(crate) fn new(
        root: &Path,
        deadline: Option<Instant>,
        work: std::rc::Rc<crate::work::Work>,
    ) -> Result<Self, String> {
        let paths = work.capture(
            root,
            &["git", "rev-parse", "--git-path", "index", "--git-path", "exact3-indexes"],
            &[],
            deadline,
        )?;
        let (index, directory) = paths
            .trim_end()
            .split_once('\n')
            .ok_or("Git did not report the private index directory")?;
        let directory = root.join(directory);
        let end = deadline.unwrap_or_else(|| Instant::now() + Duration::from_secs(30));
        let (temporary, live) = private_index(&directory, end)
            .map_err(|e| format!("private index directory {}: {e}", directory.display()))?;
        Ok(Self { temporary, _live: live, source_index: root.join(index), work, extra: Vec::new() })
    }

    fn index_git(
        &self,
        root: &Path,
        index: &Path,
        args: &[&str],
        deadline: Option<Instant>,
    ) -> Result<String, String> {
        let command: Vec<_> = ["git", "-c", "core.splitIndex=false"]
            .into_iter()
            .chain(args.iter().copied())
            .collect();
        self.work.capture(root, &command, &[("GIT_INDEX_FILE", index)], deadline)
    }

    pub(crate) fn read(
        &self,
        root: &Path,
        deadline: Option<Instant>,
    ) -> Result<(String, String), String> {
        let sparse = ["config", "--bool", "--default=false", "--get", "core.sparseCheckout"];
        if self
            .work
            .capture(root, &["git"].into_iter().chain(sparse).collect::<Vec<_>>(), &[], deadline)?
            .trim()
            == "true"
        {
            return Err("sparse checkout hides inputs; run git sparse-checkout disable".into());
        }
        let staged = self.temporary.path().join("staged");
        match fs::File::open(&self.source_index) {
            Ok(mut source) => {
                let mut copy = fs::File::create(&staged).map_err(|e| e.to_string())?;
                std::io::copy(&mut source, &mut copy).map_err(|e| e.to_string())?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                self.index_git(root, &staged, &["read-tree", "--empty"], deadline)?;
            }
            Err(e) => return Err(e.to_string()),
        }
        let flags = self.index_git(root, &staged, &["ls-files", "-v", "-z"], deadline)?;
        let hidden: Vec<_> = flags
            .split('\0')
            .filter(|p| p.as_bytes().first().is_some_and(|b| b.is_ascii_lowercase() || *b == b'S'))
            .map(|p| {
                let path = &p[2..];
                format!(
                    "{path}: git update-index --no-assume-unchanged --no-skip-worktree -- {path:?}"
                )
            })
            .collect();
        if !hidden.is_empty() {
            return Err(format!("index flags hide inputs; clear them: {}", hidden.join("; ")));
        }
        let indexed = self
            .index_git(root, &staged, &["write-tree"], deadline)
            .map(|s| s.trim().to_string())
            .map_err(|e| {
                if e.starts_with(crate::process::MACHINE_LIMIT) {
                    e
                } else {
                    format!("{e}; resolve the unmerged index and git add the resolved paths")
                }
            })?;
        let index = self.temporary.path().join("index");
        if !index.exists() {
            // The initial working scan and staged identity read the same index bytes.
            fs::copy(&staged, &index).map_err(|e| e.to_string())?;
        }
        // Git builds may ignore subsecond stat fields. Compare them ourselves before
        // trusting any cached object id, including when mtime was restored by a writer.
        let listing = self.index_git(root, &index, &["ls-files", "--debug", "-z"], deadline)?;
        let (known, mut dirty) = crate::tree::stat_changes(root, &listing)?;
        dirty.extend(
            self.extra
                .iter()
                .filter(|p| {
                    !known.contains(*p)
                        && root
                            .join(p)
                            .symlink_metadata()
                            .is_ok_and(|m| m.is_file() || m.is_symlink())
                })
                .cloned(),
        );
        if !dirty.is_empty() {
            let mut args = vec!["update-index", "--force-remove", "--"];
            args.extend(dirty.iter().map(String::as_str));
            self.index_git(root, &index, &args, deadline)?;
            let names: String = dirty
                .iter()
                .filter(|p| root.join(p).symlink_metadata().is_ok())
                .map(|p| format!("{p}\0"))
                .collect();
            if !names.is_empty() {
                let list = self.temporary.path().join("dirty");
                std::fs::write(&list, names).map_err(|e| e.to_string())?;
                self.index_git(
                    root,
                    &index,
                    &[
                        "-c",
                        "core.filemode=true",
                        "--literal-pathspecs",
                        "add",
                        "-f",
                        "--pathspec-from-file",
                        list.to_str().ok_or("non UTF-8 temporary path")?,
                        "--pathspec-file-nul",
                    ],
                    deadline,
                )?;
            }
            self.work.add(|c| {
                for name in &dirty {
                    if let Ok(m) = root.join(name).symlink_metadata() {
                        c.file_content_reads += 1;
                        c.bytes_hashed += m.len();
                    }
                }
            });
        }
        let others = self.index_git(
            root,
            &index,
            &["ls-files", "--others", "--exclude-standard", "-z"],
            deadline,
        )?;
        self.work.add(|c| {
            for name in others.split('\0').filter(|p| !p.is_empty()) {
                if let Ok(m) = root.join(name).symlink_metadata() {
                    c.file_content_reads += 1;
                    c.bytes_hashed += m.len();
                }
            }
        });
        self.index_git(
            root,
            &index,
            &[
                "-c",
                "core.filemode=true",
                "-c",
                "core.fsmonitor=false",
                "-c",
                "core.ignorestat=false",
                "add",
                "-A",
                "--",
                ".",
            ],
            deadline,
        )?;
        let tree = self.index_git(root, &index, &["write-tree"], deadline)?.trim().to_string();
        Ok((tree, indexed))
    }
}
pub(crate) fn tree_id(root: &Path, deadline: Option<Instant>) -> Result<(String, String), String> {
    Snapshot::new(root, deadline, std::rc::Rc::default())?.read(root, deadline)
}

fn tools(root: &Path, deadline: Option<Instant>) -> Result<String, String> {
    let (os, arch) = (std::env::consts::OS, std::env::consts::ARCH);
    let mac = cfg!(target_os = "macos");
    let commands = [
        (&["rustc", "-V"][..], false),
        (&["bun", "--version"][..], true),
        (if mac { &["sw_vers", "-productVersion"][..] } else { &["uname", "-r"][..] }, false),
    ];
    let mut versions = vec![os.into(), arch.into()];
    for (args, optional) in
        commands.into_iter().chain(mac.then_some((&["xcodebuild", "-version"][..], true)))
    {
        let version = capture(root, args, &[], deadline);
        if let Err(e) = &version {
            if !optional || crate::process::stopped(e) {
                return Err(e.clone());
            }
        }
        versions.push(version.unwrap_or_else(|_| "absent".into()).trim().to_string());
    }
    Ok(versions.join("\n"))
}
