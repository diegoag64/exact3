use exact_toolchain::{digest, install, Component, Fetch, File, Manifest};
use flate2::{write::GzEncoder, Compression};
use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Output},
    time::Instant,
};

const LINUX: &str = "x86_64-unknown-linux-gnu";
const MAC: &str = "aarch64-apple-darwin";
const BOOTSTRAP: &str = env!("CARGO_BIN_EXE_exact-bootstrap");
const CORE: &[u8] = b"#!/bin/sh\nprintf 'target fixture ran\\n'\n";

fn host_and_other() -> (&'static str, &'static str) {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        (MAC, LINUX)
    } else {
        (LINUX, MAC)
    }
}

fn stage(root: &Path) {
    for dir in ["origin", "input/bin", "app"] {
        fs::create_dir_all(root.join(dir)).unwrap();
    }
    let core = root.join("input/bin/exact");
    fs::write(&core, CORE).unwrap();
    fs::set_permissions(core, fs::Permissions::from_mode(0o755)).unwrap();
}

fn launch(root: &Path, hash: &str, flags: &[&str]) -> Output {
    fs::write(
        root.join("app/app.json"),
        serde_json::json!({"toolchain": format!("sha256:{hash}")}).to_string(),
    )
    .unwrap();
    Command::new(BOOTSTRAP)
        .arg(root.join("app"))
        .arg(root.join("origin"))
        .arg(root.join("cache"))
        .args(flags)
        .args(["--", "version"])
        .env("EXACT_TOOLCHAIN_WORK_COUNTS", "1")
        .output()
        .unwrap()
}

fn packed(root: &Path, target: &str) -> Output {
    let parts = root.join("parts.json");
    fs::write(&parts, "{}").unwrap();
    Command::new(BOOTSTRAP)
        .arg("pack")
        .arg(root.join("input"))
        .args(["a".repeat(40), target.into()])
        .arg(root.join("origin"))
        .arg("core")
        .arg(parts)
        .output()
        .unwrap()
}

// A valid pinned archive except for its chosen target field.
fn archived(root: &Path, target: Option<&str>) -> String {
    let mut manifest = serde_json::to_value(Manifest {
        version: 2,
        commit: "a".repeat(40),
        target: target.unwrap_or_default().into(),
        files: BTreeMap::from([(
            "bin/exact".into(),
            File {
                sha256: digest(CORE),
                bytes: CORE.len() as u64,
                executable: true,
            },
        )]),
        component: Component::Core,
        parts: BTreeMap::new(),
    })
    .unwrap();
    if target.is_none() {
        manifest.as_object_mut().unwrap().remove("target");
    }
    let mut tar = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::default()));
    for (name, data, mode) in [
        ("bin/exact", CORE, 0o755),
        (
            "manifest.json",
            &serde_json::to_vec(&manifest).unwrap(),
            0o644,
        ),
    ] {
        let mut header = tar::Header::new_ustar();
        header.set_size(data.len() as u64);
        header.set_mode(mode);
        header.set_cksum();
        tar.append_data(&mut header, name, data).unwrap();
    }
    let bytes = tar.into_inner().unwrap().finish().unwrap();
    let hash = digest(&bytes);
    fs::write(root.join("origin").join(format!("{hash}.tar.gz")), bytes).unwrap();
    hash
}

#[test]
fn native_pack_launches() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    stage(root);
    let pack = packed(root, host_and_other().0);
    assert!(
        pack.status.success(),
        "{}",
        String::from_utf8_lossy(&pack.stderr)
    );
    let record: serde_json::Value = serde_json::from_slice(&pack.stdout).unwrap();
    let run = launch(root, record["hash"].as_str().unwrap(), &[]);
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(run.stdout, b"target fixture ran\n");
}

#[test]
fn linux_archive_keeps_its_bytes() {
    let tmp = tempfile::tempdir().unwrap();
    stage(tmp.path());
    let pack = packed(tmp.path(), LINUX);
    assert!(pack.status.success(), "{pack:?}");
    let record: serde_json::Value = serde_json::from_slice(&pack.stdout).unwrap();
    assert_eq!(
        record["hash"],
        "8b8929b461ed6378ceeac000dfab349d3c708ad3e782126bf8722de89d984e1c"
    );
}

#[test]
fn seeded_foreign_target_is_named_before_core_runs() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    stage(root);
    let (host, foreign) = host_and_other();
    let hash = archived(root, Some(foreign));
    let remedy = "run the bootstrap built for the pack's target or pin a pack built for this host";
    let run = launch(root, &hash, &[]);
    assert!(
        !run.status.success() && run.stdout.is_empty(),
        "foreign core ran"
    );
    let refusal = String::from_utf8_lossy(&run.stderr);
    assert!(
        refusal.contains(foreign) && refusal.contains(host) && refusal.contains(remedy),
        "{refusal}"
    );
    assert!(!root.join("cache").join(&hash).exists());
    assert!(!root.join("app/.exact").exists());
    // A copied, complete entry has the same admission rule as a fetching launch.
    let other_app = root.join("other");
    fs::create_dir(&other_app).unwrap();
    install(
        &Fetch {
            hash: hash.clone(),
            target: foreign.into(),
            origin: root.join("origin").to_str().unwrap().into(),
            cache: root.join("cache"),
        },
        &other_app,
    )
    .unwrap();
    for flags in [&[][..], &["--verify"][..]] {
        let warm = launch(root, &hash, flags);
        let refusal = String::from_utf8_lossy(&warm.stderr);
        assert!(
            !warm.status.success() && warm.stdout.is_empty(),
            "foreign cached core ran"
        );
        assert!(
            refusal.contains(foreign) && refusal.contains(host) && refusal.contains(remedy),
            "{refusal}"
        );
    }
    assert!(!root.join("app/.exact").exists());
}

#[test]
#[cfg(debug_assertions)]
fn warm_admission_hashes_no_payload() {
    for size in [8192, 65536] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        stage(root);
        fs::write(root.join("input/payload"), vec![b'x'; size]).unwrap();
        let pack = packed(root, host_and_other().0);
        assert!(pack.status.success(), "{pack:?}");
        let record: serde_json::Value = serde_json::from_slice(&pack.stdout).unwrap();
        let hash = record["hash"].as_str().unwrap();
        let cold = launch(root, hash, &[]);
        assert!(cold.status.success(), "{cold:?}");
        let started = Instant::now();
        let warm = launch(root, hash, &[]);
        let elapsed = started.elapsed();
        assert!(warm.status.success(), "{warm:?}");
        assert_eq!(warm.stdout, b"target fixture ran\n");
        let work = String::from_utf8_lossy(&warm.stderr);
        assert!(work.contains("fetched_bytes=0"), "{work}");
        assert!(
            !work.contains("toolchain-hash "),
            "warm admission hashed payload: {work}"
        );
        println!("{size} retained bytes: 0 payload bytes hashed, {elapsed:?}");
    }
}

#[test]
fn seeded_unknown_or_missing_target_is_named() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    stage(root);
    let unknown = "unknown-fixture-target";
    let pack = packed(root, unknown);
    assert!(!pack.status.success());
    assert!(
        String::from_utf8_lossy(&pack.stderr).contains(unknown),
        "{pack:?}"
    );
    for (target, name) in [(Some(unknown), unknown), (None, "missing field `target`")] {
        let run = launch(root, &archived(root, target), &[]);
        assert!(!run.status.success() && run.stdout.is_empty(), "{run:?}");
        assert!(
            String::from_utf8_lossy(&run.stderr).contains(name),
            "{run:?}"
        );
    }
}

#[test]
fn real_host_bootstrap_binary_passes_payload_verification() {
    let bytes = fs::read(BOOTSTRAP).expect("read compiled exact-bootstrap binary");
    exact_toolchain::payload::verify_host_executable(
        &bytes,
        exact_toolchain::TARGET,
        "bin/exact-bootstrap",
    )
    .expect("real host exact-bootstrap binary must pass ABI verification");

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::create_dir_all(root.join("good/bin")).unwrap();
    let real_bin = root.join("good/bin/exact");
    if fs::hard_link(BOOTSTRAP, &real_bin).is_err() {
        fs::write(&real_bin, &bytes).unwrap();
        fs::set_permissions(&real_bin, fs::Permissions::from_mode(0o755)).unwrap();
    }

    let verify_ok = Command::new(BOOTSTRAP)
        .args(["verify-payload", "core", exact_toolchain::TARGET])
        .arg(root.join("good"))
        .output()
        .unwrap();
    assert!(
        verify_ok.status.success(),
        "verify-payload should accept real host binary: {}",
        String::from_utf8_lossy(&verify_ok.stderr)
    );

    // A shell script staged in bin/exact must be refused by verify-payload.
    stage(root);
    let verify_bad = Command::new(BOOTSTRAP)
        .args(["verify-payload", "core", exact_toolchain::TARGET])
        .arg(root.join("input"))
        .output()
        .unwrap();
    assert!(
        !verify_bad.status.success(),
        "verify-payload must refuse dummy shell script"
    );
    assert!(
        String::from_utf8_lossy(&verify_bad.stderr).contains("toolchain.payload-invalid"),
        "{}",
        String::from_utf8_lossy(&verify_bad.stderr)
    );
}
