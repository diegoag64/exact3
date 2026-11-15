use super::*;

/// A budget the gate's own work before its first command fits in on a loaded machine. The
/// commands these tests time against it run well under it or well over it.
const LOADED: Duration = Duration::from_secs(8);

#[test]
fn a_pass_before_an_overrun_is_kept_and_resubmission_resumes() {
    let repo = Repo::new();
    let marker = repo.cache.path().join("built");
    repo.write("loop/tables/units.toml", &format!("[[unit]]\ncheck = \"true\"\ngate = true\npackage = \"leaf\"\n[[unit]]\ncheck = \"if test ! -e {}; then touch {}; sleep 30; fi\"\ngate = true\npackage = \"leaf\"\n", marker.display(), marker.display()));
    repo.commit();
    repo.write("leaf/edit.txt", "edit\n");
    let mut options = repo.options();
    options.budget = LOADED;
    let first = gate(&options);
    assert!(!first.passed, "{first:?}");
    assert_eq!(repo.receipts(), 1, "{first:?}");
    let next = repo.gate();
    assert!(next.passed, "{next:?}");
    assert!(next.passed_units.iter().any(|u| u.command == "true" && u.reused), "{next:?}");
}

#[test]
fn a_slow_build_is_outside_the_fast_test_budget() {
    let repo = Repo::new();
    repo.write(
        "leaf/build.rs",
        "fn main() { std::thread::sleep(std::time::Duration::from_secs(10)); }\n",
    );
    repo.write("loop/tables/units.toml", "[[unit]]\ncheck = \"cargo test -p leaf -- --nocapture\"\ngate = true\npackage = \"leaf\"\npaths = [\".\"]\n");
    repo.commit();
    repo.write("leaf/edit.txt", "edit\n");
    let mut options = repo.options();
    options.budget = LOADED;
    let verdict = gate(&options);
    assert!(verdict.passed, "{verdict:?}");
}

#[test]
fn a_slow_test_still_exceeds_the_test_budget() {
    let repo = Repo::new();
    repo.write(
        "leaf/src/lib.rs",
        "#[test] fn slow() { std::thread::sleep(std::time::Duration::from_secs(4)); }\n",
    );
    let mut options = repo.options();
    options.budget = Duration::from_secs(2);
    let verdict = gate(&options);
    assert!(
        !verdict.passed && verdict.failures.iter().any(|f| f.reason.contains("budget-exceeded")),
        "{verdict:?}"
    );
    assert_eq!(repo.receipts(), 0);
}

#[test]
fn a_failing_build_reports_its_output_and_earns_no_receipt() {
    let repo = Repo::new();
    repo.write("leaf/src/lib.rs", "compile_error!(\"seeded build refusal\");\n");
    let verdict = repo.gate();
    assert!(!verdict.passed, "{verdict:?}");
    assert!(
        verdict
            .failures
            .iter()
            .any(|f| f.command.ends_with("--no-run") && f.reason.contains("seeded build refusal")),
        "{verdict:?}"
    );
    assert_eq!(repo.receipts(), 0);
}

#[test]
fn malformed_unit_tables_and_unselectable_hourly_rows_are_discovery_errors() {
    let repo = Repo::new();
    for table in [
        "[unit]\ncheck = \"true\"\ngate = true\npaths = [\"leaf\"]\n",
        "[[unit]]\ncheck = \"true\"\ngate = false\n",
    ] {
        repo.write("loop/tables/units.toml", table);
        let verdict = repo.gate();
        assert!(
            verdict
                .failures
                .iter()
                .any(|f| f.unit == "discovery" && f.reason.contains("loop/tables/units.toml")),
            "{verdict:?}"
        );
    }
}

#[test]
fn nonzero_exit_and_tree_write_are_both_reported() {
    let repo = Repo::new();
    repo.write("loop/tables/units.toml", "[[unit]]\ncheck = \"printf '// changed' >> leaf/src/lib.rs; exit 7\"\ngate = true\npackage = \"leaf\"\n");
    let verdict = repo.gate();
    assert!(failed(&verdict).contains(&"tree-changed"), "{verdict:?}");
    assert!(
        verdict.failures.iter().any(|f| f.reason.contains("command exited nonzero")),
        "{verdict:?}"
    );
}

#[test]
fn an_empty_index_detects_same_stat_content_changes_and_tracked_ignored_files() {
    let repo = Repo::new();
    repo.write("target/tracked.txt", "before\n");
    repo.command(&["git", "add", "-f", "target/tracked.txt"]);
    repo.commit();
    let root = repo.directory.path();
    let path = root.join("leaf/src/lib.rs");
    let old = std::time::SystemTime::now() - Duration::from_secs(10);
    fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_times(fs::FileTimes::new().set_modified(old))
        .unwrap();
    repo.command(&["git", "add", "leaf/src/lib.rs"]);
    let before = crate::gate::tree_id(root, None).unwrap();
    let path = root.join("leaf/src/lib.rs");
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    repo.write("leaf/src/lib.rs", &PASSING.replace("{ 1 }", "{ 2 }"));
    fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_times(fs::FileTimes::new().set_modified(modified))
        .unwrap();
    assert_ne!(before.0, crate::gate::tree_id(root, None).unwrap().0);
    repo.write("target/tracked.txt", "after\n");
    let after = crate::gate::tree_id(root, None).unwrap();
    let diff = crate::process::capture(
        root,
        &["git", "diff-tree", "-r", "--name-only", &before.0, &after.0],
        &[],
        None,
    )
    .unwrap();
    assert!(diff.contains("target/tracked.txt"), "{diff}");
}

#[test]
fn a_reused_run_reads_the_tree_again_before_its_verdict() {
    let repo = Repo::new();
    let marker = repo.cache.path().join("generated-once");
    let source = repo.directory.path().join("leaf/src/lib.rs");
    repo.write("generated.txt", "ok\n");
    repo.write(
        "loop/tables/units.toml",
        "[[unit]]\ncheck = \"true\"\ngate = true\npackage = \"leaf\"\n",
    );
    repo.write("loop/tables/revision.toml", &format!("[[generator]]\nname = \"edit-on-reuse\"\ncommand = [\"sh\", \"-c\", \"if test -e {}; then printf '// written' >> {}; else touch {}; fi\"]\noutputs = [\"generated.txt\"]\n", marker.display(), source.display(), marker.display()));
    repo.commit();
    repo.write("leaf/edit.txt", "edit\n");
    assert!(repo.gate().passed);
    let next = repo.gate();
    assert!(next.passed_units.iter().all(|p| p.reused), "{next:?}");
    assert!(failed(&next).contains(&"tree-changed"), "{next:?}");
}

#[test]
fn sqlite_selects_only_its_crate_and_hourly_rows_have_inputs() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let units = Units::load(root, None).unwrap();
    assert!(units.units.iter().all(|u| u.package.is_some() || !u.paths.is_empty()));
    let sqlite = units.units.iter().find(|u| u.check.contains("ibex2-sqlite")).unwrap();
    assert_eq!(sqlite.paths, ["vendor/ibex/crates/ibex2-sqlite"]);
}

#[test]
fn build_derivation_refuses_shell_programs_and_inserts_before_harness_arguments() {
    use crate::gate::build_command;
    for command in [
        "cargo nextest run",
        "cd leaf && cargo test",
        "cargo test -p leaf && true",
        "cargo test -p leaf; true",
        "cargo test -p $PACKAGE",
        "cargo test -p leaf\ntrue",
        "cargo test -p leaf > target/log",
    ] {
        assert_eq!(build_command(command), None, "{command}");
    }
    assert_eq!(
        build_command("cargo test -p leaf -- --nocapture"),
        Some("cargo test -p leaf --no-run".into())
    );
    let repo = Repo::new();
    repo.write(
        "loop/tables/units.toml",
        "[[unit]]\ncheck = \"cargo test -p leaf && true\"\ngate = true\npackage = \"leaf\"\n",
    );
    let verdict = repo.gate();
    assert!(verdict.passed, "{verdict:?}");
    assert!(verdict
        .unit_times
        .iter()
        .any(|u| u.unit.ends_with("#unit[0]") && u.build_seconds == 0.0));
}

#[test]
fn build_deadline_refuses_a_slow_build_with_its_output() {
    let repo = Repo::new();
    repo.write("leaf/build.rs", "fn main() { println!(\"cargo:warning=seeded slow build\"); std::thread::sleep(std::time::Duration::from_secs(4)); }\n");
    repo.write("loop/tables/units.toml", "[[unit]]\ncheck = \"cargo test -p leaf\"\ngate = true\npackage = \"leaf\"\npaths = [\".\"]\n[[unit]]\ncheck = \"true\"\ngate = true\npackage = \"leaf\"\n");
    repo.commit();
    repo.write("leaf/edit.txt", "edit\n");
    let mut options = repo.options();
    options.build_budget = Duration::from_secs(1);
    let verdict = gate(&options);
    assert!(
        !verdict.passed
            && verdict
                .failures
                .iter()
                .any(|f| f.command.ends_with("--no-run") && f.reason.contains("budget-exceeded")),
        "{verdict:?}"
    );
    assert_eq!(verdict.not_started.len(), 1, "{verdict:?}");
    assert_eq!(repo.receipts(), 0);
}
