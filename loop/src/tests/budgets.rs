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
fn a_unit_over_its_budget_names_both_numbers_and_later_failures_run() {
    let repo = Repo::new();
    let burn = "sh -c 'i=0; while [ $i -lt 100000 ]; do i=$((i+1)); done'; :";
    table(&repo, &[(burn, 20), ("exit 7", 1000)]);
    repo.write("leaf/build.rs", "fn main() {}\n");
    let verdict = repo.gate();
    let over = verdict.failures.iter().find(|f| f.command == burn).unwrap();
    println!("CPU REFUSAL {}", over.reason);
    assert!(over.reason.starts_with("unit-budget-exceeded: observed "), "{verdict:?}");
    assert!(over.reason.contains("budget 20 ms"), "{verdict:?}");
    assert!(over.reason.contains("measured") && over.reason.contains("--remeasure"), "{verdict:?}");
    assert!(verdict.failures.iter().any(|f| f.unit.starts_with("revision:")), "{verdict:?}");
    assert!(verdict.failures.iter().any(|f| f.command == "exit 7"), "{verdict:?}");
    assert!(verdict.not_started.is_empty(), "{verdict:?}");
    assert_eq!(repo.receipts(), 0);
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
        let mut competitor = Command::new("python3")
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
fn remeasurement_ignores_only_requested_receipts_and_refuses_the_over_budget_seed() {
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
    assert!(!seed.passed && seed.not_started.is_empty(), "{seed:?}");
    let refusal = &seed.failures[0].reason;
    println!("MEASURED SEED {refusal}");
    for text in [
        "observed 201 ms",
        "measured 100 ms",
        "budget 200 ms",
        "--remeasure 'loop/tables/units.toml#unit[0]'",
    ] {
        assert!(refusal.contains(text), "{seed:?}");
    }
}
