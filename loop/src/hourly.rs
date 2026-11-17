//! Workspace and unit checks run in place, after warming, under declared resources.
mod artifacts;
mod schedule;
use crate::gate::tree_id;
use crate::process::{capture, shell, tail, Output};
use crate::units::Units;
use crate::write_json;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[cfg(debug_assertions)]
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DispatchWork {
    pub artifact_runs: u64,
    pub build_requests: u64,
    pub source_inventories: u64,
    pub shared_builds: u64,
    pub denied_builds: u64,
    pub artifact_write_overlaps: u64,
    pub scheduler_visits: u64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Record {
    #[cfg(debug_assertions)]
    #[serde(default)]
    pub dispatch_work: DispatchWork,
    pub schema: u32,
    pub passed: bool,
    pub status: String,
    pub not_started: Vec<String>,
    pub revision: String,
    pub tree: String,
    pub host_os: String,
    pub host_arch: String,
    pub passed_count: usize,
    pub failed_count: usize,
    pub skipped_count: usize,
    /// Red rows awaiting a named event, counted neither passed nor failed.
    #[serde(default)]
    pub awaited_count: usize,
    #[serde(default)]
    pub awaited: Vec<AwaitedRow>,
    pub commands: Vec<Command>,
    #[serde(default)]
    pub makespan_seconds: f64,
    #[serde(default)]
    pub processor_seconds: f64,
    #[serde(default)]
    pub quiet_seconds: f64,
    #[serde(default)]
    pub load_before: String,
    #[serde(default)]
    pub load_after: String,
    #[serde(default)]
    pub workers: usize,
    #[serde(default)]
    pub test_threads: usize,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AwaitedRow {
    pub command: String,
    #[serde(flatten)]
    pub awaited: crate::units::Awaited,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Command {
    #[cfg(debug_assertions)]
    #[serde(default)]
    pub dispatch_work: DispatchWork,
    /// The units that declare this command; empty for the workspace commands.
    pub units: Vec<String>,
    pub command: String,
    pub exit_code: Option<i32>,
    pub status: String,
    pub seconds: f64,
    #[serde(default)]
    pub start_offset_seconds: f64,
    #[serde(default)]
    pub worker: usize,
    #[serde(default)]
    pub processor_seconds: f64,
    pub log_tail: Option<String>,
    pub readings_ms: Vec<u64>,
    #[serde(default)]
    pub budget_judged: bool,
    #[serde(default)]
    pub execution: String,
    #[serde(default)]
    pub build_seconds: f64,
    #[cfg(debug_assertions)]
    #[serde(default)]
    pub test_cases: u64,
}

const WORKSPACE: [&str; 3] = [
    "cargo test --workspace --no-fail-fast",
    "cargo clippy --workspace --all-targets --keep-going -- -D warnings",
    "cargo fmt --all -- --check",
];

/// Runs everything and writes the record to `cache/hourly/<revision>.json`.
pub fn hourly(
    root: &std::path::Path,
    cache: &std::path::Path,
) -> Result<(Record, PathBuf), String> {
    let workers =
        setting("EXACT_HOURLY_WORKERS", || worker_count(std::thread::available_parallelism()))?;
    let test_threads = setting("EXACT_HOURLY_TEST_THREADS", || {
        setting("RUST_TEST_THREADS", || worker_count(std::thread::available_parallelism()))
    })?;
    hourly_run(root, cache, workers, test_threads, |root, units, commands, start| {
        parallel(root, units, commands, start, workers, test_threads)
    })
}

fn worker_count(count: std::io::Result<std::num::NonZeroUsize>) -> Result<usize, String> {
    count.map(usize::from).map_err(|e| {
        format!("processor-count: {e}; allow host processor queries and retry scripts/hourly")
    })
}

#[cfg(test)]
pub(crate) fn hourly_with(
    root: &std::path::Path,
    cache: &std::path::Path,
    mut execute: impl FnMut(&std::path::Path, &str, Instant) -> Result<Output, String>,
) -> Result<(Record, PathBuf), String> {
    hourly_run(root, cache, 1, 1, |root, units, commands, start| {
        let deadline = start + Duration::from_secs(365 * 24 * 3600);
        for command in commands {
            command.start_offset_seconds = start.elapsed().as_secs_f64();
            let unit = unit_for(units, command);
            if run_one(root, command, unit, deadline, true, false, &mut execute) {
                return true;
            }
        }
        false
    })
}

fn hourly_run(
    root: &std::path::Path,
    cache: &std::path::Path,
    workers: usize,
    test_threads: usize,
    run: impl FnOnce(&std::path::Path, &Units, &mut [Command], Instant) -> bool,
) -> Result<(Record, PathBuf), String> {
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    let revision = capture(&root, &["git", "rev-parse", "HEAD"], &[], None)?.trim().to_string();
    let (tree, _) = tree_id(&root, None)?;
    let units = Units::load(&root, None)?;
    crate::gate::deps_files(&units.build, crate::BUILD_FILES)?;
    let mut commands: Vec<Command> = WORKSPACE
        .iter()
        .map(|c| Command { units: Vec::new(), command: c.to_string(), ..Command::default() })
        .collect();
    for unit in &units.units {
        let command = crate::gate::text(unit);
        let same = |c: &&mut Command| {
            let prior = units.units.iter().find(|u| c.units.contains(&u.id));
            c.command == command
                && prior.map_or(
                    unit.requires.is_empty()
                        && unit.unavailable_exit.is_none()
                        && unit.awaited.is_none(),
                    |p| {
                        p.requires == unit.requires
                            && p.unavailable_exit == unit.unavailable_exit
                            && p.awaited == unit.awaited
                    },
                )
        };
        if let Some(existing) = commands.iter_mut().find(same) {
            existing.units.push(unit.id.clone());
        } else {
            commands.push(Command { units: vec![unit.id.clone()], command, ..Command::default() });
        }
    }
    let start = Instant::now();
    let load_before = capture(&root, &["uptime"], &[], None)?.trim().to_string();
    for command in &mut commands {
        command.status = "not_started".into();
    }
    let interrupted = run(&root, &units, &mut commands, start);
    let makespan_seconds = start.elapsed().as_secs_f64();
    let load_after = capture(&root, &["uptime"], &[], None)?.trim().to_string();
    let awaited_rows: Vec<_> = commands
        .iter()
        .filter(|c| c.status == "awaited")
        .filter_map(|c| {
            let awaited = units.units.iter().find(|u| c.units.contains(&u.id))?.awaited.clone()?;
            Some(AwaitedRow { command: c.command.clone(), awaited })
        })
        .collect();
    let record = Record {
        #[cfg(debug_assertions)]
        dispatch_work: commands.iter().fold(DispatchWork::default(), |mut total, c| {
            total.source_inventories += c.dispatch_work.source_inventories;
            total.build_requests += c.dispatch_work.build_requests;
            total.artifact_runs += c.dispatch_work.artifact_runs;
            total.shared_builds += c.dispatch_work.shared_builds;
            total.denied_builds += c.dispatch_work.denied_builds;
            total.artifact_write_overlaps += c.dispatch_work.artifact_write_overlaps;
            total.scheduler_visits += c.dispatch_work.scheduler_visits;
            total
        }),
        workers,
        test_threads,
        makespan_seconds,
        processor_seconds: commands.iter().map(|c| c.processor_seconds).sum(),
        quiet_seconds: commands
            .iter()
            .filter(|c| units.units.iter().any(|u| c.units.contains(&u.id) && u.quiet))
            .fold(0.0, |seconds, c| seconds + c.seconds),
        load_before,
        load_after,
        schema: 1,
        status: if interrupted { "interrupted" } else { "complete" }.into(),
        not_started: commands
            .iter()
            .filter(|c| c.status == "not_started")
            .map(|c| c.command.clone())
            .collect(),
        passed: commands.iter().all(|c| c.status == "passed" || c.status == "awaited"),
        passed_count: commands.iter().filter(|c| c.status == "passed").count(),
        failed_count: commands.iter().filter(|c| c.status == "failed").count(),
        skipped_count: commands.iter().filter(|c| c.status == "skipped").count(),
        awaited_count: awaited_rows.len(),
        awaited: awaited_rows,
        revision,
        tree,
        host_os: std::env::consts::OS.into(),
        host_arch: std::env::consts::ARCH.into(),
        commands,
    };
    let directory = cache.join("hourly");
    std::fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
    let path = directory.join(format!("{}.json", record.revision));
    write_json(&path, &record)?;
    eprintln!("hourly: {} passed, {} failed, {} skipped; makespan {:.3} s; processor {:.3} s; quiet {:.3} s", record.passed_count, record.failed_count, record.skipped_count, record.makespan_seconds, record.processor_seconds, record.quiet_seconds);
    Ok((record, path))
}

#[cfg(test)]
#[path = "tests/receipt_audit.rs"]
mod receipt_audit;

fn run_one(
    root: &std::path::Path,
    command: &mut Command,
    unit: Option<&crate::units::Unit>,
    unbounded: Instant,
    quiet: bool,
    prepared: bool,
    mut execute: impl FnMut(&std::path::Path, &str, Instant) -> Result<Output, String>,
) -> bool {
    #[cfg(debug_assertions)]
    {
        command.dispatch_work.source_inventories += 2;
    }
    let before = source_key(root);
    let mut interrupted = false;
    let result: Result<Output, String> = (|| {
        let mut missing = Vec::new();
        for requirement in unit.filter(|_| !prepared).into_iter().flat_map(|u| &u.requires) {
            let output = shell(root, requirement, unbounded)?;
            command.processor_seconds += output.cpu_ms as f64 / 1000.0;
            if !output.success {
                missing.push(format!("{requirement}: {}", tail(output.log.trim(), 2000)));
            }
        }
        if !missing.is_empty() {
            return Err(format!("missing requirements: {}", missing.join(", ")));
        }
        let mut readings = Vec::new();
        command.budget_judged = quiet && unit.is_some_and(|u| u.gate());
        for _ in 0..if command.budget_judged { 3 } else { 1 } {
            let mut output = if let Some(unit) = unit.filter(|_| !prepared) {
                crate::measure::reading(unit, |step, _| {
                    let result = execute(root, step, unbounded);
                    if let Ok(output) = &result {
                        command.processor_seconds += output.cpu_ms as f64 / 1000.0;
                    }
                    result
                })?
            } else {
                {
                    let result = execute(root, &command.command, unbounded);
                    if let Ok(output) = &result {
                        command.processor_seconds += output.cpu_ms as f64 / 1000.0;
                    }
                    crate::process::command_output(result)?
                }
            };
            if prepared {
                if let Some(ceiling) = unit.and_then(|u| u.max_format_files) {
                    crate::measure::format_drift(&mut output, ceiling);
                }
            }
            #[cfg(debug_assertions)]
            {
                command.test_cases += output
                    .log
                    .lines()
                    .filter_map(|l| {
                        l.strip_prefix("running ")?.split_once(' ')?.0.parse::<u64>().ok()
                    })
                    .sum::<u64>();
            }
            command.seconds += output.elapsed_ms as f64 / 1000.0;

            if unit.is_some_and(|u| u.gate()) {
                command.readings_ms.push(output.cpu_ms);
            }
            readings.push(output);
        }
        let mut output = readings.into_iter().min_by_key(|o| o.success).unwrap();
        if let Some(unit) = unit.filter(|_| command.budget_judged) {
            let smallest = *command.readings_ms.iter().min().unwrap();
            if smallest > unit.budget_ms.unwrap() {
                output.success = false;
                output.log.push_str(&format!("\nunit-budget-exceeded: smallest of three {smallest} ms; measured {} ms; budget {} ms; reduce this unit", unit.measured_ms.unwrap_or(unit.budget_ms.unwrap()), unit.budget_ms.unwrap()));
            }
        }
        Ok(output)
    })();
    match result {
        Ok(output) => {
            command.status = if output.success {
                "passed"
            } else if !output.timed_out
                && unit.is_some_and(|u| {
                    u.unavailable_exit.is_some() && u.unavailable_exit == output.code
                })
            {
                "skipped"
            } else {
                "failed"
            }
            .into();
            command.exit_code = output.code;

            if !output.success || unit.is_some_and(|u| u.max_format_files.is_some()) {
                command.log_tail = Some(tail(&output.log, 8000));
            }
        }
        Err(reason) => {
            interrupted = reason.starts_with("interrupted");
            command.status = if interrupted {
                "interrupted"
            } else if reason.starts_with("missing requirements:") {
                "skipped"
            } else {
                "failed"
            }
            .into();
            command.log_tail = Some(reason);
        }
    }
    if let Some(awaited) = unit.and_then(|u| u.awaited.as_ref()) {
        if command.status == "failed" {
            command.status = "awaited".into();
        } else if command.status == "passed" {
            command.status = "failed".into();
            let ended = format!("awaited row passes; remove its `awaited` ({})", awaited.until);
            command.log_tail = Some(ended);
        }
    }

    let unchanged = before.and_then(|before| source_key(root).map(|after| before == after));
    if !matches!(unchanged, Ok(true)) {
        command.status = "failed".into();
        command.log_tail = Some(format!("{}\nworking-tree-changed: this unit overlapped a source write or its inventory failed ({unchanged:?}); checks must leave tracked inputs unchanged", command.log_tail.as_deref().unwrap_or("")));
    }
    interrupted
}

fn unit_for<'a>(units: &'a Units, command: &Command) -> Option<&'a crate::units::Unit> {
    units.units.iter().filter(|u| command.units.contains(&u.id)).max_by_key(|u| u.gate())
}

fn parallel(
    root: &std::path::Path,
    units: &Units,
    commands: &mut [Command],
    start: Instant,
    workers: usize,
    test_threads: usize,
) -> bool {
    let deadline = start + Duration::from_secs(365 * 24 * 3600);
    if let Err(e) = std::fs::create_dir_all(root.join("target")) {
        for c in commands {
            c.status = "failed".into();
            c.log_tail = Some(e.to_string());
        }
        return false;
    }
    let storage = match tempfile::tempdir_in(root.join("target")) {
        Ok(storage) => storage,
        Err(e) => {
            for c in commands {
                c.status = "failed".into();
                c.log_tail = Some(e.to_string());
            }
            return false;
        }
    };
    let mut plans = Vec::new();
    let mut compiled = std::collections::BTreeMap::<String, artifacts::Plan>::new();
    for (i, command) in commands.iter_mut().enumerate() {
        let unit = unit_for(units, command);
        let check = unit.map_or(command.command.as_str(), |u| u.check.as_str());
        let declared = unit.is_some_and(|u| u.builds.is_some());
        let begun = Instant::now();
        let build_offset = begun.duration_since(start).as_secs_f64();
        #[cfg(debug_assertions)]
        {
            command.dispatch_work.source_inventories += 2;
        }
        let before = source_key(root);
        let mut plan = (|| {
            if let Some(u) = unit {
                let missing = u.missing(root, deadline)?;
                if !missing.is_empty() {
                    return Err(format!("missing requirements: {}", missing.join(", ")));
                }
            }
            if !declared && (check.starts_with("cargo build ") && !unit.is_some_and(|u| u.warm)) {
                return Err("undeclared-build: declare builds with a reason and quiet build-directory ownership".into());
            }
            if let Some(key) = artifacts::Plan::key(check)
                .filter(|_| !declared && unit.is_none_or(|u| u.prepare.is_none()))
            {
                command.execution = "artifacts".into();
                if let Some(plan) = compiled.get(&key) {
                    return Ok(Some(plan.for_command(check)));
                }
                let plan = artifacts::Plan::build(
                    root,
                    check,
                    &storage.path().join(i.to_string()),
                    deadline,
                )?;
                #[cfg(debug_assertions)]
                {
                    command.dispatch_work.build_requests += 1;
                }
                command.processor_seconds += plan.build_cpu as f64 / 1000.0;
                if plan.cacheable() {
                    compiled.insert(key, plan.clone());
                }
                Ok(Some(plan))
            } else {
                command.execution = if declared { "declared-build" } else { "shell" }.into();
                Ok(None)
            }
        })();
        if !plan.as_ref().err().is_some_and(|reason| reason.starts_with("interrupted"))
            && !matches!(
                before.and_then(|key| source_key(root).map(|after| key == after)),
                Ok(true)
            )
        {
            plan = Err(
                "working-tree-changed: preparation changed tracked inputs; restore them and retry"
                    .into(),
            );
        }
        command.build_seconds = begun.elapsed().as_secs_f64();
        match plan {
            Ok(plan) => {
                if unit.is_some_and(|u| u.warm) && plan.is_some() {
                    command.status = "passed".into();
                    command.start_offset_seconds = build_offset;
                    command.seconds = command.build_seconds;
                }
                plans.push(plan);
            }
            Err(reason) => {
                if reason.starts_with("interrupted") {
                    command.status = "interrupted".into();
                    command.log_tail = Some(reason);
                    return true;
                }
                command.status =
                    if reason.starts_with("missing requirements:") { "skipped" } else { "failed" }
                        .into();
                if command.status == "failed" && unit.is_some_and(|u| u.awaited.is_some()) {
                    command.status = "awaited".into();
                }
                command.log_tail = Some(reason);
                plans.push(None);
            }
        }
    }
    let recorded: Vec<schedule::Job> = serde_json::from_str(include_str!("hourly/recorded.json"))
        .expect("recorded scheduling fixture");
    let jobs: Vec<_> = commands
        .iter()
        .map(|c| {
            let unit = unit_for(units, c);
            schedule::Job {
                command: c.command.clone(),
                seconds: recorded.iter().find(|j| j.command == c.command).map_or_else(
                    || unit.and_then(|u| u.measured_ms).unwrap_or(0) as f64 / 1000.0,
                    |j| j.seconds,
                ),
                exclusive: units
                    .units
                    .iter()
                    .filter(|u| c.units.contains(&u.id))
                    .flat_map(|u| u.exclusive.clone())
                    .collect(),
                quiet: units.units.iter().any(|u| c.units.contains(&u.id) && u.quiet),
            }
        })
        .collect();
    let mut pending: Vec<_> = commands
        .iter()
        .enumerate()
        .filter_map(|(i, c)| (c.status == "not_started").then_some(i))
        .collect();
    let mut active: Vec<(usize, usize)> = vec![];
    let mut interrupted = false;
    #[cfg(debug_assertions)]
    let mut visits = 0;
    std::thread::scope(|scope| {
        let (send, receive) = std::sync::mpsc::channel();
        loop {
            while !interrupted && active.len() < workers {
                let indices: Vec<_> = active.iter().map(|r| r.0).collect();
                let Some(i) = schedule::next_counted(&jobs, &pending, &indices, false, || {
                    #[cfg(debug_assertions)]
                    {
                        visits += 1;
                    }
                }) else {
                    break;
                };
                pending.retain(|&p| p != i);
                let worker = (0..workers).find(|w| active.iter().all(|r| r.1 != *w)).unwrap();
                let mut command = commands[i].clone();
                #[cfg(debug_assertions)]
                if !active.is_empty()
                    && (command.execution == "declared-build"
                        || active.iter().any(|(j, _)| commands[*j].execution == "declared-build"))
                {
                    command.dispatch_work.artifact_write_overlaps += 1;
                }
                active.push((i, worker));
                command.worker = worker;
                let send = send.clone();
                let plan = &plans[i];
                let storage_path = storage.path();
                let alone = jobs[i].quiet
                    || jobs[i].exclusive.iter().any(|r| r == "checkout")
                    || workers == 1;
                let comparable = plan.as_ref().is_none_or(|p| p.cacheable());
                scope.spawn(move || {
                    let unit = unit_for(units, &command);
                    let prepared = plan.is_some()
                        || unit.is_none_or(|u| u.prepare.is_none() && u.builds.is_none());
                    let begun = Instant::now();
                    command.start_offset_seconds = begun.duration_since(start).as_secs_f64();
                    let result = artifacts::Guard::new(
                        root,
                        storage_path,
                        unit.is_some_and(|u| u.builds.is_some()),
                        test_threads,
                    );
                    let interrupted = match result {
                        Ok(guard) => {
                            #[cfg(debug_assertions)]
                            let mut artifact_runs = 0;
                            let interrupted = run_one(
                                root,
                                &mut command,
                                unit,
                                deadline,
                                alone && comparable,
                                prepared,
                                |_, step, deadline| match plan {
                                    Some(plan) => {
                                        #[cfg(debug_assertions)]
                                        {
                                            artifact_runs += plan.runs.len() as u64;
                                        }
                                        plan.execute(&guard, deadline, test_threads)
                                    }
                                    None => guard.shell(
                                        if prepared {
                                            unit.map_or(step, |u| u.check.as_str())
                                        } else {
                                            step
                                        },
                                        deadline,
                                    ),
                                },
                            );
                            #[cfg(debug_assertions)]
                            {
                                command.dispatch_work.artifact_runs += artifact_runs;
                                let (builds, denied) = guard.counts();
                                command.dispatch_work.shared_builds += builds;
                                command.dispatch_work.denied_builds += denied;
                            }
                            interrupted
                        }
                        Err(reason) => {
                            command.status = "failed".into();
                            command.log_tail = Some(reason);
                            false
                        }
                    };
                    command.seconds = begun.elapsed().as_secs_f64();
                    let _ = send.send((i, command, interrupted));
                });
            }
            if active.is_empty() {
                break;
            }
            let (i, command, stopped) = receive.recv().expect("hourly worker completion");
            commands[i] = command;
            interrupted |= stopped;
            active.retain(|r| r.0 != i);
        }
    });
    #[cfg(debug_assertions)]
    if let Some(c) = commands.first_mut() {
        c.dispatch_work.scheduler_visits += visits;
    }
    interrupted
}

// Read-only: write-tree may lock the real index while another worker inventories it.
fn source_key(root: &std::path::Path) -> Result<String, String> {
    let diff = capture(root, &["git", "diff", "--no-ext-diff", "--binary", "HEAD"], &[], None)?;
    let names =
        capture(root, &["git", "ls-files", "--others", "--exclude-standard", "-z"], &[], None)?;
    let mut bytes = diff.into_bytes();
    for name in names.split('\0').filter(|n| !n.is_empty()) {
        bytes.extend_from_slice(name.as_bytes());
        let path = root.join(name);
        if path.is_file() {
            bytes.extend(std::fs::read(path).map_err(|e| e.to_string())?);
        }
    }
    Ok(crate::tree::digest([bytes.as_slice()]))
}

#[cfg(test)]
#[path = "tests/artifacts.rs"]
mod artifact_tests;

fn setting(name: &str, default: impl FnOnce() -> Result<usize, String>) -> Result<usize, String> {
    match std::env::var(name) {
        Ok(value) => value
            .parse::<usize>()
            .ok()
            .filter(|v| *v > 0)
            .ok_or_else(|| format!("{name} needs a positive integer")),
        Err(std::env::VarError::NotPresent) => default(),
        Err(e) => Err(format!("{name}: {e}")),
    }
}

#[cfg(test)]
#[path = "tests/hourly_measure.rs"]
mod measurements;
