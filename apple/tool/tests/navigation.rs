//! Route input, native navigation chrome and safe-area viewport selection.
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
