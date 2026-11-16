//! The hourly lane: the whole workspace and every unit, in place, unbudgeted.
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
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AwaitedRow {
    pub command: String,
    #[serde(flatten)]
    pub awaited: crate::units::Awaited,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Command {
    /// The units that declare this command; empty for the workspace commands.
    pub units: Vec<String>,
    pub command: String,
    pub exit_code: Option<i32>,
    pub status: String,
    pub seconds: f64,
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
    hourly_with(root, cache, shell)
}

pub(crate) fn hourly_with(
    root: &std::path::Path,
    cache: &std::path::Path,
    mut execute: impl FnMut(&std::path::Path, &str, Instant) -> Result<Output, String>,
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
    let unbounded = Instant::now() + Duration::from_secs(365 * 24 * 3600);
    let mut interrupted = false;
    let mut awaited_rows = Vec::new();
    for command in &mut commands {
        command.status = "not_started".into();
        if interrupted {
            continue;
        }
        let unit =
            units.units.iter().filter(|u| command.units.contains(&u.id)).max_by_key(|u| u.gate());
        let result: Result<Output, String> = (|| {
            let missing =
                unit.map(|u| u.missing(&root, unbounded)).transpose()?.unwrap_or_default();
            if !missing.is_empty() {
                return Err(format!("missing requirements: {}", missing.join(", ")));
            }
            let mut readings = Vec::new();
            for _ in 0..if unit.is_some_and(|u| u.gate()) { 3 } else { 1 } {
                let output = if let Some(unit) = unit {
                    crate::measure::reading(unit, |step, _| execute(&root, step, unbounded))?
                } else {
                    crate::process::command_output(execute(&root, &command.command, unbounded))?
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
                let row = AwaitedRow { command: command.command.clone(), awaited: awaited.clone() };
                awaited_rows.push(row);
            } else if command.status == "passed" {
                command.status = "failed".into();
                let ended = format!("awaited row passes; remove its `awaited` ({})", awaited.until);
                command.log_tail = Some(ended);
            }
        }
    }
    let record = Record {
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
    Ok((record, path))
}

#[cfg(test)]
#[path = "tests/receipt_audit.rs"]
mod receipt_audit;
