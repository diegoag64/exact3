//! A partial per-kind run cannot stand in for the complete reading.
use std::{fs, path::Path, process::Command};

#[test]
fn per_kind_reader_refuses_missing_workloads_and_short_cells() {
    let runner = env!("CARGO_BIN_EXE_exact-js-bench");
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("reading/micro.py");
    let work = std::env::temp_dir().join(format!("js-micro-reading-{}", std::process::id()));
    let inputs = work.join("input");
    fs::create_dir_all(&inputs).unwrap();
    let names = Command::new(runner).arg("micro-list").output().unwrap();
    assert!(names.status.success());
    let names = String::from_utf8(names.stdout).unwrap();
    let refuse = |samples: &str, why: &str| {
        let result = Command::new("python3")
            .arg(&script)
            .arg(&work)
            .args([runner, runner])
            .arg(work.join("results"))
            .env("BENCH_SAMPLES", samples)
            .output()
            .unwrap();
        assert!(!result.status.success());
        let message = String::from_utf8(result.stderr).unwrap();
        assert!(message.contains(why), "{message}");
    };
    fs::write(inputs.join("micro.list"), &names).unwrap();
    refuse("0", "at least eleven");
    refuse("10", "at least eleven");
    refuse("11", "workloads without inputs");
    fs::write(
        inputs.join("micro.list"),
        names.lines().skip(1).collect::<Vec<_>>().join("\n"),
    )
    .unwrap();
    refuse("11", "workload manifest differs");
    fs::remove_dir_all(work).unwrap();
}

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("js-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// Seeded failure: a micro reading that starts the first baseline although preparation built
/// only Hermes (a leftover `g1-first` in the directory) is refused by the engines it names.
#[test]
fn per_kind_reader_starts_only_prepared_engines() {
    let runner = env!("CARGO_BIN_EXE_exact-js-bench");
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("reading/micro.py");
    let work = scratch("micro-engines");
    let inputs = work.join("input");
    fs::create_dir_all(&inputs).unwrap();
    let names = Command::new(runner).arg("micro-list").output().unwrap();
    let names = String::from_utf8(names.stdout).unwrap();
    fs::write(inputs.join("micro.list"), &names).unwrap();
    for name in names.split_whitespace() {
        fs::write(inputs.join(format!("m-{name}.answer")), "").unwrap();
    }
    fs::write(work.join("baselines.json"), "[\"hermes\"]\n").unwrap();
    fs::write(work.join("g1-first"), "").unwrap();
    let result = Command::new("python3")
        .arg(&script)
        .arg(&work)
        .args([runner, runner])
        .arg(work.join("results"))
        .env("BENCH_SAMPLES", "11")
        .output()
        .unwrap();
    let message = String::from_utf8(result.stderr).unwrap();
    assert!(!result.status.success());
    assert!(
        message.contains("['hermes'] (engines exact, hermes)"),
        "{message}"
    );
    fs::remove_dir_all(work).unwrap();
}

/// Seeded failure: a reading without the first baseline judges no Hermes floor. The ratios are
/// the 2026-11-30 reading's.
#[test]
fn throughput_judges_hermes_floors_without_the_first_baseline() {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("reading/bars.py");
    let results = scratch("bars-throughput");
    let bars = |j4: f64| {
        let ratios: Vec<String> = ["j1", "j1-1", "j1-2", "j1-4", "j3-4", "j6", "j7"]
            .iter()
            .map(|job| format!("\"{job}\": 1.0"))
            .chain([format!("\"j4\": {j4}"), "\"j5\": 0.0791".into()])
            .collect();
        let summary = format!(
            "{{\"cells\": {{}}, \"ratios\": {{\"hermes\": {{{}}}}}}}",
            ratios.join(", ")
        );
        fs::write(results.join("summary.json"), summary).unwrap();
        let out = Command::new("python3")
            .arg(&script)
            .arg("throughput")
            .arg(&results)
            .output()
            .unwrap();
        (out.status.code(), String::from_utf8(out.stdout).unwrap())
    };
    let (status, out) = bars(0.1253);
    assert_eq!(status, Some(1), "{out}");
    assert!(out.contains("G2 j4 / Hermes: 0.1253 against 0.6"), "{out}");
    assert!(out.contains("G2 j5 / Hermes: 0.0791 against 0.6"), "{out}");
    assert!(
        out.contains("G2 mean / first: unmeasured against 1.3"),
        "{out}"
    );
    assert!(
        out.contains("misses G2 j4 / Hermes, G2 j5 / Hermes; unmeasured"),
        "{out}"
    );
    fs::remove_dir_all(results).unwrap();
}

/// Seeded failure: preparation that deletes a directory holding, or held by, an input it was
/// given. Each input here is refused before the first deletion, naming the directory.
#[test]
fn preparation_refuses_inputs_it_would_remove() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let script = manifest.join("reading/prepare.py");
    let target = manifest.join("../../target");
    let work = scratch("prepare-overlap");
    let refuse = |source: &Path, archive: Option<&Path>, why: &str| {
        let mut command = Command::new("python3");
        command
            .arg(&script)
            .arg(&work)
            .env("EXACT_HERMES_SOURCE", source)
            .env_remove("EXACT_JS_FIRST_ARCHIVE");
        if let Some(archive) = archive {
            command.env("EXACT_JS_FIRST_ARCHIVE", archive);
        }
        let result = command.output().unwrap();
        let message = String::from_utf8(result.stderr).unwrap();
        assert!(!result.status.success());
        assert!(message.contains(why), "{message}");
        assert!(message.contains("move the input outside"), "{message}");
    };
    let absent = format!("absent-{}", std::process::id());
    let elsewhere = work.join("elsewhere");
    refuse(
        &target.join("g1-hermes-src").join(&absent),
        None,
        "overlaps target/g1-hermes-src,",
    );
    refuse(&work.join("results/hermes"), None, "results,");
    refuse(&work, None, "results,");
    let archive = target.join("g1-first-src").join(&absent);
    refuse(&elsewhere, Some(&archive), "overlaps target/g1-first-src,");
    assert!(!work.join("results").exists() && !work.join("baselines.json").exists());
    fs::remove_dir_all(work).unwrap();
}
