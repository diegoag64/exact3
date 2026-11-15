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
