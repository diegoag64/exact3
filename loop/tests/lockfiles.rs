//! Cargo is the freshness oracle, including failures retained as seeds.
use std::{fs, path::Path, process::Command};

fn run(root: &Path) -> serde_json::Value {
    let output = Command::new(env!("CARGO_BIN_EXE_exact-loop"))
        .arg("locks")
        .current_dir(root)
        .output()
        .unwrap();
    serde_json::from_slice(&output.stdout).unwrap()
}

fn fixture(count: usize) -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    assert!(Command::new("git")
        .args(["init", "-q"])
        .current_dir(root.path())
        .status()
        .unwrap()
        .success());
    for i in 0..count {
        let path = root.path().join(format!("p{i}"));
        fs::create_dir_all(path.join("src")).unwrap();
        fs::write(
            path.join("Cargo.toml"),
            format!("[workspace]\n[package]\nname='p{i}'\nversion='0.1.0'\nedition='2021'\n"),
        )
        .unwrap();
        fs::write(path.join("src/lib.rs"), "").unwrap();
        assert!(Command::new("cargo")
            .args(["generate-lockfile", "--offline"])
            .current_dir(&path)
            .status()
            .unwrap()
            .success());
    }
    root
}

fn bound(report: &serde_json::Value, locks: usize) -> bool {
    report["locks_found"] == locks && report["cargo_checks"] == locks
}

#[test]
fn lockfiles_cost_law() {
    for locks in [1, 8] {
        let root = fixture(locks);
        let start = std::time::Instant::now();
        let report = run(root.path());
        assert_eq!(report["passed"], true, "{report}");
        assert!(bound(&report, locks), "{report}");
        eprintln!(
            "locks={locks} cargo_checks={} elapsed_ms={}",
            report["cargo_checks"],
            start.elapsed().as_millis()
        );
    }
}

#[test]
fn lockfiles_refuse_every_stale_manifest_without_writing_and_allow_unused_packages() {
    let root = fixture(2);
    assert_eq!(run(root.path())["passed"], true);
    let before: Vec<_> =
        (0..2).map(|i| fs::read(root.path().join(format!("p{i}/Cargo.lock"))).unwrap()).collect();
    for i in 0..2 {
        let manifest = root.path().join(format!("p{i}/Cargo.toml"));
        let text = fs::read_to_string(&manifest).unwrap().replace("0.1.0", "0.2.0");
        fs::write(manifest, text).unwrap();
    }
    let report = run(root.path());
    assert_eq!(report["passed"], false, "{report}");
    assert_eq!(report["failures"].as_array().unwrap().len(), 2, "{report}");
    for (i, bytes) in before.iter().enumerate() {
        assert_eq!(&fs::read(root.path().join(format!("p{i}/Cargo.lock"))).unwrap(), bytes);
        assert!(report["failures"][i]["fix"].as_str().unwrap().contains("--offline"));
    }
    let root = fixture(1);
    let lock = root.path().join("p0/Cargo.lock");
    let mut text = fs::read_to_string(&lock).unwrap();
    text.push_str("\n[[package]]\nname='unused'\nversion='0.1.0'\n");
    fs::write(&lock, &text).unwrap();
    let report = run(root.path());
    assert_eq!(report["passed"], true, "unused packages are outside Cargo freshness: {report}");
    assert_eq!(fs::read_to_string(lock).unwrap(), text);
}

#[test]
fn lockfiles_refuse_a_dependency_for_a_different_target() {
    let root = fixture(2);
    let manifest = root.path().join("p0/Cargo.toml");
    let text = fs::read_to_string(&manifest).unwrap();
    fs::write(
        manifest,
        format!("{text}\n[target.'cfg(target_os = \"none\")'.dependencies]\np1={{path='../p1'}}\n"),
    )
    .unwrap();
    let report = run(root.path());
    assert_eq!(report["passed"], false, "{report}");
    assert_eq!(report["failures"][0]["lock"], "p0/Cargo.lock");
}
