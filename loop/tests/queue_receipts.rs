mod support;
use std::fs;
use std::path::Path;

fn git(root: &Path, args: &[&str]) -> String {
    let output = support::command("git")
        .args(args)
        .current_dir(root)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert!(output.status.success(), "{args:?}: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

#[test]
fn a_failed_qualification_prints_the_saved_unit_verdict() {
    let repo = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let root = repo.path();
    support::isolate_cargo(root);
    fs::create_dir_all(root.join("loop/tables")).unwrap();
    fs::write(root.join(".gitignore"), "target/\n").unwrap();
    fs::write(root.join("input"), "before\n").unwrap();
    fs::write(
        root.join("owners.toml"),
        [".gitignore", "input", "loop", "owners.toml"]
            .iter()
            .map(|p| format!("[[owner]]\npath = {p:?}\nowner = 'fixture'\n"))
            .collect::<String>(),
    )
    .unwrap();
    let rows = [
        "true",
        "echo first-fixture-failure \"$PWD/input\"; exit 7",
        "echo second-fixture-failure \"$HOME/private-fixture\"; exit 8",
    ];
    fs::write(
        root.join("loop/tables/units.toml"),
        rows.iter().map(|check| format!(
            "[[unit]]\ncheck = {check:?}\ngate = true\npaths = ['input']\nbudget_ms = 100\nmeasured_ms = 50\n"
        )).collect::<String>(),
    ).unwrap();
    let deny = cache.path().join("deny.txt");
    fs::write(&deny, "# fixture rules\n").unwrap();
    git(root, &["init", "-q", "-b", "main"]);
    git(root, &["config", "user.name", "Fixture"]);
    git(root, &["config", "user.email", "fixture.invalid"]);
    git(root, &["add", "."]);
    git(root, &["-c", "commit.gpgsign=false", "commit", "-qm", "The fixture holds."]);
    let before = git(root, &["rev-parse", "main"]);
    git(root, &["checkout", "-qb", "lane/fixture"]);
    fs::write(root.join("input"), "changed\n").unwrap();
    git(root, &["-c", "commit.gpgsign=false", "commit", "-qam", "The input changes."]);
    let run = |args: &[&str], cache: &Path| {
        let output = support::command_in(env!("CARGO_BIN_EXE_exact-loop"), root)
            .args(args)
            .arg("--cache")
            .arg(cache)
            .arg("--deny")
            .arg(&deny)
            .output()
            .unwrap();
        assert!(!output.status.success());
        let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let gate = value.get("gate").unwrap_or(&value);
        assert_eq!(gate["passed"], false, "{value}");
        let path = gate["record"].as_str().expect("the failed gate names its saved verdict");
        assert_eq!(Path::new(path).parent(), Some(Path::new("failed-qualifications")), "{path}");
        assert!(!Path::new(path).is_absolute(), "{path}");
        let stdout = String::from_utf8(output.stdout).unwrap();
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert_eq!(stderr.lines().last().unwrap(), format!("failed qualification record: {path}"));
        let body = fs::read_to_string(cache.join(path)).unwrap();
        for text in [&stdout, &stderr, &body] {
            assert!(!text.contains(root.to_str().unwrap()), "{text}");
            assert!(!text.contains(cache.to_str().unwrap()), "{text}");
            if let Some(home) = std::env::var_os("HOME").filter(|p| !p.is_empty()) {
                let emitted = Path::new(&home).join("private-fixture");
                assert!(!text.contains(emitted.to_str().unwrap()), "{text}");
            }
        }
        let record: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(&record, gate);
        record
    };
    let mut previous = None;
    for args in
        [&["gate"][..], &["queue", "submit", "lane/fixture", "--message", "The input holds."]]
    {
        let record = run(args, cache.path());
        let path = record["record"].as_str().unwrap();
        assert_ne!(previous.as_deref(), Some(path));
        previous = Some(path.to_string());
        assert_eq!(record["passed_units"].as_array().unwrap().len(), 1);
        assert_eq!(record["passed_units"][0]["command"], rows[0]);
        let failures = record["failures"].as_array().unwrap();
        assert_eq!(failures.len(), 2, "{record}");
        for (failure, (command, reason)) in failures
            .iter()
            .zip(rows[1..].iter().zip(["first-fixture-failure", "second-fixture-failure"]))
        {
            assert_eq!(failure["command"], *command);
            assert!(failure["reason"].as_str().unwrap().contains(reason), "{failure}");
        }
    }
    assert_eq!(git(root, &["rev-parse", "main"]), before);
    let blocked = cache.path().join("blocked");
    fs::create_dir(&blocked).unwrap();
    fs::write(blocked.join("receipts"), "file in place of the receipts directory").unwrap();
    let record = run(&["gate"], &blocked);
    assert_eq!(record["failures"][0]["unit"], "discovery");
    let unrecorded = record["not_started"].as_array().unwrap();
    assert_eq!(unrecorded.len(), rows.len(), "{record}");
    for (unit, command) in unrecorded.iter().zip(rows) {
        assert_eq!(unit["command"], command);
        assert!(unit["reason"].as_str().unwrap().contains("before recording this unit"));
    }
}

#[test]
fn the_queue_cli_reports_landing_cost_and_reuses_the_worktree_pass() {
    let repo = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let root = repo.path();
    support::isolate_cargo(root);
    fs::write(root.join(".gitignore"), "target/\n").unwrap();
    fs::create_dir_all(root.join("loop/tables")).unwrap();
    fs::create_dir(root.join("input")).unwrap();
    fs::write(root.join("input/value"), "original\n").unwrap();
    fs::write(
        root.join("loop/tables/units.toml"),
        "[[unit]]\ncheck = 'test -s input/value'\ngate = true\nbudget_ms = 1000\nmeasured_ms = 500\npaths = ['input']\n",
    )
    .unwrap();
    fs::write(
        root.join("owners.toml"),
        [".gitignore", "input", "loop", "owners.toml"]
            .iter()
            .map(|p| format!("[[owner]]\npath = {p:?}\nowner = 'fixture'\n"))
            .collect::<String>(),
    )
    .unwrap();
    let deny = cache.path().join("deny.txt");
    fs::write(&deny, "# fixture rules\n").unwrap();
    for args in [
        vec!["init", "-q", "-b", "main"],
        vec!["config", "user.name", "Fixture"],
        vec!["config", "user.email", "fixture.invalid"],
        vec!["add", "."],
        vec!["-c", "commit.gpgsign=false", "commit", "-qm", "The declared inputs hold."],
        vec!["checkout", "-qb", "lane/fixture"],
    ] {
        git(root, &args);
    }
    fs::write(root.join("input/value"), "changed\n").unwrap();
    git(root, &["add", "."]);
    git(root, &["-c", "commit.gpgsign=false", "commit", "-qm", "The input changes."]);
    let run = |args: &[&str]| {
        let output = support::command_in(env!("CARGO_BIN_EXE_exact-loop"), root)
            .args(args)
            .arg("--cache")
            .arg(cache.path())
            .arg("--deny")
            .arg(&deny)
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
        let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        (value, String::from_utf8(output.stderr).unwrap())
    };
    let (passed, _) = run(&["gate"]);
    assert_eq!(passed["cost"]["units_run"], 1);
    let (landed, stderr) =
        run(&["queue", "submit", "lane/fixture", "--message", "The input holds."]);
    assert_eq!(landed["cost"]["units_run"], 0);
    assert_eq!(landed["cost"]["units_reused"], 1);
    let summary: Vec<_> = stderr.lines().filter(|l| l.starts_with("landed:")).collect();
    assert_eq!(summary.len(), 1, "{stderr}");
    assert_eq!(
        summary[0],
        format!("landed: {} ms, 0 units run, 1 units reused, 0 budget misses", landed["wall_ms"])
    );
    assert_eq!(git(root, &["rev-parse", "main"]), landed["landed"].as_str().unwrap());
    let record: serde_json::Value =
        serde_json::from_slice(&fs::read(landed["qualification"].as_str().unwrap()).unwrap())
            .unwrap();
    assert_eq!(record["cost"]["units_run"], 0);
    #[cfg(debug_assertions)]
    assert!(record["gate"]["work_counts"]["git_subprocesses"].as_u64().unwrap() > 0);
    assert_eq!(queue_timing(&record, &landed), Ok(()));
    for bad in [serde_json::json!(0), serde_json::json!(-1), serde_json::Value::Null] {
        let mut seed = record.clone();
        seed["phase_seconds"]["gate"] = bad;
        assert_eq!(queue_timing(&seed, &landed), Err("record gate duration".into()));
    }
    let mut seed = landed.clone();
    seed["phase_seconds"]["ref_update"] = serde_json::json!(0);
    assert_eq!(queue_timing(&record, &seed), Err("verdict ref_update duration".into()));
    let mut seed = record.clone();
    seed["wall_ms"] = serde_json::json!(landed["wall_ms"].as_u64().unwrap() + 1);
    assert_eq!(queue_timing(&seed, &landed), Err("record exceeds verdict wall time".into()));
}

fn queue_timing(record: &serde_json::Value, verdict: &serde_json::Value) -> Result<(), String> {
    let phases = ["authorization", "merge", "integration", "gate"];
    for (name, timing, ref_update) in [("record", record, false), ("verdict", verdict, true)] {
        let check = |phase: &str, seconds: &serde_json::Value| {
            if seconds.as_f64().is_some_and(|n| n.is_finite() && n > 0.0) {
                Ok(())
            } else {
                Err(format!("{name} {phase} duration"))
            }
        };
        for phase in phases {
            check(phase, &timing["phase_seconds"][phase])?;
        }
        if ref_update {
            check("ref_update", &timing["phase_seconds"]["ref_update"])?;
        }
        for (phase, duration) in timing["phase_seconds"].as_object().unwrap() {
            check(phase, duration)?;
        }
    }
    let stored = record["wall_ms"].as_u64().ok_or("record wall time")?;
    let elapsed = verdict["wall_ms"].as_u64().ok_or("verdict wall time")?;
    if stored > elapsed {
        return Err("record exceeds verdict wall time".into());
    }
    Ok(())
}
