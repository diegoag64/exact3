fn undeclared_rows(rows: &[super::Unit]) -> Vec<&str> {
    rows.iter()
        .filter(|u| crate::hourly::artifacts::undeclared(u))
        .map(|u| u.check.as_str())
        .collect()
}

fn independent_writers(rows: &[super::Unit]) -> Vec<&str> {
    rows.iter()
        .filter(|u| {
            crate::hourly::artifacts::shared_writer(u)
                && !u.exclusive.iter().any(|r| r == "build-directory")
        })
        .map(|u| u.check.as_str())
        .collect()
}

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

#[test]
fn undeclared_hourly_seed_is_refused_before_execution() {
    let mut unit = super::Unit { check: "bun test fixture.test.mjs".into(), ..Default::default() };
    for gate in [false, true] {
        unit.gate = Some(gate);
        assert_eq!(undeclared_rows(std::slice::from_ref(&unit)), [unit.check.as_str()]);
    }
    unit.builds = Some("The fixture hook compiles its input.".into());
    unit.exclusive.push("build:fixture".into());
    assert!(!crate::hourly::artifacts::undeclared(&unit));
    unit.builds = None;
    unit.check = "cargo test --manifest-path fixture/Cargo.toml".into();
    assert!(crate::hourly::artifacts::undeclared(&unit));
    unit.check = "cargo test -p fixture --test acceptance".into();
    assert!(!crate::hourly::artifacts::undeclared(&unit));
}

#[test]
fn resource_schedule_replay_preserves_the_tier_and_its_bounds() {
    crate::hourly::schedule::checks::resource_replay_acceptance();
}

#[test]
fn real_table_policy_uses_one_discovery() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut units = Units::load(root, None).unwrap();
    let (distribution, budget_errors) = units.budget_report();
    tool_paths::audit(root, &units);
    {
        // sqlite selects only its crate and hourly rows have inputs.
        assert!(units.units.iter().all(|u| u.package.is_some() || !u.paths.is_empty()));
        let unsafe_rows = independent_writers(&units.units);
        assert!(
            unsafe_rows.is_empty(),
            "opaque commands and every script they name require shared ownership: {unsafe_rows:?}"
        );
        for command in ["cargo test --manifest-path leaf/Cargo.toml --target-dir target/leaf && cargo test -p leaf", "sh fixture-driver.sh"] {
            let seed = super::Unit { check: command.into(), builds: Some("The fixture builds a product.".into()), exclusive: vec!["independent".into()], ..Default::default() };
            assert_eq!(independent_writers(&[seed]), [command], "independence seed must be refused by the same policy");
        }
        let undeclared = undeclared_rows(&units.units);
        assert!(undeclared.is_empty(), "hourly builds need declarations: {undeclared:?}");
        assert!(
            units.units.iter().all(|u| !u.gate() || !u.quiet || u.budget_ms.is_some()),
            "judged quiet rows carry their processor budget"
        );
        let mut resources = std::collections::BTreeMap::<&str, usize>::new();
        for u in &units.units {
            for resource in &u.exclusive {
                *resources.entry(resource).or_default() += 1;
            }
        }
        println!(
            "HOURLY_POLICY declared={} fallback={} resources={resources:?}",
            units.units.iter().filter(|u| u.builds.is_some()).count(),
            undeclared.len()
        );
        let sqlite = units.units.iter().find(|u| u.check.contains("ibex2-sqlite")).unwrap();
        assert_eq!(sqlite.paths, ["vendor/ibex/crates/ibex2-sqlite"]);
    }
    {
        // real table budget distribution.
        for u in units.units.iter().filter(|u| u.gate()) {
            let measured = u.measured_ms.expect("blocking rows carry measured processor time");
            assert_eq!(u.budget_ms, Some((measured * 2).div_ceil(100) * 100), "{}", u.id);
        }
        println!("DISTRIBUTION {}", serde_json::to_string(&distribution).unwrap());
        assert!(budget_errors.is_empty(), "{budget_errors:?}");
    }
    {
        // runner full suite is hourly with a blocking subset.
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
    {
        // every cargo unit has a seed or a reason.
        let table =
            fs::read_to_string(root.join("loop/tables/seed-exemptions.toml")).unwrap_or_default();
        let missing = crate::tests::seeded::omissions(&units, &table).unwrap();
        assert!(missing.is_empty(), "unseedable units need a reason: {missing:?}");
    }
    {
        // semantic set blocks dependency changes.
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
    {
        // executable doctests have their own declared rows.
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
    {
        // ordinary selections keep the declared headroom.
        assert_eq!(units.selection_margin_ms, 29500);
        assert!(budget_errors.is_empty(), "{budget_errors:?}");
    }
    {
        // owner coverage uses a declared compile time input.
        let source =
            fs::read_to_string(root.join("loop/src/queue/owner_coverage_tests.rs")).unwrap();
        assert!(source.contains("include_str!("), "the revision check must observe this input");
        assert!(units.inputs["exact-loop"].contains("owners.toml"));
        assert!(budget_errors.is_empty(), "control tables are priced by their selected rows");
        units.inputs.get_mut("exact-loop").unwrap().remove("owners.toml");
        let mut inputs = crate::tree::inventory(root, None).unwrap();
        inputs.retain(|file, _| file == "loop/src/queue/owner_coverage_tests.rs");
        let mut report = crate::checks::CheckReport::default();
        report.declare(&units, &inputs, None).unwrap();
        assert!(report.findings.iter().any(|f| f.category == "undeclared-input"
            && f.file == "loop/src/queue/owner_coverage_tests.rs"));
    }
}

#[path = "tool_paths_tests.rs"]
pub(crate) mod tool_paths;

#[test]
fn budget_projection_preserves_every_path_and_its_selected_rows() {
    use std::collections::BTreeSet;

    fn agrees(units: &Units, rows: &[(Vec<usize>, String)], required: &BTreeSet<&str>) -> bool {
        let paths = rows.iter().map(|(_, path)| path.as_str()).collect();
        required.is_subset(&paths)
            && rows.iter().all(|(selected, path)| {
                selected == &units.select(&[path.clone()].into(), |_| false, false, None).gate
            })
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let units = Units::load(root, None).unwrap();
    let required = units
        .packages
        .values()
        .map(|package| package.directory.as_str())
        .chain(units.units.iter().flat_map(|unit| unit.paths.iter().map(String::as_str)))
        .filter(|path| {
            ![".", "owners.toml", "pieces.toml"].contains(path)
                && !super::control(path)
                && !crate::receipt::partial(path)
                && !units.undeclared(path, &|_| false)
        })
        .collect();
    assert!(agrees(&units, &units.path_selections(), &required));
    for size in [8, 64] {
        let repo = crate::tests::Repo::new();
        let mut units = Units::load(repo.directory.path(), None).unwrap();
        let inputs: Vec<_> = (0..size).map(|i| format!("source/{i}")).collect();
        let first = units.units.len();
        units.units.extend(inputs.iter().map(|path| super::Unit {
            check: format!("true # {path}"),
            gate: Some(true),
            package: Some("leaf".into()),
            paths: vec![path.clone()],
            ..Default::default()
        }));
        let required = inputs.iter().map(String::as_str).collect();
        let rows = units.path_selections();
        assert!(agrees(&units, &rows, &required));
        let mut changed = Units::load(repo.directory.path(), None).unwrap();
        changed.units = units.units.clone();
        changed.units[first].paths.clear();
        assert!(
            !agrees(&units, &changed.path_selections(), &required),
            "the projection omitted its first path"
        );
        changed.units[first + 1].paths.push(inputs[0].clone());
        assert!(
            !agrees(&units, &changed.path_selections(), &required),
            "the projection put the first path in the wrong row"
        );
        println!(
            "budget projection size={size} paths={} row-visit-bound={}",
            rows.len(),
            rows.len() * units.units.len()
        );
    }
}

#[test]
fn js_tool_helper_has_a_declared_hourly_row() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let units = Units::load(root, None).unwrap();
    assert!(units
        .units
        .iter()
        .any(|u| !u.gate() && u.check == "bun test ./loop/tests/tools.test.mjs"));
}
