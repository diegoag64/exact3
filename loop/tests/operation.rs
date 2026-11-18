mod support;
#[test]
fn operation_errors_start_with_their_kind() {
    for args in [
        vec!["gate", "--budget-ms", "0"],
        vec!["gate", "--unknown", "value"],
        vec!["check", "--root", "/nonexistent-exact-loop-fixture"],
    ] {
        let output =
            support::command(env!("CARGO_BIN_EXE_exact-loop")).args(args).output().unwrap();
        assert!(!output.status.success());
        let verdict: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let reason = verdict["failures"][0]["reason"].as_str().unwrap();
        assert!(reason.starts_with("check-failed:"), "{reason}");
    }
}

#[test]
fn measure_writes_five_readings_and_only_budget_values_and_failed_checks_write_nothing() {
    let root = tempfile::tempdir().unwrap();
    support::isolate_cargo(root.path());
    std::fs::create_dir_all(root.path().join("loop/tables")).unwrap();
    std::fs::write(root.path().join("input"), "fixture").unwrap();
    let path = root.path().join("loop/tables/units.toml");
    let text = "# preserve bytes\n[[unit]]\ncheck = 'true' # unchanged\ngate = true\npaths = ['input']\nmeasured_ms  =  17 # reading\nbudget_ms = 100 # headroom\n\n[[unit]]\ncheck = 'exit 7'\ngate = true\npaths = ['input']\nmeasured_ms = 17\nbudget_ms = 100\n";
    std::fs::write(&path, text).unwrap();
    let run = |ids: &[&str], check: bool| {
        let mut command = support::command_in(env!("CARGO_BIN_EXE_exact-loop"), root.path());
        command.args(["gate", "measure"]).args(ids);
        if check {
            command.arg("--check");
        }
        command.output().unwrap()
    };
    let id = "loop/tables/units.toml#unit[0]";
    let dry = run(&[id], true);
    assert!(dry.status.success(), "{}", String::from_utf8_lossy(&dry.stdout));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    let result = run(&[id], false);
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stdout));
    let result: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    let row = &result["measurements"][0];
    let readings = row["readings_ms"].as_array().unwrap();
    assert_eq!(readings.len(), 5);
    let largest = readings.iter().map(|v| v.as_u64().unwrap()).max().unwrap();
    assert_eq!(row["measured_ms"], largest);
    assert_eq!(row["budget_ms"], (2 * largest).max(1).div_ceil(100) * 100);
    let expected = text.replacen("  17 # reading", &format!("  {largest} # reading"), 1).replacen(
        "100 # headroom",
        &format!("{} # headroom", row["budget_ms"]),
        1,
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), expected);
    let failed = run(&["loop/tables/units.toml#unit[1]"], false);
    assert!(!failed.status.success());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), expected);
    std::fs::write(
        &path,
        text.replace("measured_ms  =  17 # reading\n", "")
            .replace("budget_ms = 100 # headroom\n", ""),
    )
    .unwrap();
    assert!(
        run(&[id], false).status.success(),
        "new rows can be measured before they have budgets"
    );
}

#[test]
fn check_json_has_no_selection_counters() {
    let root = tempfile::tempdir().unwrap();
    support::isolate_cargo(root.path());
    std::fs::write(root.path().join(".gitignore"), "target/\n").unwrap();
    let git = support::command_in("git", root.path()).args(["init", "-q"]).output().unwrap();
    assert!(git.status.success());
    let output = support::command_in(env!("CARGO_BIN_EXE_exact-loop"), root.path())
        .args(["gate", "check"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(report["budgets"].is_object(), "{report}");
    assert!(report.get("selection_work").is_none(), "{report}");
}
