use exact_static_web::Design;
use std::fs;

#[test]
fn kept_style_edits_compare_script_parts_and_viewport_policy() {
    let app = tempfile::tempdir().unwrap();
    let before = include_str!("fixtures/token-shape.contract");
    fs::write(
        app.path().join("app.json"),
        r#"{"name":"Style edit","app":{"id":"test.style-edit","name":"Style edit"}}"#,
    )
    .unwrap();
    fs::write(app.path().join("app.contract"), before).unwrap();
    let mut design = Design::read(app.path()).unwrap();
    let publication = design.publish(&app.path().join("published"));
    assert_eq!(publication.exit_code, 0, "{:?}", publication.findings);
    let edited = before.replace("padding=12", "padding=16");
    let table = design.prepare_source(&edited).unwrap();
    assert!(table["styles"]
        .as_object()
        .unwrap()
        .values()
        .any(|style| style.as_str().unwrap().contains("padding-top:16px")));
    let changed_action = edited.replace("count + 1", "count + 2");
    let refusal = design.prepare_source(&changed_action).unwrap_err();
    assert!(refusal.contains("differs beyond its styles"), "{refusal}");
    let changed_policy = edited.replace("resizes-visual", "resizes-content");
    let refusal = design.prepare_source(&changed_policy).unwrap_err();
    assert!(refusal.contains("differs beyond its styles"), "{refusal}");
    assert_eq!(design.source(), before);
    assert_eq!(design.prepare_source(&edited).unwrap(), table);
}
