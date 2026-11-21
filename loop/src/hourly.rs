//! Workspace and unit checks run in place, after warming, under declared resources.
pub(crate) mod apple_trace;
pub(crate) mod artifacts;
mod deadlines;
pub(crate) mod schedule;
#[cfg(unix)]
mod storage;
use crate::gate::tree_id;
use crate::process::{capture, shell, tail, Output};
use crate::units::{Platform, Units};
use crate::write_json;
pub use apple_trace::refresh_apple_trace;
use deadlines::{Deadline, Limits, PhaseError, HELPER_LIMIT};
pub use deadlines::{Phase, Timeout};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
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
    #[serde(default)]
    pub undeclared_builds: u64,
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
    #[serde(default)]
    pub processor_class: ProcessorClass,
    pub passed_count: usize,
    pub failed_count: usize,
    pub skipped_count: usize,
    #[serde(default)]
    pub refused_count: usize,
    #[serde(default)]
    pub refused_by_publisher: BTreeMap<String, usize>,
    /// Red rows awaiting a named event, counted neither passed nor failed.
    #[serde(default)]
    pub awaited_count: usize,
    #[serde(default)]
    pub awaited: Vec<AwaitedRow>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub provisional_apple_traces: Vec<String>,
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
    #[serde(default = "schedule::default_simulators")]
    pub simulator_limit: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProcessorClass {
    PerformanceMajority,
    #[default]
    Uncalibrated,
}

impl ProcessorClass {
    fn detect(root: &std::path::Path) -> Self {
        if !(cfg!(target_os = "macos") && cfg!(target_arch = "aarch64")) {
            return Self::Uncalibrated;
        }
        let keys = ["sysctl", "-n", "hw.perflevel0.physicalcpu_max", "hw.physicalcpu_max"];
        capture(root, &keys, &[], Some(Instant::now() + Duration::from_secs(5)))
            .map_or(Self::Uncalibrated, |counts| Self::from_counts(&counts))
    }

    fn from_counts(counts: &str) -> Self {
        let mut cores = counts.split_whitespace().map(str::parse::<u32>);
        match (cores.next(), cores.next(), cores.next()) {
            (Some(Ok(fast)), Some(Ok(total)), None) if fast > total / 2 && fast <= total => {
                Self::PerformanceMajority
            }
            _ => Self::Uncalibrated,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AwaitedRow {
    pub command: String,
    #[serde(flatten)]
    pub awaited: crate::units::Awaited,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Command {
    #[serde(skip)]
    apple_trace_request: Option<String>,
    #[serde(skip)]
    apple_trace: Option<apple_trace::Observation>,
    #[cfg(debug_assertions)]
    #[serde(default)]
    pub dispatch_work: DispatchWork,
    /// The units that declare this command; empty for the workspace commands.
    pub units: Vec<String>,
    pub command: String,
    pub exit_code: Option<i32>,
    pub status: String,
    pub seconds: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout: Option<Timeout>,
    #[serde(default)]
    pub start_offset_seconds: f64,
    #[serde(default)]
    pub worker: usize,
    #[serde(default)]
    pub processor_seconds: f64,
    pub log_tail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused_by: Option<String>,
    pub readings_ms: Vec<u64>,
    #[serde(default)]
    pub budget_judged: bool,
    #[serde(default)]
    pub execution: String,
    #[serde(default)]
    pub resources: Vec<String>,
    #[serde(default)]
    pub shared_resources: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub simulator_slots: Option<usize>,
    #[serde(default)]
    pub build_seconds: f64,
    #[serde(default)]
    pub build_start_offset_seconds: f64,
    #[serde(default)]
    pub build_preparation: Option<String>,
    #[cfg(debug_assertions)]
    #[serde(default)]
    pub test_cases: u64,
}

const WORKSPACE: [&str; 3] = [
    "cargo test --workspace --no-fail-fast",
    "cargo clippy --workspace --all-targets --keep-going -- -D warnings",
    "cargo fmt --all -- --check",
];
pub(crate) const STORAGE_NAME: &str = "hourly";
const PREBUILT_ARTIFACTS: &str = "prebuilt-artifacts";

fn shared_products(root: &std::path::Path) -> PathBuf {
    root.join("target").join(STORAGE_NAME).join(PREBUILT_ARTIFACTS)
}

fn row_directory(command: &Command, unit: Option<&crate::units::Unit>) -> String {
    let build_prepare = unit.and_then(|u| u.build_prepare.as_deref());
    let tool_build = unit.and_then(|u| u.tool_build.as_deref());
    crate::tree::digest(
        [
            command.command.as_str(),
            build_prepare.unwrap_or_default(),
            tool_build.unwrap_or_default(),
        ]
        .into_iter()
        .chain(command.units.iter().map(String::as_str))
        .map(str::as_bytes),
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Pruning {
    BeforeRun,
    Skip,
    Only,
}

/// Runs this host's assigned rows and writes the record to `cache/hourly/<revision>.json`.
pub fn hourly(
    root: &std::path::Path,
    cache: &std::path::Path,
) -> Result<Option<(Record, PathBuf)>, String> {
    hourly_with_pruning(root, cache, Pruning::BeforeRun)
}

pub fn hourly_with_pruning(
    root: &std::path::Path,
    cache: &std::path::Path,
    pruning: Pruning,
) -> Result<Option<(Record, PathBuf)>, String> {
    let platform = Platform::host()?;
    #[cfg(unix)]
    {
        hourly_on(root, cache, platform, pruning, storage::MIN_FREE_BYTES)
    }
    #[cfg(not(unix))]
    {
        let _ = (root, cache, platform, pruning);
        Err("hourly requires Linux or macOS; retry there".into())
    }
}

#[cfg(test)]
pub(crate) fn hourly_fixture(
    root: &std::path::Path,
    cache: &std::path::Path,
) -> Result<(Record, PathBuf), String> {
    Ok(hourly_on(root, cache, Platform::Macos, Pruning::BeforeRun, 0)?
        .expect("macOS has workspace commands"))
}

#[cfg(unix)]
fn hourly_on(
    root: &std::path::Path,
    cache: &std::path::Path,
    platform: Platform,
    pruning: Pruning,
    minimum_free: u64,
) -> Result<Option<(Record, PathBuf)>, String> {
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    let _lock = storage::lock(&root)?;
    let units = Units::load(&root, Some(Instant::now() + Duration::from_secs(300)))?;
    let commands = commands_for(&units, platform);
    let layout = Dispatch::new(&units, &commands);
    let running = pruning != Pruning::Only && !commands.is_empty();
    let capacity = running.then(worker_settings).transpose()?;
    let records = cache.join(STORAGE_NAME);
    if pruning != Pruning::Skip {
        let live: std::collections::HashSet<_> =
            layout.targets.iter().flatten().map(String::as_str).collect();
        if live.is_empty() {
            eprintln!("hourly prune: skipped because no private targets are live");
        } else if let Some(directory) = storage::open(&root)? {
            let protected = [
                ("Cargo target directory", units.target.as_path()),
                ("Cargo build directory", units.build.as_path()),
                ("hourly record directory", records.as_path()),
                ("receipt directory", &cache.join("receipts")),
                ("qualification record directory", &cache.join("qualifications")),
                ("qualification input directory", &cache.join("qualification-inputs")),
                ("failed qualification directory", &cache.join("failed-qualifications")),
                ("shared preparation directory", &shared_products(&root)),
            ];
            let pruned = storage::prune(directory, &live, &protected).map_err(|e| {
                format!("hourly-prune: cannot prune target/hourly ({e}). Check the reported path before retrying.")
            })?;
            if pruning == Pruning::Only && !pruned.partial.is_empty() {
                return Err("hourly-prune: some stale targets remain at volume boundaries. Move the mounted volumes outside target/hourly and retry.".into());
            }
        }
    }
    let Some(capacity) = capacity else {
        return Ok(None);
    };
    storage::check_free_space(&root, minimum_free)?;
    record_run(
        &root,
        &records,
        &units,
        commands,
        capacity,
        |root, units, commands, start, class| {
            dispatch(root, units, commands, start, capacity, class, layout)
        },
    )
    .map(Some)
}

fn worker_settings() -> Result<(usize, usize), String> {
    let workers =
        setting("EXACT_HOURLY_WORKERS", || worker_count(std::thread::available_parallelism()))?;
    let threads = setting("EXACT_HOURLY_TEST_THREADS", || {
        setting("RUST_TEST_THREADS", || worker_count(std::thread::available_parallelism()))
    })?;
    Ok((workers, threads))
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
    hourly_run(root, cache, 1, 1, |root, units, commands, start, _| {
        let recorded = timings::Timings::parse(timings::RECORDED, || {}).unwrap();
        for command in commands {
            command.start_offset_seconds = start.elapsed().as_secs_f64();
            let unit = unit_for(units, command);
            let deadline =
                Deadline::new(Instant::now(), Limits::for_row(command, unit, &recorded).run);
            if run_one(
                root,
                command,
                (units, unit),
                deadline,
                Some(ProcessorClass::PerformanceMajority),
                false,
                &mut execute,
            ) {
                return true;
            }
        }
        false
    })
}

#[cfg(test)]
fn hourly_run(
    root: &std::path::Path,
    cache: &std::path::Path,
    workers: usize,
    test_threads: usize,
    run: impl FnOnce(&std::path::Path, &Units, &mut [Command], Instant, ProcessorClass) -> bool,
) -> Result<(Record, PathBuf), String> {
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    let units = Units::load(&root, None)?;
    let commands = commands_for(&units, Platform::Macos);
    record_run(&root, &cache.join(STORAGE_NAME), &units, commands, (workers, test_threads), run)
}

fn record_run(
    root: &std::path::Path,
    directory: &std::path::Path,
    units: &Units,
    mut commands: Vec<Command>,
    (workers, test_threads): (usize, usize),
    run: impl FnOnce(&std::path::Path, &Units, &mut [Command], Instant, ProcessorClass) -> bool,
) -> Result<(Record, PathBuf), String> {
    let snapshot_deadline = Instant::now() + HELPER_LIMIT;
    let revision = capture(root, &["git", "rev-parse", "HEAD"], &[], Some(snapshot_deadline))?
        .trim()
        .to_string();
    let (tree, _) = tree_id(root, Some(snapshot_deadline))?;
    let (provisional_apple_traces, untraced) = apple_trace::coverage(root, units)?;
    crate::gate::deps_files(
        &units.build,
        crate::BUILD_FILES,
        Instant::now() + Duration::from_secs(30),
    )?;
    let start = Instant::now();
    let load_before =
        capture(root, &["uptime"], &[], Some(Instant::now() + HELPER_LIMIT))?.trim().to_string();
    for command in &mut commands {
        command.status = "not_started".into();
    }
    let processor_class = ProcessorClass::detect(root);
    let interrupted = run(root, units, &mut commands, start, processor_class);
    for log in commands.iter_mut().filter_map(|c| c.log_tail.as_mut()) {
        if let Some((end, _)) = log.char_indices().nth(LOG_LIMIT) {
            log.truncate(end);
        }
    }
    let makespan_seconds = start.elapsed().as_secs_f64();
    let load_after =
        capture(root, &["uptime"], &[], Some(Instant::now() + HELPER_LIMIT))?.trim().to_string();
    let awaited_rows: Vec<_> = commands
        .iter()
        .filter(|c| c.status == "awaited")
        .filter_map(|c| {
            let awaited = units.units.iter().find(|u| c.units.contains(&u.id))?.awaited.clone()?;
            Some(AwaitedRow { command: c.command.clone(), awaited })
        })
        .collect();
    let mut refused_by_publisher = BTreeMap::new();
    for publisher in commands.iter().filter_map(|c| c.refused_by.as_ref()) {
        *refused_by_publisher.entry(publisher.clone()).or_insert(0) += 1;
    }
    let record = Record {
        #[cfg(debug_assertions)]
        dispatch_work: commands.iter().fold(DispatchWork::default(), |mut total, c| {
            total.source_inventories += c.dispatch_work.source_inventories;
            total.build_requests += c.dispatch_work.build_requests;
            total.artifact_runs += c.dispatch_work.artifact_runs;
            total.shared_builds += c.dispatch_work.shared_builds;
            total.denied_builds += c.dispatch_work.denied_builds;
            total.undeclared_builds += c.dispatch_work.undeclared_builds;
            total.artifact_write_overlaps += c.dispatch_work.artifact_write_overlaps;
            total.scheduler_visits += c.dispatch_work.scheduler_visits;
            total
        }),
        workers,
        test_threads,
        simulator_limit: units.simulator_limit,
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
        failed_count: commands
            .iter()
            .filter(|c| matches!(c.status.as_str(), "failed" | "timed-out"))
            .count(),
        skipped_count: commands.iter().filter(|c| c.status == "skipped").count(),
        refused_count: refused_by_publisher.values().sum(),
        refused_by_publisher,
        awaited_count: awaited_rows.len(),
        awaited: awaited_rows,
        provisional_apple_traces,
        revision,
        tree,
        host_os: std::env::consts::OS.into(),
        host_arch: std::env::consts::ARCH.into(),
        processor_class,
        commands,
    };
    std::fs::create_dir_all(directory).map_err(|e| e.to_string())?;
    let path = directory.join(format!("{}.json", record.revision));
    write_json(&path, &record)?;
    let timed_out = record.commands.iter().filter(|c| c.timeout.is_some()).count();
    eprintln!("hourly: {} passed, {} failed ({timed_out} timed out), {} refused, {} skipped; makespan {:.3} s; processor {:.3} s; quiet {:.3} s", record.passed_count, record.failed_count, record.refused_count, record.skipped_count, record.makespan_seconds, record.processor_seconds, record.quiet_seconds);
    for (publisher, count) in &record.refused_by_publisher {
        eprintln!("hourly: {count} readers refused by publisher {publisher}");
    }
    eprintln!("hourly: {untraced} Apple simulator rows have no trace entry");
    for id in &record.provisional_apple_traces {
        eprintln!(
            "hourly: provisional Apple trace for {id}; run {}",
            apple_trace::refresh_command(id)
        );
    }
    Ok((record, path))
}

#[cfg(test)]
#[path = "tests/receipt_audit.rs"]
mod receipt_audit;

fn joins_workspace(unit: &crate::units::Unit) -> bool {
    unit.requires.is_empty() && unit.unavailable_exit.is_none() && unit.awaited.is_none()
}

fn commands_for(units: &Units, platform: Platform) -> Vec<Command> {
    let due: std::collections::BTreeSet<_> =
        units.units.iter().filter(|u| u.hourly_host() == platform).map(|u| &u.id).collect();
    commands(units)
        .into_iter()
        .enumerate()
        .filter_map(|(index, mut command)| {
            command.units.retain(|id| due.contains(id));
            let workspace_due = index < WORKSPACE.len() && platform == Platform::Macos;
            (workspace_due || !command.units.is_empty()).then_some(command)
        })
        .collect()
}

fn commands(units: &Units) -> Vec<Command> {
    let mut commands: Vec<Command> = WORKSPACE
        .iter()
        .map(|c| Command { units: Vec::new(), command: c.to_string(), ..Command::default() })
        .collect();
    for unit in &units.units {
        let command = crate::gate::text(unit);
        let same = |c: &&mut Command| {
            if c.command != command {
                return false;
            }
            let prior = units.units.iter().find(|u| c.units.contains(&u.id));
            prior.map_or(joins_workspace(unit), |p| {
                p.requires == unit.requires
                    && p.build_prepare == unit.build_prepare
                    && p.tool_build == unit.tool_build
                    && p.publishes == unit.publishes
                    && p.prebuilt == unit.prebuilt
                    && p.unavailable_exit == unit.unavailable_exit
                    && p.awaited == unit.awaited
            })
        };
        if let Some(existing) = commands.iter_mut().find(same) {
            existing.units.push(unit.id.clone());
        } else {
            commands.push(Command { units: vec![unit.id.clone()], command, ..Command::default() });
        }
    }
    commands
}

const LOG_LIMIT: usize = 8000;

fn failure_log(log: &str, prefix: &str) -> String {
    let end = tail(log, LOG_LIMIT - prefix.chars().count());
    let omitted = log.len() - end.len();
    if omitted == 0 {
        return format!("{prefix}{end}");
    }
    let pattern = r#"(?m)(?:^|: )(error[:\[])|^test [^\r\n]* (\.\.\. FAILED)\r?$|^(?:fatal:|\(fail\))|"level":"error"|panicked at"#;
    let Some(found) = regex::Regex::new(pattern).unwrap().captures(log) else {
        return format!("{prefix}{end}");
    };
    let hit = found.get(1).or_else(|| found.get(2)).or_else(|| found.get(0)).unwrap();
    if hit.start() >= omitted {
        return format!("{prefix}{end}");
    }
    let line_head = log[..hit.end()].rsplit('\n').next().unwrap();
    let start = hit.end() - tail(line_head, 256).len();
    // Only the last excerpt line can enter the original tail. Every character
    // copied there pushes the retained tail past that character.
    let cutoff = end.find('\n').map_or(log.len(), |newline| omitted + newline + 1);
    let mut kept = prefix.to_string();
    for line in log[start..cutoff].lines().take(3) {
        kept.extend(line.chars().take(512).chain(['\n']));
    }
    kept.push_str("… output omitted …\n");
    kept.push_str(&tail(&end, LOG_LIMIT - kept.chars().count()));
    kept
}

fn record_error(command: &mut Command, reason: String) -> bool {
    command.status = if reason.starts_with("interrupted") {
        "interrupted"
    } else if reason.starts_with("missing requirements:") {
        "skipped"
    } else {
        "failed"
    }
    .into();
    command.log_tail = Some(reason);
    command.status == "interrupted"
}

fn run_one(
    root: &std::path::Path,
    command: &mut Command,
    (units, unit): (&Units, Option<&crate::units::Unit>),
    deadline: Deadline,
    quiet_class: Option<ProcessorClass>,
    prepared: bool,
    mut execute: impl FnMut(&std::path::Path, &str, Instant) -> Result<Output, String>,
) -> bool {
    #[cfg(debug_assertions)]
    {
        command.dispatch_work.source_inventories += 2;
    }
    let before = source_key(root);
    let mut interrupted = false;
    let check = unit.map_or(command.command.as_str(), |u| u.check.as_str());
    let awaited = unit.and_then(|u| u.awaited.as_ref());
    let diagnostic = awaited.and_then(|a| a.diagnostic.as_deref());
    let mut matched_diagnostic = false;
    let result: Result<Output, PhaseError> = (|| {
        if let Some(unit) = unit.filter(|_| !prepared) {
            unit.missing_requirements(|step| {
                let output = shell(root, step, deadline.end())?;
                command.processor_seconds += output.cpu_ms as f64 / 1000.0;
                PhaseError::output(output)
            })?
            .map_or(Ok(()), |reason| Err(PhaseError::from(reason)))?;
        }
        let mut readings = Vec::new();
        let linux = unit.is_some_and(|u| u.hourly_host() == Platform::Linux);
        let linux_budget = if linux {
            units
                .units
                .iter()
                .filter(|u| command.units.contains(&u.id))
                .filter_map(|u| u.linux_budget_ms)
                .min()
        } else {
            None
        };
        let reads_processor = unit.is_some_and(|u| u.gate()) || linux_budget.is_some();
        let sampled_quiet = quiet_class.is_some() && reads_processor;
        let budget = if sampled_quiet && linux {
            linux_budget
        } else if sampled_quiet && quiet_class == Some(ProcessorClass::PerformanceMajority) {
            unit.and_then(|u| u.budget_ms)
        } else {
            None
        };
        command.budget_judged = budget.is_some();
        for _ in 0..if sampled_quiet { 3 } else { 1 } {
            let mut execute = |step: &str| {
                let output = execute(root, step, deadline.end())?;
                command.processor_seconds += output.cpu_ms as f64 / 1000.0;
                if step == check && unit.and_then(|u| u.prepare.as_deref()) != Some(step) {
                    matched_diagnostic = diagnostic.is_some_and(|line| {
                        !output.success
                            && !output.timed_out
                            && output.code.is_some()
                            && output.log.lines().any(|l| l == line)
                    });
                }
                Ok(output)
            };
            let mut output = match unit.filter(|_| !prepared) {
                Some(unit) => crate::measure::reading(unit, |step, _, _| execute(step)),
                None => crate::process::command_output(execute(&command.command)),
            }?;
            if prepared {
                artifacts::refuse_empty_tests(check, &mut output);
                if let Some(ceiling) = unit.and_then(|u| u.max_format_files) {
                    crate::measure::format_drift(&mut output, ceiling);
                }
            }
            #[cfg(debug_assertions)]
            {
                command.test_cases += artifacts::libtest_count(&output.log);
            }
            command.seconds += output.elapsed_ms as f64 / 1000.0;
            let output = PhaseError::output(output)?;

            if reads_processor {
                command.readings_ms.push(output.cpu_ms);
            }
            readings.push(output);
        }
        let mut output = readings.into_iter().min_by_key(|o| o.success).unwrap();
        if let Some(budget) = budget {
            let smallest = *command.readings_ms.iter().min().unwrap();
            if smallest > budget {
                let measured = unit.filter(|_| !linux).and_then(|u| u.measured_ms);
                let prior = measured.map_or_else(String::new, |ms| format!("measured {ms} ms; "));
                output.success = false;
                output.log.push_str(&format!("\nunit-budget-exceeded: smallest of three {smallest} ms; {prior}budget {budget} ms; reduce this unit"));
            }
        }
        Ok(output)
    })();
    let command_output = result.is_ok();
    match result {
        Ok(output) => {
            let unavailable = unit.and_then(|u| u.unavailable_exit);
            command.status = if output.success {
                "passed"
            } else if unavailable.is_some() && unavailable == output.code {
                "skipped"
            } else {
                "failed"
            }
            .into();
            command.exit_code = output.code;

            if !output.success || unit.is_some_and(|u| u.max_format_files.is_some()) {
                command.log_tail = Some(output.log);
            }
        }
        Err(error) => interrupted = deadline.record_failure(command, Phase::Run, error),
    }
    if let Some(awaited) = awaited {
        if command.status == "failed" && (diagnostic.is_none() || matched_diagnostic) {
            command.status = "awaited".into();
        } else if command.status == "passed" {
            command.status = "failed".into();
            let ended = format!("awaited row passes; remove its `awaited` ({})", awaited.until);
            command.log_tail = Some(ended);
        }
    }

    let unchanged = before.and_then(|before| source_key(root).map(|after| before == after));
    let reason = if matches!(unchanged, Ok(true)) {
        ""
    } else {
        if command.timeout.is_none() {
            command.status = "failed".into();
        }
        "working-tree-changed: this unit overlapped a source write or its inventory failed; checks must leave tracked inputs unchanged\n"
    };
    if let Some(log) = command.log_tail.as_mut().filter(|_| command_output) {
        *log = match command.status.as_str() {
            "passed" => tail(log, LOG_LIMIT),
            _ => failure_log(log, reason),
        };
    } else if !reason.is_empty() {
        let log = command.log_tail.get_or_insert_default();
        *log = failure_log(log, reason);
    }
    interrupted
}

fn unit_for<'a>(units: &'a Units, command: &Command) -> Option<&'a crate::units::Unit> {
    units.units.iter().filter(|u| command.units.contains(&u.id)).max_by_key(|u| u.gate())
}

fn shared_preparation(unit: Option<&crate::units::Unit>, early: bool) -> bool {
    !early && unit.is_none_or(|u| u.build_prepare.is_none() && u.tool_build.is_none())
}

fn admitted_preparation(unit: Option<&crate::units::Unit>, early: bool) -> bool {
    unit.is_some_and(|u| {
        u.build_prepare.is_some()
            || u.tool_build.is_some()
            || early && artifact_key(Some(u), &u.check).is_some()
    })
}

fn verify_preparation<T>(
    root: &std::path::Path,
    before: Result<String, String>,
    result: Result<T, PhaseError>,
    source_error: &str,
) -> Result<T, PhaseError> {
    if result.as_ref().err().is_some_and(PhaseError::interrupted)
        || matches!(before.and_then(|key| source_key(root).map(|after| key == after)), Ok(true))
    {
        result
    } else if let Err(PhaseError::TimedOut(log)) = result {
        Err(PhaseError::TimedOut(failure_log(&log, source_error)))
    } else {
        Err(source_error.trim_end().into())
    }
}

fn preparation_failed(
    command: &mut Command,
    unit: Option<&crate::units::Unit>,
    deadline: Deadline,
    error: PhaseError,
) -> bool {
    let interrupted = deadline.record_failure(command, Phase::Preparation, error);
    if command.status == "failed"
        && unit.and_then(|u| u.awaited.as_ref()).is_some_and(|a| a.diagnostic.is_none())
    {
        command.status = "awaited".into();
    }
    interrupted
}

fn prepare_shared(
    root: &std::path::Path,
    units: &Units,
    commands: &mut [Command],
    storage: &std::path::Path,
    start: Instant,
    layout: (&[bool], &[Limits]),
) -> (Vec<Option<artifacts::Plan>>, bool) {
    let (early, limits) = layout;
    let mut plans = Vec::new();
    let mut compiled = std::collections::BTreeMap::<(bool, String), artifacts::Plan>::new();
    for (i, command) in commands.iter_mut().enumerate() {
        let unit = unit_for(units, command);
        // Preparation belongs to the row's admitted execution, not compilation.
        if !shared_preparation(unit, early[i]) {
            plans.push(None);
            continue;
        }
        let check = unit.map_or(command.command.as_str(), |u| u.check.as_str());
        let declared = unit.is_some_and(|u| u.builds.is_some() && !artifacts::undeclared(u));
        let begun = Instant::now();
        let deadline = Deadline::new(begun, limits[i].prepare);
        let build_offset = begun.duration_since(start).as_secs_f64();
        command.build_start_offset_seconds = build_offset;
        #[cfg(debug_assertions)]
        {
            command.dispatch_work.source_inventories += 2;
        }
        let before = source_key(root);
        let key = artifact_key(unit, check).map(|key| (unit.is_some_and(product_phase), key));
        let plan = (|| {
            if let Some(u) = unit {
                u.missing_requirements(|step| {
                    PhaseError::output(shell(root, step, deadline.end())?)
                })?
                .map_or(Ok(()), |reason| Err(PhaseError::from(reason)))?;
            }
            if let Some(key) = &key {
                command.execution = "artifacts".into();
                if let Some(plan) = compiled.get(key) {
                    return Ok(Some(plan.for_command(check)));
                }
                #[cfg(debug_assertions)]
                {
                    command.dispatch_work.build_requests += 1;
                }
                let native_artifacts = shared_products(root);
                let plan = artifacts::Plan::build(
                    root,
                    check,
                    &storage.join(i.to_string()),
                    deadline.end(),
                    key.0.then_some(native_artifacts.as_path()),
                )?;
                command.processor_seconds += plan.build_cpu as f64 / 1000.0;
                Ok(Some(plan))
            } else {
                command.execution = if declared {
                    "declared-build"
                } else if unit.is_some_and(artifacts::undeclared) {
                    "undeclared"
                } else {
                    "shell"
                }
                .into();
                Ok(None)
            }
        })();
        let plan = verify_preparation(
            root,
            before,
            plan,
            "working-tree-changed: preparation changed tracked inputs; restore them and retry\n",
        );
        command.build_seconds = begun.elapsed().as_secs_f64();
        match plan {
            Ok(plan) => {
                if let (Some(key), Some(reusable)) = (key, plan.as_ref().filter(|p| p.cacheable()))
                {
                    compiled.entry(key).or_insert_with(|| reusable.clone());
                }
                if unit.is_some_and(|u| u.warm) && plan.is_some() {
                    command.status = "passed".into();
                    command.start_offset_seconds = build_offset;
                    command.seconds = command.build_seconds;
                }
                plans.push(plan);
            }
            Err(error) => {
                if preparation_failed(command, unit, deadline, error) {
                    return (plans, true);
                }
                plans.push(None);
            }
        }
    }
    (plans, false)
}

fn prepare_admitted(
    root: &std::path::Path,
    unit: &crate::units::Unit,
    guard: &mut artifacts::Guard,
    (directory, target): (&std::path::Path, Option<&std::path::Path>),
    command: &mut Command,
    deadline: Deadline,
) -> Result<Option<artifacts::Plan>, PhaseError> {
    let (_, prefix) = timings::identity(command.command.as_str(), Some(unit));
    command.build_preparation = prefix.map(str::to_owned);
    #[cfg(debug_assertions)]
    {
        command.dispatch_work.source_inventories += 2;
        command.dispatch_work.build_requests += 1;
    }
    let before = source_key(root);
    let result = (|| {
        unit.missing_requirements(|step| PhaseError::output(shell(root, step, deadline.end())?))?
            .map_or(Ok(()), |reason| Err(PhaseError::from(reason)))?;
        if let Some(prefix) = prefix {
            let output = guard.prepare(prefix, deadline.end())?;
            command.processor_seconds += output.cpu_ms as f64 / 1000.0;
            if !output.success {
                command.exit_code = output.code;
                return Err(failure_log(&output.log, "build-prepare: ").into());
            }
        }
        if artifacts::Plan::key(&unit.check).is_none() || unit.prepare.is_some() {
            return Ok(None);
        }
        #[cfg(debug_assertions)]
        {
            command.dispatch_work.build_requests += 1;
        }
        let built = artifacts::Plan::build(root, &unit.check, directory, deadline.end(), target)?;
        command.processor_seconds += built.build_cpu as f64 / 1000.0;
        Ok(Some(built))
    })();
    verify_preparation(
        root,
        before,
        result,
        "working-tree-changed: build preparation changed source inputs\n",
    )
}

mod replay;
pub(crate) mod timings;

fn jobs_for(units: &Units, commands: &[Command]) -> Vec<schedule::Job> {
    let recorded =
        timings::Timings::parse(timings::RECORDED, || {}).expect("recorded scheduling timings");
    jobs_with_timings(units, commands, &recorded)
}

fn jobs_with_timings(
    units: &Units,
    commands: &[Command],
    recorded: &timings::Timings,
) -> Vec<schedule::Job> {
    let publishers: std::collections::BTreeMap<_, _> = commands
        .iter()
        .enumerate()
        .filter_map(|(i, c)| Some((unit_for(units, c)?.publishes.as_deref()?, i)))
        .collect();
    commands
        .iter()
        .map(|c| {
            let unit = unit_for(units, c);
            schedule::Job {
                #[cfg(test)]
                command: c.command.clone(),
                simulator_limit: units.simulator_limit,
                reads: unit.map_or_else(Vec::new, |u| u.prebuilt.clone()),
                publishes: unit.is_some_and(|u| u.publishes.is_some()),
                after: unit
                    .into_iter()
                    .flat_map(|u| &u.prebuilt)
                    .map(|name| publishers[name.as_str()])
                    .collect(),
                simulator_slots: unit.and_then(|u| u.simulator_slots).unwrap_or(1),
                seconds: unit.and_then(|u| u.hourly_seconds).unwrap_or_else(|| {
                    if unit.is_some_and(|u| u.hourly_host() == Platform::Linux) {
                        unit.and_then(|u| u.linux_budget_ms).unwrap_or(0) as f64 / 1000.0
                    } else {
                        recorded.get(timings::identity(c.command.as_str(), unit)).map_or_else(
                            || unit.and_then(|u| u.measured_ms).unwrap_or(0) as f64 / 1000.0,
                            |j| j.seconds,
                        )
                    }
                }),
                exclusive: units
                    .units
                    .iter()
                    .filter(|u| c.units.contains(&u.id))
                    .flat_map(|u| u.exclusive.clone())
                    .chain(
                        unit.filter(|u| artifacts::undeclared(u)).map(|_| "build-directory".into()),
                    )
                    .collect(),
                quiet: unit_for(units, c).is_some_and(artifacts::undeclared)
                    || units.units.iter().any(|u| c.units.contains(&u.id) && u.quiet),
            }
        })
        .collect()
}

fn early_row(units: &Units, c: &Command, j: &schedule::Job) -> bool {
    !j.quiet
        && !j.exclusive.iter().any(|r| r == "build-directory")
        && unit_for(units, c).is_some_and(|u| {
            !product_phase(u) && (u.builds.is_some() || artifact_key(Some(u), &u.check).is_some())
        })
}

fn product_phase(unit: &crate::units::Unit) -> bool {
    unit.publishes.is_some() || !unit.prebuilt.is_empty()
}

fn artifact_key(unit: Option<&crate::units::Unit>, check: &str) -> Option<String> {
    artifacts::Plan::key(check).filter(|_| {
        unit.is_none_or(|u| {
            u.prepare.is_none()
                && !artifacts::undeclared(u)
                && (u.builds.is_none()
                    || u.build_prepare.is_some()
                    || u.tool_build.is_some()
                    || product_phase(u))
        })
    })
}

fn compilation_job(
    units: &Units,
    commands: &[Command],
    jobs: &[schedule::Job],
    early: &[bool],
) -> schedule::Job {
    schedule::Job {
        exclusive: std::iter::once("build-directory".into())
            .chain(
                jobs.iter()
                    .enumerate()
                    .filter(|(i, _)| {
                        let unit = unit_for(units, &commands[*i]);
                        shared_preparation(unit, early[*i])
                            && !unit.is_some_and(product_phase)
                            && artifact_key(
                                unit,
                                unit.map_or(commands[*i].command.as_str(), |u| &u.check),
                            )
                            .is_some()
                    })
                    .flat_map(|(_, j)| j.exclusive.clone()),
            )
            .collect(),
        ..Default::default()
    }
}

struct Dispatch {
    jobs: Vec<schedule::Job>,
    early: Vec<bool>,
    targets: Vec<Option<String>>,
    limits: Vec<Limits>,
    recorded: timings::Timings,
}

impl Dispatch {
    fn new(units: &Units, commands: &[Command]) -> Self {
        let recorded =
            timings::Timings::parse(timings::RECORDED, || {}).expect("recorded scheduling timings");
        let jobs = jobs_with_timings(units, commands, &recorded);
        let limits = commands
            .iter()
            .map(|command| Limits::for_row(command, unit_for(units, command), &recorded))
            .collect();
        let mut names = std::collections::HashSet::new();
        let (early, targets) = commands
            .iter()
            .zip(&jobs)
            .map(|(command, job)| {
                let early = early_row(units, command, job);
                let unit = unit_for(units, command);
                let check = unit.map_or(command.command.as_str(), |u| &u.check);
                let declared =
                    unit.is_some_and(|u| u.builds.is_some() && !artifacts::undeclared(u));
                let private = unit.is_some_and(|u| product_phase(u) && u.prepare.is_none())
                    || early && artifacts::Plan::key(check).is_some()
                    || !declared
                        && shared_preparation(unit, early)
                        && artifact_key(unit, check).is_some();
                let target = private.then(|| {
                    let name = row_directory(command, unit);
                    assert!(names.insert(name.clone()), "duplicate hourly target directory {name}");
                    name
                });
                (early, target)
            })
            .unzip();
        Self { jobs, early, targets, limits, recorded }
    }
}

#[doc(hidden)]
pub fn planned_private_targets(
    root: &std::path::Path,
    platform: Platform,
) -> Result<BTreeMap<String, Vec<String>>, String> {
    let units = Units::load(root, None)?;
    let commands = commands_for(&units, platform);
    let layout = Dispatch::new(&units, &commands);
    Ok(layout
        .targets
        .into_iter()
        .zip(commands)
        .filter_map(|(name, row)| name.map(|name| (name, row.units)))
        .collect())
}

#[cfg(test)]
fn parallel(
    root: &std::path::Path,
    units: &Units,
    commands: &mut [Command],
    start: Instant,
    workers: usize,
    test_threads: usize,
    processor_class: ProcessorClass,
) -> bool {
    let layout = Dispatch::new(units, commands);
    dispatch(root, units, commands, start, (workers, test_threads), processor_class, layout)
}

fn dispatch(
    root: &std::path::Path,
    units: &Units,
    commands: &mut [Command],
    start: Instant,
    (workers, test_threads): (usize, usize),
    processor_class: ProcessorClass,
    layout: Dispatch,
) -> bool {
    layout.announce(units, commands);
    let Dispatch { mut jobs, early, targets, limits, .. } = layout;
    let target = root.join("target");
    let hourly = target.join(STORAGE_NAME);
    let storage =
        match std::fs::create_dir_all(&target).and_then(|()| tempfile::tempdir_in(&target)) {
            Ok(storage) => storage,
            Err(e) => {
                for c in commands {
                    c.status = "failed".into();
                    c.log_tail = Some(e.to_string());
                }
                return false;
            }
        };
    for (command, job) in commands.iter_mut().zip(&jobs) {
        command.resources = job.exclusive.clone();
        command.shared_resources = job.reads.clone();
        command.simulator_slots = job.reserved_simulator_slots();
    }
    let compilation = jobs.len();
    jobs.push(compilation_job(units, commands, &jobs, &early));
    let mut pending: Vec<_> = commands
        .iter()
        .enumerate()
        .filter_map(|(i, c)| (c.status == "not_started").then_some(i))
        .collect();
    let mut active: Vec<(usize, usize)> = vec![];
    let mut interrupted = false;
    #[cfg(debug_assertions)]
    let mut visits = 0;
    enum Done {
        Built(Vec<Command>, Vec<Option<artifacts::Plan>>, bool),
        Ran(usize, Box<Command>, bool),
    }
    std::thread::scope(|scope| {
        let (send, receive) = std::sync::mpsc::channel();
        let build_send = send.clone();
        let mut building = commands.to_vec();
        let storage_path = storage.path();
        let early_ref = &early;
        let limits_ref = &limits;
        scope.spawn(move || {
            let (plans, stopped) = prepare_shared(
                root,
                units,
                &mut building,
                storage_path,
                start,
                (early_ref, limits_ref),
            );
            let _ = build_send.send(Done::Built(building, plans, stopped));
        });
        let mut plans: Vec<Option<artifacts::Plan>> = vec![None; commands.len()];
        let mut completed = vec![false; commands.len()];
        let mut built = false;
        loop {
            if built {
                pending.retain(|&i| {
                    #[cfg(debug_assertions)]
                    {
                        visits += 1;
                    }
                    let failed = jobs[i]
                        .after
                        .iter()
                        .copied()
                        .find(|&p| completed[p] && commands[p].status != "passed");
                    if let Some(p) = failed {
                        let publisher = commands[p].command.clone();
                        let reason = format!(
                            "refused: publisher {publisher} failed; fix it and rerun hourly"
                        );
                        commands[i].status = "refused".into();
                        commands[i].refused_by = Some(publisher);
                        commands[i].log_tail = Some(reason);
                    }
                    failed.is_none()
                });
            }
            while !interrupted && active.len() + usize::from(!built) < workers {
                let indices: Vec<_> =
                    active.iter().map(|r| r.0).chain((!built).then_some(compilation)).collect();
                let eligible: Vec<_> = pending
                    .iter()
                    .copied()
                    .filter(|&i| {
                        #[cfg(debug_assertions)]
                        {
                            visits += 1;
                        }
                        (early[i] || built) && jobs[i].after.iter().all(|&p| completed[p])
                    })
                    .collect();
                let Some(i) = schedule::next_counted(&jobs, &eligible, &indices, false, || {
                    #[cfg(debug_assertions)]
                    {
                        visits += 1;
                    }
                    true
                }) else {
                    break;
                };
                pending.retain(|&p| p != i);
                let worker = (0..workers)
                    .find(|w| (built || *w != 0) && active.iter().all(|r| r.1 != *w))
                    .unwrap();
                let mut command = commands[i].clone();
                #[cfg(debug_assertions)]
                if !active.is_empty()
                    && jobs[i].exclusive.iter().any(|r| r == "build-directory")
                    && active
                        .iter()
                        .any(|(j, _)| jobs[*j].exclusive.iter().any(|r| r == "build-directory"))
                {
                    command.dispatch_work.artifact_write_overlaps += 1;
                }
                active.push((i, worker));
                command.worker = worker;
                let send = send.clone();
                let mut plan = plans[i].clone();
                let is_early = early[i];
                let target = targets[i].as_ref().map(|name| hourly.join(name));
                let simulator = command.simulator_slots.is_some();
                let test_threads = if simulator { 1 } else { test_threads };
                let shared_products = jobs[i]
                    .exclusive
                    .iter()
                    .filter(|r| r.starts_with("target/skelios/"))
                    .cloned()
                    .collect();
                let storage_path = storage.path();
                let limits = limits[i];
                let alone = jobs[i].quiet
                    || jobs[i].exclusive.iter().any(|r| r == "checkout")
                    || workers == 1;
                let comparable = plan.as_ref().is_none_or(|p| p.cacheable());
                scope.spawn(move || {
                    let unit = unit_for(units, &command);
                    let mut prepared = plan.is_some()
                        || unit.is_none_or(|u| u.prepare.is_none() && u.builds.is_none());
                    let begun = Instant::now();
                    command.start_offset_seconds = begun.duration_since(start).as_secs_f64();
                    if is_early {
                        command.execution = "declared-build".into();
                    }
                    let result = artifacts::Guard::new(
                        root,
                        storage_path,
                        unit.is_some_and(|u| u.builds.is_some() && !artifacts::undeclared(u)),
                        test_threads,
                    )
                    .and_then(|mut guard| {
                        let trace = command
                            .apple_trace_request
                            .as_ref()
                            .map(|id| {
                                let identity = timings::identity(command.command.clone(), unit);
                                apple_trace::Capture::begin(root, &mut guard, id.clone(), identity)
                            })
                            .transpose()?;
                        Ok((guard, trace))
                    });
                    let interrupted = match result {
                        Ok((mut guard, trace)) => {
                            guard.shared_products = shared_products;
                            guard.shared_build_directory = command
                                .resources
                                .iter()
                                .any(|resource| resource == "build-directory");
                            guard.simulator = simulator;
                            guard.native_cache = unit.is_some_and(|u| {
                                u.exclusive
                                    .iter()
                                    .any(|r| r.starts_with("cache:apple-") || r == "cache:carrier")
                            });
                            guard.prebuilt = unit.map_or_else(Vec::new, |u| u.prebuilt.clone());
                            guard.publishes = unit.and_then(|u| u.publishes.clone());
                            if let Some(target) = &target {
                                guard.own_target(target);
                            }
                            let mut preparation_error = None;
                            if admitted_preparation(unit, is_early) {
                                let unit = unit.unwrap();
                                let deadline = Deadline::new(begun, limits.prepare);
                                command.build_start_offset_seconds =
                                    begun.duration_since(start).as_secs_f64();
                                match prepare_admitted(
                                    root,
                                    unit,
                                    &mut guard,
                                    (
                                        &storage_path.join(format!("early-{i}")),
                                        target.as_deref().filter(|_| is_early),
                                    ),
                                    &mut command,
                                    deadline,
                                ) {
                                    Ok(built) => {
                                        command.execution = if built.is_some() {
                                            "artifacts"
                                        } else {
                                            "declared-build"
                                        }
                                        .into();
                                        plan = built;
                                    }
                                    Err(error) => preparation_error = Some((deadline, error)),
                                }
                                command.build_seconds = begun.elapsed().as_secs_f64();
                                prepared = unit.prepare.is_none();
                            }
                            let run_begun = Instant::now();
                            command.start_offset_seconds =
                                run_begun.duration_since(start).as_secs_f64();
                            #[cfg(debug_assertions)]
                            let mut artifact_runs = 0;
                            let interrupted = if let Some((deadline, error)) = preparation_error {
                                preparation_failed(&mut command, unit, deadline, error)
                            } else {
                                run_one(
                                    root,
                                    &mut command,
                                    (units, unit),
                                    Deadline::new(run_begun, limits.run),
                                    (alone && comparable).then_some(processor_class),
                                    prepared,
                                    |_, step, deadline| match &plan {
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
                                )
                            };
                            // Finish removing private test snapshots before the next row can trace.
                            drop(plan);
                            if let Some(trace) = trace.filter(|_| command.status == "passed") {
                                match trace.finish(root, command.simulator_slots) {
                                    Ok(row) => command.apple_trace = Some(row),
                                    Err(reason) => {
                                        record_error(&mut command, reason);
                                    }
                                }
                            }
                            #[cfg(debug_assertions)]
                            {
                                command.dispatch_work.artifact_runs += artifact_runs;
                                let (builds, denied) = guard.counts();
                                command.dispatch_work.shared_builds += builds;
                                command.dispatch_work.undeclared_builds += denied;
                                if denied > 0 {
                                    command.execution = "undeclared".into();
                                }
                            }
                            interrupted
                        }
                        Err(reason) => {
                            command.status = "failed".into();
                            command.log_tail = Some(reason);
                            false
                        }
                    };
                    command.seconds = start.elapsed().as_secs_f64() - command.start_offset_seconds;
                    let _ = send.send(Done::Ran(i, Box::new(command), interrupted));
                });
            }
            if active.is_empty() && built {
                break;
            }
            match receive.recv().expect("hourly worker completion") {
                Done::Built(prepared, ready, stopped) => {
                    for (i, command) in prepared.into_iter().enumerate().filter(|(i, _)| !early[*i])
                    {
                        commands[i] = command;
                    }
                    plans = ready;
                    for (i, plan) in plans.iter().enumerate().filter(|(i, _)| !early[*i]) {
                        if plan.is_some()
                            && !unit_for(units, &commands[i]).is_some_and(product_phase)
                        {
                            jobs[i].reads.push("build-directory".into());
                            commands[i].shared_resources = jobs[i].reads.clone();
                        }
                    }
                    built = true;
                    interrupted |= stopped;
                    for &i in &pending {
                        completed[i] = commands[i].status != "not_started";
                    }
                    pending.retain(|&i| commands[i].status == "not_started");
                }
                Done::Ran(i, command, stopped) => {
                    commands[i] = *command;
                    completed[i] = true;
                    interrupted |= stopped;
                    active.retain(|r| r.0 != i);
                }
            }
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
    let deadline = Some(Instant::now() + HELPER_LIMIT);
    let diff = capture(root, &["git", "diff", "--no-ext-diff", "--binary", "HEAD"], &[], deadline)?;
    let names =
        capture(root, &["git", "ls-files", "--others", "--exclude-standard", "-z"], &[], deadline)?;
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

#[cfg(test)]
mod regressions_tests;

#[cfg(test)]
pub(crate) mod apple_trace_tests;

#[cfg(test)]
mod platform_tests;
