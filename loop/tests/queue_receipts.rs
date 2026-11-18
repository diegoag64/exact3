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
fn the_queue_cli_reports_landing_cost_and_reuses_the_worktree_pass() {
    let repo = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let root = repo.path();
    support::isolate_cargo(root);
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
        ["input", "loop", "owners.toml"]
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
    assert!(record["wall_ms"].as_u64().unwrap() <= landed["wall_ms"].as_u64().unwrap());
    assert_eq!(record["cost"]["units_run"], 0);
    for phase in ["authorization", "merge", "integration", "gate"] {
        assert!(record["phase_seconds"][phase].as_f64().unwrap() > 0.0);
    }
    #[cfg(debug_assertions)]
    assert!(record["gate"]["work_counts"]["git_subprocesses"].as_u64().unwrap() > 0);
    assert!(landed["phase_seconds"]["ref_update"].as_f64().unwrap() > 0.0);
}
