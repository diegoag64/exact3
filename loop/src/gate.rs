//! Selected commands run in place, with receipts for declared inputs (LLP 1172.025 B1).
use crate::checks::{self, CheckReport};
use crate::owners::Owners;
use crate::process::{capture, tail, Output};
use crate::tree::digest;
use crate::units::{Unit, Units};
use crate::{read_json, write_json};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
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
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Verdict {
    pub schema: u32,
    pub passed: bool,
    pub wall_ms: u64,
    pub budget_ms: u64,
    pub build_budget_ms: u64,
    pub base: String,
    pub tree: Option<String>,
    pub changed: Vec<String>,
    pub widened: Option<String>,
    pub exceptions: Vec<String>,
    pub passed_units: Vec<Pass>,
    pub failures: Vec<Finding>,
    pub not_started: Vec<Finding>,
    pub hourly: Vec<Finding>,
    pub skipped: Vec<Finding>,
    pub overhead_seconds: BTreeMap<String, f64>,
    pub checks: Option<CheckReport>,
    pub cost: Cost,
    pub unit_times: Vec<UnitTime>,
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
    gate_with(options, |root, command, budget| {
        let deadline = Instant::now().checked_add(budget);
        crate::process::shell_until(root, command, || deadline.is_some_and(|d| Instant::now() >= d))
    })
}

pub(crate) fn gate_with(
    options: &GateOptions,
    mut execute: impl FnMut(&Path, &str, Duration) -> Result<Output, String>,
) -> Verdict {
    let start = Instant::now();
    let mut verdict = Verdict {
        schema: 1,
        budget_ms: options.budget.as_millis() as u64,
        build_budget_ms: options.build_budget.as_millis() as u64,
        base: options.base.clone(),
        ..Verdict::default()
    };
    if let Err(reason) = run(options, &mut execute, &mut verdict) {
        let command = format!("scripts/gate --base {}", options.base);
        verdict.failures.push(Finding { unit: "discovery".into(), command, reason });
    }
    verdict.wall_ms = start.elapsed().as_millis() as u64;
    if verdict.cost.test_seconds * 1000.0 >= verdict.budget_ms as f64
        && !verdict.failures.iter().any(|f| f.unit == "budget-exceeded")
    {
        verdict.failures.push(Finding {
            unit: "budget-exceeded".into(),
            command: "scripts/gate".into(),
            reason:
                "budget-exceeded: the whole run exceeded its budget; make its blocking set faster"
                    .into(),
        });
    }
    for f in &mut verdict.failures {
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
) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(30);
    let start = Instant::now();
    let root = options.root.canonicalize().map_err(|e| e.to_string())?;
    let before = tree_id(&root, Some(deadline))?;
    verdict.overhead_seconds.insert("tree_id".into(), start.elapsed().as_secs_f64());
    let start = Instant::now();
    verdict.tree = Some(before.0.clone());
    let base = format!("{}^{{commit}}", options.base);
    let base = git(&root, &["rev-parse", "--verify", &base], Some(deadline))
        .map_err(|e| format!("{e}; pass an existing --base revision"))?;
    let diff = git(
        &root,
        &["diff-tree", "-r", "-z", "--name-only", "--no-renames", &base, &before.0],
        Some(deadline),
    )?;
    verdict.changed = diff.split('\0').filter(|p| !p.is_empty()).map(str::to_string).collect();
    let units = Units::load(&root, Some(deadline));
    verdict.overhead_seconds.insert("discovery".into(), start.elapsed().as_secs_f64());
    if let Ok(units) = &units {
        verdict.overhead_seconds.insert("cargo_metadata".into(), units.metadata_seconds);
    }
    let start = Instant::now();
    let range = format!("{}..HEAD", options.base);
    let (report, failures) = checks::for_gate(
        &root,
        &range,
        &options.deny,
        &options.cache,
        units.as_ref().ok(),
        Some(deadline),
    );
    verdict.overhead_seconds.insert("revision_checks".into(), start.elapsed().as_secs_f64());
    verdict.checks = report;
    verdict.failures.extend(failures);
    if verdict.failures.iter().any(|f| f.reason.starts_with("interrupted")) {
        return Err("interrupted: completed receipts remain; retry scripts/gate".into());
    }
    let units = units?;
    let owners = match std::fs::read_to_string(root.join("owners.toml")) {
        Ok(text) => Some(Owners::parse(&text)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("owners.toml: {e}")),
    };
    let prose = |path: &str| {
        let row = owners.as_ref().map(|o| o.row(path));
        path.ends_with(".md") || row.is_some_and(|r| r.is_ok_and(|r| r.prose))
    };
    let start = Instant::now();
    let inputs = crate::receipt::Inputs::load(&root, &before, deadline, &base)?;
    let controls = inputs.changed_readers(&units);
    verdict.overhead_seconds.insert("receipt_inputs".into(), start.elapsed().as_secs_f64());
    let selection = units.select(
        &verdict.changed.iter().cloned().collect(),
        prose,
        options.all,
        Some(&controls),
    );
    let mut budget = options.budget;
    if verdict.changed.iter().any(|p| crate::under(p, "loop"))
        && units.budget_sum(&selection.gate) > 30000
    {
        if let Some(e) = &units.exception {
            verdict.exceptions.push(e.name.clone());
            budget = budget.max(Duration::from_millis(e.budget_ms));
            verdict.budget_ms = budget.as_millis() as u64;
        }
    }
    verdict.widened = selection.widened;
    for (index, reason) in selection.hourly {
        let unit = &units.units[index];
        let missing = unit.missing(&root, deadline)?;
        if missing.is_empty() {
            verdict.hourly.push(finding(unit, reason));
        } else {
            verdict
                .skipped
                .push(finding(unit, format!("missing requirements: {}", missing.join(", "))));
        }
    }
    let mut selected: Vec<&Unit> = selection.gate.iter().map(|&i| &units.units[i]).collect();
    for directory in ["receipts", "timings"] {
        std::fs::create_dir_all(options.cache.join(directory)).map_err(|e| e.to_string())?;
    }
    let timing = |unit: &Unit| {
        let name = format!("{}.json", digest([text(unit).as_bytes()]));
        options.cache.join("timings").join(name)
    };
    let mut estimates = BTreeMap::new();
    for unit in &selected {
        estimates.insert(&unit.id, read_json::<u64>(&timing(unit))?.unwrap_or(0));
    }
    selected.sort_by_key(|u| (estimates[&u.id], u.id.clone()));
    let start = Instant::now();
    let tools = tools(&root, Some(deadline))?;
    verdict.overhead_seconds.insert("tools".into(), start.elapsed().as_secs_f64());
    let mut outcomes = BTreeMap::<String, (String, String)>::new();
    let mut completed = BTreeMap::new();
    let mut stopped: Option<String> = None;
    let mut changed = false;
    for unit in selected {
        let command = text(unit);
        let key = inputs.key(&units, unit, &command, &tools, &prose);
        let receipt_path = options.cache.join("receipts").join(format!("{key}.json"));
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
            write_json(&receipt_path, &Receipt { key, command, wall_ms })?;
            verdict.cost.units_reused += 1;
            verdict.passed_units.push(pass(unit, true, wall_ms));
            continue;
        }
        if let Some((command, reason)) = outcomes.get(&command) {
            verdict
                .failures
                .push(Finding { command: command.clone(), ..finding(unit, reason.clone()) });
            continue;
        }
        verdict.cost.units_run += 1;
        let build = build_command(&unit.check);
        let (build_before, test_before) = (verdict.cost.build_seconds, verdict.cost.test_seconds);
        let mut result = None;
        let mut unit_ms = 0;
        for (step, building) in unit
            .prepare
            .as_deref()
            .map(|s| (s, s.split(" && ").any(|part| build_command(part).is_some())))
            .into_iter()
            .chain(build.as_deref().map(|s| (s, true)))
            .chain((build.as_deref() != Some(&unit.check)).then_some((&*unit.check, false)))
        {
            let (limit, charged) = if building {
                (options.build_budget, &mut verdict.cost.build_seconds)
            } else {
                (budget, &mut verdict.cost.test_seconds)
            };
            let remaining = limit.saturating_sub(Duration::from_secs_f64(*charged));
            let output = if remaining.is_zero() {
                Err("budget-exceeded: no time to start a command".into())
            } else {
                execute(&root, step, remaining)
            };
            let output = crate::process::command_output(output);
            if let Ok(output) = &output {
                *charged += output.elapsed_ms as f64 / 1000.0;
                // Charge the reaped process tree's user + system time. Sleep and
                // waits are bounded only by the whole run's wall-time allowance.
                if !building {
                    unit_ms += output.cpu_ms;
                }
            }
            let success = output.as_ref().is_ok_and(|o| o.success);
            result = Some((output, step));
            if !success
                || unit_ms > unit.budget_ms.unwrap()
                || verdict.cost.test_seconds >= budget.as_secs_f64()
            {
                break;
            }
        }
        let (output, step) = result.unwrap();
        let build_seconds = verdict.cost.build_seconds - build_before;
        let test_seconds = verdict.cost.test_seconds - test_before;
        verdict.unit_times.push(UnitTime {
            unit: unit.id.clone(),
            build_seconds,
            test_seconds,
            measured_ms: unit_ms,
        });
        let wall_ms = ((build_seconds + test_seconds) * 1000.0) as u64;
        let output = match output {
            Ok(output) => output,
            Err(reason) => {
                verdict
                    .failures
                    .push(Finding { command: step.into(), ..finding(unit, reason.clone()) });
                stopped = Some(reason);
                continue;
            }
        };
        let unit_over = unit_ms > unit.budget_ms.unwrap();
        let failure = if unit_over {
            Some(format!("unit-budget-exceeded: observed {unit_ms} ms processor time; measured {} ms; budget {} ms; reduce this unit or split its hourly suite; re-measure: scripts/gate --all --remeasure '{}' --budget-ms 3600000\n{}", unit.measured_ms.unwrap_or(unit.budget_ms.unwrap()), unit.budget_ms.unwrap(), unit.id, tail(&output.log, 12000)))
        } else if output.timed_out {
            Some(format!("budget-exceeded: the command exhausted its budget; reduce this step or declare an hourly suite with a blocking subset\n{}", tail(&output.log, 12000)))
        } else if !output.success {
            Some(format!("unit-failed: command exited nonzero:\n{}", tail(&output.log, 12000)))
        } else if verdict.cost.test_seconds >= budget.as_secs_f64() {
            Some(
                "budget-exceeded: the command exhausted its budget; reduce the blocking set".into(),
            )
        } else {
            None
        };
        if let Some(reason) = &failure {
            outcomes.insert(command.clone(), (step.to_string(), reason.clone()));
            verdict
                .failures
                .push(Finding { command: step.into(), ..finding(unit, reason.clone()) });
        }
        if (output.timed_out && !unit_over) || verdict.cost.test_seconds >= budget.as_secs_f64() {
            stopped = failure.clone();
        }
        // Verification must finish even after a timeout, to retain earlier true passes.
        changed = !unchanged(&root, &before, &unit.check, verdict)?;
        if changed {
            continue;
        }
        write_json(&timing(unit), &((test_seconds * 1000.0) as u64))?;
        if failure.is_none() {
            completed.insert(command.clone(), wall_ms);
            write_json(&receipt_path, &Receipt { key, command, wall_ms })?;
            verdict.passed_units.push(pass(unit, false, wall_ms));
        }
    }
    if !changed {
        unchanged(&root, &before, "scripts/gate", verdict)?;
    }
    Ok(())
}

fn unchanged(
    root: &Path,
    before: &(String, String),
    command: &str,
    verdict: &mut Verdict,
) -> Result<bool, String> {
    let start = Instant::now();
    let deadline = Some(start + Duration::from_secs(30));
    let after = tree_id(root, deadline)?;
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
    if cargo
        .split_whitespace()
        .any(|w| matches!(w, "--doc" | "--no-run" | "--help" | "-h" | "--list"))
    {
        return None;
    }
    Some(format!("{} --no-run", cargo.trim()))
}

fn text(unit: &Unit) -> String {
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

fn git(root: &Path, args: &[&str], deadline: Option<Instant>) -> Result<String, String> {
    let args: Vec<&str> = ["git"].iter().chain(args).copied().collect();
    Ok(capture(root, &args, &[], deadline)?.trim().to_string())
}

/// The Git tree of the working tree as it is, untracked unignored files
/// included, written through an empty temporary index.
pub(crate) fn tree_id(root: &Path, deadline: Option<Instant>) -> Result<(String, String), String> {
    if git(
        root,
        &["config", "--bool", "--default=false", "--get", "core.sparseCheckout"],
        deadline,
    )? == "true"
    {
        return Err("sparse checkout hides inputs; run git sparse-checkout disable".into());
    }
    let flags = git(root, &["ls-files", "-v", "-z"], deadline)?;
    let hidden: Vec<_> = flags
        .split('\0')
        .filter(|p| p.as_bytes().first().is_some_and(|b| b.is_ascii_lowercase() || *b == b'S'))
        .map(|p| {
            let path = &p[2..];
            format!("{path}: git update-index --no-assume-unchanged --no-skip-worktree -- {path:?}")
        })
        .collect();
    if !hidden.is_empty() {
        return Err(format!("index flags hide inputs; clear them: {}", hidden.join("; ")));
    }
    let indexed = git(root, &["write-tree"], deadline)
        .map_err(|e| format!("{e}; resolve the unmerged index and git add the resolved paths"))?;
    let temporary = tempfile::tempdir().map_err(|e| e.to_string())?;
    let index = temporary.path().join("index");
    let env = [("GIT_INDEX_FILE", index.as_path())];
    capture(root, &["git", "read-tree", "--empty"], &env, deadline)?;
    // Seed only tracked names, never stat data; ignored tracked inputs still belong.
    capture(root, &["git", "ls-files", "-z", "--cached"], &[], deadline).and_then(|names| {
        let list = temporary.path().join("paths");
        let names: String = names
            .split('\0')
            .filter(|n| !n.is_empty() && root.join(n).symlink_metadata().is_ok())
            .map(|n| format!("{n}\0"))
            .collect();
        if names.is_empty() {
            return Ok(String::new());
        }
        std::fs::write(&list, names).map_err(|e| e.to_string())?;
        let list = list.to_str().ok_or("non UTF-8 temporary path")?;
        capture(
            root,
            &[
                "git",
                "--literal-pathspecs",
                "add",
                "-f",
                "--pathspec-from-file",
                list,
                "--pathspec-file-nul",
            ],
            &env,
            deadline,
        )
    })?;
    capture(root, &["git", "add", "-A", "--", "."], &env, deadline)?;
    Ok((capture(root, &["git", "write-tree"], &env, deadline)?.trim().to_string(), indexed))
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
            if !optional || e.starts_with("budget-exceeded") || e.starts_with("interrupted") {
                return Err(e.clone());
            }
        }
        versions.push(version.unwrap_or_else(|_| "absent".into()).trim().to_string());
    }
    Ok(versions.join("\n"))
}
