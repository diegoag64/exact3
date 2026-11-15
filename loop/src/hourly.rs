//! The hourly lane: the whole workspace and every unit, in place, unbudgeted.
use crate::gate::{execute, tree_id};
use crate::process::{capture, tail};
use crate::units::Units;
use crate::write_json;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Debug, Serialize, Deserialize)]
pub struct Record {
    pub schema: u32,
    pub passed: bool,
    pub revision: String,
    pub tree: String,
    pub host_os: String,
    pub host_arch: String,
    pub commands: Vec<Command>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Command {
    /// The units that declare this command; empty for the workspace commands.
    pub units: Vec<String>,
    pub command: String,
    pub exit_code: Option<i32>,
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
        match commands.iter_mut().find(|c| c.command == command) {
            Some(existing) => existing.units.push(unit.id.clone()),
            None => commands.push(Command {
                units: vec![unit.id.clone()],
                command,
                ..Command::default()
            }),
        }
    }
    let unbounded = Instant::now() + Duration::from_secs(365 * 24 * 3600);
    for command in &mut commands {
        let unit = units.units.iter().find(|u| command.units.contains(&u.id));
        let prepare = unit.and_then(|u| u.prepare.as_deref());
        let check = unit.map_or(command.command.as_str(), |u| u.check.as_str());
        let (output, _) = execute(&root, prepare, check, unbounded)?;
        command.exit_code = output.code;
        command.seconds = output.elapsed_ms as f64 / 1000.0;
        if !output.success {
            command.log_tail = Some(tail(&output.log, 8000));
        }
    }
    let record = Record {
        schema: 1,
        passed: commands.iter().all(|c| c.exit_code == Some(0)),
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
