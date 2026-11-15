use super::*;

fn charged(success: bool, timed_out: bool, ms: u64) -> process::Output {
    process::Output {
        success,
        timed_out,
        code: Some(if success { 0 } else { 1 }),
        log: String::new(),
        elapsed_ms: ms,
    }
}

#[test]
fn a_pass_before_an_overrun_is_kept_and_resubmission_resumes() {
    let repo = Repo::new();
    repo.write("loop/tables/units.toml", "[[unit]]\ncheck = \"true\"\ngate = true\npackage = \"leaf\"\n[[unit]]\ncheck = \"false\"\ngate = true\npackage = \"leaf\"\n");
    repo.commit();
    repo.write("leaf/edit.txt", "edit\n");
    let mut options = repo.options();
    options.budget = Duration::from_millis(10);
    let first = crate::gate::gate_with(&options, |_, command, remaining| {
        assert_eq!(remaining.as_millis(), if command == "true" { 10 } else { 9 });
        Ok(charged(command == "true", command == "false", if command == "true" { 1 } else { 9 }))
    });
    assert!(!first.passed, "{first:?}");
    assert_eq!(repo.receipts(), 1, "{first:?}");
    let next = crate::gate::gate_with(&options, |_, command, _| {
        assert_eq!(command, "false");
        Ok(charged(true, false, 1))
    });
    assert!(next.passed, "{next:?}");
    assert!(next.passed_units.iter().any(|u| u.command == "true" && u.reused));
}

#[test]
fn a_slow_build_is_outside_the_fast_test_budget() {
    let repo = Repo::new();
    repo.write("leaf/edit.txt", "edit\n");
    let mut options = repo.options();
    options.budget = Duration::from_millis(10);
    let verdict = crate::gate::gate_with(&options, |_, command, remaining| {
        let build = command.ends_with("--no-run");
        assert_eq!(remaining, if build { options.build_budget } else { options.budget });
        Ok(charged(true, false, if build { 10_000 } else { 1 }))
    });
    assert!(verdict.passed, "{verdict:?}");
    assert_eq!(verdict.cost.build_seconds, 10.0);
    assert_eq!(verdict.cost.test_seconds, 0.001);
}

#[test]
fn a_slow_test_still_exceeds_the_test_budget() {
    let repo = Repo::new();
    repo.write("leaf/edit.txt", "edit\n");
    let mut options = repo.options();
    options.budget = Duration::from_millis(10);
    let verdict = crate::gate::gate_with(&options, |_, command, _| {
        let build = command.ends_with("--no-run");
        Ok(charged(build, !build, 10))
    });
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
    repo.command(&["git", "config", "core.checkStat", "minimal"]);
    repo.command(&["git", "config", "core.trustctime", "false"]);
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
        "cargo test -p leaf --doc",
        "cargo test -p leaf --no-run",
        "cargo test -p leaf --doc -- --nocapture",
        "cargo test -p leaf --help",
        "cargo test -p leaf -h",
        "cargo test -p leaf --list",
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
    repo.write("loop/tables/units.toml", "[[unit]]\ncheck = \"cargo test -p leaf\"\ngate = true\npackage = \"leaf\"\n[[unit]]\ncheck = \"true\"\ngate = true\npackage = \"leaf\"\n");
    repo.commit();
    repo.write("leaf/edit.txt", "edit\n");
    let mut options = repo.options();
    options.build_budget = Duration::from_millis(10);
    let verdict = crate::gate::gate_with(&options, |_, command, remaining| {
        assert_eq!(command, "cargo test -p leaf --no-run");
        assert_eq!(remaining, options.build_budget);
        Ok(charged(false, true, 10))
    });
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

#[test]
fn a_build_finishing_on_its_last_poll_leaves_a_unit_failure_and_final_tree_read() {
    let repo = Repo::new();
    repo.write("loop/tables/units.toml", "[[unit]]\ncheck = \"cargo test -p leaf --lib\"\ngate = true\npackage = \"leaf\"\n[[unit]]\ncheck = \"cargo test -p leaf --tests\"\ngate = true\npackage = \"leaf\"\n[[unit]]\ncheck = \"true\"\ngate = true\npackage = \"leaf\"\n");
    repo.commit();
    repo.write("leaf/edit.txt", "edit\n");
    let mut options = repo.options();
    options.build_budget = Duration::from_millis(10);
    let mut calls = 0;
    let verdict = crate::gate::gate_with(&options, |_, _, _| {
        calls += 1;
        Ok(charged(true, false, if calls == 1 { 10 } else { 1 }))
    });
    assert_eq!(calls, 2, "{verdict:?}");
    assert_eq!(verdict.passed_units.len(), 1);
    assert_eq!(verdict.unit_times.len(), 2);
    assert!(
        verdict
            .failures
            .iter()
            .any(|f| f.unit.ends_with("#unit[1]") && f.reason.contains("budget-exceeded")),
        "{verdict:?}"
    );
    assert!(!failed(&verdict).contains(&"discovery"));
    assert_eq!(verdict.not_started.len(), 1);
    assert!(verdict.overhead_seconds["verification"] > 0.0);
}

#[test]
fn prepare_supplies_the_build_input_once_and_doctests_run_as_declared() {
    for flag in ["--lib", "--doc"] {
        let repo = Repo::new();
        let input = repo.directory.path().join("target/input.rs");
        fs::create_dir_all(input.parent().unwrap()).unwrap();
        let marker = repo.cache.path().join("prepared");
        repo.write("leaf/src/lib.rs", "include!(\"../../target/input.rs\");\n");
        repo.write(
            "loop/tables/units.toml",
            &format!(
                r#"[[unit]]
prepare = "test ! -e {} && touch {} && echo 'pub fn value() {{}}' > {}"
check = "cargo test -p leaf {flag}"
gate = true
package = "leaf"
paths = ["."]
"#,
                marker.display(),
                marker.display(),
                input.display()
            ),
        );
        repo.commit();
        repo.write("leaf/edit.txt", "edit\n");
        let verdict = repo.gate();
        assert!(verdict.passed, "{flag}: {verdict:?}");
        assert_eq!(verdict.cost.units_run, 1);
    }
}

#[test]
fn requirements_are_present_absent_or_refused_on_blocking_units() {
    let repo = Repo::new();
    repo.write("Cargo.toml", "[workspace]\nmembers = [\"leaf\"]\nresolver = \"2\"\n");
    repo.write("loop/tables/units.toml", "[[unit]]\ncheck = \"true\"\ngate = false\npaths = [\"leaf\"]\nrequires = [\"command -v sh\", \"test -f leaf/src/lib.rs\"]\n[[unit]]\ncheck = \"exit 9\"\ngate = false\npaths = [\"leaf\"]\nrequires = [\"command -v exact_missing_fixture_tool\", \"test -f leaf/missing\"]\n");
    let (record, _) = hourly::hourly(repo.directory.path(), repo.cache.path()).unwrap();
    assert!(record.commands.iter().any(|c| c.command == "true" && c.exit_code == Some(0)));
    let skipped = record.commands.iter().find(|c| c.command == "exit 9").unwrap();
    let json = serde_json::to_value(skipped).unwrap();
    assert_eq!(json["status"], "skipped");
    assert!(json["log_tail"].as_str().unwrap().contains("exact_missing_fixture_tool"));
    assert!(json["log_tail"].as_str().unwrap().contains("leaf/missing"));
    assert_eq!(skipped.exit_code, None);
    let mut options = repo.options();
    options.all = true;
    let verdict = gate(&options);
    let json = serde_json::to_value(&verdict).unwrap();
    assert_eq!(json["skipped"].as_array().unwrap().len(), 1, "{verdict:?}");
    repo.write(
        "loop/tables/units.toml",
        "[[unit]]\ncheck = \"true\"\ngate = true\npaths = [\"leaf\"]\nrequires = [\"sh\"]\n",
    );
    assert!(Units::load(repo.directory.path(), None).err().unwrap().contains("blocking"));
}

#[test]
fn a_completed_check_at_the_test_deadline_earns_no_receipt() {
    let repo = Repo::new();
    repo.write("leaf/edit.txt", "edit\n");
    let mut options = repo.options();
    options.budget = Duration::from_millis(10);
    let verdict = crate::gate::gate_with(&options, |_, command, _| {
        Ok(charged(true, false, if command.ends_with("--no-run") { 1 } else { 10 }))
    });
    assert!(!verdict.passed, "{verdict:?}");
    assert_eq!(repo.receipts(), 0, "{verdict:?}");
}

fn blocking_checks(name: &str) -> Vec<String> {
    let table: toml::Value = toml::from_str(include_str!("../../tables/units.toml")).unwrap();
    table["unit"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| {
            r.get("package").and_then(|p| p.as_str()) == Some(name)
                && r["gate"].as_bool() == Some(true)
        })
        .map(|r| r["check"].as_str().unwrap().into())
        .collect()
}

#[test]
fn blocking_loop_row_keeps_its_correctness_suites() {
    assert!(blocking_checks("exact-loop").iter().any(|c| c == "cargo test -p exact-loop -- --skip interrupt_and_terminate_reap_the_active_group_without_receipts"), "the gate must exercise receipts, selection, queue, leases and ownership");
}

#[test]
fn blocking_apple_row_keeps_its_full_library() {
    assert!(
        blocking_checks("exact-apple-session")
            .iter()
            .any(|c| c == "cargo test -p exact-apple-session --lib"),
        "the median whole suite fits"
    );
}
