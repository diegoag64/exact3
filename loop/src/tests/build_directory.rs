//! Files no unit reads, filling the dependency directory, leave a doctest row's verdict unchanged.
use super::*;

const FIXTURE_DEPS: &str = "target/debug/deps";
const PROFILE_DEPS: &str = "debug/deps";
const PROFILE_LOCK: &str = "debug/.cargo-build-lock";

/// The row's processor reading after `files` unread entries are added to `target/debug/deps`.
fn doctest_reading(repo: &Repo, files: usize, build_files: usize) -> (Verdict, u64) {
    let deps = repo.directory.path().join(FIXTURE_DEPS);
    for i in 0..files {
        fs::File::create(deps.join(format!("unread-{i:07}.unread.cgu.0.rcgu.o"))).unwrap();
    }
    let options = GateOptions { remeasure: Some("all".into()), build_files, ..repo.options() };
    let verdict = gate(&options);
    let row = verdict.unit_times.iter().find(|t| t.unit.ends_with("row-000"));
    let reading = row.map_or(0, |t| t.measured_ms);
    println!("{} files: {reading} ms processor", fs::read_dir(&deps).unwrap().count());
    (verdict, reading)
}

#[test]
#[ignore = "fills a dependency directory with 200000 files; about 30 s"]
fn unread_dependency_files_leave_a_doctest_verdict_unchanged() {
    let repo = Repo::new();
    let example = "/// ```compile_fail\n/// let value: u8 = \"text\";\n/// ```\n";
    repo.write("leaf/src/lib.rs", &format!("{}pub fn example() {{}}\n", example.repeat(20)));
    let row =
        "---\ncheck = 'cargo test -p leaf --doc'\ngate = true\nbudget_ms = 500\npackage = 'leaf'\n";
    repo.write_units(row);
    repo.commit();
    repo.write("leaf/edit.txt", "selects the row\n");
    let (_, empty) = doctest_reading(&repo, 0, BUILD_FILES);
    // The seed keeps every file: the reading rises with them and the hard bound refuses it.
    let (seeded, rising) = doctest_reading(&repo, 200_000, usize::MAX);
    let refusal = seeded.failures.iter().map(|f| f.reason.as_str()).collect::<String>();
    assert!(rising > 5000 && refusal.contains("beside 2000"), "{empty} ms, {rising} ms: {refusal}");
    assert!(seeded.budget_misses[0].deps_files >= 200_000);
    let (full, reading) = doctest_reading(&repo, 0, BUILD_FILES);
    assert!(full.passed && reading < 5000, "{empty} ms became {reading} ms: {:?}", full.failures);
}

#[test]
fn a_dependency_directory_keeps_its_lock_deadline_under_an_hour_allowance() {
    use std::sync::mpsc;
    let repo = Repo::new();
    let root = repo.directory.path();
    let build = root.join("target");
    let deps = build.join(PROFILE_DEPS);
    fs::create_dir_all(&deps).unwrap();
    for name in ["a", "b", "c"] {
        fs::write(deps.join(name), "").unwrap();
    }
    repo.write_units(
        "---\ncheck = 'touch target/checked'\ngate = true\nbudget_ms = 1000\npackage = 'leaf'\n",
    );
    repo.commit();
    repo.write("leaf/edit.txt", "select the fixture unit");
    let mut options = repo.options();
    options.budget = Duration::from_secs(3600);
    options.build_files = 2;
    options.remeasure = Some("all".into());
    let lock = build.join(PROFILE_LOCK);
    let lock_name = lock.strip_prefix(&build).unwrap().to_string_lossy().into_owned();
    std::thread::scope(|scope| {
        let (locked, acquired) = mpsc::channel();
        let (unlock, released) = mpsc::channel();
        let holder = scope.spawn(move || {
            let file = fs::File::create(lock).unwrap();
            file.try_lock().unwrap();
            locked.send(()).unwrap();
            released.recv_timeout(Duration::from_secs(45))
        });
        acquired.recv_timeout(FIXTURE_WAIT).expect("the Cargo build lock was not acquired");
        let verdict = gate(&options);
        let retained = fs::read_dir(&deps).map(|entries| entries.count());
        let _ = unlock.send(());
        assert!(verdict.passed, "{verdict:?}");
        assert!(
            verdict.skipped.iter().any(|f| {
                f.unit == "build-directory"
                    && f.reason.starts_with("prune-refused:")
                    && f.reason.contains(&lock_name)
                    && f.reason.contains("busy")
            }),
            "a busy Cargo build lock must refuse pruning without failing the gate: {verdict:?}"
        );
        assert_eq!(retained.unwrap(), 3);
        assert!(root.join("target/checked").is_file());
        assert!(holder.join().unwrap().is_ok(), "the gate waited until the lock was released");
    });
    assert!(gate(&options).passed);
    assert!(!deps.exists(), "pruning did not resume after the lock was released");
}

#[test]
fn a_gate_reusing_every_pass_leaves_the_build_directory_alone() {
    let repo = super::receipts::fixture(false);
    let first = super::receipts::all(&repo);
    let deps = repo.directory.path().join(FIXTURE_DEPS);
    fs::create_dir_all(&deps).unwrap();
    let retained = deps.join("retained");
    fs::write(&retained, "").unwrap();
    let options = GateOptions { all: true, build_files: 0, ..repo.options() };
    let next = gate(&options);
    assert!(next.passed && next.cost.units_run == 0, "{next:?}");
    assert_eq!(next.cost.units_reused, first.cost.units_run);
    assert!(retained.exists(), "receipt reuse touched the build directory");
}

#[test]
fn cargo_dependency_cleanup_skips_foreign_hourly_entries() {
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    for dir in ["fixture-profile/deps", "hourly/deps"] {
        fs::create_dir_all(root.join(dir)).unwrap();
        fs::write(root.join(dir).join("keep"), "fixture").unwrap();
    }
    crate::gate::deps_files(root, 0, Instant::now() + Duration::from_secs(1)).unwrap();
    assert!(!root.join("fixture-profile/deps").exists());
    assert_eq!(fs::read_to_string(root.join("hourly/deps/keep")).unwrap(), "fixture");
}

#[test]
fn deps_files_rechecks_count_and_absence_under_cargo_build_lock() {
    use std::sync::mpsc;

    // Case 1: another process removes deps/ while we wait for .cargo-build-lock.
    {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        let deps = root.join(PROFILE_DEPS);
        fs::create_dir_all(&deps).unwrap();
        for name in ["a", "b", "c"] {
            fs::write(deps.join(name), "").unwrap();
        }
        let lock = root.join(PROFILE_LOCK);
        let (locked_tx, locked_rx) = mpsc::channel();
        let (scanned_tx, scanned_rx) = mpsc::channel();
        let deps_clone = deps.clone();
        std::thread::scope(|scope| {
            let holder = scope.spawn(move || {
                let file = fs::File::create(lock).unwrap();
                file.try_lock().unwrap();
                locked_tx.send(()).unwrap();
                scanned_rx.recv_timeout(FIXTURE_WAIT).unwrap();
                fs::remove_dir_all(&deps_clone).unwrap();
            });
            locked_rx.recv_timeout(FIXTURE_WAIT).unwrap();
            let count = crate::gate::deps_files_with(
                root,
                2,
                Instant::now() + Duration::from_secs(5),
                |_| scanned_tx.send(()).unwrap(),
            )
            .expect("already-removed deps/ must not fail with NotFound");
            assert_eq!(count, 0);
            assert!(!deps.exists());
            holder.join().unwrap();
        });
    }

    // Case 2: another process prunes deps/ and populates fewer than limit fresh files.
    {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        let deps = root.join(PROFILE_DEPS);
        fs::create_dir_all(&deps).unwrap();
        for name in ["a", "b", "c"] {
            fs::write(deps.join(name), "").unwrap();
        }
        let lock = root.join(PROFILE_LOCK);
        let (locked_tx, locked_rx) = mpsc::channel();
        let (scanned_tx, scanned_rx) = mpsc::channel();
        let deps_clone = deps.clone();
        std::thread::scope(|scope| {
            let holder = scope.spawn(move || {
                let file = fs::File::create(lock).unwrap();
                file.try_lock().unwrap();
                locked_tx.send(()).unwrap();
                scanned_rx.recv_timeout(FIXTURE_WAIT).unwrap();
                fs::remove_dir_all(&deps_clone).unwrap();
                fs::create_dir_all(&deps_clone).unwrap();
                fs::write(deps_clone.join("fresh.rlib"), "fresh").unwrap();
            });
            locked_rx.recv_timeout(FIXTURE_WAIT).unwrap();
            let count = crate::gate::deps_files_with(
                root,
                2,
                Instant::now() + Duration::from_secs(5),
                |_| scanned_tx.send(()).unwrap(),
            )
            .expect("recreated small deps/ must succeed");
            assert_eq!(count, 1);
            assert_eq!(fs::read_to_string(deps.join("fresh.rlib")).unwrap(), "fresh");
            holder.join().unwrap();
        });
    }
}

#[allow(dead_code)]
#[path = "../../build.rs"]
mod build_script;

#[test]
fn the_implementation_key_tracks_compiled_inputs() {
    let repo = Repo::new();
    repo.write("loop/Cargo.toml", "[package]\nname = 'gate-fixture'\n");
    repo.write("loop/build.rs", "");
    repo.write("loop/src/lib.rs", "pub fn gate() {}\n");
    repo.write("loop/tables/units/test.toml", "# Test declaration.\n");
    let root = repo.directory.path().join("loop");
    let key = build_script::implementation_key(&root);
    repo.write("loop/tables/units/test.toml", "# Edited test declaration.\n");
    assert_eq!(build_script::implementation_key(&root), key, "table edit changed the key");
    repo.write("loop/src/lib.rs", "pub fn gate() { panic!() }\n");
    assert_ne!(build_script::implementation_key(&root), key, "source edit preserved the key");
}
