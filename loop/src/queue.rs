//! Squashed three-way integration under a single-writer lease (LLP 1172.025 B1, B5).
use crate::gate::Cost;
use crate::lease::Lease;
use crate::owners::Owners;
use crate::process::capture;
use crate::tree::digest;
use crate::{gate, read_json, write_json, Finding, GateOptions, Verdict};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub struct SubmitOptions {
    pub root: PathBuf,
    pub branch: String,
    pub message: String,
    pub owner: String,
    pub owner_override: Option<String>,
    pub cache: PathBuf,
    pub deny: Option<PathBuf>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct QueueVerdict {
    pub schema: u32,
    pub passed: bool,
    #[serde(default)]
    pub wall_ms: u64,
    pub landed: Option<String>,
    pub qualification: Option<String>,
    pub failures: Vec<Finding>,
    pub authorized_rows: Vec<String>,
    pub budget_misses: Vec<BudgetMiss>,
    pub findings: Vec<Finding>,
    /// The gate on the integrated tree, its revision checks included.
    pub gate: Option<Verdict>,
    pub cost: Cost,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct BudgetMiss {
    unit: String,
    identity: String,
    over_ms: u64,
}

pub fn submit(options: &SubmitOptions) -> QueueVerdict {
    submit_with(options, gate)
}

fn submit_with(
    options: &SubmitOptions,
    mut run_gate: impl FnMut(&GateOptions) -> Verdict,
) -> QueueVerdict {
    let mut verdict = QueueVerdict { schema: 1, ..QueueVerdict::default() };
    if let Err(reason) = integrate(options, &mut verdict, &mut run_gate) {
        verdict.failures.push(Finding {
            unit: "queue".into(),
            command: format!(
                "scripts/queue submit {} --owner {} --message-file <message>",
                options.branch, options.owner
            ),
            reason: if reason.starts_with("ownership:") || reason.starts_with("merge-conflict:") {
                reason
            } else {
                format!("check-failed: {reason}")
            },
        });
    }
    verdict.passed = verdict.landed.is_some();
    verdict
}

fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    let command: Vec<_> = std::iter::once("git").chain(args.iter().copied()).collect();
    capture(root, &command, &[], None).map(|s| s.trim_end().to_string())
}

fn integrate(
    options: &SubmitOptions,
    verdict: &mut QueueVerdict,
    run_gate: &mut impl FnMut(&GateOptions) -> Verdict,
) -> Result<(), String> {
    let start = Instant::now();
    if options.message.trim().is_empty() || options.owner.trim().is_empty() {
        return Err("submit needs a nonempty --message and --owner (or a lane branch name)".into());
    }
    if options.owner_override.as_ref().is_some_and(|r| r.trim().is_empty()) {
        return Err("--owner-override needs a reason".into());
    }
    let root = options.root.canonicalize().map_err(|e| e.to_string())?;
    let common =
        PathBuf::from(git(&root, &["rev-parse", "--path-format=absolute", "--git-common-dir"])?);
    let lease = Lease::acquire(&common.join("exact3-queue.lock"), Duration::from_secs(1320))?;
    let main = git(&root, &["rev-parse", "--verify", "refs/heads/main^{commit}"])?;
    // Updating a checked-out branch would leave its index and files behind its ref.
    let worktrees = git(&root, &["worktree", "list", "--porcelain"])?;
    if worktrees.lines().any(|line| line == "branch refs/heads/main") {
        return Err("main is checked out; detach that checkout before submitting so its files cannot lag the ref".into());
    }
    git(&root, &["check-ref-format", &format!("refs/heads/{}", options.branch)])?;
    let submitted = git(
        &root,
        &["rev-parse", "--verify", &format!("refs/heads/{}^{{commit}}", options.branch)],
    )?;
    let base = git(&root, &["merge-base", &main, &submitted])?;
    let changed =
        git(&root, &["diff", "--name-only", "--no-renames", "-z", &base, &submitted, "--"])?;
    let paths: Vec<String> =
        changed.split('\0').filter(|p| !p.is_empty()).map(str::to_string).collect();
    if paths.is_empty() {
        return Err("submission changes no paths; submit a branch with a change".into());
    }
    let owners = Owners::parse(&git(&root, &["show", &format!("{main}:owners.toml")])?)?;
    let packages = if paths.iter().any(|p| owners.shared_file(p)) {
        Some((revision_packages(&root, &base)?, revision_packages(&root, &submitted)?))
    } else {
        None
    };
    let mut denied = Vec::new();
    for path in &paths {
        let contents = |revision: &str| -> Result<String, String> {
            if !owners.shared_file(path)
                || git(&root, &["ls-tree", revision, "--", path])?.is_empty()
            {
                Ok(String::new())
            } else {
                capture(&root, &["git", "show", &format!("{revision}:{path}")], &[], None)
            }
        };
        for (row, owner) in
            owners.authorize(path, &contents(&base)?, &contents(&submitted)?, |name, old| {
                let maps = packages.as_ref()?;
                (if old { &maps.0 } else { &maps.1 }).get(name)?.clone()
            })?
        {
            if owner == options.owner {
                verdict.authorized_rows.push(row);
            } else {
                denied.push(format!("{row}, submission owner is {}", options.owner));
            }
        }
    }
    if !denied.is_empty() && options.owner_override.is_none() {
        return Err(format!(
            "ownership: {}; ask the row's owner to submit, or provide --owner-override with a reason",
            denied.join("; ")
        ));
    }
    let view = integration(&root, &common, &options.cache, &main)?;
    let tree = git(&root, &["merge-tree", "--write-tree", &main, &submitted]).map_err(|e| {
        format!("merge-conflict: resolve the named paths on the submission and resubmit: {e}")
    })?;
    let candidate = git(
        &view,
        &["-c", "commit.gpgsign=false", "commit-tree", &tree, "-p", &main, "-m", &options.message],
    )?;
    git(&view, &["-c", "core.hooksPath=/dev/null", "reset", "--hard", &candidate])?;
    // The revision checks run inside the gate and cover the squash message.
    let mut gate_options = GateOptions {
        root: view.clone(),
        base: main.clone(),
        cache: options.cache.clone(),
        build_budget: Duration::from_secs(1200),
        budget: Duration::from_secs(30),
        deny: options.deny.clone(),
        all: false,
        remeasure: None,
    };
    let mut result = run_gate(&gate_options);
    if !result.failures.is_empty()
        && result.failures.iter().all(|f| f.reason.starts_with("budget-exceeded:"))
    {
        let first = result;
        gate_options.budget = Duration::MAX;
        result = run_gate(&gate_options);
        if result.tree != first.tree {
            return Err("check-failed: retry changed the integrated tree; resubmit".into());
        }
        if let Some(failure) = first.failures.iter().find(|f| f.unit != "budget-exceeded") {
            let units = crate::units::Units::load(&view, None)?;
            let unit = units.units.iter().find(|u| u.id == failure.unit).ok_or_else(|| {
                format!("budget unit {} no longer resolves; resubmit", failure.unit)
            })?;
            let identity = serde_json::to_string(&(&unit.package, &unit.check)).unwrap();
            let mut prior_misses = 0;
            for revision in git(&root, &["rev-list", &main])?.lines() {
                if let Some(record) = read_json::<serde_json::Value>(
                    &options.cache.join("qualifications").join(format!("{revision}.json")),
                )? {
                    prior_misses += usize::from(
                        record["budget_misses"]
                            .as_array()
                            .is_some_and(|rows| rows.iter().any(|m| m["identity"] == identity)),
                    );
                }
            }
            let interrupted = first.unit_times.last().map_or(0.0, |t| t.test_seconds);
            let required_ms = ((first.cost.test_seconds - interrupted + result.cost.test_seconds)
                * 1000.0) as u64;
            verdict.budget_misses.push(BudgetMiss {
                unit: failure.unit.clone(),
                identity,
                over_ms: required_ms
                    .max((first.cost.test_seconds * 1000.0) as u64)
                    .saturating_sub(first.budget_ms),
            });
            if prior_misses > 0 {
                verdict.findings.push(Finding { unit: failure.unit.clone(), command: failure.command.clone(), reason: "repeated-budget-miss: this blocking unit missed its budget before; reduce its blocking subset".into() });
            }
        }
        result.cost.build_seconds += first.cost.build_seconds;
        result.cost.test_seconds += first.cost.test_seconds;
        result.cost.units_run += first.cost.units_run;
        result.cost.units_reused += first.cost.units_reused;
    }
    let unchecked = result.checks.as_ref().map_or(Vec::new(), |c| c.unchecked.clone());
    let passed = result.passed && unchecked.is_empty();
    verdict.cost = result.cost.clone();
    verdict.gate = Some(result);
    if !passed {
        return Err(if unchecked.is_empty() {
            "check-failed: the integrated gate failed; run the reproducing commands in gate.failures and resubmit"
                .into()
        } else {
            format!("check-failed: privacy categories were unchecked ({}); configure the external deny-list and resubmit", unchecked.join(", "))
        });
    }
    lease.check()?;
    let records = options.cache.join("qualifications");
    fs::create_dir_all(&records).map_err(|e| e.to_string())?;
    let record_path = records.join(format!("{candidate}.json"));
    let record = serde_json::json!({
        "schema": 1, "revision": candidate, "parent": main,
        "submitted": submitted, "owner": options.owner,
        "owner_override": options.owner_override, "overridden_rows": denied,
        "authorized_rows": verdict.authorized_rows, "budget_misses": verdict.budget_misses,
        "findings": verdict.findings, "host_os": std::env::consts::OS,
        "host_arch": std::env::consts::ARCH, "scope": "default-features/current-host",
        "gate": verdict.gate, "cost": verdict.cost, "wall_ms": start.elapsed().as_millis() as u64,
    });
    write_json(&record_path, &record)?;
    // Updating main is the last fallible action; a concurrent move bounces.
    if let Err(error) = git(&root, &["update-ref", "refs/heads/main", &candidate, &main]) {
        let _ = fs::remove_file(&record_path);
        return Err(error);
    }
    verdict.qualification = Some(record_path.to_string_lossy().into());
    verdict.landed = Some(candidate);
    verdict.wall_ms = start.elapsed().as_millis() as u64;
    Ok(())
}

/// Package directories are read from committed manifests, never the caller's files.
fn revision_packages(
    root: &Path,
    revision: &str,
) -> Result<std::collections::BTreeMap<String, Option<String>>, String> {
    let mut packages = std::collections::BTreeMap::new();
    for file in git(root, &["ls-tree", "-r", "--name-only", "-z", revision])?.split('\0') {
        if file != "Cargo.toml" && !file.ends_with("/Cargo.toml") {
            continue;
        }
        let text = git(root, &["show", &format!("{revision}:{file}")])?;
        let table: toml::Value =
            toml::from_str(&text).map_err(|e| format!("{revision}:{file}: {e}"))?;
        if let Some(name) =
            table.get("package").and_then(|p| p.get("name")).and_then(|n| n.as_str())
        {
            let directory = file.strip_suffix("/Cargo.toml").unwrap_or(".").to_string();
            packages.entry(name.to_string()).and_modify(|p| *p = None).or_insert(Some(directory));
        }
    }
    Ok(packages)
}

/// The integration worktree persists in the cache, one per repository, so
/// its build state stays warm; each submission resets it to main.
fn integration(root: &Path, common: &Path, cache: &Path, main: &str) -> Result<PathBuf, String> {
    let path = cache
        .join("queue")
        .join(&digest([common.to_string_lossy().as_bytes()])[..16])
        .join("integration");
    let hooks = ["-c", "core.hooksPath=/dev/null"];
    if path.join(".git").exists() {
        git(&path, &[hooks[0], hooks[1], "checkout", "--detach", "-f", main])?;
        git(&path, &["clean", "-ffdq"])?;
    } else {
        git(root, &["worktree", "prune"])?;
        if path.exists() {
            fs::remove_dir_all(&path).map_err(|e| e.to_string())?;
        }
        fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
        let target = path.to_str().ok_or("non UTF-8 worktree path")?;
        git(root, &[hooks[0], hooks[1], "worktree", "add", "--detach", target, main])?;
    }
    Ok(path)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
#[path = "queue/merge_tests.rs"]
mod merge_cases;

#[cfg(test)]
#[path = "queue/owner_coverage_tests.rs"]
mod owner_coverage;
