use exact_static_web::{build, Build};
#[test]
#[ignore = "hourly: finite and keyed control targets publish"]
fn finite_and_keyed_control_targets_publish() {
    let app = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../apps/web-fixture/dynamic-controls");
    let temp = tempfile::tempdir().unwrap();
    let result = build(&Build {
        app,
        out: temp.path().join("site"),
        development: false,
        fragment: None,
    });
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let html = std::fs::read_to_string(temp.path().join("site/index.html")).unwrap();
    assert!(
        html.contains("aria-controls=") && html.contains("pane-north"),
        "finite control targets are published"
    );
    if let Some(path) = std::env::var_os("EXACT_CONTROLS_PAGE") {
        std::fs::write(path, html).unwrap();
    }
}

#[test]
fn unbounded_control_targets_are_refused_by_name() {
    let temp = tempfile::tempdir().unwrap();
    std::fs::write(
        temp.path().join("app.json"),
        include_str!("../../apps/web-fixture/dynamic-controls/app.json"),
    )
    .unwrap();
    let source = include_str!("../../apps/web-fixture/dynamic-controls/app.contract")
        .replace(
            "  state south = false",
            "  state south = false\n  state target = \"pane-north\"",
        )
        .replace(
            "aria-controls=(south ? \"pane-south\" : \"pane-north\")",
            "aria-controls=target",
        );
    std::fs::write(temp.path().join("app.contract"), source).unwrap();
    let result = build(&Build {
        app: temp.path().into(),
        out: temp.path().join("site"),
        development: false,
        fragment: None,
    });
    assert!(
        result
            .findings
            .iter()
            .any(|d| d.message.contains("id references need finite targets")),
        "{:?}",
        result.findings
    );
    assert!(!temp.path().join("site").exists());
}
