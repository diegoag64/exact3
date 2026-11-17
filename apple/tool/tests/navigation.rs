//! Route input, native navigation chrome and safe-area viewport selection.
use exact_apple_tool::{
    build::{self, Options},
    root,
    simulator::Simulator,
    Result,
};
use std::fs;
#[test]
fn navigation_fixture_selects_native_links_chrome_and_viewport() {
    let p = contract::compile_path(&root().join("apps/apple-navigation/app.contract")).unwrap();
    assert!(exact_apple_tool::selection::navigation_chrome(&p));
}
#[test]
#[ignore = "compares native navigation and viewport on an owned simulator"]
fn navigation_and_viewport_match_independent_uikit_controllers() -> Result<()> {
    build::prebuild(true)?;
    let product = build::build_app(
        Options {
            simulator: true,
            development: true,
            reference: false,
        },
        "apple-navigation",
    )?;
    let mut device = Simulator::named(&format!("afield1-navigation-{}", std::process::id()))?;
    let result = (|| -> Result<()> {
        device.install(&product)?;
        for seed in [
            "control",
            "href-lost",
            "chrome-bar",
            "chrome-scroll",
            "chrome-large",
            "viewport-cover",
        ] {
            let path = device.documents(&product)?.join("navigation.json");
            let _ = fs::remove_file(path);
            let pid = device.start(&product, &["--navigation-suite", "--applier-seed", seed])?;
            let row = device.tree(&product, "navigation.json", pid);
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
