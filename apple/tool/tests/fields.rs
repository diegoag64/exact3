//! Field hints are compared with independently configured UIKit controls.
#[path = "hourly/mod.rs"]
mod hourly;
use exact_apple_tool::{
    build::{self, Options},
    root,
    simulator::Simulator,
    Result,
};
use std::fs;
#[test]
fn field_fixture_compiles_and_selects_hints() {
    let plan = contract::compile_path(&root().join("apps/apple-fields/app.contract")).unwrap();
    assert!(exact_apple_tool::selection::native_hints(&plan));
    for app in ["hello", "notes"] {
        let plan =
            contract::compile_path(&root().join(format!("apps/{app}/app.contract"))).unwrap();
        assert!(!exact_apple_tool::selection::native_hints(&plan), "{app}");
    }
}
#[test]
#[ignore = "presents fields and independent UIKit controls on an owned simulator"]
fn fields_match_uikit_and_refuse_trait_mutations() -> Result<()> {
    hourly::catalogue(true)?;
    let product = build::build_app(
        Options {
            simulator: true,
            development: true,
            reference: false,
        },
        "apple-fields",
    )?;
    let mut device = Simulator::named(&format!("afield1-fields-{}", std::process::id()))?;
    let result = (|| -> Result<()> {
        device.install(&product)?;
        for seed in [
            "control",
            "field-placeholder",
            "field-placeholder-colour",
            "field-capitalization",
            "field-content",
            "field-correction",
            "field-return",
            "field-keyboard",
        ] {
            let report = device.documents(&product)?.join("fields.json");
            let _ = fs::remove_file(&report);
            let pid = device.start(&product, &["--fields-suite", "--applier-seed", seed])?;
            let row = device.tree(&product, "fields.json", pid);
            device.stop(pid)?;
            let row = row?;
            let failures = row["failures"].as_array().ok_or("missing failures")?;
            if seed == "control" {
                assert!(failures.is_empty(), "{row}");
            } else {
                assert!(!failures.is_empty(), "native seed {seed} escaped: {row}");
            }
            eprintln!(
                "{seed}: {} comparisons; {} refusals",
                row["comparisons"],
                failures.len()
            );
        }
        Ok(())
    })();
    let deleted = device.delete();
    result?;
    deleted
}
