use super::*;
use crate::tests::Repo;

pub(super) fn setup() -> (Repo, SubmitOptions, String) {
    let repo = Repo::new();
    let table = [
        ".gitignore",
        "Cargo.toml",
        "Cargo.lock",
        "leaf",
        "app",
        "spare",
        "owners.toml",
        "copied",
        "loop",
    ]
    .iter()
    .map(|p| format!("[[owner]]\npath = {p:?}\nowner = \"fixture\"\n"))
    .collect::<String>();
    repo.write("owners.toml", &table);
    repo.commit();
    let before = git(repo.directory.path(), &["rev-parse", "main"]).unwrap();
    repo.command(&["git", "checkout", "-qb", "lane/fixture"]);
    repo.write("leaf/src/lib.rs", "pub fn value() -> u8 { 2 }\n");
    repo.commit();
    let deny = repo.cache.path().join("deny.txt");
    fs::write(&deny, "# no additional fixture rules\n").unwrap();
    let options = SubmitOptions {
        root: repo.directory.path().into(),
        branch: "lane/fixture".into(),
        message: "The fixture returns its new value.".into(),
        owner: "fixture".into(),
        owner_override: None,
        cache: repo.cache.path().into(),
        deny: Some(deny),
    };
    (repo, options, before)
}

#[test]
fn blank_separated_own_row_appends_without_override() {
    shared_rows("append");
}

#[test]
fn blank_separated_own_row_inserts_without_override() {
    shared_rows("insert");
}

#[test]
fn blank_separated_own_row_removes_without_override() {
    shared_rows("remove");
}

#[test]
fn blank_separated_own_row_removes_at_end_without_override() {
    shared_rows("remove-end");
}

#[test]
fn papercut_rows_own() {
    shared_rows("own");
}

#[test]
fn papercut_rows_foreign() {
    shared_rows("foreign");
}

#[test]
fn papercut_rows_reorder() {
    shared_rows("reorder");
}

#[test]
fn papercut_rows_ceiling() {
    shared_rows("ceiling");
}

fn shared_rows(change: &str) {
    let (repo, options, _) = setup();
    let owners = fs::read_to_string(repo.directory.path().join("owners.toml")).unwrap();
    let owners = owners
        .replace("path = \"loop\"\nowner = \"fixture\"", "path = \"loop\"\nowner = \"table\"");
    repo.write("owners.toml", &format!("{owners}\n[[owner]]\npath = 'pieces.toml'\nowner = 'table'\n[[shared]]\nfile = 'pieces.toml'\narray = 'piece'\nkey = 'path'\n[[shared]]\nfile = 'loop/tables/units.toml'\narray = 'unit'\nkey = 'package'\n"));
    let a = "[[piece]]\npath = 'leaf'\n# Room for the interface.\nceiling = 3\n";
    let b = "[[piece]]\npath = 'loop'\nceiling = 4\n";
    let c = "[[piece]]\npath = 'app'\nceiling = 2\n";
    let d = "[[piece]]\npath = 'loop/other'\nceiling = 4\n";
    let before = match change {
        "append" => b.to_string(),
        "insert" => format!("{b}{d}"),
        "remove" => format!("{b}\n{c}\n{d}"),
        "remove-end" => format!("{b}\n{c}"),
        _ => format!("{a}{b}"),
    };
    repo.write("pieces.toml", &before);
    repo.commit();
    let base = git(repo.directory.path(), &["rev-parse", "HEAD"]).unwrap();
    repo.command(&["git", "update-ref", "refs/heads/main", &base]);
    match change {
        "append" => repo.write("pieces.toml", &format!("{b}\n{c}")),
        "insert" => repo.write("pieces.toml", &format!("{b}\n{c}\n{d}")),
        "remove" => repo.write("pieces.toml", &format!("{b}{d}")),
        "remove-end" => repo.write("pieces.toml", b),
        "own" => {
            repo.write("pieces.toml", &format!("{a}{b}[[piece]]\npath = 'app'\nceiling = 2\n"));
            repo.write(
                "loop/tables/units.toml",
                "[[unit]]\npackage = 'leaf'\ncheck = 'cargo test -p leaf'\ngate = true\nbudget_ms = 1000\n",
            );
        }
        "foreign" => repo.write("pieces.toml", &format!("{a}{}", b.replace("4", "5"))),
        "reorder" => repo.write("pieces.toml", &format!("{b}{a}")),
        _ => repo.write(
            "pieces.toml",
            &format!(
                "{}{b}",
                a.replace("3", "6")
                    .replace("Room for the interface.", "The interface carries another field.")
            ),
        ),
    }
    repo.commit();
    let result = submit(&options);
    assert_eq!(
        result.passed,
        matches!(change, "own" | "ceiling" | "append" | "insert" | "remove" | "remove-end"),
        "{change}: {result:?}"
    );
    if result.passed {
        let record = fs::read_to_string(result.qualification.unwrap()).unwrap();
        let record: serde_json::Value = serde_json::from_str(&record).unwrap();
        let expected = if change == "own" {
            vec![
                "pieces.toml#piece[app]: owners.toml row app allows fixture",
                "loop/tables/units.toml#unit[leaf]: owners.toml row leaf allows fixture",
            ]
        } else if change == "ceiling" {
            vec!["pieces.toml#piece[leaf]: owners.toml row leaf allows fixture"]
        } else {
            vec!["pieces.toml#piece[app]: owners.toml row app allows fixture"]
        };
        for row in expected {
            assert!(
                record["authorized_rows"].as_array().unwrap().iter().any(|r| r == row),
                "{record}"
            );
        }
    } else {
        assert!(result.failures[0].reason.starts_with("ownership:"), "{result:?}");
        assert!(result.failures[0].reason.contains(if change == "foreign" {
            "piece[loop]"
        } else {
            "pieces.toml"
        }));
    }
}

#[test]
fn papercut_retry_slow_pass() {
    budget_retry(true, true);
}

#[test]
fn papercut_retry_slow_fail() {
    budget_retry(true, false);
}

#[test]
fn papercut_retry_fast_fail() {
    budget_retry(false, false);
}

fn budget_retry(slow: bool, success: bool) {
    let (repo, options, before) = setup();
    let calls = std::cell::Cell::new(0);
    let trees = std::cell::RefCell::new(Vec::new());
    let mut run = |o: &GateOptions| {
        trees.borrow_mut().push(crate::gate::tree_id(&o.root, None).unwrap());
        let result = crate::gate::gate_with(o, |_, command, _budget| {
            let testing = !command.ends_with("--no-run");
            if testing {
                calls.set(calls.get() + 1);
            }
            let timed_out = testing && slow && o.budget < Duration::from_secs(31);
            Ok(crate::process::Output {
                success: !testing || (!timed_out && success),
                timed_out,
                code: if timed_out { None } else { Some(if !testing || success { 0 } else { 1 }) },
                log: String::new(),
                elapsed_ms: if timed_out { 31_000 } else { 1 },
                cpu_ms: if timed_out { 31_000 } else { 1 },
            })
        });
        whole_run_fixture(result, slow)
    };
    let result = submit_with(&options, &mut run);
    assert_eq!(result.passed, success, "{result:?}");
    assert_eq!(calls.get(), if slow { 2 } else { 1 }, "{result:?}");
    assert!(trees.borrow().windows(2).all(|t| t[0] == t[1]));
    if success {
        let record: serde_json::Value =
            serde_json::from_slice(&fs::read(result.qualification.unwrap()).unwrap()).unwrap();
        assert_eq!(record["budget_misses"][0]["unit"], "default:leaf");
        assert_eq!(record["budget_misses"][0]["over_ms"], 1000);
        assert!(result.cost.test_seconds >= 62.0);
        repo.command(&["git", "reset", "--hard", "main"]);
        repo.write("leaf/src/lib.rs", "pub fn value() -> u8 { 3 }\n");
        repo.commit();
        let repeated = submit_with(&options, &mut run);
        assert!(repeated.passed, "{repeated:?}");
        assert!(serde_json::to_string(&repeated).unwrap().contains("repeated-budget-miss"));
    } else {
        assert_eq!(git(repo.directory.path(), &["rev-parse", "main"]).unwrap(), before);
    }
}

#[test]
fn squash_preserves_main_only_paths_and_records_qualification() {
    let (repo, options, before) = setup();
    // Move main independently without switching this checkout.
    let other = tempfile::tempdir().unwrap();
    repo.command(&["git", "worktree", "add", "--detach", other.path().to_str().unwrap(), "main"]);
    fs::write(other.path().join("spare/main-only.txt"), "keep\n").unwrap();
    git(other.path(), &["add", "."]).unwrap();
    git(
        other.path(),
        &["-c", "commit.gpgsign=false", "commit", "-qm", "An unrelated input holds."],
    )
    .unwrap();
    let parent = git(other.path(), &["rev-parse", "HEAD"]).unwrap();
    repo.command(&["git", "update-ref", "refs/heads/main", &parent, &before]);
    repo.command(&["git", "worktree", "remove", other.path().to_str().unwrap()]);
    let result = submit(&options);
    assert!(result.passed, "{result:?}");
    let stdout = serde_json::to_value(&result).unwrap();
    let landed = result.landed.unwrap();
    assert_eq!(git(repo.directory.path(), &["rev-parse", "main^"]).unwrap(), parent);
    assert_eq!(git(repo.directory.path(), &["show", "main:spare/main-only.txt"]).unwrap(), "keep");
    assert_eq!(
        git(repo.directory.path(), &["show", "-s", "--format=%B", "main"]).unwrap(),
        options.message
    );
    let record: serde_json::Value =
        serde_json::from_slice(&fs::read(result.qualification.unwrap()).unwrap()).unwrap();
    assert_eq!(record["revision"], landed);
    assert!(record["gate"]["passed"].as_bool().unwrap());
    // Seconds are floats: a value read back from JSON may differ in its last digit.
    for key in ["build_seconds", "test_seconds"] {
        let (a, b) = (stdout["cost"][key].as_f64().unwrap(), record["cost"][key].as_f64().unwrap());
        assert!((a - b).abs() < 1e-9, "{key}: {a} and {b}");
    }
    assert_eq!(record["cost"]["units_run"], result.cost.units_run);
    assert_eq!(record["cost"]["units_reused"], result.cost.units_reused);
    assert!(record["cost"]["build_seconds"].as_f64().unwrap() > 0.0);
    assert!(record["cost"]["test_seconds"].as_f64().unwrap() > 0.0);
}

#[test]
fn ownership_bounce_leaves_main_and_worktree_unchanged_and_override_records_reason() {
    let (repo, mut options, before) = setup();
    options.owner = "different".into();
    let denied = submit(&options);
    assert!(!denied.passed);
    assert!(denied.failures[0].reason.contains("row leaf allows fixture"));
    assert_eq!(git(repo.directory.path(), &["rev-parse", "main"]).unwrap(), before);
    options.owner_override = Some("The path owner delegated this change.".into());
    let accepted = submit(&options);
    assert!(accepted.passed, "{accepted:?}");
    let record: serde_json::Value =
        serde_json::from_slice(&fs::read(accepted.qualification.unwrap()).unwrap()).unwrap();
    assert_eq!(record["owner_override"], options.owner_override.unwrap());
}

#[test]
fn a_revision_failure_and_a_test_failure_are_both_reported_and_main_stays() {
    let (repo, mut options, before) = setup();
    options.message = ["See issue ", "37"].concat();
    repo.write("leaf/src/lib.rs", "#[test] fn refuses() { panic!(\"deliberate\"); }\n");
    repo.commit();
    let result = submit(&options);
    assert!(!result.passed, "{result:?}");
    let gate = result.gate.unwrap();
    let units: Vec<_> = gate.failures.iter().map(|f| f.unit.as_str()).collect();
    assert!(units.contains(&"revision:issue-reference"), "{units:?}");
    assert!(units.contains(&"default:leaf"), "{units:?}");
    assert_eq!(git(repo.directory.path(), &["rev-parse", "main"]).unwrap(), before);
}

#[test]
fn lock_excludes_second_writer_and_releases_on_drop() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("queue.lock");
    let first = Lease::acquire(&path, Duration::from_secs(30)).unwrap();
    assert!(Lease::acquire(&path, Duration::from_secs(30)).err().unwrap().contains("holder PID"));
    drop(first);
    assert!(Lease::acquire(&path, Duration::from_secs(30)).is_ok());
}

#[test]
fn expired_lease_refuses_landing_and_cannot_be_stolen_while_live() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("queue.lock");
    let lease = Lease::acquire(&path, Duration::ZERO).unwrap();
    assert!(lease.check().unwrap_err().contains("expired"));
    assert!(Lease::acquire(&path, Duration::from_secs(30)).is_err());
    drop(lease);
    assert!(Lease::acquire(&path, Duration::from_secs(30)).is_ok());
}

fn advance_main(repo: &Repo, base: &str, content: &str) -> String {
    let blob = repo.cache.path().join("main-file");
    fs::write(&blob, content).unwrap();
    let hash = git(repo.directory.path(), &["hash-object", "-w", blob.to_str().unwrap()]).unwrap();
    let index = repo.cache.path().join("main-index");
    let env = [("GIT_INDEX_FILE", index.as_path())];
    capture(repo.directory.path(), &["git", "read-tree", base], &env, None).unwrap();
    capture(
        repo.directory.path(),
        &["git", "update-index", "--cacheinfo", "100644", &hash, "leaf/src/lib.rs"],
        &env,
        None,
    )
    .unwrap();
    let tree = capture(repo.directory.path(), &["git", "write-tree"], &env, None).unwrap();
    let parent = git(
        repo.directory.path(),
        &["commit-tree", tree.trim(), "-p", base, "-m", "The main input holds."],
    )
    .unwrap();
    repo.command(&["git", "update-ref", "refs/heads/main", &parent, base]);
    parent
}

#[test]
fn three_way_merge_preserves_both_edits_in_one_file() {
    let (repo, options, _) = setup();
    // Separate functions give Git an unchanged context between the edits.
    let original = "pub fn first() -> u8 { 1 }\n\n// separator\n\npub fn last() -> u8 { 1 }\n";
    repo.write("leaf/src/lib.rs", original);
    repo.commit();
    let base = git(repo.directory.path(), &["rev-parse", "HEAD"]).unwrap();
    repo.command(&["git", "update-ref", "refs/heads/main", &base]);
    repo.write("leaf/src/lib.rs", &original.replace("first() -> u8 { 1 }", "first() -> u8 { 2 }"));
    repo.commit();
    let parent =
        advance_main(&repo, &base, &original.replace("last() -> u8 { 1 }", "last() -> u8 { 3 }"));
    let result = submit(&options);
    assert!(result.passed, "{result:?}");
    let merged = git(repo.directory.path(), &["show", "main:leaf/src/lib.rs"]).unwrap();
    assert!(
        merged.contains("first() -> u8 { 2 }") && merged.contains("last() -> u8 { 3 }"),
        "{merged}"
    );
    assert_eq!(
        git(repo.directory.path(), &["rev-list", "--parents", "-1", "main"])
            .unwrap()
            .split_whitespace()
            .count(),
        2
    );
    assert_eq!(git(repo.directory.path(), &["rev-parse", "main^"]).unwrap(), parent);
}

#[test]
fn three_way_merge_bounces_overlap_and_delete_modify_by_path() {
    for delete in [false, true] {
        let (repo, options, base) = setup();
        if delete {
            repo.command(&["git", "rm", "leaf/src/lib.rs"]);
            repo.commit();
        }
        let parent = advance_main(&repo, &base, "pub fn value() -> u8 { 3 }\n");
        let result = submit(&options);
        assert!(!result.passed, "{result:?}");
        assert!(
            result.failures[0].reason.contains("conflict")
                && result.failures[0].reason.contains("leaf/src/lib.rs"),
            "{result:?}"
        );
        assert!(result.gate.is_none(), "{result:?}");
        assert_eq!(git(repo.directory.path(), &["rev-parse", "main"]).unwrap(), parent);
    }
}

#[test]
fn papercut_row_boundaries_duplicates_and_unknown_keys_fall_back_to_the_file_owner() {
    let owners = Owners::parse("[[owner]]\npath='p'\nowner='piece'\n[[owner]]\npath='pieces.toml'\nowner='table'\n[[owner]]\npath='owners.toml'\nowner='table'\n[[shared]]\nfile='pieces.toml'\narray='piece'\nkey='path'\n[[shared]]\nfile='owners.toml'\narray='owner'\nkey='path'\n").unwrap();
    let a = "[[piece]]\npath='p'\nceiling=2\n";
    let b = "[[piece]]\npath='p'\nceiling=3\n";
    for (before, after, expected) in [
        (a.to_string(), String::new(), "piece"),
        (a.to_string(), format!("{a}{a}"), "piece"),
        ("[[piece]]\npath='p/a'\n# first\nceiling=2\n[[piece]]\npath='p/b'\n# second\nceiling=3\n".into(), "[[piece]]\npath='p/b'\n# changed formatting\nceiling=3\n[[piece]]\npath='p/a'\n# changed comment\nceiling=2\n".into(), "table"),
        (format!("# outside\n{a}"), a.to_string(), "table"),
        (a.to_string(), format!("{a}unknown=1\n"), "table"),
        (format!("{a}{b}"), format!("{b}{a}"), "table"),
    ] {
        let rows = owners.authorize("pieces.toml", &before, &after, |_, _| None).unwrap();
        assert_eq!(rows[0].1, expected, "{rows:?}");
    }
    let base = "[[shared]]\nfile='pieces.toml'\narray='piece'\nkey='path'\n[[owner]]\npath='p'\nowner='piece'\n";
    let rows = owners
        .authorize(
            "owners.toml",
            base,
            &format!("{base}[[owner]]\npath='p/sub'\nowner='piece'\n"),
            |_, _| None,
        )
        .unwrap();
    assert_eq!(rows[0].1, "piece", "{rows:?}");
}

mod regressions;

// The queue's legacy whole-run retry remains independent of per-unit limits.
fn whole_run_fixture(mut result: crate::Verdict, slow: bool) -> crate::Verdict {
    if slow {
        for failure in &mut result.failures {
            failure.reason = failure.reason.replace("unit-budget-exceeded:", "budget-exceeded:");
        }
        result.cost.test_seconds = 31.0;
        for time in &mut result.unit_times {
            if time.test_seconds > 0.0 {
                time.test_seconds = 31.0;
            }
        }
    }
    result
}

#[test]
fn a_unit_budget_refusal_never_uses_the_whole_run_retry() {
    let (repo, options, before) = setup();
    let mut calls = 0;
    let result = submit_with(&options, |o| {
        calls += 1;
        crate::gate::gate_with(o, |_, command, _| {
            Ok(crate::process::Output {
                success: true,
                timed_out: false,
                code: Some(0),
                log: String::new(),
                elapsed_ms: if command.ends_with("--no-run") { 1 } else { 1001 },
                cpu_ms: if command.ends_with("--no-run") { 1 } else { 1001 },
            })
        })
    });
    assert!(!result.passed && result.budget_misses.is_empty(), "{result:?}");
    assert_eq!(calls, 1);
    assert!(result
        .gate
        .unwrap()
        .failures
        .iter()
        .any(|f| f.reason.starts_with("unit-budget-exceeded:")));
    assert_eq!(git(repo.directory.path(), &["rev-parse", "main"]).unwrap(), before);
}
