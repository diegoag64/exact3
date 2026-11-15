use std::process::Command;

#[test]
fn missing_bun_fix_names_only_the_compressor_problem() {
    let temp = tempfile::tempdir().unwrap();
    let app = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/hello");
    let output = Command::new(env!("CARGO_BIN_EXE_exact-static-web"))
        .env("PATH", temp.path())
        .arg("build")
        .arg(app)
        .arg("--out")
        .arg(temp.path().join("site"))
        .arg("--json")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(3));
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let fix = result["findings"][0]["fixes"][0]["title"].as_str().unwrap();
    assert!(fix.contains("Bun"), "{fix}");
    assert!(!fix.contains("output"), "{fix}");
    assert!(!temp.path().join("site").exists());
}

#[test]
fn binary_returns_one_envelope_with_the_matching_exit_code() {
    let temp = tempfile::tempdir().unwrap();
    let app = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/hello");
    let out = temp.path().join("site");
    for expected in [0, 3] {
        let output = Command::new(env!("CARGO_BIN_EXE_exact-static-web"))
            .args([
                "build",
                app.to_str().unwrap(),
                "--out",
                out.to_str().unwrap(),
                "--json",
            ])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(expected));
        let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(result["envelope"], 1);
        assert_eq!(result["exit_code"], expected);
        assert_eq!(result["receipt"]["argv"][0], "build");
    }
    let output = Command::new(env!("CARGO_BIN_EXE_exact-static-web"))
        .arg("--json")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["verdict"], "usage");
    assert_eq!(result["findings"][0]["id"], "web.usage");
}
