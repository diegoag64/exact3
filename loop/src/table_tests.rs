use crate::units::Units;
use std::fs;

fn blocking_checks(name: &str) -> Vec<String> {
    let table: toml::Value = toml::from_str(include_str!("../tables/units.toml")).unwrap();
    table["unit"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| {
            r.get("package").and_then(|p| p.as_str()) == Some(name)
                && r["gate"].as_bool() == Some(true)
        })
        .map(|r| r["check"].as_str().unwrap().into())
        .collect()
}

#[test]
fn blocking_loop_row_keeps_its_correctness_suites() {
    let checks = blocking_checks("exact-loop");
    for command in [
        "cargo test -p exact-loop --lib tests:: -- --skip queue::tests --skip checks::tests --skip day_two:: --skip followup:: --skip receipts:: --skip interrupt_and_terminate_reap_the_active_group_without_receipts",
        "cargo test -p exact-loop --lib tests::day_two",
        "cargo test -p exact-loop --lib tests::followup",
        "cargo test -p exact-loop --lib queue::tests -- --skip regressions::",
        "cargo test -p exact-loop --lib queue::tests::regressions",
        "cargo test -p exact-loop --lib checks::tests",
        "cargo test -p exact-loop --test operation",
        "cargo test -p exact-loop --lib tests::receipts",
        "cargo test -p exact-loop --test queue_receipts",
    ] {
        assert!(checks.iter().any(|c| c == command), "missing correctness partition: {command}");
    }
}

#[test]
fn blocking_apple_row_keeps_its_full_library() {
    assert!(
        blocking_checks("exact-apple-session")
            .iter()
            .any(|c| c == "cargo test -p exact-apple-session --lib"),
        "the median whole suite fits"
    );
}

#[test]
fn sqlite_selects_only_its_crate_and_hourly_rows_have_inputs() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let units = Units::load(root, None).unwrap();
    assert!(units.units.iter().all(|u| u.package.is_some() || !u.paths.is_empty()));
    let sqlite = units.units.iter().find(|u| u.check.contains("ibex2-sqlite")).unwrap();
    assert_eq!(sqlite.paths, ["vendor/ibex/crates/ibex2-sqlite"]);
}

#[test]
fn real_table_budget_distribution() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let units = Units::load(root, None).unwrap();
    for u in units.units.iter().filter(|u| u.gate()) {
        let measured = u.measured_ms.expect("blocking rows carry measured processor time");
        assert_eq!(u.budget_ms, Some((measured * 2).div_ceil(100) * 100), "{}", u.id);
    }
    println!("DISTRIBUTION {}", serde_json::to_string(&units.budget_report().0).unwrap());
    assert!(units.budget_report().1.is_empty(), "{:?}", units.budget_report().1);
}

#[test]
fn runner_full_suite_is_hourly_with_a_blocking_subset() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let units = Units::load(root, None).unwrap();
    let runner: Vec<_> =
        units.units.iter().filter(|u| u.package.as_deref() == Some("exact-runner")).collect();
    assert!(runner
        .iter()
        .filter(|u| u.check == "cargo test -p exact-runner --no-fail-fast")
        .all(|u| !u.gate()));
    assert!(runner
        .iter()
        .any(|u| u.gate() && u.check == "cargo test -p exact-runner --test request_class --test surface_record --no-fail-fast"));
}

#[test]
fn every_cargo_unit_has_a_seed_or_a_reason() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let units = Units::load(root, None).unwrap();
    let table =
        fs::read_to_string(root.join("loop/tables/seed-exemptions.toml")).unwrap_or_default();
    let missing = crate::tests::seeded::omissions(&units, &table).unwrap();
    assert!(missing.is_empty(), "unseedable units need a reason: {missing:?}");
}
