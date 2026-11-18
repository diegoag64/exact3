use super::*;

#[test]
fn lock_versions_select_dependents_but_not_unrelated_units_and_comments_select_none() {
    for (changed, expected) in
        [("leaf", vec!["default:app", "default:leaf"]), ("spare", vec!["default:spare"])]
    {
        let repo = Repo::new();
        let manifest = format!("{changed}/Cargo.toml");
        let text = fs::read_to_string(repo.directory.path().join(&manifest))
            .unwrap()
            .replace("0.1.0", "0.1.1");
        repo.write(&manifest, &text);
        repo.command(&["cargo", "generate-lockfile", "--offline"]);
        let verdict = crate::gate::gate_with(&repo.options(), |_, _, _| {
            Ok(process::Output {
                success: true,
                timed_out: false,
                code: Some(0),
                log: String::new(),
                elapsed_ms: 1,
                cpu_ms: 1,
            })
        });
        assert!(verdict.passed && verdict.widened.is_none(), "{verdict:?}");
        let mut names: Vec<_> = verdict.passed_units.iter().map(|p| p.unit.as_str()).collect();
        names.sort();
        assert_eq!(names, expected, "{verdict:?}");
    }
    let repo = Repo::new();
    let lock = fs::read_to_string(repo.directory.path().join("Cargo.lock")).unwrap();
    assert_eq!(
        crate::lock::projection(&lock, &["leaf"].into()),
        crate::lock::projection(&format!("{lock}\n# same resolution\n"), &["leaf"].into())
    );
}

#[test]
fn registry_lock_versions_and_removed_edges_reach_only_their_consumers() {
    let before = "version = 4\n[[package]]\nname = 'app'\nversion = '0.1.0'\ndependencies = ['middle']\n[[package]]\nname = 'middle'\nversion = '0.1.0'\ndependencies = ['remote 1.0.0']\n[[package]]\nname = 'remote'\nversion = '1.0.0'\nsource = 'registry+https://example.org/index'\n[[package]]\nname = 'unrelated'\nversion = '0.1.0'\n";
    let after = before.replace("1.0.0", "2.0.0");
    let removed = before.replace("dependencies = ['remote 1.0.0']", "dependencies = []");
    for name in ["app", "middle", "remote", "unrelated"] {
        let names = [name].into();
        assert_eq!(
            crate::lock::projection(before, &names) == crate::lock::projection(&after, &names),
            name == "unrelated"
        );
        assert_eq!(
            crate::lock::projection(before, &names) == crate::lock::projection(&removed, &names),
            !["app", "middle"].contains(&name)
        );
    }
    for unreadable in
        ["not a lock", "version = 9\npackage = []", &before.replace("'remote 1.0.0'", "'missing'")]
    {
        assert!(crate::lock::projection(unreadable, &["app"].into()).is_none());
    }
}

#[test]
fn unreadable_lock_diff_selects_every_blocking_unit() {
    let repo = Repo::new();
    repo.write("Cargo.lock", "not a lock");
    repo.commit();
    fs::remove_file(repo.directory.path().join("Cargo.lock")).unwrap();
    repo.command(&["cargo", "generate-lockfile", "--offline"]);
    let verdict = crate::gate::gate_with(&repo.options(), |_, _, _| {
        Ok(process::Output {
            success: true,
            elapsed_ms: 1,
            cpu_ms: 1,
            timed_out: false,
            code: Some(0),
            log: String::new(),
        })
    });
    assert!(verdict.widened.as_ref().is_some_and(|r| r.contains("Cargo.lock")), "{verdict:?}");
    assert_eq!(verdict.passed_units.len(), 3, "{verdict:?}");
}

#[test]
fn cargo_inputs_read_all_manifests_and_locks_and_reuse_after_source_edits() {
    let repo = Repo::new();
    repo.write("loop/tables/units.toml", "[[unit]]\ncheck = 'true'\ngate = true\ncargo_inputs = true\npaths = ['loop']\nbudget_ms = 100\n");
    repo.commit();
    let run = || {
        let mut options = repo.options();
        options.all = true;
        let verdict = crate::gate::gate_with(&options, |_, _, _| {
            Ok(process::Output {
                success: true,
                timed_out: false,
                code: Some(0),
                log: String::new(),
                elapsed_ms: 1,
                cpu_ms: 1,
            })
        });
        assert!(verdict.passed, "{verdict:?}");
        verdict
            .passed_units
            .into_iter()
            .find(|p| p.key.command == crate::receipt::component("true"))
            .unwrap()
    };
    assert!(!run().reused);
    repo.write("leaf/src/lib.rs", "pub fn changed() {}\n");
    assert!(run().reused, "source bytes are not Cargo freshness inputs");
    repo.write("Cargo.toml", "[workspace]\nmembers=['leaf','app','spare']\nresolver='2'\n[workspace.dependencies]\nunread={version='1'}\n");
    assert!(!run().reused, "even an unused workspace manifest entry is read");
    let units = repo.units();
    let unit = units.units.iter().find(|u| u.check == "true").unwrap();
    let text = fs::read_to_string(repo.directory.path().join("Cargo.lock")).unwrap();
    let lock: toml::Value = toml::from_str(&text).unwrap();
    assert_eq!(units.reads(unit, "Cargo.lock", Some(&lock)), Some(lock.to_string()));
    repo.write("trial/Cargo.toml", "[workspace]\n[package]\nname='trial'\nversion='0.1.0'\n");
    repo.write("trial/src/lib.rs", "");
    repo.command(&[
        "cargo",
        "generate-lockfile",
        "--offline",
        "--manifest-path",
        "trial/Cargo.toml",
    ]);
    assert!(!run().reused, "a new standalone manifest and lock are inputs");
    assert!(run().reused);
    repo.write("trial/Cargo.lock", "version=4\n");
    assert!(!run().reused);
}

#[test]
fn lockfiles_excess_work_seed_runs_cargo_twice() {
    for n in [1, 8] {
        let repo = crate::tests::Repo::new();
        for i in 1..n {
            repo.write(
                &format!("p{i}/Cargo.toml"),
                &format!("[workspace]\n[package]\nname='p{i}'\nversion='0.1.0'\nedition='2021'\n"),
            );
            repo.write(&format!("p{i}/src/lib.rs"), "");
            repo.command(&[
                "cargo",
                "generate-lockfile",
                "--offline",
                "--manifest-path",
                &format!("p{i}/Cargo.toml"),
            ]);
        }
        let root = repo.directory.path();
        let start = std::time::Instant::now();
        let bound = |r: &serde_json::Value| r["locks_found"] == n && r["cargo_checks"] == n;
        let good = crate::lockfiles::check_runs(root, 1).unwrap();
        let excess = crate::lockfiles::check_runs(root, 2).unwrap();
        assert!(good["passed"] == true && bound(&good), "{good}");
        assert!(!bound(&excess), "{excess}");
        eprintln!(
            "locks={n} checks={} excess={} elapsed_ms={}",
            good["cargo_checks"],
            excess["cargo_checks"],
            start.elapsed().as_millis()
        );
    }
}
