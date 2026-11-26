use super::{
    sync_clock::Input,
    sync_data::Case,
    sync_run::{self, Run},
};
use exact_store_api::StoreDirectory;
use exact_store_file_host::{Directory, Handle, Io as FileIo};
use exact_store_sqlite::SqliteDirectory;
use std::{
    process::Command,
    time::{Duration, Instant},
};

#[allow(dead_code)]
#[derive(Clone, Copy, Default)]
struct Io {
    calls: u64,
    bytes: u64,
    wal_calls: u64,
    wal_bytes: u64,
}

#[allow(dead_code)]
#[path = "../../../file-host/tests/comparison/vfs.rs"]
mod vfs;

const CASE: &str = "EXACT_COLLECTION_FIRST_SYNC_CASE";

fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1_000.0
}

#[allow(dead_code)]
fn milliseconds(start: Instant) -> f64 {
    ms(start.elapsed())
}

fn percentiles(mut samples: Vec<Duration>) -> [f64; 4] {
    samples.sort_unstable();
    let n = samples.len();
    assert!(n != 0);
    let median = (ms(samples[(n - 1) / 2]) + ms(samples[n / 2])) / 2.0;
    [
        median,
        ms(samples[(n * 95).div_ceil(100) - 1]),
        ms(samples[(n * 99).div_ceil(100) - 1]),
        ms(samples[n - 1]),
    ]
}

fn report(case: Case, backend: &str, pass: &str, run: Run<FileIo>) {
    let label = case.label();
    let work = &run.work;
    println!(
        "TOTAL,{label},{backend},{pass},{:.6},{:.6},{:.2},{:.5},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{:.6},{:.6},{:.6},{:.6}",
        ms(run.barrier), ms(run.rest), case.rows as f64 / run.rest.as_secs_f64(),
        run.io.write_bytes as f64 / run.input_bytes as f64,
        run.input_bytes, run.live_bytes, run.io.write_bytes, run.io.read_calls, run.io.read_bytes,
        run.min_packet, run.max_packet, run.bulk,
        work.actual.seeks, work.limit.seeks, work.actual.returned, work.limit.returned,
        work.actual.submitted, work.limit.submitted,
        work.commits, work.barriers, work.maintenance, work.receipts,
        ms(run.source), ms(run.apply), ms(run.store.commit), ms(run.store.maintenance),
    );
    println!(
        "POINT,{label},{backend},{pass},{},{},{}",
        work.point_max.seeks, work.point_max.returned, work.point_max.submitted
    );
    for input in [Input::Edit, Input::Demand] {
        let selected: Vec<_> = run
            .samples
            .iter()
            .filter(|sample| sample.due.input == input)
            .collect();
        let n = selected.len();
        let [median, p95, p99, max] =
            percentiles(selected.iter().map(|sample| sample.latency).collect());
        let waited = selected
            .iter()
            .filter(|sample| sample.issued > sample.due.at + Duration::from_millis(1))
            .count();
        println!("LATENCY,{label},{backend},{pass},{input:?},{n},{median:.6},{p95:.6},{p99:.6},{max:.6},{waited}");
        for sample in selected {
            println!(
                "SAMPLE,{label},{backend},{pass},{input:?},{:.6},{:.6},{:.6}",
                ms(sample.due.at),
                ms(sample.issued),
                ms(sample.replied)
            );
        }
    }
}

#[test]
#[ignore = "launched in a fresh process by first_sync_readings"]
fn first_sync_reading_child() {
    let case = std::env::var(CASE).expect("run first_sync_readings to select a reading");
    let [backend, rows, shape, keys, direction, pass]: [&str; 6] =
        case.split(',').collect::<Vec<_>>().try_into().unwrap();
    let case = Case {
        rows: rows.parse().unwrap(),
        mixed: shape.parse().unwrap(),
        scattered: keys.parse().unwrap(),
        reverse: direction.parse().unwrap(),
    };
    let dir = tempfile::tempdir().unwrap();
    let run = match backend {
        "files" => {
            let directory = Directory::default();
            sync_run::run(
                case,
                || directory.open(dir.path(), 1).unwrap(),
                Handle::take_io,
            )
        }
        "sqlite" => {
            let meter = vfs::Meter::new();
            sync_run::run(
                case,
                || SqliteDirectory::open_exclusive(dir.path(), 1).unwrap(),
                |_| meter.take(),
            )
        }
        _ => panic!("unknown first sync backend {backend}"),
    };
    report(case, backend, pass, run);
}

fn peak_bytes(report: &str) -> Option<u64> {
    if cfg!(target_os = "macos") {
        report.lines().find_map(|line| {
            let (value, _) = line.trim().split_once("  maximum resident set size")?;
            value.trim().parse().ok()
        })
    } else {
        report.lines().find_map(|line| {
            let (_, value) = line
                .trim()
                .split_once("Maximum resident set size (kbytes):")?;
            Some(value.trim().parse::<u64>().ok()? * 1024)
        })
    }
}

fn read(case: Case, backend: &str, pass: usize) -> Result<(), String> {
    let label = case.label();
    let selection = format!(
        "{backend},{},{},{},{},{pass}",
        case.rows, case.mixed, case.scattered, case.reverse
    );
    let flag = if cfg!(target_os = "macos") {
        "-l"
    } else {
        "-v"
    };
    let result = Command::new("/usr/bin/time")
        .arg(flag)
        .arg(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "sync_reading::first_sync_reading_child",
            "--ignored",
            "--nocapture",
        ])
        .env(CASE, selection)
        .output()
        .unwrap();
    let stderr = String::from_utf8(result.stderr).unwrap();
    let stdout = String::from_utf8(result.stdout).unwrap();
    if !result.status.success() {
        return Err(format!(
            "{label},{backend},{pass}: {}\n{stdout}{stderr}",
            result.status
        ));
    }
    let rss = peak_bytes(&stderr).ok_or_else(|| format!("no peak resident memory: {stderr}"))?;
    for line in stdout.lines().filter(|line| {
        line.starts_with("TOTAL,")
            || line.starts_with("POINT,")
            || line.starts_with("LATENCY,")
            || line.starts_with("SAMPLE,")
    }) {
        println!("{line}");
    }
    assert!(stdout.lines().any(|line| line.starts_with("TOTAL,")));
    println!("RSS,{label},{backend},{pass},{rss}");
    Ok(())
}

fn readings(sizes: &[(usize, bool)], passes: usize) {
    let mut failures = Vec::new();
    for pass in 0..passes {
        let order = if pass % 2 == 0 {
            ["files", "sqlite"]
        } else {
            ["sqlite", "files"]
        };
        for &(rows, mixed) in sizes {
            for scattered in [false, true] {
                for reverse in [false, true] {
                    let case = Case {
                        rows,
                        mixed,
                        scattered,
                        reverse,
                    };
                    for backend in order {
                        if let Err(error) = read(case, backend, pass + 1) {
                            eprintln!("{error}");
                            failures.push(error);
                        }
                    }
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} first-sync readings failed",
        failures.len()
    );
}

#[test]
#[ignore = "hourly large first-sync readings"]
fn first_sync_hourly() {
    readings(
        &[
            (64_000, false),
            (512_000, false),
            (3_000, true),
            (24_000, true),
        ],
        1,
    );
}

#[test]
#[ignore = "three alternating release runs of every first-sync case"]
fn first_sync_readings() {
    readings(
        &[
            (1_000, false),
            (8_000, false),
            (64_000, false),
            (512_000, false),
            (3_000, true),
            (24_000, true),
        ],
        3,
    );
}
