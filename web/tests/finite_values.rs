use exact_static_web::{build, Build};
#[test]
#[ignore = "hourly: finite style results lower without a runtime helper"]
fn finite_style_results_lower_without_a_runtime_helper() {
    let app =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/web-fixture/finite-values");
    let temp = tempfile::tempdir().unwrap();
    let result = build(&Build {
        app,
        out: temp.path().join("site"),
        development: false,
        fragment: None,
    });
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let html = std::fs::read_to_string(temp.path().join("site/index.html")).unwrap();
    assert!(html.contains("color:") && html.contains("font-weight:"));
    assert!(!html.contains("function style"));
    if let Some(path) = std::env::var_os("EXACT_FINITE_PAGE") {
        std::fs::write(path, html).unwrap();
    }
}
