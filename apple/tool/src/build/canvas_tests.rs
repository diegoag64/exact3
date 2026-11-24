use super::*;
use serde_json::json;

#[test]
fn canvas_clock_follows_the_plan_without_adding_an_archive() {
    for (source, clock) in [
        (
            include_str!("../../tests/canvas/retired-wake.contract"),
            true,
        ),
        (
            include_str!("../../tests/canvas/resident/app.contract"),
            false,
        ),
    ] {
        let plan = contract::compile(source).unwrap();
        let selected = Configuration::for_plan(&plan);
        assert!(!selected.field_events);
        assert_eq!(selected.seek_clock, clock);
    }
    for simulator in [false, true] {
        assert_eq!(super::super::archive_recipes(simulator).len(), 50);
    }
}

#[test]
fn canvas_archive_must_be_reported_by_the_selected_manifest() {
    let record = |manifest: &str, crate_type: &str, output: &str| {
        json!({
            "reason": "compiler-artifact",
            "manifest_path": manifest,
            "target": {"crate_types": [crate_type]},
            "filenames": [output]
        })
    };
    let manifest = Path::new("canvas-link/Cargo.toml");
    let path = "cargo-products/selected.a";
    let dependency = record(
        "dependency/Cargo.toml",
        "staticlib",
        "cargo-products/dependency.a",
    );
    let wrong_type = record(manifest.to_str().unwrap(), "rlib", path);
    let selected = record(manifest.to_str().unwrap(), "staticlib", path);
    let without_product = format!("{dependency}\n{wrong_type}");
    assert!(product_archive(&without_product, manifest)
        .unwrap_err()
        .to_string()
        .contains("did not report the Canvas product archive"));
    assert_eq!(
        product_archive(&format!("{without_product}\n{selected}"), manifest).unwrap(),
        Path::new(path)
    );
    assert!(
        product_archive(&format!("{selected}\n{selected}"), manifest)
            .unwrap_err()
            .to_string()
            .contains("more than one Canvas product archive")
    );
}
