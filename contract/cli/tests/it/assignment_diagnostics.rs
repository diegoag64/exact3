//! Assignment errors keep their identifier range in both diagnostic renderings.
use super::diagnostics::{diagnostics, App};

#[test]
fn assignment_diagnostics_underline_only_the_identifier_in_text() {
    let app = App::new("assignment-text");
    app.write(
        "app.contract",
        "component App\n  action change\n    missing = 123\n  view\n    text \"ok\"\n",
    );
    let output = app.run(&["app.contract"]);
    assert_eq!(output.status.code(), Some(1));
    let text = String::from_utf8(output.stderr).unwrap();
    assert!(text.contains("[type-assign-not-state]"), "{text}");
    assert_eq!(
        text.lines().find(|l| l.contains('^')),
        Some("   |     ^^^^^^^")
    );
}

#[test]
fn assignment_diagnostics_keep_the_identifier_end_col_in_json() {
    let app = App::new("assignment-json");
    app.write(
        "app.contract",
        "component App\n  action change\n    missing = 123\n  view\n    text \"ok\"\n",
    );
    let errors = diagnostics(&app.run(&["app.contract", "--json"]), 1);
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0]["id"], "type-assign-not-state");
    assert_eq!(
        (errors[0]["col"].as_u64(), errors[0]["end_col"].as_u64()),
        (Some(5), Some(12))
    );
}
