#![cfg(all(windows, target_arch = "x86_64"))]

use exact_toolchain::{pack_component_verified, Component, Pack, TARGET};
use std::{collections::BTreeMap, fs, process::Command};

const BOOTSTRAP: &str = env!("CARGO_BIN_EXE_exact-bootstrap");

#[test]
fn pinned_launch_reuses_and_restamps_the_installed_windows_tree() {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("sample app");
    let cache = temp.path().join("local cache");
    let pack = Pack {
        directory: temp.path().join("bundle"),
        origin: temp.path().join("origin"),
        commit: "b".repeat(40),
        target: TARGET.into(),
    };
    fs::create_dir(&app).unwrap();
    fs::create_dir_all(pack.directory.join("bin")).unwrap();
    // Use a real PE payload whose target command identifies the child.
    fs::copy(BOOTSTRAP, pack.directory.join("bin/exact.exe")).unwrap();
    fs::write(pack.directory.join("data"), b"payload").unwrap();
    let packed = pack_component_verified(&pack, Component::Core, BTreeMap::new()).unwrap();
    let pin = serde_json::json!({"toolchain":format!("sha256:{}", packed.hash)});
    fs::write(app.join("app.json"), pin.to_string()).unwrap();
    let bootstrap = || {
        let mut command = Command::new(BOOTSTRAP);
        command
            .arg(&app)
            .arg(&pack.origin)
            .arg(&cache)
            .arg("--airgapped-origin");
        command
    };
    let launch = |verify| {
        let mut command = bootstrap();
        if verify {
            command.arg("--verify");
        }
        let output = command
            .args(["--", "target"])
            .env("EXACT_TOOLCHAIN_WORK_COUNTS", "1")
            .output()
            .unwrap();
        let log = String::from_utf8(output.stderr).unwrap();
        assert!(output.status.success(), "{log}");
        assert_eq!(String::from_utf8(output.stdout).unwrap().trim(), TARGET);
        log
    };
    let cold = launch(false);
    assert!(
        cold.contains(&format!("fetched_bytes={}", packed.archive_bytes)),
        "{cold}"
    );
    let warm = launch(false);
    assert!(warm.contains("fetched_bytes=0"), "{warm}");
    assert!(!warm.contains("toolchain-hash installed"), "{warm}");
    let entry = cache.join(&packed.hash);
    let marker = || fs::read(entry.join(".complete.json")).unwrap();
    let before = marker();
    let data = entry.join("data");
    let replacement = temp.path().join("restored");
    fs::copy(&data, &replacement).unwrap();
    fs::rename(replacement, &data).unwrap();
    let restored = launch(false);
    assert!(restored.contains("fetched_bytes=0"), "{restored}");
    assert_ne!(before, marker());
    let after = marker();
    assert!(!launch(false).contains("toolchain-hash installed"));
    assert!(launch(true).contains("fetched_bytes=0"));
    assert_eq!(after, marker());

    let child = bootstrap().args(["--", "unknown"]).output().unwrap();
    assert_eq!(child.status.code(), Some(3));
    let stderr = String::from_utf8(child.stderr).unwrap();
    assert!(
        stderr.contains("fetched_bytes=0") && stderr.contains("toolchain.usage"),
        "{stderr}"
    );
}

#[test]
fn unsupported_update_leaves_the_pin_and_cache_alone() {
    let root = tempfile::tempdir().unwrap();
    let app = root.path().join("app");
    let cache = root.path().join("cache");
    fs::create_dir(&app).unwrap();
    let pin = app.join("app.json");
    fs::write(&pin, b"{}").unwrap();
    let output = Command::new(BOOTSTRAP)
        .arg(&app)
        .arg(root.path().join("origin"))
        .arg(&cache)
        .args(["--airgapped-origin", "--", "update"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(3));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("toolchain.unsupported-host"), "{stderr}");
    assert_eq!(fs::read(pin).unwrap(), b"{}");
    assert!(!cache.exists());
}
