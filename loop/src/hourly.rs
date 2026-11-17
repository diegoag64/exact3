//! Workspace and unit checks run in place, after warming, under declared resources.
mod schedule;
use crate::gate::tree_id;
use crate::process::{capture, shell, tail, Output};
use crate::units::Units;
use crate::write_json;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Debug, Serialize, Deserialize)]
pub struct Record {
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
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AwaitedRow {
    pub command: String,
    #[serde(flatten)]
    pub awaited: crate::units::Awaited,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Command {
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
    let workers = worker_count(std::thread::available_parallelism())?;
    hourly_run(root, cache, |root, units, commands, start| {
        parallel(root, units, commands, start, workers)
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
    hourly_run(root, cache, |root, units, commands, start| {
        let deadline = start + Duration::from_secs(365 * 24 * 3600);
        for command in commands {
            command.start_offset_seconds = start.elapsed().as_secs_f64();
            let unit = unit_for(units, command);
            if run_one(root, command, unit, deadline, &mut execute) {
                return true;
            }
        }
        false
    })
}

fn hourly_run(
    root: &std::path::Path,
    cache: &std::path::Path,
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
    mut execute: impl FnMut(&std::path::Path, &str, Instant) -> Result<Output, String>,
) -> bool {
    let before = source_key(root);
    let mut interrupted = false;
    let result: Result<Output, String> = (|| {
        let mut missing = Vec::new();
        for requirement in unit.into_iter().flat_map(|u| &u.requires) {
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
        for _ in 0..if unit.is_some_and(|u| u.gate()) { 3 } else { 1 } {
            let output = if let Some(unit) = unit {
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
            command.seconds += output.elapsed_ms as f64 / 1000.0;

            if unit.is_some_and(|u| u.gate()) {
                command.readings_ms.push(output.cpu_ms);
            }
            readings.push(output);
        }
        let mut output = readings.into_iter().min_by_key(|o| o.success).unwrap();
        if let Some(unit) = unit.filter(|u| u.gate()) {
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
) -> bool {
    let deadline = start + Duration::from_secs(365 * 24 * 3600);
    let warm: Vec<_> = commands
        .iter()
        .enumerate()
        .filter_map(|(i, c)| {
            units.units.iter().any(|u| c.units.contains(&u.id) && u.warm).then_some(i)
        })
        .collect();
    for i in warm {
        let unit = unit_for(units, &commands[i]);
        if run_at(root, &mut commands[i], unit, deadline, start) {
            return true;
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
    std::thread::scope(|scope| {
        let (send, receive) = std::sync::mpsc::channel();
        loop {
            while !interrupted && active.len() < workers {
                let indices: Vec<_> = active.iter().map(|r| r.0).collect();
                let Some(i) = schedule::next(&jobs, &pending, &indices) else { break };
                pending.retain(|&p| p != i);
                let worker = (0..workers).find(|w| active.iter().all(|r| r.1 != *w)).unwrap();
                active.push((i, worker));
                let mut command = commands[i].clone();
                command.worker = worker;
                let send = send.clone();
                scope.spawn(move || {
                    let unit = unit_for(units, &command);
                    let interrupted = run_at(root, &mut command, unit, deadline, start);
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
    interrupted
}

fn run_at(
    root: &std::path::Path,
    command: &mut Command,
    unit: Option<&crate::units::Unit>,
    deadline: Instant,
    start: Instant,
) -> bool {
    let begun = Instant::now();
    command.start_offset_seconds = begun.duration_since(start).as_secs_f64();
    let interrupted = run_one(root, command, unit, deadline, shell);
    command.seconds = begun.elapsed().as_secs_f64();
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
