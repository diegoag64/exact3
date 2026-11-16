use exact_apple_tool::{root, selection};
#[test]
fn image_fixture_selects_its_native_sources_and_styles() {
    let plan = contract::compile_path(&root().join("apps/apple-images/app.contract")).unwrap();
    assert!(selection::native(&plan, "Image"));
    assert!(
        selection::style_refusals(&plan).is_empty(),
        "{:?}",
        selection::style_refusals(&plan)
    );
    for app in ["hello", "notes"] {
        let plan =
            contract::compile_path(&root().join(format!("apps/{app}/app.contract"))).unwrap();
        assert!(!selection::native(&plan, "Image"));
    }
}
