//! Squashed three-way integration under a single-writer lease (LLP 1172.025 B1, B5).
use crate::gate::{BudgetMiss, Cost};
use crate::lease::Lease;
use crate::owners::Owners;
use crate::process::capture;
use crate::tree::digest;
use crate::{write_json, Finding, GateOptions, GateReport};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use std::{collections::BTreeMap, fs};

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
    #[serde(default)]
    pub phase_seconds: std::collections::BTreeMap<String, f64>,
    pub landed: Option<String>,
    pub qualification: Option<String>,
    pub failures: Vec<Finding>,
    pub authorized_rows: Vec<String>,
    pub budget_misses: Vec<BudgetMiss>,
    /// The gate on the integrated tree, its revision checks included.
    pub gate: Option<GateReport>,
    pub cost: Cost,
}

pub fn submit(options: &SubmitOptions) -> QueueVerdict {
    submit_with(options, crate::gate::integrated_gate)
}

fn submit_with(
    options: &SubmitOptions,
    mut run_gate: impl FnMut(&GateOptions, &str) -> GateReport,
) -> QueueVerdict {
    let started = Instant::now();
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
    verdict.wall_ms = started.elapsed().as_millis() as u64;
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
    run_gate: &mut impl FnMut(&GateOptions, &str) -> GateReport,
) -> Result<(), String> {
    let start = Instant::now();
    if options.message.trim().is_empty() || options.owner.trim().is_empty() {
        return Err("submit needs a nonempty --message and --owner (or a lane branch name)".into());
    }
    if options.owner_override.as_ref().is_some_and(|r| r.trim().is_empty()) {
        return Err("--owner-override needs a reason".into());
    }
    crate::checks::submission_message(&options.message, options.deny.as_deref())?;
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
    let phase = Instant::now();
    let paths = changed_paths(&root, &base, &submitted)?;
    if paths.is_empty() {
        return Err("submission changes no paths; submit a branch with a change".into());
    }
    // Read main's attributes even if the caller edits or removes its copy.
    let tree = capture(
        &root,
        &["git", "merge-tree", "--write-tree", &main, &submitted],
        &[("GIT_ATTR_SOURCE", Path::new(&main))],
        None,
    )
    .map(|s| s.trim_end().to_string())
    .map_err(|e| {
        format!("merge-conflict: resolve the named paths on the submission and resubmit: {e}")
    })?;
    check_union(&root, &paths, [&base, &main, &submitted, &tree])?;
    use crate::{hourly::timings, pieces};
    if paths.iter().any(|p| p == timings::FILE) {
        timings::Timings::parse(&revision_text(&root, &tree, timings::FILE)?, || {})?;
    }
    if paths.iter().any(|p| p == pieces::REPLAY) {
        pieces::replay_bounds(&revision_text(&root, &tree, pieces::REPLAY)?)?;
    }
    verdict.phase_seconds.insert("merge".into(), phase.elapsed().as_secs_f64());
    let phase = Instant::now();
    let paths = changed_paths(&root, &main, &tree)?;
    let revisions = [main.as_str(), tree.as_str()];
    let [before, after] = revisions.map(|r| git(&root, &["show", &format!("{r}:owners.toml")]));
    let (owners, merged) = (Owners::parse(&before?)?, Owners::parse(&after?)?);
    let packages = paths
        .iter()
        .any(|p| crate::units::file_unit(p).is_some())
        .then(|| revisions.map(|r| revision_packages(&root, r)));
    let packages = packages.map(|[a, b]| Ok::<_, String>([a?, b?])).transpose()?;
    let mut denied = Vec::new();
    for path in &paths {
        let read = |revision| revision_text(&root, revision, path);
        let [before, after] = if owners.shared_file(path) {
            [read(&main)?, read(&tree)?]
        } else {
            Default::default()
        };
        let owner_rows = owners.authorize(
            path,
            [&before, &after],
            &merged,
            || read(&submitted),
            |name, old| packages.as_ref()?[usize::from(!old)].get(name)?.clone(),
        )?;
        for (row, owner) in owner_rows {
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
    verdict.phase_seconds.insert("authorization".into(), phase.elapsed().as_secs_f64());
    let candidate = git(
        &root,
        &["-c", "commit.gpgsign=false", "commit-tree", &tree, "-p", &main, "-m", &options.message],
    )?;
    let phase = Instant::now();
    let view = integration(&root, &common, &options.cache, &candidate)?;
    verdict.phase_seconds.insert("integration".into(), phase.elapsed().as_secs_f64());
    // The revision checks run inside the gate and cover the squash message.
    let gate_options = GateOptions {
        root: view.clone(),
        base: main.clone(),
        cache: options.cache.clone(),
        build_budget: Duration::from_secs(1200),
        budget: Duration::from_secs(30),
        deny: options.deny.clone(),
        all: false,
        remeasure: None,
        build_files: crate::gate::BUILD_FILES,
    };
    let phase = Instant::now();
    let report = run_gate(&gate_options, &submitted);
    let result = &report.verdict;
    verdict.phase_seconds.insert("gate".into(), phase.elapsed().as_secs_f64());
    verdict.budget_misses = result.budget_misses.clone();
    let unchecked = result.checks.as_ref().map_or(Vec::new(), |c| c.unchecked.clone());
    let passed = result.passed && unchecked.is_empty();
    verdict.cost = result.cost.clone();
    verdict.gate = Some(report);
    if !passed {
        return Err(if unchecked.is_empty() {
            "check-failed: the integrated gate failed; run the reproducing commands in gate.failures and resubmit"
                .into()
        } else {
            format!("check-failed: privacy categories were unchecked ({}); configure the external deny-list and resubmit", unchecked.join(", "))
        });
    }
    let gate = verdict.gate.as_ref().unwrap();
    for (kind, actual) in [
        ("worktree", gate.verdict.tree.as_deref().unwrap_or_default()),
        ("index", gate.index.as_str()),
    ] {
        if actual != tree {
            let deadline = Some(Instant::now() + Duration::from_secs(30));
            let paths = crate::gate::tree_difference(&view, &tree, actual, deadline);
            return Err(format!("integration-tree-mismatch: verified {kind} tree {actual} differs from merge tree {tree}; remove or commit the differing inputs: {paths}"));
        }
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
        "host_os": std::env::consts::OS,
        "host_arch": std::env::consts::ARCH, "scope": "default-features/current-host",
        "gate": verdict.gate, "cost": verdict.cost, "phase_seconds": verdict.phase_seconds, "wall_ms": start.elapsed().as_millis() as u64,
    });
    write_json(&record_path, &record)?;
    // Updating main is the last fallible action; a concurrent move bounces.
    let phase = Instant::now();
    if let Err(error) = git(&root, &["update-ref", "refs/heads/main", &candidate, &main]) {
        let _ = fs::remove_file(&record_path);
        return Err(error);
    }
    verdict.phase_seconds.insert("ref_update".into(), phase.elapsed().as_secs_f64());
    verdict.qualification = Some(record_path.to_string_lossy().into());
    verdict.landed = Some(candidate);
    verdict.wall_ms = start.elapsed().as_millis() as u64;
    Ok(())
}

fn changed_paths(root: &Path, before: &str, after: &str) -> Result<Vec<String>, String> {
    let output = git(root, &["diff", "--name-only", "--no-renames", "-z", before, after, "--"])?;
    Ok(output.split_terminator('\0').map(str::to_string).collect())
}

fn check_union(root: &Path, paths: &[String], revisions: [&str; 4]) -> Result<(), String> {
    let mut args = vec!["check-attr", "--source", revisions[1], "-z", "merge", "--"];
    args.extend(paths.iter().map(String::as_str));
    let attributes = git(root, &args)?;
    let mut fields = attributes.split_terminator('\0');
    while let (Some(path), Some(_), Some(driver)) = (fields.next(), fields.next(), fields.next()) {
        if driver == "union" {
            let [base, main, submitted, output] = revisions.map(|r| revision_text(root, r, path));
            check_union_lines(&base?, &main?, &submitted?, &output?).map_err(|reason| {
                format!("merge-conflict: {path}: {reason}; repeat the edit atop main")
            })?;
        }
    }
    Ok(())
}

fn check_union_lines(base: &str, main: &str, submitted: &str, output: &str) -> Result<(), String> {
    let concurrent = base != main && base != submitted;
    for (reason, old, new, required) in [
        ("main changes base lines", base, main, concurrent),
        ("submission changes base lines", base, submitted, concurrent),
        ("loses main lines", main, output, main != base || submitted == base),
        ("loses submission lines", submitted, output, submitted != base),
    ] {
        let mut remaining = new.split_inclusive('\n');
        let old = if required { old } else { "" };
        for (index, line) in old.split_inclusive('\n').enumerate() {
            if !remaining.any(|candidate| candidate == line) {
                return Err(format!("{reason}: line {} {line:?}", index + 1));
            }
        }
    }
    let mut counts = BTreeMap::<_, i64>::new();
    for (text, delta) in [(main, 1), (submitted, 1), (base, -1), (output, -1)] {
        for line in text.split_inclusive('\n') {
            *counts.entry(line).or_default() += delta;
        }
    }
    if let Some((line, delta)) = counts.into_iter().find(|(_, count)| *count != 0) {
        return Err(format!("changes line counts by {delta} for {line:?}"));
    }
    Ok(())
}

fn revision_text(root: &Path, revision: &str, path: &str) -> Result<String, String> {
    if git(root, &["ls-tree", revision, "--", path])?.is_empty() {
        return Ok(String::new());
    }
    capture(root, &["git", "show", &format!("{revision}:{path}")], &[], None)
}

type PackageDirectories = BTreeMap<String, Option<String>>;

/// Package directories come from the manifests in the authorized revision.
fn revision_packages(root: &Path, revision: &str) -> Result<PackageDirectories, String> {
    let mut packages = PackageDirectories::new();
    let listing = git(root, &["ls-tree", "-r", "--name-only", "-z", revision])?;
    for file in
        listing.split_terminator('\0').filter(|p| *p == "Cargo.toml" || p.ends_with("/Cargo.toml"))
    {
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
/// its build state stays warm; each submission checks out the candidate once.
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
