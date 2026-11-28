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
