//! Selected commands run in place, with receipts for the whole tree (LLP 1172.025 B1).
use crate::checks::{self, CheckReport};
use crate::owners::Owners;
use crate::process::{capture, shell, tail, Output};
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
    pub deny: Option<PathBuf>,
    /// Select every gate unit, whatever changed.
    pub all: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Verdict {
    pub schema: u32,
    pub passed: bool,
    pub wall_ms: u64,
    pub budget_ms: u64,
    pub base: String,
    pub tree: Option<String>,
    pub changed: Vec<String>,
    pub widened: Option<String>,
    pub passed_units: Vec<Pass>,
    pub failures: Vec<Finding>,
    pub not_started: Vec<Finding>,
    pub hourly: Vec<Finding>,
    pub checks: Option<CheckReport>,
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
    tree: String,
    command: String,
    wall_ms: u64,
}

/// One verdict, whatever fails. Revision checks and units both always run.
pub fn gate(options: &GateOptions) -> Verdict {
    let start = Instant::now();
    let mut verdict = Verdict {
        schema: 1,
        budget_ms: options.budget.as_millis() as u64,
        base: options.base.clone(),
        ..Verdict::default()
    };
    if let Err(reason) = run(options, start + options.budget, &mut verdict) {
        let command = format!("scripts/gate --base {}", options.base);
        verdict.failures.push(Finding { unit: "discovery".into(), command, reason });
    }
    if start.elapsed() >= options.budget
        && !verdict.failures.iter().any(|f| f.unit == "budget-exceeded")
    {
        verdict.failures.push(Finding {
            unit: "budget-exceeded".into(),
            command: "scripts/gate".into(),
            reason: "the whole run exceeded its budget; make its blocking set faster".into(),
        });
    }
    verdict.wall_ms = start.elapsed().as_millis() as u64;
    verdict.passed = verdict.failures.is_empty();
    verdict
}

fn run(options: &GateOptions, deadline: Instant, verdict: &mut Verdict) -> Result<(), String> {
    let root = options.root.canonicalize().map_err(|e| e.to_string())?;
    let before = tree_id(&root, Some(deadline))?;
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
    let range = format!("{}..HEAD", options.base);
    let (report, failures) = checks::for_gate(
        &root,
        &range,
        &options.deny,
        &options.cache,
        units.as_ref().ok(),
        Some(deadline),
    );
    verdict.checks = report;
    verdict.failures.extend(failures);
    if verdict.failures.iter().any(|f| f.reason.starts_with("interrupted")) {
        return Err("interrupted: no receipts kept; retry scripts/gate".into());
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
    let selection = units.select(&verdict.changed.iter().cloned().collect(), prose, options.all);
    verdict.widened = selection.widened;
    for (index, reason) in selection.hourly {
        verdict.hourly.push(finding(&units.units[index], reason));
    }
    let mut selected: Vec<&Unit> = selection.gate.iter().map(|&i| &units.units[i]).collect();
    if selected.is_empty() {
        return Ok(());
    }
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
    let tools = tools(&root, Some(deadline))?;
    let mut outcomes: BTreeMap<String, Option<String>> = BTreeMap::new();
    let mut receipts = Vec::new();
    let mut exhausted = false;
    let mut changed = false;
    for unit in selected {
        let command = text(unit);
        let key = digest([
            before.0.as_bytes(),
            before.1.as_bytes(),
            command.as_bytes(),
            tools.as_bytes(),
        ]);
        let receipt_path = options.cache.join("receipts").join(format!("{key}.json"));
        if changed || exhausted || Instant::now() >= deadline {
            exhausted |= Instant::now() >= deadline;
            verdict
                .not_started
                .push(finding(unit, "the tree changed or the budget ran out first".into()));
            continue;
        }
        if let Some(receipt) = read_json::<Receipt>(&receipt_path)? {
            if receipt.key != key || receipt.tree != before.0 {
                return Err(format!(
                    "{}: a receipt that does not match its key; remove it",
                    receipt_path.display()
                ));
            }
            verdict.passed_units.push(pass(unit, true, receipt.wall_ms));
            continue;
        }
        match outcomes.get(&key) {
            Some(None) => verdict.passed_units.push(pass(unit, true, 0)),
            Some(Some(command)) => verdict.failures.push(Finding {
                unit: unit.id.clone(),
                command: command.clone(),
                reason: "the same command failed above".into(),
            }),
            None => {
                let (output, step) =
                    execute(&root, unit.prepare.as_deref(), &unit.check, deadline)?;
                let refusal =
                    |reason| Finding { unit: unit.id.clone(), command: step.into(), reason };
                let wall_ms = output.elapsed_ms;
                let failure = if output.timed_out {
                    Some(format!("budget-exceeded: the process group was stopped; make the unit faster or declare an hourly suite with a blocking subset\n{}", tail(&output.log, 4000)))
                } else if !output.success {
                    Some(format!("command exited nonzero:\n{}", tail(&output.log, 12000)))
                } else {
                    None
                };
                exhausted = output.timed_out || Instant::now() >= deadline;
                if exhausted {
                    verdict.failures.push(refusal(failure.unwrap_or_else(|| {
                        "budget-exceeded: unit finished after the deadline".into()
                    })));
                    continue;
                }
                match tree_id(&root, Some(deadline)) {
                    Ok(after) if after == before => {}
                    after => {
                        changed = true;
                        let files = match after {
                            Ok(after) => [(&before.0, &after.0), (&before.1, &after.1)]
                                .iter()
                                .map(|(old, new)| {
                                    git(
                                        &root,
                                        &[
                                            "diff-tree",
                                            "-r",
                                            "--name-only",
                                            "--no-renames",
                                            old,
                                            new,
                                        ],
                                        Some(deadline),
                                    )
                                })
                                .collect::<Result<Vec<_>, _>>()?
                                .join("\n"),
                            Err(reason) => reason,
                        };
                        verdict.failures.push(Finding { unit: "tree-changed".into(), command: unit.check.clone(), reason: format!("a unit changed the tree or index, so no receipt is kept; commit or ignore: {files}") });
                        continue;
                    }
                }
                write_json(&timing(unit), &wall_ms)?;
                outcomes.insert(key.clone(), failure.as_ref().map(|_| step.to_string()));
                match failure {
                    Some(reason) => verdict.failures.push(refusal(reason)),
                    None => {
                        let tree = before.0.clone();
                        receipts.push((receipt_path, Receipt { key, tree, command, wall_ms }));
                        verdict.passed_units.push(pass(unit, false, wall_ms));
                    }
                }
            }
        }
    }
    if changed {
        return Ok(());
    }
    if Instant::now() >= deadline {
        return Err("budget-exceeded: no receipts kept after the deadline".into());
    }
    for (path, receipt) in receipts {
        write_json(&path, &receipt)?;
    }
    Ok(())
}

/// Runs prepare and check separately, each as written; shared by both lanes.
pub(crate) fn execute<'a>(
    root: &Path,
    prepare: Option<&'a str>,
    check: &'a str,
    deadline: Instant,
) -> Result<(Output, &'a str), String> {
    let mut elapsed = 0;
    for (step, command) in prepare.into_iter().map(|p| ("prepare", p)).chain([("check", check)]) {
        let mut output = shell(root, command, deadline)?;
        elapsed += output.elapsed_ms;
        output.elapsed_ms = elapsed;
        if !output.success || step == "check" {
            if !output.success {
                output.log = format!("{step}: {}", output.log);
            }
            return Ok((output, command));
        }
    }
    unreachable!()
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
/// included, written through a temporary copy of the index.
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
            format!(
                "{}: git update-index --no-assume-unchanged --no-skip-worktree -- {:?}",
                &p[2..],
                &p[2..]
            )
        })
        .collect();
    if !hidden.is_empty() {
        return Err(format!("index flags hide inputs; clear them: {}", hidden.join("; ")));
    }
    let indexed = git(root, &["write-tree"], deadline)
        .map_err(|e| format!("{e}; resolve the unmerged index and git add the resolved paths"))?;
    let index =
        git(root, &["rev-parse", "--path-format=absolute", "--git-path", "index"], deadline)?;
    let temporary = tempfile::tempdir().map_err(|e| e.to_string())?;
    let copy = temporary.path().join("index");
    match std::fs::copy(index, &copy) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            return Err(format!("copy the index: {e}"))
        }
        _ => {}
    }
    let env = [("GIT_INDEX_FILE", copy.as_path())];
    capture(root, &["git", "add", "-A", "--", "."], &env, deadline)?;
    Ok((capture(root, &["git", "write-tree"], &env, deadline)?.trim().to_string(), indexed))
}

fn tools(root: &Path, deadline: Option<Instant>) -> Result<String, String> {
    let rustc = capture(root, &["rustc", "-V"], &[], deadline)?;
    let bun = match capture(root, &["bun", "--version"], &[], deadline) {
        Err(e) if e.starts_with("budget-exceeded") || e.starts_with("interrupted") => {
            return Err(e)
        }
        result => result.unwrap_or_else(|_| "absent".into()),
    };
    let (os, arch) = (std::env::consts::OS, std::env::consts::ARCH);
    Ok(format!("{}\n{}\n{os}\n{arch}", rustc.trim(), bun.trim()))
}
