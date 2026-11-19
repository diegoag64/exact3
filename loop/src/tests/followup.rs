use super::*;

#[test]
fn preparation_at_the_test_deadline_starts_no_build_or_check() {
    let repo = Repo::new();
    repo.write_units(
        r#"---
prepare = "true"
check = "cargo test -p leaf"
gate = true
budget_ms = 1000
package = "leaf"
---
check = "true"
gate = true
budget_ms = 1000
package = "leaf"
"#,
    );
    repo.commit();
    repo.write("leaf/edit.txt", "edit\n");
    let mut options = repo.options();
    options.budget = Duration::from_millis(10);
    let mut calls = Vec::new();
    let verdict = crate::gate::gate_with(&options, |_, command, _| {
        calls.push(command.to_string());
        Ok(process::Output {
            success: true,
            timed_out: false,
            code: Some(0),
            log: String::new(),
            elapsed_ms: 10,
            cpu_ms: 10,
        })
    });
    assert_eq!(calls, ["true"], "{verdict:?}");
    assert!(!verdict.passed);
    assert_eq!(verdict.not_started.len(), 1);
    assert_eq!(repo.receipts(), 0);
}

#[test]
fn declared_unavailable_exit_is_skipped_and_other_nonzero_exits_fail() {
    let repo = Repo::new();
    repo.write("Cargo.toml", "[workspace]\nmembers = [\"leaf\"]\nresolver = \"2\"\n");
    repo.command(&["cargo", "fmt", "--all"]);
    repo.write_units(
        r#"---
check = "echo 'unavailable: fixture prerequisite'; exit 77"
gate = false
package = "leaf"
unavailable_exit = 77
---
check = "echo 'broken fixture'; exit 7"
gate = false
package = "leaf"
unavailable_exit = 77
---
check = "echo 'unavailable: fixture prerequisite'; exit 77"
gate = false
paths = ["leaf"]
"#,
    );
    let (record, _) = hourly::hourly_fixture(repo.directory.path(), repo.cache.path()).unwrap();
    let skipped = record.commands.iter().find(|c| c.exit_code == Some(77)).unwrap();
    assert_eq!(skipped.status, "skipped");
    assert!(record.commands.iter().any(|c| c.exit_code == Some(77) && c.status == "failed"));
    assert!(skipped.log_tail.as_ref().unwrap().contains("fixture prerequisite"));
    assert!(record.commands.iter().any(|c| c.exit_code == Some(7) && c.status == "failed"));

    repo.write_units(
        r#"---
check = "exit 77"
gate = false
package = "leaf"
unavailable_exit = 77
"#,
    );
    let (record, path) = hourly::hourly_fixture(repo.directory.path(), repo.cache.path()).unwrap();
    assert_eq!(record.failed_count, 0, "{record:?}");
    assert_eq!(record.skipped_count, 1, "{record:?}");
    let saved: hourly::Record = crate::read_json(&path).unwrap().unwrap();
    assert_eq!(saved.status, "complete");
    assert!(!saved.passed);
}

#[test]
fn interruption_during_the_second_of_four_commands_leaves_two_unstarted() {
    let repo = Repo::new();
    repo.write("Cargo.toml", "[workspace]\nmembers = [\"leaf\"]\nresolver = \"2\"\n");
    repo.write_units("---\ncheck = \"true\"\ngate = false\npackage = \"leaf\"\n");
    let mut calls = 0;
    let (record, path) =
        hourly::hourly_with(repo.directory.path(), repo.cache.path(), |_, _, _| {
            calls += 1;
            if calls == 2 {
                return Err("interrupted: controlled cancellation".into());
            }
            Ok(process::Output {
                success: true,
                timed_out: false,
                code: Some(0),
                log: String::new(),
                elapsed_ms: 1,
                cpu_ms: 1,
            })
        })
        .unwrap();
    assert_eq!(calls, 2);
    assert_eq!(record.commands.len(), 4);
    assert_eq!(record.status, "interrupted");
    assert_eq!(record.not_started.len(), 2);
    assert_eq!(
        record.commands.iter().map(|c| c.status.as_str()).collect::<Vec<_>>(),
        ["passed", "interrupted", "not_started", "not_started"]
    );
    assert!(!record.passed);
    let saved: hourly::Record = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    assert_eq!(saved.not_started, record.not_started);
}

#[test]
fn requirements_resolve_the_configured_executable_in_the_working_tree() {
    let repo = Repo::new();
    repo.write_units(r#"---
check = "true"
gate = false
package = "leaf"
requires = ['CHARON=target/configured; test -n "$CHARON" && test -x "$CHARON"']
---
check = "false"
gate = false
package = "leaf"
requires = ['unset CHARON; PATH=target; command -v charon >/dev/null && test -n "${CHARON:-}" && test -x "$CHARON"']
"#);
    repo.write("target/configured", "#!/bin/sh\nexit 0\n");
    repo.write("target/charon", "#!/bin/sh\nexit 0\n");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for name in ["configured", "charon"] {
            fs::set_permissions(
                repo.directory.path().join("target").join(name),
                fs::Permissions::from_mode(0o755),
            )
            .unwrap();
        }
    }
    let units = repo.units();
    let deadline = Instant::now() + Duration::from_secs(10);
    assert!(units.units[0]
        .missing_requirements(|step| process::shell(repo.directory.path(), step, deadline))
        .unwrap()
        .is_none());
    assert!(units.units[1]
        .missing_requirements(|step| process::shell(repo.directory.path(), step, deadline))
        .unwrap()
        .is_some());
    fs::remove_file(repo.directory.path().join("target/configured")).unwrap();
    assert!(units.units[0]
        .missing_requirements(|step| process::shell(repo.directory.path(), step, deadline))
        .unwrap()
        .is_some());
}

#[test]
fn repeated_preparation_is_refused_by_the_same_gate_path() {
    let repo = Repo::new();
    let marker = repo.cache.path().join("prepared");
    repo.write_units(&format!(
        r#"---
prepare = "test ! -e {} && touch {}"
check = "true"
gate = true
budget_ms = 1000
package = "leaf"
"#,
        marker.display(),
        marker.display()
    ));
    repo.commit();
    repo.write("leaf/edit.txt", "edit\n");
    let mut prepares = 0;
    let verdict = crate::gate::gate_with(&repo.options(), |root, command, remaining| {
        let deadline = Instant::now() + remaining;
        if command.starts_with("test !") {
            prepares += 1;
            assert!(process::shell(root, command, deadline)?.success);
        }
        process::shell(root, command, deadline)
    });
    assert_eq!(prepares, 1);
    assert!(!verdict.passed);
    assert!(verdict.failures.iter().any(|f| f.reason.contains("command exited nonzero")));
    assert_eq!(repo.receipts(), 0);
}

#[test]
#[cfg(unix)]
fn extraction_rows_accept_a_configured_path_and_refuse_path_only_installations() {
    use std::os::unix::fs::PermissionsExt;
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let units = Units::load(root, None).unwrap();
    let repo = Repo::new();
    repo.write("target/configured", "#!/bin/sh\nexit 0\n");
    repo.write("target/charon", "#!/bin/sh\nexit 0\n");
    for name in ["configured", "charon"] {
        fs::set_permissions(
            repo.directory.path().join("target").join(name),
            fs::Permissions::from_mode(0o755),
        )
        .unwrap();
    }
    let mut count = 0;
    for unit in units.units.iter().filter(|u| u.check.contains("sh semantics/vm-extract/check.sh"))
    {
        let probe = unit.requires.last().unwrap();
        for (setup, present) in
            [("CHARON=target/configured; PATH=target", true), ("unset CHARON; PATH=target", false)]
        {
            let command = format!("{setup}; {probe}");
            let output = process::shell(
                repo.directory.path(),
                &command,
                Instant::now() + Duration::from_secs(10),
            )
            .unwrap();
            assert_eq!(output.success, present, "{}: {}", unit.id, output.log);
        }
        count += 1;
    }
    assert_eq!(count, 3);
}

#[test]
fn interruption_during_the_first_of_three_units_leaves_two_unstarted() {
    for interrupted_step in ["prepare", "cargo test -p leaf --no-run", "cargo test -p leaf"] {
        let repo = Repo::new();
        repo.write_units(
            r#"---
prepare = "prepare"
check = "cargo test -p leaf"
gate = true
budget_ms = 1000
package = "leaf"
---
check = "later"
gate = true
budget_ms = 1000
package = "leaf"
---
check = "last"
gate = true
budget_ms = 1000
package = "leaf"
"#,
        );
        repo.commit();
        repo.write("leaf/edit.txt", "edit\n");
        let mut calls = Vec::new();
        let verdict = crate::gate::gate_with(&repo.options(), |_, command, _| {
            calls.push(command.to_string());
            if command == interrupted_step {
                return Err("interrupted: controlled cancellation; retry the command".into());
            }
            Ok(process::Output {
                success: true,
                timed_out: false,
                code: Some(0),
                log: String::new(),
                elapsed_ms: 1,
                cpu_ms: 1,
            })
        });
        assert_eq!(calls.last().unwrap(), interrupted_step, "{verdict:?}");
        assert!(!verdict.passed);
        assert!(verdict.passed_units.is_empty());
        assert_eq!(verdict.failures.len(), 1, "{verdict:?}");
        assert!(verdict.failures[0].unit.ends_with("row-000"));
        assert_eq!(verdict.failures[0].command, interrupted_step);
        assert!(verdict.failures[0].reason.starts_with("interrupted"), "{verdict:?}");
        assert_eq!(
            verdict.not_started.iter().map(|f| f.command.as_str()).collect::<Vec<_>>(),
            ["later", "last"]
        );
        assert!(verdict.not_started.iter().all(|f| f.reason.starts_with("interrupted")));
        assert_eq!(verdict.unit_times.len(), 1);
        let time = &verdict.unit_times[0];
        let expected = match interrupted_step {
            "prepare" => (0.0, 0.0),
            "cargo test -p leaf --no-run" => (0.0, 0.001),
            _ => (0.001, 0.001),
        };
        assert_eq!((time.build_seconds, time.test_seconds), expected);
        assert_eq!(repo.receipts(), 0);
    }
}

#[test]
fn an_awaited_red_row_is_listed_apart_and_an_awaited_pass_fails() {
    let repo = Repo::new();
    repo.write("Cargo.toml", "[workspace]\nmembers = [\"leaf\"]\nresolver = \"2\"\n");
    let formatted =
        "pub fn value() -> u8 {\n    1\n}\n#[test]\nfn valid() {\n    assert_eq!(value(), 1);\n}\n";
    repo.write("leaf/src/lib.rs", formatted);
    let row = |check: &str, awaited: &str| {
        format!("---\ncheck = \"{check}\"\ngate = false\npackage = \"leaf\"\n{awaited}")
    };
    let awaited = "awaited = { reason = \"fixture design\", until = \"fixture decision\" }\n";
    // Seeds: an awaited row with no reason, an empty reason, and a blocking awaited row.
    for table in [
        row("exit 3", "awaited = { until = \"fixture decision\" }\n"),
        row("exit 3", "awaited = { reason = \" \", until = \"fixture decision\" }\n"),
        row("exit 3", "awaited = { reason = \"fixture design\", until = \"\" }\n"),
        format!("---\ncheck = \"exit 3\"\ngate = true\nbudget_ms = 1000\nmeasured_ms = 1\npackage = \"leaf\"\n{awaited}"),
    ] {
        repo.write_units(&table);
        let refusal = Units::load(repo.directory.path(), None).err().unwrap_or_default();
        assert!(refusal.contains("awaited"), "{table}: {refusal}");
    }
    repo.write_units(&(row("exit 3", awaited) + &row("exit 4", "")));
    let (record, _) = hourly::hourly_fixture(repo.directory.path(), repo.cache.path()).unwrap();
    let red = record.commands.iter().find(|c| c.command == "exit 3").unwrap();
    // Seed: an awaited row silently counted as passed.
    assert_eq!(red.status, "awaited", "{record:?}");
    assert_eq!((record.failed_count, record.awaited_count), (1, 1), "{record:?}");
    assert_eq!(record.passed_count, record.commands.len() - 2);
    assert_eq!(record.awaited.len(), 1);
    assert_eq!(record.awaited[0].command, "exit 3");
    assert_eq!(record.awaited[0].awaited.until, "fixture decision");
    repo.write_units(&row("exit 3", awaited).replace("exit 3", "true"));
    let (record, _) = hourly::hourly_fixture(repo.directory.path(), repo.cache.path()).unwrap();
    assert_eq!(record.awaited_count, 0);
    assert!(record.awaited.is_empty());
    assert!(!record.passed, "an awaited row that passes is reported: {record:?}");
    let ended = record.commands.iter().find(|c| c.command == "true").unwrap();
    assert_eq!(ended.status, "failed");
    assert!(ended.log_tail.as_deref().unwrap().contains("remove its `awaited`"));
    repo.write_units(&row("exit 3", awaited));
    let (record, _) = hourly::hourly_fixture(repo.directory.path(), repo.cache.path()).unwrap();
    assert!(record.passed, "only awaited rows are red: {record:?}");
}

#[test]
fn an_awaited_refusal_can_require_its_exact_diagnostic_from_the_check() {
    let repo = Repo::new();
    repo.write("Cargo.toml", "[workspace]\nmembers = [\"leaf\"]\nresolver = \"2\"\n");
    repo.write("leaf/src/lib.rs", "compile_error!(\"known refusal\");\n");
    let awaited =
        r#"awaited = { reason = "fixture", until = "the fix", diagnostic = "known refusal" }"#;
    let row = |prepare: &str, check: &str| {
        format!("---\n{prepare}check = \"{check}\"\ngate = false\npackage = \"leaf\"\n{awaited}\n")
    };
    let exact = "echo 'known refusal'; exit 1";
    let partial = "echo 'known refusal plus another failure'; exit 1";
    let unexpectedly_passes = "echo 'known refusal'";
    let simulator = "echo 'simulator refused boot'; exit 1";
    let skipped_check = "echo 'the check never ran'; exit 2";
    let broken_build = "cargo test -p leaf --lib";
    repo.write_units(
        &[
            row("", exact),
            row("", partial),
            row("", simulator),
            row("", unexpectedly_passes),
            row("prepare = \"echo 'known refusal'; exit 1\"\n", skipped_check),
            row("", broken_build),
        ]
        .concat(),
    );
    let (record, _) = hourly::hourly_fixture(repo.directory.path(), repo.cache.path()).unwrap();
    for (check, status) in [
        (exact, "awaited"),
        (partial, "failed"),
        (simulator, "failed"),
        (unexpectedly_passes, "failed"),
        (skipped_check, "failed"),
        (broken_build, "failed"),
    ] {
        let command = record
            .commands
            .iter()
            .find(|c| {
                c.command == check
                    || c.command.lines().last().and_then(|s| s.strip_prefix("check: "))
                        == Some(check)
            })
            .unwrap_or_else(|| panic!("missing check {check}: {:?}", record.commands));
        assert_eq!(command.status, status, "{command:?}");
    }
}
