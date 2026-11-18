use super::*;

fn table(repo: &Repo, rows: &[(&str, u64)]) {
    let text = rows
        .iter()
        .map(|(check, budget)| {
            format!(
        "[[unit]]\ncheck = {check:?}\ngate = true\npackage = \"leaf\"\nbudget_ms = {budget}\n"
    )
        })
        .collect::<String>();
    repo.write("loop/tables/units.toml", &text);
    repo.commit();
    let previous =
        fs::read_to_string(repo.directory.path().join("leaf/edit.txt")).unwrap_or_default();
    repo.write("leaf/edit.txt", &format!("{previous}changed\n"));
}

#[test]
fn busy_budget_misses_pass_once_and_hard_bounds_and_test_failures_refuse_receipts() {
    for (cpu, wall, success, passes) in [
        (201, 201, true, true),
        (1000, 5000, true, true),
        (5001, 5001, true, false),
        (100, 120001, true, false),
        (201, 201, false, false),
    ] {
        let repo = Repo::new();
        table(&repo, &[("true # measured", 200)]);
        let mut options = repo.options();
        options.budget = Duration::from_secs(300);
        let mut calls = 0;
        let verdict = crate::gate::gate_with(&options, |_, _, _| {
            calls += 1;
            Ok(process::Output {
                success,
                timed_out: false,
                code: Some(if success { 0 } else { 7 }),
                log: "seeded failure".into(),
                elapsed_ms: wall,
                cpu_ms: cpu,
            })
        });
        assert_eq!(verdict.passed, passes, "{verdict:?}");
        assert_eq!(calls, 1);
        assert_eq!(repo.receipts(), usize::from(passes));
        let json = serde_json::to_value(&verdict).unwrap();
        let misses = json["budget_misses"].as_array().expect("budget misses are recorded");
        assert_eq!(misses.len(), usize::from(cpu > 200));
        if cpu > 200 {
            assert_eq!(misses[0]["observed_ms"], cpu);
            assert_eq!(misses[0]["measured_ms"], 200);
            assert_eq!(misses[0]["budget_ms"], 200);
        }
        if passes {
            assert_eq!(repo.gate().cost.units_reused, 1);
        }
    }
}

#[test]
fn hourly_smallest_of_three_refuses_only_sustained_growth_and_never_masks_failure() {
    for (readings, fails) in
        [([201, 202, 203], true), ([201, 200, 203], false), ([0, 200, 203], true)]
    {
        let repo = Repo::new();
        table(&repo, &[("true # hourly reading", 200)]);
        let mut samples = Vec::new();
        let (record, _) = crate::hourly::hourly_with(
            repo.directory.path(),
            repo.cache.path(),
            |_, command, _| {
                let ms = if command == "true # hourly reading" {
                    let ms = readings[samples.len()];
                    samples.push(ms);
                    ms
                } else {
                    1
                };
                Ok(process::Output {
                    success: ms != 0,
                    timed_out: false,
                    code: Some(if ms == 0 { 7 } else { 0 }),
                    log: "seeded failure".into(),
                    elapsed_ms: ms,
                    cpu_ms: ms,
                })
            },
        )
        .unwrap();
        assert_eq!(record.passed, !fails, "{record:?}");
        assert_eq!(samples.len(), 3);
        assert_eq!(repo.receipts(), 0);
    }
}

#[test]
fn one_path_over_budget_is_named_hourly_relief_passes_and_wide_is_only_reported() {
    let repo = Repo::new();
    repo.write("loop/tables/units.toml", "[[unit]]\ncheck = 'true # own'\ngate = true\nbudget_ms = 16000\npackage = 'leaf'\n[[unit]]\ncheck = 'true # dependent'\ngate = true\nbudget_ms = 15000\npackage = 'app'\nblock_on_dependency_change = true\n");
    let units = repo.units();
    let error = units.budget_report().1.join("\n");
    assert!(repo
        .gate()
        .failures
        .iter()
        .any(|f| f.reason.contains("leaf: blocking measurements sum to 31000 ms")));
    assert!(
        error.contains("leaf") && error.contains("31000 ms") && error.contains("dependent"),
        "{error}"
    );
    let path = repo.directory.path().join("loop/tables/units.toml");
    repo.write(
        "loop/tables/units.toml",
        &fs::read_to_string(path)
            .unwrap()
            .replace("block_on_dependency_change = true", "block_on_dependency_change = false"),
    );
    let units = repo.units();
    assert!(units.budget_report().1.is_empty());
    let summary = units.budget_report().0;
    assert_eq!(summary.wide_ms, 32000);
    assert_eq!(summary.count, 3);
    assert_eq!(summary.median_ms, 15000.0);
    let selected = units.select(&["leaf".into()].into(), |_| false, false, None);
    assert!(selected
        .hourly
        .iter()
        .any(|(i, reason)| units.units[*i].package.as_deref() == Some("app")
            && reason.contains("depends on changed package leaf")));
    let mut options = repo.options();
    options.all = true; // A row edit is narrow; request the wide arithmetic case explicitly.
    let wide = gate(&options);
    assert!(wide.passed && wide.widened.is_some(), "{wide:?}");
    assert_eq!(wide.checks.unwrap().budgets.unwrap().wide_ms, 32000);
    repo.write(
        "loop/tables/units.toml",
        "[[unit]]\ncheck = 'true'\ngate = true\npackage = 'leaf'\n",
    );
    assert!(repo.gate().failures.iter().any(|f| f.reason.contains("budget_ms")));
}

#[test]
fn sleep_and_a_processor_budget_under_contention_pass() {
    let repo = Repo::new();
    table(&repo, &[("sleep 0.1", 50)]);
    let sleeper = repo.gate();
    assert!(sleeper.passed && sleeper.cost.units_run == 1, "{sleeper:?}");
    let invoked = std::cell::Cell::new(false);
    table(&repo, &[("i=0; while [ $i -lt 1000 ]; do i=$((i+1)); done", 500)]);
    let verdict = crate::gate::gate_with(&repo.options(), |root, command, remaining| {
        invoked.set(true);
        use std::io::{BufRead, BufReader};
        let mut competitor = crate::test_environment::command("python3")
            .args(["-c", "import os,time; os.write(1,b'ready\\n'); end=time.monotonic()+1\nwhile time.monotonic()<end: pass"])
            .stdout(std::process::Stdio::piped()).spawn().unwrap();
        let mut ready = String::new();
        BufReader::new(competitor.stdout.take().unwrap()).read_line(&mut ready).unwrap();
        assert_eq!(ready, "ready\n");
        let output = process::shell(root, command, Instant::now() + remaining);
        competitor.wait().unwrap();
        if let Ok(o) = &output {
            println!("CONTENTION processor={} ms wall={} ms", o.cpu_ms, o.elapsed_ms);
        }
        output
    });
    assert!(verdict.passed && invoked.get(), "{verdict:?}");
}

#[test]
fn parallel_scheduling_declarations_are_refused() {
    let repo = Repo::new();
    for extra in
        ["parallelism = 2\n[[unit]]", "[[unit]]\npriority = 1", "[[unit]]\nresources = ['shared']"]
    {
        repo.write(
            "loop/tables/units.toml",
            &format!("{extra}\ncheck = 'true'\ngate = true\nbudget_ms = 1000\npackage = 'leaf'\n"),
        );
        assert!(repo.gate().failures.iter().any(|f| f.reason.contains("unknown key")));
    }
}

#[test]
fn overlapping_non_package_paths_are_bounded_and_identical_commands_count_once() {
    let repo = Repo::new();
    repo.write("data/child/input", "input");
    let rows = "[[unit]]\ncheck = 'true # parent'\ngate = true\nbudget_ms = 16000\npaths = ['data']\n[[unit]]\ncheck = 'true # child'\ngate = true\nbudget_ms = 15000\npaths = ['data/child']\n";
    repo.write("loop/tables/units.toml", rows);
    let errors = repo.units().budget_report().1;
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].starts_with("data/child: blocking measurements sum to 31000 ms"));
    repo.write(
        "loop/tables/units.toml",
        &rows.replace("gate = true\nbudget_ms = 15000", "gate = false\nbudget_ms = 15000"),
    );
    assert!(repo.units().budget_report().1.is_empty());
    repo.write(
        "loop/tables/units.toml",
        &rows.replace("true # child", "true # parent").replace("15000", "16000"),
    );
    assert!(repo.units().budget_report().1.is_empty());
    repo.write("loop/tables/units.toml", &rows.replace("true # child", "true # parent"));
    assert!(repo.units().budget_report().1.iter().any(|e| e.contains("identical commands")));
}

#[test]
fn compound_tests_and_build_preparation_leave_only_execution_charged() {
    let repo = Repo::new();
    for (prepare, check, expected) in [
        ("cargo build -p leaf", "true", vec!["cargo build -p leaf", "true"]),
        ("true", "cargo build -p leaf", vec!["true", "cargo build -p leaf"]),
        (
            "true",
            "cargo test -p leaf && cargo test -p app",
            vec![
                "true",
                "cargo test -p leaf --no-run && cargo test -p app --no-run",
                "cargo test -p leaf && cargo test -p app",
            ],
        ),
    ] {
        repo.write("loop/tables/units.toml", &format!("[[unit]]\nprepare = {prepare:?}\ncheck = {check:?}\ngate = true\nbudget_ms = 1000\npackage = 'leaf'\n"));
        repo.commit();
        repo.write("leaf/edit.txt", check);
        let mut calls = Vec::new();
        let verdict = crate::gate::gate_with(&repo.options(), |_, command, _| {
            calls.push(command.to_owned());
            let building = command.contains("cargo build") || command.contains("--no-run");
            Ok(process::Output {
                success: true,
                timed_out: false,
                code: Some(0),
                log: String::new(),
                elapsed_ms: if building { 5000 } else { 1 },
                cpu_ms: if building { 5000 } else { 1 },
            })
        });
        assert!(verdict.passed, "{verdict:?}");
        assert_eq!(calls, expected);
        assert_eq!(verdict.cost.build_seconds, 5.0);
        assert!(verdict.cost.test_seconds <= 0.002);
    }
}

#[test]
fn measurements_bound_selections_and_explicit_rows_refuse_missing_readings() {
    let repo = Repo::new();
    let rows = "[[unit]]\ncheck = 'true # one'\ngate = true\nbudget_ms = 20000\nmeasured_ms = 10000\npackage = 'leaf'\n[[unit]]\ncheck = 'true # two'\ngate = true\nbudget_ms = 20000\nmeasured_ms = 10000\npackage = 'leaf'\n";
    repo.write("loop/tables/units.toml", rows);
    assert!(repo.units().budget_report().1.is_empty());
    repo.write(
        "loop/tables/units.toml",
        &rows.replace("measured_ms = 10000", "measured_ms = 16000"),
    );
    assert!(repo.units().budget_report().1.iter().any(|e| e.contains("32000 ms")));
    fs::write(
        repo.directory.path().join("loop/tables/units.toml"),
        rows.replace("measured_ms = 10000\n", ""),
    )
    .unwrap();
    assert!(repo.gate().failures.iter().any(|f| f.reason.contains("needs measured_ms")));
}

#[test]
fn remeasurement_ignores_only_requested_receipts_and_records_the_over_budget_seed() {
    let repo = Repo::new();
    table(&repo, &[("true # leaf", 200)]);
    repo.write(
        "loop/tables/units.toml",
        &fs::read_to_string(repo.directory.path().join("loop/tables/units.toml"))
            .unwrap()
            .replace("measured_ms = 200", "measured_ms = 100"),
    );
    let mut options = repo.options();
    let output = |ms| process::Output {
        success: true,
        timed_out: false,
        code: Some(0),
        log: String::new(),
        elapsed_ms: ms,
        cpu_ms: ms,
    };
    let run = |options: &GateOptions, ms| crate::gate::gate_with(options, |_, _, _| Ok(output(ms)));
    let clean = run(&options, 100);
    assert!(clean.passed, "{clean:?}");
    assert_eq!(run(&options, 201).cost.units_reused, 1);
    options.remeasure = Some("app".into());
    assert_eq!(run(&options, 201).cost.units_reused, 1);
    options.remeasure = Some("leaf".into());
    assert!(run(&options, 200).passed); // Exactly twice the reading remains within its budget.
    let seed = run(&options, 201);
    assert!(seed.passed && seed.not_started.is_empty(), "{seed:?}");
    let json = serde_json::to_value(seed).unwrap();
    assert_eq!(json["budget_misses"][0]["observed_ms"], 201);
}

#[test]
fn a_prepare_miss_still_runs_the_declared_check_and_failure_never_earns_a_receipt() {
    for failing_check in [false, true] {
        let repo = Repo::new();
        table(&repo, &[("true", 200)]);
        let path = repo.directory.path().join("loop/tables/units.toml");
        let text = fs::read_to_string(&path).unwrap();
        repo.write("loop/tables/units.toml", &text.replace("check =", "prepare = 'true'\ncheck ="));
        let mut calls = 0;
        let verdict = crate::gate::gate_with(&repo.options(), |_, command, _| {
            calls += 1;
            assert_eq!(command, "true");
            let success = calls == 1 || !failing_check;
            Ok(process::Output {
                success,
                timed_out: false,
                code: Some(if success { 0 } else { 7 }),
                log: "seeded check failure".into(),
                elapsed_ms: 201,
                cpu_ms: 201,
            })
        });
        assert_eq!(calls, 2, "a prepare miss cannot skip the check");
        assert_eq!(verdict.passed, !failing_check, "{verdict:?}");
        assert_eq!(repo.receipts(), usize::from(!failing_check));
        assert_eq!(verdict.budget_misses[0].observed_ms, 402);
    }
}

#[test]
fn nested_copy_changes_bound_ancestors_and_reuse_the_same_projection() {
    for (parent, child) in [("[[copy]]\n", "copy.verification"), ("", "verification")] {
        let repo = Repo::new();
        repo.write("loop/tables/units.toml", "[[unit]]\ncheck = 'true # validator'\ngate = true\nwhole_tables = true\nbudget_ms = 1000\npaths = ['loop']\n");
        let rows = format!("{parent}check = 'true # parent'\ngate = true\nbudget_ms = 16000\npackage = 'leaf'\n[[{child}]]\ncheck = 'true # child'\ngate = true\nbudget_ms = 15000\npackage = 'app'\noracle = 'before'\n");
        repo.write("copied/fixture.toml", &rows);
        repo.commit();
        repo.write("copied/fixture.toml", &rows.replace("before", "after"));
        let units = repo.units();
        let trees = crate::gate::tree_id(repo.directory.path(), None).unwrap();
        let inputs = crate::receipt::Inputs::load(repo.directory.path(), &trees, Instant::now() + Duration::from_secs(30), "main").unwrap();
        let selection = units.select(&["copied/fixture.toml".into()].into(), |_| false, false, Some(&inputs.changed_readers(&units)));
        assert_eq!(units.budget_sum(&selection.gate), 32000);
        let (report, errors) = units.budget_report();
        let at = if parent.is_empty() { "verification[0]" } else { "copy[0].verification[0]" };
        assert!(errors.iter().any(|e| e.contains(at) && e.contains("32000")), "{errors:?}");
        assert!(report.largest.contains(&(format!("copied/fixture.toml#{at}"), 32000)));
        repo.write("copied/fixture.toml", &rows.replacen("gate = true", "gate = false", 1));
        assert!(repo.units().budget_report().1.is_empty());
    }
}

#[test]
fn hourly_format_drift_refuses_growth_and_errors_but_accepts_shrinkage() {
    for (count, error, passes) in [
        (79, false, true),
        (80, false, false),
        (78, false, true),
        (0, false, true),
        (1, true, false),
    ] {
        let repo = Repo::new();
        repo.write("loop/tables/units.toml", "[[unit]]\ncheck = 'cargo fmt --all -- --check'\ngate = false\npaths = ['.']\nmax_format_files = 79\n");
        let (record, _) = crate::hourly::hourly_with(repo.directory.path(), repo.cache.path(), |_, command, _| {
            let fmt = command == "cargo fmt --all -- --check";
            let log = if fmt { (0..count).map(|n| format!("Diff in /tmp/fixture/f{n}.rs:1:\n error => refused,\n-old\n+new\nDiff in /tmp/fixture/f{n}.rs:9:\n-old\n+new\n")).collect::<String>() } else { String::new() };
            Ok(process::Output { success: !fmt || count == 0, timed_out: false, code: Some(if fmt && count > 0 {1} else {0}), log: format!("{log}{}", if error { "error: rustfmt failed" } else { "" }), elapsed_ms: 1, cpu_ms: 1 })
        }).unwrap();
        assert_eq!(record.passed, passes, "{record:?}");
    }
}
