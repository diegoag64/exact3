use super::*;

const TABLE: &str = "[[unit]]\ncheck = 'true # leaf'\ngate = true\nbudget_ms = 1000\npackage = 'leaf'\n[[unit]]\ncheck = 'true # app'\ngate = true\nbudget_ms = 1000\npackage = 'app'\n[[unit]]\ncheck = 'true # tables'\nwhole_tables = true\ngate = true\nbudget_ms = 1000\npaths = ['loop/tables', 'copied', 'Cargo.toml']\n";

fn fixture() -> Repo {
    let repo = Repo::new();
    repo.write("loop/tables/units.toml", TABLE);
    repo.write("copied/empty.toml", "");
    repo.commit();
    let mut options = repo.options();
    options.all = true;
    assert!(gate(&options).passed);
    repo
}

fn check(repo: &Repo, selected: &[&str], rerun: &[&str]) {
    repo.command(&["cargo", "generate-lockfile", "--offline"]);
    let result = repo.gate();
    assert!(result.passed, "{result:?}");
    assert!(result.passed_units.iter().all(|p| !p.reused), "stale receipt accepted: {result:?}");
    let actual: BTreeSet<_> = result.passed_units.iter().map(|p| p.command.as_str()).collect();
    assert_eq!(actual, selected.iter().copied().collect(), "{result:?}");
    let mut options = repo.options();
    options.all = true;
    let result = gate(&options);
    assert!(result.passed, "{result:?}");
    let stale: BTreeSet<_> =
        result.passed_units.iter().filter(|p| !p.reused).map(|p| p.command.as_str()).collect();
    // Selection just ran these; all other receipts must still be reusable.
    assert!(stale.is_empty(), "unexpected invalidation: {result:?}");
    for command in rerun {
        assert!(actual.contains(command), "{result:?}");
    }
}

#[test]
fn row_addition_budget_and_command_changes_only_read_the_changed_row() {
    for edit in [
        format!("{TABLE}[[unit]]\ncheck = 'true # spare'\ngate = true\nbudget_ms = 1000\npackage = 'spare'\n"),
        TABLE.replacen("budget_ms = 1000", "budget_ms = 1100", 1),
        TABLE.replace("true # leaf", "true # changed"),
    ] {
        let repo = fixture();
        repo.write("loop/tables/units.toml", &edit);
        let own = if edit.contains("true # spare") { "true # spare" } else if edit.contains("true # changed") { "true # changed" } else { "true # leaf" };
        check(&repo, &[own, "true # tables"], &[own]);
    }
}

#[test]
fn new_workspace_member_does_not_invalidate_existing_members() {
    let repo = fixture();
    repo.write("new/Cargo.toml", "[package]\nname = 'new'\nversion = '0.1.0'\nedition = '2021'\n");
    repo.write("new/src/lib.rs", PASSING);
    repo.write(
        "Cargo.toml",
        "[workspace]\nmembers = ['leaf', 'app', 'spare', 'new']\nresolver = '2'\n",
    );
    check(&repo, &["cargo test -p new", "true # tables"], &["cargo test -p new"]);
}

#[test]
fn workspace_dependency_entry_selects_its_users_and_their_closure() {
    let repo = fixture();
    repo.write("leaf/Cargo.toml", "[package]\nname = 'leaf'\nversion = '0.1.0'\nedition = '2021'\n[dependencies]\nspare.workspace = true\n");
    repo.write("Cargo.toml", "[workspace]\nmembers = ['leaf', 'app', 'spare']\nresolver = '2'\n[workspace.dependencies]\nspare = { path = 'spare' }\n");
    check(&repo, &["true # leaf", "true # app", "true # tables"], &["true # leaf", "true # app"]);
}

#[test]
fn profile_and_global_setting_changes_refuse_every_old_receipt() {
    for (path, text) in [
        ("Cargo.toml", "[workspace]\nmembers = ['leaf', 'app', 'spare']\nresolver = '2'\n[profile.test]\nopt-level = 1\n".to_string()),
        ("loop/tables/units.toml", format!("[settings.loop_exception]\nname = 'fixture'\nbudget_ms = 32000\nmeasured_ms = 31000\nreason = 'The fixture exercises global settings.'\n{TABLE}")),
    ] {
        let repo = fixture();
        repo.write(path, &text);
        let result = repo.gate();
        assert!(result.passed, "{result:?}");
        assert_eq!(result.cost.units_reused, 0, "{result:?}");
        assert_eq!(result.passed_units.len(), 4, "{result:?}");
    }
}

#[test]
fn copied_rows_and_explicit_control_readers_keep_unrelated_receipts() {
    let repo = fixture();
    repo.write("pieces.toml", "# pieces\n");
    repo.write(
        "owners.toml",
        &[
            ".gitignore",
            "Cargo.toml",
            "Cargo.lock",
            "leaf",
            "app",
            "spare",
            "loop",
            "copied",
            "pieces.toml",
            "owners.toml",
        ]
        .iter()
        .map(|p| format!("[[owner]]\npath = {p:?}\nowner = 'fixture'\n"))
        .collect::<String>(),
    );
    repo.write(
        "copied/empty.toml",
        "[[copy]]\ncheck = 'true # copy'\npackage = 'leaf'\ngate = true\nbudget_ms = 1000\n",
    );
    check(&repo, &["true # copy", "true # tables"], &["true # copy"]);
    let table = fs::read_to_string(repo.directory.path().join("copied/empty.toml")).unwrap();
    repo.write(
        "copied/empty.toml",
        &format!("[[copy]]\ncheck = 'true # unrelated'\npackage = 'spare'\ngate = false\n{table}"),
    );
    let result = repo.gate();
    assert!(result.passed, "{result:?}");
    assert_eq!(result.passed_units.len(), 2, "{result:?}");
    assert!(result.passed_units.iter().any(|p| p.command == "true # copy" && p.reused));
}

#[test]
fn a_loop_exception_is_named_on_reuse_and_never_bounds_another_path() {
    let repo = Repo::new();
    let table = "[settings.loop_exception]\nname = 'loop-fixture'\nbudget_ms = 32000\nmeasured_ms = 31000\nreason = 'Required correctness partitions exceed the ordinary bound.'\n[[unit]]\ncheck = 'true # first'\ngate = true\nbudget_ms = 16000\npaths = ['loop']\n[[unit]]\ncheck = 'true # second'\ngate = true\nbudget_ms = 15000\npaths = ['loop']\n";
    repo.write("loop/tables/units.toml", table);
    let mut options = repo.options();
    options.budget = Duration::from_secs(30);
    for _ in 0..2 {
        let result = gate(&options);
        assert!(result.passed, "{result:?}");
        assert_eq!(result.exceptions, ["loop-fixture"]);
        assert_eq!(result.budget_ms, 32000);
    }
    repo.write("data/value", "input");
    repo.write("loop/tables/units.toml", &table.replace("['loop']", "['data']"));
    assert!(repo
        .units()
        .budget_report()
        .1
        .iter()
        .any(|e| e.starts_with("data: blocking measurements sum to 31000 ms; ceiling 30000 ms")));
    repo.write("loop/tables/units.toml", &table.replace("32000", "30000"));
    assert!(Units::load(repo.directory.path(), None).is_err());
}

#[test]
#[ignore = "budget replay of the fixed twenty landings; executes no unit"]
fn replay_twenty_landings() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let units = Units::load(root, None).unwrap();
    let owners =
        crate::owners::Owners::parse(&fs::read_to_string(root.join("owners.toml")).unwrap())
            .unwrap();
    let prose = |p: &str| p.ends_with(".md") || owners.row(p).is_ok_and(|r| r.prose);
    for (commit, before_ms) in [
        ("159bf46", 9400),
        ("2f3f64a", 29100),
        ("5602a45", 21700),
        ("169809a", 18800),
        ("8c69dd0", 140600),
        ("e120ca3", 140600),
        ("265dc6c", 140600),
        ("ac03e59", 28000),
        ("2cb75eb", 140600),
        ("354c90b", 140600),
        ("5205a6f", 140600),
        ("98922a6", 140600),
        ("f361a15", 140600),
        ("d0d63f2", 140600),
        ("f097c2d", 140600),
        ("d3a39cc", 30400),
        ("87c5d35", 140600),
        ("86c8111", 29400),
        ("1329b06", 140600),
        ("ff0627e", 33200),
    ] {
        let parent = format!("{commit}^");
        let deadline = Instant::now() + Duration::from_secs(60);
        let inputs =
            crate::receipt::Inputs::load(root, &(commit.into(), commit.into()), deadline, &parent)
                .unwrap();
        let controls = inputs.changed_readers(&units);
        let paths = crate::process::capture(
            root,
            &["git", "diff", "--name-only", "--no-renames", &parent, commit],
            &[],
            Some(deadline),
        )
        .unwrap();
        let selected = units.select(
            &paths.lines().map(str::to_string).collect(),
            prose,
            false,
            Some(&controls),
        );
        println!(
            "REPLAY {}",
            serde_json::json!({"commit":commit,"before_ms":before_ms,"after_ms":units.budget_sum(&selected.gate),"widened":selected.widened,"units":selected.gate.iter().map(|&i| units.units[i].check.clone()).collect::<Vec<_>>() })
        );
    }
}

#[test]
fn changing_prepare_refuses_the_old_receipt_and_reports_the_failure() {
    let repo = fixture();
    repo.write(
        "loop/tables/units.toml",
        &TABLE.replacen("check = 'true # leaf'", "check = 'true # leaf'\nprepare = 'exit 7'", 1),
    );
    let result = repo.gate();
    assert!(!result.passed, "{result:?}");
    assert!(result.failures.iter().any(|f| f.command == "exit 7"));
    assert_eq!(result.cost.units_reused, 0);
}

#[test]
fn a_deleted_base_only_input_does_not_change_identical_tree_receipts() {
    let repo = fixture();
    repo.write("leaf/removed", "old input\n");
    repo.commit();
    fs::remove_file(repo.directory.path().join("leaf/removed")).unwrap();
    repo.commit();
    let mut options = repo.options();
    options.base = "main^".into();
    options.all = true;
    let first = gate(&options);
    assert!(first.passed, "{first:?}");
    let current = super::receipts::all(&repo);
    assert!(current.passed_units.iter().all(|p| p.reused), "{current:?}");
}
