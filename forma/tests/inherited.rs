use exact_forma::{check, Vocab};

const STARTER: &str = include_str!("../../apps/forma-starter/app.forma");

#[test]
fn inherited_dials_keep_kind_and_direct_token_dependencies() {
    let folded = check(STARTER, &Vocab::default()).unwrap();
    for (token, dial, kind) in [
        ("control.accent", "accent", "color"),
        ("control.radius", "roundness", "length"),
    ] {
        let t = folded.tokens.iter().find(|t| t.name == token).unwrap();
        assert_eq!(t.kind.name(), kind);
        assert_eq!(folded.value(token, 0).unwrap().css(), "inherit");
        assert_eq!(t.dials, [dial]);
        assert_eq!(t.reads, [dial]);
    }
    assert!(folded.ir().contains("inherit"));
}

#[test]
fn computed_inherited_dials_name_the_missing_value_and_fix() {
    for expr in ["color-mix(in srgb, accent, white)", "calc(roundness * 2)"] {
        let src = format!("{STARTER}\n  computed = {expr}\n");
        let errors = check(&src, &Vocab::default()).unwrap_err();
        assert!(
            errors.iter().any(|e| e.id == "forma.inherit-computed"
                && e.message.contains("author the dial, or use it directly")),
            "{errors:?}"
        );
    }
}

#[test]
fn inherited_aliases_propagate_and_computation_through_them_is_refused() {
    let source = format!("{STARTER}\n  paint = control.accent\n  radius = control.radius\n");
    let folded = check(&source, &Vocab::default()).unwrap();
    assert_eq!(folded.value("paint", 0).unwrap().css(), "inherit");
    assert_eq!(folded.value("radius", 0).unwrap().css(), "inherit");
    for expression in ["color-mix(in srgb, paint 0%, white)", "calc(radius * 0)"] {
        let source = format!("{source}  computed = {expression}\n");
        let errors = check(&source, &Vocab::default()).unwrap_err();
        assert!(
            errors.iter().any(|e| e.id == "forma.inherit-computed"),
            "{errors:?}"
        );
    }
}

#[test]
fn inherited_computation_diagnostic_fixture_matches_the_producer() {
    let source = include_str!("../../diag/fixtures/forma.inherit-computed/input/app.forma");
    let record: serde_json::Value = serde_json::from_str(include_str!(
        "../../diag/fixtures/forma.inherit-computed/record.json"
    ))
    .unwrap();
    let errors = check(source, &Vocab::default()).unwrap_err();
    assert_eq!(errors.len(), 1);
    let e = &errors[0];
    assert_eq!(e.id, record["id"].as_str().unwrap());
    assert_eq!(e.message, record["message"].as_str().unwrap());
    assert_eq!(e.line, record["range"]["line"].as_u64().unwrap() as u32);
    assert_eq!(e.col, record["range"]["column"].as_u64().unwrap() as u32);
}
