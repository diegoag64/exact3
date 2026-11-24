//! Authored alpha, inherited pointer gates, disabled ink and content-position snapping.
#[path = "hourly/mod.rs"]
mod hourly;
use exact_apple_tool::{
    build::{self, Options},
    root,
    simulator::Simulator,
    Result,
};
use std::{fs, path::PathBuf};

fn appearance_lease() -> Result<fs::File> {
    let directory = build::product_directory("appearance");
    fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(directory.join("fixture.lock"))
        .map_err(|error| error.to_string())?;
    file.lock().map_err(|error| error.to_string())?;
    Ok(file)
}

#[test]
fn appearance_fixture_retires_the_four_style_refusals() {
    let p = contract::compile_path(&root().join("apps/apple-appearance/app.contract")).unwrap();
    assert!(exact_apple_tool::selection::appearance_effects(&p));
    assert!(exact_apple_tool::selection::style_refusals(&p).is_empty());
}
#[test]
#[ignore = "compares UIKit appearance and snap delegates on an owned simulator"]
fn authored_appearance_matches_native_controls_and_refuses_mutations() -> Result<()> {
    let _lease = appearance_lease()?;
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
    let mut device = Simulator::named(&format!("native-appearance-{}", std::process::id()))?;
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

#[test]
#[ignore = "reads the final interaction gates of a styled UIKit hover product"]
fn styled_labels_keep_their_hover_gate() -> Result<()> {
    let _lease = appearance_lease()?;
    hourly::catalogue(true)?;
    let path = styled_hover_source()?;
    let mut products = Vec::new();
    for development in [false, true] {
        products.push((
            development,
            build::build_app_from(
                Options {
                    simulator: true,
                    development,
                    reference: false,
                },
                "apple-appearance",
                &path,
            )?,
        ));
    }
    let mut simulator =
        Simulator::named_for_automation(&format!("styled-hover-{}", std::process::id()))?;
    let result = (|| -> Result<()> {
        for (development, product) in products {
            let seeds = if development {
                &["control", "style-drops-hover-label"][..]
            } else {
                &["control"][..]
            };
            simulator.install(&product)?;
            for seed in seeds {
                let arguments = [
                    "--appearance-suite",
                    "--appearance-hover",
                    "--applier-seed",
                    seed,
                ];
                let _ = fs::remove_file(simulator.documents(&product)?.join("appearance.json"));
                let pid = simulator.start(&product, &arguments)?;
                let row = simulator.tree(&product, "appearance.json", pid);
                simulator.stop(pid)?;
                let row = row?;
                assert_eq!(row["comparisons"], 4, "{row}");
                let expected = if *seed == "control" {
                    serde_json::json!([])
                } else {
                    serde_json::json!(["stage 0 Enabled hover"])
                };
                assert_eq!(row["failures"], expected, "{development} {seed}");
            }
        }
        Ok(())
    })();
    let deleted = simulator.delete();
    result?;
    deleted
}

fn styled_hover_source() -> Result<PathBuf> {
    let source = root().join("target/lane/styled-hover");
    fs::create_dir_all(&source).map_err(|error| error.to_string())?;
    fs::copy(root().join("apps/hello/app.json"), source.join("app.json"))
        .map_err(|error| error.to_string())?;
    let path = source.join("app.contract");
    fs::write(&path, include_str!("appearance/hover.contract"))
        .map_err(|error| error.to_string())?;
    Ok(path)
}

#[path = "appearance/paint.rs"]
mod paint;
