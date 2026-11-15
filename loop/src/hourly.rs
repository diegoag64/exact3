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
    pub commands: Vec<Command>,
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
    let mut commands: Vec<Command> = WORKSPACE
        .iter()
        .map(|c| Command { units: Vec::new(), command: c.to_string(), ..Command::default() })
        .collect();
    for unit in &units.units {
        let command = match &unit.prepare {
            Some(prepare) => format!("prepare: {prepare}\ncheck: {}", unit.check),
            None => unit.check.clone(),
        };
        match commands.iter_mut().find(|c| {
            let prior = units.units.iter().find(|u| c.units.contains(&u.id));
            c.command == command
                && prior.map_or(unit.requires.is_empty() && unit.unavailable_exit.is_none(), |p| {
                    p.requires == unit.requires && p.unavailable_exit == unit.unavailable_exit
                })
        }) {
            Some(existing) => existing.units.push(unit.id.clone()),
            None => commands.push(Command {
                units: vec![unit.id.clone()],
                command,
                ..Command::default()
            }),
        }
    }
    let unbounded = Instant::now() + Duration::from_secs(365 * 24 * 3600);
    let mut interrupted = false;
    for command in &mut commands {
        command.status = "not_started".into();
        if interrupted {
            continue;
        }
        let unit = units.units.iter().find(|u| command.units.contains(&u.id));
        let result: Result<Option<Output>, String> = (|| {
            let missing =
                unit.map(|u| u.missing(&root, unbounded)).transpose()?.unwrap_or_default();
            if !missing.is_empty() {
                command.status = "skipped".into();
                command.log_tail = Some(format!("missing requirements: {}", missing.join(", ")));
                return Ok(None);
            }
            let prepare = unit.and_then(|u| u.prepare.as_deref());
            let check = unit.map_or(command.command.as_str(), |u| u.check.as_str());
            let mut elapsed = 0;
            for (step, last) in prepare.into_iter().map(|p| (p, false)).chain([(check, true)]) {
                let mut output = crate::process::command_output(execute(&root, step, unbounded))?;
                elapsed += output.elapsed_ms;
                output.elapsed_ms = elapsed;
                if !output.success || last {
                    return Ok(Some(output));
                }
            }
            unreachable!()
        })();
        match result {
            Ok(Some(output)) => {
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
                command.seconds = output.elapsed_ms as f64 / 1000.0;
                if !output.success {
                    command.log_tail = Some(tail(&output.log, 8000));
                }
            }
            Ok(None) => {}
            Err(reason) => {
                interrupted = reason.starts_with("interrupted");
                command.status = if interrupted { "interrupted" } else { "failed" }.into();
                command.log_tail = Some(reason);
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
        passed: commands.iter().all(|c| c.status == "passed"),
        passed_count: commands.iter().filter(|c| c.status == "passed").count(),
        failed_count: commands.iter().filter(|c| c.status == "failed").count(),
        skipped_count: commands.iter().filter(|c| c.status == "skipped").count(),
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
