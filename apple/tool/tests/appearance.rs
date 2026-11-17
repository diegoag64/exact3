//! Authored alpha, inherited pointer gates, disabled ink and content-position snapping.
use exact_apple_tool::{
    build::{self, Options},
    root,
    simulator::Simulator,
    Result,
};
use std::fs;
#[test]
fn appearance_fixture_retires_the_four_style_refusals() {
    let p = contract::compile_path(&root().join("apps/apple-appearance/app.contract")).unwrap();
    assert!(exact_apple_tool::selection::appearance_effects(&p));
    assert!(exact_apple_tool::selection::style_refusals(&p).is_empty());
}
#[test]
#[ignore = "compares UIKit appearance and snap delegates on an owned simulator"]
fn authored_appearance_matches_native_controls_and_refuses_mutations() -> Result<()> {
    build::prebuild(true)?;
    let product = build::build_app(
        Options {
            simulator: true,
            development: true,
            reference: false,
        },
        "apple-appearance",
    )?;
    let mut device = Simulator::named(&format!("afield1-appearance-{}", std::process::id()))?;
    let result = (|| -> Result<()> {
        device.install(&product)?;
        for seed in [
            "control",
            "css-alpha",
            "css-alpha-hit",
            "css-pointer",
            "css-pointer-auto",
            "css-disabled-dims",
            "css-snap",
        ] {
            let path = device.documents(&product)?.join("appearance.json");
            let _ = fs::remove_file(path);
            let pid = device.start(&product, &["--appearance-suite", "--applier-seed", seed])?;
            let row = device.tree(&product, "appearance.json", pid);
            device.stop(pid)?;
            let row = row?;
            let f = row["failures"].as_array().ok_or("missing failures")?;
            if seed == "control" {
                assert!(f.is_empty(), "{row}");
            } else {
                assert!(!f.is_empty(), "{seed} escaped {row}");
            }
            eprintln!(
                "{seed}: {} comparisons; {} refusals",
                row["comparisons"],
                f.len()
            );
        }
        Ok(())
    })();
    let deleted = device.delete();
    result?;
    deleted
}
