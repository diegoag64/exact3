//! Fixture outcomes are independent of dispatcher outputs and tool exports.
use crate::tests::Repo;
use std::process::Command;

#[test]
fn parent_outputs_do_not_select_fixture_builds_or_receipts() {
    let parent = tempfile::tempdir().unwrap();
    let target = parent.path().join("not-a-build-directory");
    std::fs::write(&target, "parent output").unwrap();
    for test in [
        "tests::a_pass_is_reused_until_its_package_input_changes",
        "hourly::artifact_tests::preparations_stay_with_the_generated_input_they_check",
    ] {
        let output = crate::test_environment::command(std::env::current_exe().unwrap())
            .args(["--exact", test, "--nocapture"])
            .env("CARGO_TARGET_DIR", &target)
            .env("EXACT_HOURLY_PRIVATE_TARGET", &target)
            .env("CARGO", "missing-parent-cargo")
            .env("EXACT_HOURLY_BUILD_DECLARED", "wrong-parent-value")
            .env("EXACT3_GATE_CACHE", parent.path().join("receipts"))
            .env("EXACT_TEST_TOOLS", r#"{"CARGO_BIN_EXE_leaf":"missing-parent-tool"}"#)
            .output()
            .unwrap();
        let log = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(log.contains("running 1 test"), "the seed must reach its test: {log}");
        assert!(
            output.status.success()
                && log.contains("test result: ok. 1 passed; 0 failed; 0 ignored;"),
            "parent environment changed {test}: {log}"
        );
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "parent output");
        assert!(!parent.path().join("receipts").exists());
    }
}

#[test]
fn parent_cargo_build_directory_does_not_reach_nested_builds() {
    let parent = tempfile::tempdir().unwrap();
    let target = parent.path().join("not-a-build-directory");
    std::fs::write(&target, "parent output").unwrap();
    std::fs::write(
        parent.path().join("config.toml"),
        format!("[build]\nbuild-dir = {:?}\n", target.to_str().unwrap()),
    )
    .unwrap();
    let output = crate::test_environment::command(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "hourly::regressions_tests::nested_explicit_target_directory_fallback_keeps_shared_ownership",
            "--nocapture",
        ])
        .env("CARGO_HOME", parent.path())
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && log.contains("test result: ok. 1 passed; 0 failed; 0 ignored;"),
        "{log}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "parent output");
}

#[test]
fn fixture_environment_work_visits_declared_entries_and_fixture_ancestors() {
    let root = tempfile::tempdir().unwrap();
    crate::test_environment::isolate_cargo(root.path());
    for entries in [8, 64] {
        let mut command = Command::new("true");
        command.current_dir(root.path().join("leaf"));
        for i in 0..entries {
            command.env(format!("FIXTURE_{i}"), "declared");
        }
        let start = std::time::Instant::now();
        let ancestors = 2;
        let bound = 2 * entries + 19 + ancestors;
        let work = crate::test_environment::prepare(&mut command);
        let accepts = |visits| visits <= bound;
        assert!(accepts(work));
        let excess = work + crate::test_environment::prepare(&mut command);
        assert!(!accepts(excess), "a repeated preparation must fail the same bound");
        println!("fixture environment E={entries} D={ancestors} visits={work} bound={bound} seed={excess} elapsed_us={}", start.elapsed().as_micros());
    }
}

#[test]
fn independent_cargo_homes_extract_registry_sources_into_their_own_directories() {
    let repos = [Repo::new(), Repo::new()];
    for repo in &repos {
        let manifest =
            std::fs::read_to_string(repo.directory.path().join("leaf/Cargo.toml")).unwrap();
        repo.write("leaf/Cargo.toml", &format!("{manifest}\n[dependencies]\nserde_json = \"1\"\n"));
        crate::test_environment::link_registry(repo.directory.path()).unwrap();
    }
    std::thread::scope(|scope| {
        for repo in &repos {
            scope.spawn(|| {
                repo.command(&["cargo", "metadata", "--offline", "--format-version", "1"]);
            });
        }
    });
    for repo in &repos {
        let home = crate::test_environment::cargo_home(repo.directory.path());
        let sources = home.join("registry/src");
        assert!(
            std::fs::symlink_metadata(&sources).unwrap().is_dir(),
            "a fixture Cargo home shares a writable registry source directory"
        );
        let extracted = std::fs::read_dir(&sources)
            .unwrap()
            .flat_map(|index| std::fs::read_dir(index.unwrap().path()).unwrap())
            .map(|package| package.unwrap().path())
            .find(|path| path.file_name().unwrap().to_string_lossy().starts_with("serde_json-"))
            .unwrap();
        assert!(extracted.canonicalize().unwrap().starts_with(home.canonicalize().unwrap()));
        assert!(extracted.join(".cargo-ok").is_file());
    }
}
