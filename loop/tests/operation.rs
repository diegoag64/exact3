#[test]
fn operation_errors_start_with_their_kind() {
    for args in [
        vec!["gate", "--budget-ms", "0"],
        vec!["gate", "--unknown", "value"],
        vec!["check", "--root", "/nonexistent-exact-loop-fixture"],
    ] {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_exact-loop"))
            .args(args)
            .output()
            .unwrap();
        assert!(!output.status.success());
        let verdict: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let reason = verdict["failures"][0]["reason"].as_str().unwrap();
        assert!(reason.starts_with("check-failed:"), "{reason}");
    }
}
