//! The product screen's roles and states, read through UIKit's accessibility on a simulator,
//! equal a hand-built UIKit screen of the same content before and after each state change.
use exact_apple_tool::{
    build::{self, Options},
    root,
    simulator::Simulator,
    Result,
};
use std::fs;

#[test]
#[ignore = "builds the product screen and presents it on a dedicated simulator"]
fn the_product_screen_reads_as_a_hand_built_uikit_screen_through_each_state_change() -> Result<()> {
    build::prebuild(true)?;
    let options = Options {
        simulator: true,
        development: true,
        reference: false,
    };
    let product = build::build_app(options, "product-tabs")?;
    let mut device = Simulator::named(&format!("aacc1-access-{}", std::process::id()))?;
    let result = (|| -> Result<()> {
        device.install(&product)?;
        let out = root().join("target/aacc1-accessibility");
        fs::create_dir_all(&out).map_err(|e| e.to_string())?;
        // Each seed mutates one behaviour the presenter claims; the check must name it.
        for (seed, refusal) in [
            ("control", ""),
            ("tab-without-selected", "tree first revision"),
            ("recreates-on-state", "identity after Reviews"),
            ("hidden-reachable", "tree after Hide promo"),
            ("dialog-behind-reachable", "tree after Delete item"),
            ("container-swallows", "tree first revision"),
            ("progress-keeps-value", "tree after Upload more"),
        ] {
            let report = device.documents(&product)?.join("accessibility.json");
            let _ = fs::remove_file(&report);
            let pid = device.start(&product, &["--accessibility-suite", "--applier-seed", seed])?;
            let row = device.tree(&product, "accessibility.json", pid)?;
            device.stop(pid)?;
            fs::write(
                out.join(format!("{seed}.json")),
                serde_json::to_vec_pretty(&row).unwrap(),
            )
            .map_err(|e| e.to_string())?;
            let failures: Vec<String> = row["failures"]
                .as_array()
                .ok_or("the report has no failures")?
                .iter()
                .map(|f| f.as_str().unwrap_or_default().to_string())
                .collect();
            eprintln!("{seed}: {failures:?}");
            if refusal.is_empty() {
                assert!(failures.is_empty(), "control: {failures:#?}");
                assert_eq!(
                    row["steps"].as_array().map(Vec::len),
                    Some(11),
                    "every state compared"
                );
            } else {
                assert!(
                    failures.iter().any(|f| f.starts_with(refusal)),
                    "seed {seed} escaped: {failures:#?}"
                );
            }
        }
        Ok(())
    })();
    let deleted = device.delete();
    result?;
    deleted
}

/// The fixture's device bytes, recorded in the lane report, and selection by use read from the
/// link maps: the fixture links the reader of state and its publisher; hello links neither
/// (the device ratchet holds hello's bytes).
#[test]
#[ignore = "links the product screen's device product from the prepared catalogue"]
fn the_product_screen_links_the_reader_of_state_and_hello_does_not() -> Result<()> {
    let live = |map: &str, symbol: &str| {
        map.lines()
            .any(|l| l.ends_with(symbol) && !l.starts_with("<<dead>>"))
    };
    let options = Options {
        simulator: false,
        development: false,
        reference: false,
    };
    let hello = build::build(options)?;
    let product = build::build_app(options, "product-tabs")?;
    let map = |p: &build::Product| {
        String::from_utf8_lossy(&fs::read(p.bundle.parent().unwrap().join("link.map")).unwrap())
            .into_owned()
    };
    for symbol in ["_exact_links_accessibility_walk", "exact_scene6access4read"] {
        assert!(live(&map(&product), symbol), "the fixture links {symbol}");
        assert!(!live(&map(&hello), symbol), "hello links {symbol}");
    }
    eprintln!(
        "product-tabs: executable {} bytes, bundle {} bytes",
        product.executable_bytes, product.bundle_bytes
    );
    eprintln!(
        "hello: executable {} bytes, bundle {} bytes",
        hello.executable_bytes, hello.bundle_bytes
    );
    Ok(())
}
