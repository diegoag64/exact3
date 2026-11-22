//! Route input, native navigation chrome and safe-area viewport selection.
#[path = "hourly/mod.rs"]
mod hourly;
use exact_apple_tool::{
    build::{self, Options, Product},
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
    hourly::catalogue(true)?;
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
        let mut findings = Vec::new();
        device.install(&product)?;
        let release = build::build_app(
            Options {
                simulator: true,
                development: false,
                reference: false,
            },
            "apple-navigation",
        )?;
        for (seed, refusal) in [
            ("control", ""),
            ("href-lost", "href route URL"),
            ("chrome-bar", "bar presence"),
            ("chrome-scroll", "authored navigationScroll"),
            ("chrome-large", "large title preference"),
            ("viewport-cover", "viewport frame"),
            ("viewport-never-insets", "automatic inset of 116 points"),
            ("viewport-loses-scroll-origin", "stage 4 hittable Details"),
            ("release", ""),
        ] {
            let product = if seed == "release" {
                device.install(&release)?;
                &release
            } else {
                &product
            };
            let row = read_navigation(&mut device, product, &["--applier-seed", seed])?;
            let f = row["failures"].as_array().ok_or("missing failures")?;
            if refusal.is_empty() {
                eprintln!("{seed}: {}", row["geometry"]);
                if !f.is_empty() || row["comparisons"] != 55 || row["geometryComparisons"] != 8 {
                    findings.push(format!("{seed}: {row}"));
                }
            } else if !f.iter().any(|entry| {
                entry
                    .as_str()
                    .is_some_and(|message| message.contains(refusal))
            }) {
                findings.push(format!("{seed}: expected {refusal}: {row}"));
            }
            eprintln!(
                "{seed}: {} comparisons; {} refusals",
                row["comparisons"],
                f.len()
            );
        }
        if findings.is_empty() {
            Ok(())
        } else {
            Err(findings.join("\n").into())
        }
    })();
    let deleted = device.delete();
    result?;
    deleted
}

fn read_navigation(
    device: &mut Simulator,
    product: &Product,
    arguments: &[&str],
) -> Result<serde_json::Value> {
    let path = device.documents(product)?.join("navigation.json");
    let _ = fs::remove_file(path);
    let pid = device.start(product, &[&["--navigation-suite"], arguments].concat())?;
    let row = device.tree(product, "navigation.json", pid);
    device.stop(pid)?;
    row
}

#[test]
#[ignore = "awaited on UIKit: cover with a native bar budgets its top inset once"]
fn cover_with_native_bar_awaits_single_safe_area_inset() -> Result<()> {
    hourly::catalogue(true)?;
    let mut device = Simulator::named(&format!("navigation-inset-limit-{}", std::process::id()))?;
    let result = (|| -> Result<()> {
        const AWAITED: &str = "cover with a native bar budgets its top inset once";
        for development in [true, false] {
            let product = build::build_app(
                Options {
                    simulator: true,
                    development,
                    reference: false,
                },
                "apple-navigation",
            )?;
            device.install(&product)?;
            let row = read_navigation(&mut device, &product, &["--scroll-inset-limit", "yes"])?;
            assert_eq!(row["comparisons"], 3, "{row}");
            assert_eq!(row["failures"], serde_json::json!([]), "{row}");
            let sequence = row["geometry"].as_array().ok_or("missing inset sequence")?;
            let [plain, padded] = sequence.as_slice() else {
                return Err(format!("wanted before and after authored padding: {row}").into());
            };
            for state in sequence {
                assert_eq!(state["cover"], true, "{state}");
                assert_eq!(state["barVisible"], true, "{state}");
                assert_eq!(state["automatic"], true, "{state}");
                assert_eq!(state["scrollSafeArea"], 168, "{state}");
            }
            let value = |state: &serde_json::Value, field: &str| {
                state[field]
                    .as_f64()
                    .unwrap_or_else(|| panic!("missing {field}: {state}"))
            };
            let authored = value(padded, "reportedInset");
            let native = value(plain, "nativeInset");
            let added = value(padded, "presentedMarker") - value(plain, "presentedMarker");
            assert!(
                added.abs() > 0.5,
                "{AWAITED} now holds; remove the awaited check entry: {row}"
            );
            assert_eq!(value(padded, "nativeInset"), native, "{row}");
            assert_eq!(
                value(padded, "marker") - value(plain, "marker"),
                authored,
                "{row}"
            );
            assert!(native > 0.0 && added == authored && authored > 0.0, "{row}");
            eprintln!("awaited {AWAITED}: development={development}; UIKit={native}pt, author={authored}pt, marker moved {added}pt");
        }
        Ok(())
    })();
    let deleted = device.delete();
    result?;
    deleted
}

#[path = "navigation/inset_work.rs"]
mod inset_work;

#[path = "navigation/late_scroll.rs"]
mod late_scroll;

#[test]
#[ignore = "compares tab stacks and resource content on an owned simulator"]
fn selected_tab_content_matches_independent_uikit_stacks() -> Result<()> {
    hourly::catalogue(true)?;
    let product = build::build_app(
        Options {
            simulator: true,
            development: true,
            reference: false,
        },
        "apple-tabs",
    )?;
    let mut device = Simulator::named(&format!("tabs-{}", std::process::id()))?;
    let result = (|| -> Result<()> {
        device.install(&product)?;
        let mut failures = vec![];
        for seed in [
            "control",
            "appends-unbound-tab",
            "blank-tab-top",
            "resets-tab-stack",
            "shrinks-to-outlet",
            "covers-tab-content",
            "paints-over-tab-content",
        ] {
            let _ = fs::remove_file(device.documents(&product)?.join("tabs.json"));
            let pid = device.start(&product, &["--tabs-suite", "--applier-seed", seed])?;
            let row = device.tree(&product, "tabs.json", pid);
            device.screenshot(&format!("tabs-{seed}.png"))?;
            device.stop(pid)?;
            let row = row?;
            fs::write(
                root().join(format!("target/skelios/evidence/tabs-{seed}.json")),
                serde_json::to_vec_pretty(&row).unwrap(),
            )
            .unwrap();
            let refused = row["failures"].as_array().ok_or("missing failures")?;
            eprintln!(
                "{seed}: {} comparisons; {} refusals: {refused:?}",
                row["comparisons"],
                refused.len()
            );
            if (seed == "control") != refused.is_empty() {
                failures.push(format!("{seed}: {row}"));
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
        Ok(())
    })();
    let deleted = device.delete();
    result?;
    deleted
}

#[test]
fn routed_tabs_fixture_has_independent_stacks_and_a_resource() {
    let p = contract::compile_path(&root().join("apps/apple-tabs/app.contract")).unwrap();
    assert_eq!(p.routes.iter().filter(|r| r.tab).count(), 3);
    assert_eq!(p.resources.len(), 1);
}

#[path = "../../../session/ios/tests/support/shard_list.rs"]
mod shard_list;

#[test]
fn ignored_navigation_shards_cover_the_harness() {
    shard_list::assert_ignored_shards(
        &root(),
        "cargo test -p exact-apple-tool --test navigation",
        &[],
    );
}
