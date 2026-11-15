use super::*;

#[test]
fn preparation_at_the_test_deadline_starts_no_build_or_check() {
    let repo = Repo::new();
    repo.write(
        "loop/tables/units.toml",
        r#"[[unit]]
prepare = "true"
check = "cargo test -p leaf"
gate = true
budget_ms = 1000
package = "leaf"
[[unit]]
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
    repo.write(
        "loop/tables/units.toml",
        r#"[[unit]]
check = "echo 'unavailable: fixture prerequisite'; exit 77"
gate = false
package = "leaf"
unavailable_exit = 77
[[unit]]
check = "echo 'broken fixture'; exit 7"
gate = false
package = "leaf"
unavailable_exit = 77
[[unit]]
check = "echo 'unavailable: fixture prerequisite'; exit 77"
gate = false
package = "leaf"
"#,
    );
    let (record, _) = hourly::hourly(repo.directory.path(), repo.cache.path()).unwrap();
    let skipped = record.commands.iter().find(|c| c.exit_code == Some(77)).unwrap();
    assert_eq!(skipped.status, "skipped");
    assert!(record.commands.iter().any(|c| c.exit_code == Some(77) && c.status == "failed"));
    assert!(skipped.log_tail.as_ref().unwrap().contains("fixture prerequisite"));
    assert!(record.commands.iter().any(|c| c.exit_code == Some(7) && c.status == "failed"));
}

#[test]
fn interruption_during_the_second_of_four_commands_leaves_two_unstarted() {
    let repo = Repo::new();
    repo.write("Cargo.toml", "[workspace]\nmembers = [\"leaf\"]\nresolver = \"2\"\n");
    repo.write(
        "loop/tables/units.toml",
        "[[unit]]\ncheck = \"true\"\ngate = false\npackage = \"leaf\"\n",
    );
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
    repo.write("loop/tables/units.toml", r#"[[unit]]
check = "true"
gate = false
package = "leaf"
requires = ['CHARON=target/configured; test -n "$CHARON" && test -x "$CHARON"']
[[unit]]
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
    assert!(units.units[0].missing(repo.directory.path(), deadline).unwrap().is_empty());
    assert_eq!(units.units[1].missing(repo.directory.path(), deadline).unwrap().len(), 1);
    fs::remove_file(repo.directory.path().join("target/configured")).unwrap();
    assert_eq!(units.units[0].missing(repo.directory.path(), deadline).unwrap().len(), 1);
}

#[test]
fn repeated_preparation_is_refused_by_the_same_gate_path() {
    let repo = Repo::new();
    let marker = repo.cache.path().join("prepared");
    repo.write(
        "loop/tables/units.toml",
        &format!(
            r#"[[unit]]
prepare = "test ! -e {} && touch {}"
check = "true"
gate = true
budget_ms = 1000
package = "leaf"
"#,
            marker.display(),
            marker.display()
        ),
    );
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
        repo.write(
            "loop/tables/units.toml",
            r#"[[unit]]
prepare = "prepare"
check = "cargo test -p leaf"
gate = true
budget_ms = 1000
package = "leaf"
[[unit]]
check = "later"
gate = true
budget_ms = 1000
package = "leaf"
[[unit]]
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
        assert!(verdict.failures[0].unit.ends_with("#unit[0]"));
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
