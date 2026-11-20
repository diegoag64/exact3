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

#[test]
fn changing_button_appearance_in_a_fragment_requires_its_sheet() {
    let app = tempfile::tempdir().unwrap();
    fs::write(
        app.path().join("app.json"),
        include_str!("../../apps/forma-starter/app.json"),
    )
    .unwrap();
    fs::write(
        app.path().join("app.contract"),
        include_str!("../../apps/forma-starter/app.contract"),
    )
    .unwrap();
    fs::write(
        app.path().join("app.forma"),
        include_str!("../../apps/forma-starter/app.forma"),
    )
    .unwrap();
    let mut design = Design::read_fragment(app.path(), "guest").unwrap();
    let built = design.publish(&app.path().join("fragment"));
    assert_eq!(built.exit_code, 0, "{:?}", built.findings);
    let range = exact_session_host::DialRange {
        bounds: "0px..24px".into(),
        step: Some("1px".into()),
    };
    let result = design.prepare_ranged_token_edit("roundness", "12px", Some(&range));
    let refusal = result
        .err()
        .expect("a fragment has no editable document sheet");
    assert!(refusal.contains("beyond its style table"), "{refusal}");
}

#[test]
fn ranged_edit_refuses_an_ambiguous_declaration_before_preparation() {
    let app = tempfile::tempdir().unwrap();
    let source = include_str!("../../apps/forma-starter/app.contract");
    let design = format!(
        "{}  roundness: length = 4px\n",
        include_str!("../../apps/forma-starter/app.forma")
    );
    let entry = app.path().join("app.contract");
    let path = app.path().join("app.forma");
    fs::write(&entry, source).unwrap();
    fs::write(&path, &design).unwrap();
    let host = Design::read(app.path()).unwrap();
    let range = exact_session_host::DialRange {
        bounds: "0px..24px".into(),
        step: Some("1px".into()),
    };
    let refusal = host
        .prepare_ranged_token_edit("roundness", "12px", Some(&range))
        .err()
        .expect("both declarations reach the requested spelling");
    assert!(refusal.contains("ambiguous between dial `dial:roundness` at line 6 and token `token:roundness` at line 11"), "{refusal}");
    assert_eq!(fs::read_to_string(path).unwrap(), design);
    assert_eq!(fs::read_to_string(entry).unwrap(), source);
}
