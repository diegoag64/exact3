use exact_static_web::{build, Build};
#[test]
#[ignore = "hourly: modal commands publish through the transaction boundary"]
fn modal_commands_publish_through_the_transaction_boundary() {
    let app =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/web-fixture/dialog-command");
    let temp = tempfile::tempdir().unwrap();
    let result = build(&Build {
        app,
        out: temp.path().join("site"),
        development: false,
        fragment: None,
    });
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let html = std::fs::read_to_string(temp.path().join("site/index.html")).unwrap();
    if let Some(path) = std::env::var_os("EXACT_COMMANDS_PAGE") {
        std::fs::write(path, html).unwrap();
    }
}
