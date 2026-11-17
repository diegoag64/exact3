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

#[test]
fn semantic_set_blocks_dependency_changes() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let units = Units::load(root, None).unwrap();
    let oracle = units
        .units
        .iter()
        .position(|u| u.check == "cargo run -p contract-difftest -- gate")
        .unwrap();
    assert!(units.units[oracle].block_on_dependency_change, "semantic dependencies must block");
    for path in ["kernel", "runner", "contract", "plan"] {
        let selected = units.select(&[path.into()].into(), |_| false, false, None);
        assert!(selected.gate.contains(&oracle), "{path} must select the semantic set");
    }
}

#[test]
fn owner_coverage_uses_a_declared_compile_time_input() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let source = fs::read_to_string(root.join("loop/src/queue/owner_coverage_tests.rs")).unwrap();
    assert!(source.contains("include_str!("), "the revision check must observe this input");
    let mut units = Units::load(root, None).unwrap();
    assert!(units.inputs["exact-loop"].contains("owners.toml"));
    assert!(units.budget_report().1.is_empty(), "control tables are priced by their selected rows");
    units.inputs.get_mut("exact-loop").unwrap().remove("owners.toml");
    let inputs = crate::tree::inventory(root, None).unwrap();
    let mut report = crate::checks::CheckReport::default();
    report.declare(&units, &inputs, None).unwrap();
    assert!(report
        .findings
        .iter()
        .any(|f| f.category == "undeclared-input"
            && f.file == "loop/src/queue/owner_coverage_tests.rs"));
}

#[test]
fn executable_doctests_have_their_own_declared_rows() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let units = Units::load(root, None).unwrap();
    for package in ["exact-plan", "exact-markdown"] {
        let rows: Vec<_> =
            units.units.iter().filter(|u| u.package.as_deref() == Some(package)).collect();
        assert!(
            rows.iter().any(|u| u.check.split_whitespace().any(|w| w == "--doc")),
            "{package}: missing doctest row"
        );
        assert!(
            rows.iter()
                .filter(|u| u.gate() && !u.check.contains("--doc"))
                .all(|u| u.check.contains("--tests")),
            "{package}: implicit doctest compilation"
        );
    }
}

#[test]
fn ordinary_selections_keep_the_declared_headroom() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let units = Units::load(root, None).unwrap();
    assert_eq!(units.selection_margin_ms, 27000);
    let report = crate::measure::selections(root, None).unwrap();
    assert_eq!(report["passed"], true, "{}", report["failures"]);
}

#[test]
fn selection_margin_refuses_a_seeded_overlap_and_deduplicates_commands() {
    let repo = crate::tests::Repo::new();
    let table = "[[unit]]\ncheck = 'true # own'\ngate = true\npackage = 'leaf'\nmeasured_ms = 16000\nbudget_ms = 32000\n[[unit]]\ncheck = 'true # dependent'\ngate = true\npackage = 'app'\npaths = ['leaf']\nmeasured_ms = 9000\nbudget_ms = 18000\n";
    repo.write("loop/tables/units.toml", table);
    let report = crate::measure::selections(repo.directory.path(), Some(24000)).unwrap();
    assert_eq!(report["passed"], false);
    let leaf =
        report["selections"].as_array().unwrap().iter().find(|r| r["path"] == "leaf").unwrap();
    assert_eq!(leaf["measured_ms"], 25000);
    assert_eq!(leaf["units"].as_array().unwrap().len(), 2);
    repo.write(
        "loop/tables/units.toml",
        &table.replace("gate = true\npackage = 'app'", "gate = false\npackage = 'app'"),
    );
    assert_eq!(
        crate::measure::selections(repo.directory.path(), Some(24000)).unwrap()["passed"],
        true
    );
    let shared = table
        .replace("true # dependent", "true # own")
        .replace("9000", "16000")
        .replace("18000", "32000");
    repo.write("loop/tables/units.toml", &shared);
    let report = crate::measure::selections(repo.directory.path(), Some(24000)).unwrap();
    assert_eq!(report["passed"], true, "{report}");
}
