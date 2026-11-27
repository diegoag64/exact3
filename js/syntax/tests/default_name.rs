//! An anonymous default export is named "default" (ECMA-262 §16.2.3.7); a
//! named one keeps its own name.
use exact_js_syntax::{parse, Mode};

fn lowered(source: &str) -> String {
    format!(
        "{:?}",
        parse(source, Mode::Module, &Default::default()).unwrap()
    )
}

#[test]
fn anonymous_default_exports_are_named_default() {
    for source in [
        "export default function () {}",
        "export default (() => 1)",
        "export default class {}",
    ] {
        let hir = lowered(source);
        let named = hir.contains("display_name: \"default\"")
            || hir.contains("Class(Class { name: \"default\"");
        assert!(named, "{source}: {hir}");
    }
}

#[test]
fn seeded_a_named_default_export_keeps_its_name() {
    let hir = lowered("export default function f() {}");
    assert!(!hir.contains("display_name: \"default\""), "{hir}");
}
