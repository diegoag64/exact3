//! Authored alpha, inherited pointer gates, disabled ink and content-position snapping.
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
fn appearance_fixture_retires_the_four_style_refusals() {
    let p = contract::compile_path(&root().join("apps/apple-appearance/app.contract")).unwrap();
    assert!(exact_apple_tool::selection::appearance_effects(&p));
    assert!(exact_apple_tool::selection::style_refusals(&p).is_empty());
}
#[test]
#[ignore = "compares UIKit appearance and snap delegates on an owned simulator"]
fn authored_appearance_matches_native_controls_and_refuses_mutations() -> Result<()> {
    hourly::catalogue(true)?;
    let cases = [
        ("control", ""),
        ("css-alpha", "stage 0 alpha"),
        ("css-alpha-hit", "stage 0 opacity changes hit testing"),
        ("css-pointer", "stage 0 parent pointer gate"),
        ("css-pointer-auto", "stage 0 auto restores interaction"),
        ("css-disabled-dims", "stage 0 disabled alpha"),
        (
            "css-disabled-requires-button",
            "stage 0 disabled control missing",
        ),
        ("css-snap", "stage 0 snap at"),
    ];
    let mut device = Simulator::named(&format!("afield1-appearance-{}", std::process::id()))?;
    let result = (|| -> Result<()> {
        for (development, flavor, cases) in [
            (false, "release", &cases[..1]),
            (true, "development", &cases[..]),
        ] {
            let product = build::build_app(
                Options {
                    simulator: true,
                    development,
                    reference: false,
                },
                "apple-appearance",
            )?;
            device.install(&product)?;
            for &(seed, expected) in cases {
                let path = device.documents(&product)?.join("appearance.json");
                let _ = fs::remove_file(path);
                let pid =
                    device.start(&product, &["--appearance-suite", "--applier-seed", seed])?;
                let row = device.tree(&product, "appearance.json", pid);
                device.stop(pid)?;
                let row = row?;
                let failures = row["failures"].as_array().ok_or("missing failures")?;
                eprintln!(
                    "{flavor} {seed}: {} comparisons; {} refusals: {failures:?}",
                    row["comparisons"],
                    failures.len()
                );
                if expected.is_empty() {
                    assert_eq!(row["comparisons"], 69, "{row}");
                    assert!(failures.is_empty(), "{row}");
                } else {
                    assert!(
                        failures
                            .iter()
                            .filter_map(serde_json::Value::as_str)
                            .any(|failure| failure.starts_with(expected)),
                        "{seed} escaped {row}"
                    );
                }
            }
        }
        Ok(())
    })();
    let deleted = device.delete();
    result?;
    deleted
}
