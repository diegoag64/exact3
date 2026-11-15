use super::*;

fn trust_units(repo: &Repo) {
    let table = fs::read_to_string(repo.directory.path().join("owners.toml")).unwrap();
    repo.write(
        "owners.toml",
        &format!(
            "{}\n[[shared]]\nfile='loop/tables/units.toml'\narray='unit'\nkey='package'\n",
            table.replace(
                "path = \"loop\"\nowner = \"fixture\"",
                "path = \"loop\"\nowner = \"table\""
            )
        ),
    );
    repo.commit();
    let base = git(repo.directory.path(), &["rev-parse", "HEAD"]).unwrap();
    repo.command(&["git", "update-ref", "refs/heads/main", &base]);
}

fn unit(package: &str, check: &str) -> String {
    format!("[[unit]]\npackage='{package}'\ncheck='{check}'\ngate=true\nbudget_ms=1000\n")
}

#[test]
fn unowned_path_can_land_with_recorded_override_and_new_owner() {
    let (repo, mut options, _) = setup();
    let table = fs::read_to_string(repo.directory.path().join("owners.toml")).unwrap();
    repo.write("new/value.txt", "new\n");
    repo.write("owners.toml", &format!("{table}\n[[owner]]\npath='new'\nowner='fixture'\n"));
    repo.commit();
    let refused = submit(&options);
    assert!(refused.failures[0].reason.starts_with("ownership:"), "{refused:?}");
    options.owner_override = Some("The new directory receives its first owner.".into());
    let result = submit(&options);
    assert!(result.passed, "{result:?}");
    let record: serde_json::Value =
        serde_json::from_slice(&fs::read(result.qualification.unwrap()).unwrap()).unwrap();
    assert!(
        record["overridden_rows"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r.as_str().unwrap().contains("new/value.txt")),
        "{record}"
    );
    assert_eq!(record["owner_override"], options.owner_override.unwrap());
}

#[test]
fn removed_package_row_uses_the_merge_base_manifest() {
    let (repo, options, _) = setup();
    repo.write("loop/tables/units.toml", &unit("spare", "cargo test -p spare"));
    trust_units(&repo);
    repo.write("Cargo.toml", "[workspace]\nmembers=['leaf','app']\nresolver='2'\n");
    repo.command(&["git", "rm", "-qr", "spare"]);
    repo.write("loop/tables/units.toml", "");
    repo.command(&["cargo", "generate-lockfile", "--offline"]);
    repo.commit();
    let result = submit(&options);
    assert!(result.passed, "{result:?}");
    assert!(
        result.authorized_rows.iter().any(
            |r| r == "loop/tables/units.toml#unit[spare]: owners.toml row spare allows fixture"
        ),
        "{result:?}"
    );
}

#[test]
fn branch_only_package_resolves_without_callers_manifest() {
    let (repo, options, _) = setup();
    trust_units(&repo);
    repo.write("spare/new/Cargo.toml", "[package]\nname='new-package'\nversion='0.1.0'\n");
    repo.write("spare/new/src/lib.rs", "pub fn value() {}\n");
    repo.write(
        "Cargo.toml",
        "[workspace]\nmembers=['leaf','app','spare','spare/new']\nresolver='2'\n",
    );
    repo.write("loop/tables/units.toml", &unit("new-package", "cargo test -p new-package"));
    repo.command(&["cargo", "generate-lockfile", "--offline"]);
    repo.commit();
    let base = git(repo.directory.path(), &["rev-parse", "main"]).unwrap();
    repo.command(&["git", "checkout", "--detach", &base]);
    let result = submit(&options);
    assert!(result.passed, "{result:?}");
    assert!(
        result
            .authorized_rows
            .iter()
            .any(|r| r.contains("#unit[spare/new]: owners.toml row spare allows fixture")),
        "{result:?}"
    );
}

#[test]
fn dirty_caller_manifest_cannot_reassign_a_foreign_package_row() {
    let (repo, options, _) = setup();
    let owners = fs::read_to_string(repo.directory.path().join("owners.toml"))
        .unwrap()
        .replace("path = \"spare\"\nowner = \"fixture\"", "path = \"spare\"\nowner = \"foreign\"");
    repo.write("owners.toml", &owners);
    repo.write("loop/tables/units.toml", &unit("spare", "cargo test -p spare"));
    trust_units(&repo);
    repo.write("loop/tables/units.toml", &unit("spare", "cargo test -p spare --lib"));
    repo.commit();
    repo.write("spare/Cargo.toml", "[package]\nname='disguised'\nversion='0.1.0'\n");
    repo.write("leaf/disguise/Cargo.toml", "[package]\nname='spare'\nversion='0.1.0'\n");
    repo.write("leaf/disguise/src/lib.rs", "pub fn value() {}\n");
    repo.write(
        "Cargo.toml",
        "[workspace]\nmembers=['leaf','app','spare','leaf/disguise']\nresolver='2'\n",
    );
    let result = submit(&options);
    assert!(!result.passed && result.gate.is_none(), "{result:?}");
    assert!(result.failures[0].reason.contains("row spare allows foreign"), "{result:?}");
}

#[test]
fn unresolved_unit_package_refuses_by_row_even_with_override() {
    let (repo, mut options, _) = setup();
    trust_units(&repo);
    repo.write("loop/tables/units.toml", &unit("absent", "true"));
    repo.commit();
    options.owner_override = Some("An override cannot resolve a package.".into());
    let result = submit(&options);
    assert!(result.gate.is_none(), "{result:?}");
    assert!(
        result.failures[0].reason.contains("unit[0]")
            && result.failures[0].reason.contains("absent"),
        "{result:?}"
    );
}

#[test]
fn whitespace_between_rows_requires_an_owner() {
    let owners = Owners::parse("[[owner]]\npath='p'\nowner='piece'\n[[owner]]\npath='pieces.toml'\nowner='table'\n[[shared]]\nfile='pieces.toml'\narray='piece'\nkey='path'\n").unwrap();
    let a = "[[piece]]\npath='p/a'\nceiling=2\n";
    let b = "[[piece]]\npath='p/b'\nceiling=2\n";
    let rows = owners
        .authorize("pieces.toml", &format!("{a}{b}"), &format!("{a}\n{b}"), |_, _| None)
        .unwrap();
    assert!(!rows.is_empty(), "whitespace must not authorize an empty row set");
    assert!(rows[0].0.contains("owners.toml row p allows piece"), "{rows:?}");
}

#[test]
fn inserted_row_preserves_budget_history_without_false_repeats() {
    let (repo, options, _) = setup();
    repo.write("loop/tables/units.toml", &unit("leaf", "cargo test -p leaf"));
    repo.commit();
    let target = std::cell::Cell::new("cargo test -p leaf");
    let run = |o: &GateOptions| {
        let result = crate::gate::gate_with(o, |_, command, _budget| {
            let testing = command == target.get();
            let timed_out = testing && o.budget < Duration::from_secs(31);
            Ok(crate::process::Output {
                success: !timed_out,
                timed_out,
                code: (!timed_out).then_some(0),
                log: String::new(),
                elapsed_ms: if timed_out { 31_000 } else { 1 },
                cpu_ms: if timed_out { 31_000 } else { 1 },
            })
        });
        whole_run_fixture(result, true)
    };
    let first = submit_with(&options, run);
    assert!(first.passed, "{first:?}");
    assert!(first.findings.is_empty());
    repo.command(&["git", "reset", "--hard", "main"]);
    // The row insertion is unread by leaf; its input edit exercises the same miss identity.
    repo.write("leaf/src/lib.rs", "pub fn value() -> u8 { 3 }\n");
    // The inserted hourly row occupies the old display location but never runs.
    repo.write(
        "loop/tables/units.toml",
        &format!(
            "{}{}",
            unit("spare", "cargo test -p spare").replace("gate=true", "gate=false"),
            unit("leaf", "cargo test -p leaf")
        ),
    );
    repo.commit();
    let second = submit_with(&options, run);
    assert!(second.passed, "{second:?}");
    assert_eq!(second.findings.len(), 1, "{second:?}");
    assert!(second.findings[0].reason.starts_with("repeated-budget-miss:"));
    repo.command(&["git", "reset", "--hard", "main"]);
    repo.write("loop/tables/units.toml", &unit("spare", "cargo test -p spare"));
    repo.commit();
    target.set("cargo test -p spare");
    let different = submit_with(&options, run);
    assert!(different.passed && different.findings.is_empty(), "{different:?}");
}

#[test]
fn a_record_directory_becoming_unwritable_respects_the_ref_boundary() {
    use std::os::unix::fs::PermissionsExt;
    for during_ref_update in [false, true] {
        let (repo, options, before) = setup();
        let records = options.cache.join("qualifications");
        fs::create_dir(&records).unwrap();
        if during_ref_update {
            let hook = repo.directory.path().join(".git/hooks/reference-transaction");
            fs::write(&hook, format!("#!/bin/sh\nchmod a-w '{}'\n", records.display())).unwrap();
            fs::set_permissions(hook, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let result = submit_with(&options, |o| {
            let verdict = crate::gate(o);
            assert!(verdict.passed, "{verdict:?}");
            if !during_ref_update {
                fs::set_permissions(&records, fs::Permissions::from_mode(0o555)).unwrap();
            }
            verdict
        });
        fs::set_permissions(&records, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(result.passed, during_ref_update, "{result:?}");
        if during_ref_update {
            assert!(result.failures.is_empty(), "{result:?}");
            let record: serde_json::Value =
                serde_json::from_slice(&fs::read(result.qualification.unwrap()).unwrap()).unwrap();
            assert!(record["wall_ms"].is_u64(), "{record}");
            assert!(record["wall_ms"].as_u64().unwrap() <= result.wall_ms);
        } else {
            assert!(!result.failures.is_empty() && result.landed.is_none(), "{result:?}");
            assert_eq!(git(repo.directory.path(), &["rev-parse", "main"]).unwrap(), before);
            assert_eq!(fs::read_dir(&records).unwrap().count(), 0);
        }
    }
}
