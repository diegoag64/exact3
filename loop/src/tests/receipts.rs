use super::*;

fn fixture(block: bool) -> Repo {
    let repo = Repo::new();
    repo.write("data/leaf.txt", "input\n");
    repo.write(
        "loop/tables/units.toml",
        &format!(
            r#"[[unit]]
check = "test -s leaf/src/lib.rs"
gate = true
package = "leaf"
paths = ["data/leaf.txt"]
[[unit]]
check = "test -s app/src/lib.rs"
gate = true
package = "app"
block_on_dependency_change = {block}
[[unit]]
check = "true"
gate = false
package = "spare"
"#
        ),
    );
    repo.commit();
    repo
}

fn all(repo: &Repo) -> Verdict {
    let mut options = repo.options();
    options.all = true;
    let verdict = gate(&options);
    assert!(verdict.passed, "{verdict:?}");
    verdict
}

fn reuse(verdict: &Verdict) -> Vec<bool> {
    let mut passes: Vec<_> = verdict.passed_units.iter().collect();
    passes.sort_by_key(|p| &p.unit);
    passes.iter().map(|p| p.reused).collect()
}

#[test]
fn disjoint_inputs_invalidate_only_their_reader() {
    let repo = fixture(false);
    assert_eq!(reuse(&all(&repo)), [false, false]);
    repo.write("leaf/src/lib.rs", &format!("{PASSING}\n"));
    assert_eq!(reuse(&all(&repo)), [false, true]);
}

#[test]
fn unread_prose_and_another_package_reuse_both_receipts() {
    let repo = fixture(false);
    all(&repo);
    for path in ["notes.md", "spare/untracked.txt"] {
        repo.write(path, "unread\n");
        assert_eq!(reuse(&all(&repo)), [true, true], "{path}");
        repo.command(&["git", "add", path]);
        assert_eq!(reuse(&all(&repo)), [true, true], "staged {path}");
    }
}

#[test]
fn undeclared_nonprose_invalidates_every_receipt() {
    undeclared("shared/input.txt");
}

#[test]
fn an_unnamed_local_dependency_invalidates_every_receipt() {
    undeclared("spare/src/lib.rs");
}

fn undeclared(path: &str) {
    let repo = fixture(false);
    if path.starts_with("spare/") {
        repo.write(
            "Cargo.toml",
            "[workspace]\nmembers = ['leaf', 'app']\nexclude = ['spare']\nresolver = '2'\n",
        );
        repo.write("leaf/Cargo.toml", "[package]\nname = 'leaf'\nversion = '0.1.0'\nedition = '2021'\n[dependencies]\nspare = { path = '../spare' }\n");
        let table =
            fs::read_to_string(repo.directory.path().join("loop/tables/units.toml")).unwrap();
        repo.write("loop/tables/units.toml", table.rsplit_once("[[unit]]").unwrap().0);
    }
    repo.write(path, "before\n");
    repo.command(&["cargo", "generate-lockfile", "--offline"]);
    repo.commit();
    assert_eq!(reuse(&all(&repo)), [false, false]);
    repo.write(path, "after\n");
    let changed = repo.gate();
    assert!(changed.passed, "{changed:?}");
    assert!(changed.widened.is_some(), "{changed:?}");
    assert_eq!(reuse(&changed), [false, false], "{path}");
    assert_eq!(reuse(&repo.gate()), [true, true]);
}

#[test]
fn a_clone_reuses_identical_inputs_but_refuses_a_byte_change() {
    let repo = fixture(false);
    all(&repo);
    let clone = tempfile::tempdir().unwrap();
    repo.command(&[
        "git",
        "clone",
        "-q",
        repo.directory.path().to_str().unwrap(),
        clone.path().to_str().unwrap(),
    ]);
    let mut options = repo.options();
    options.root = clone.path().into();
    options.all = true;
    let first = gate(&options);
    assert!(first.passed, "{first:?}");
    assert_eq!(reuse(&first), [true, true]);
    fs::write(clone.path().join("leaf/src/lib.rs"), format!("{PASSING}\n")).unwrap();
    let changed = gate(&options);
    assert!(changed.passed, "{changed:?}");
    assert_eq!(reuse(&changed), [false, true]);
}

#[test]
fn dependencies_invalidate_only_when_the_unit_blocks_on_them() {
    for block in [false, true] {
        let repo = fixture(block);
        all(&repo);
        repo.write("data/leaf.txt", "changed declared dependency input\n");
        assert_eq!(reuse(&all(&repo)), [false, !block]);
        let selected = repo.gate();
        assert!(selected.passed, "{selected:?}");
        assert_eq!(selected.passed_units.len(), if block { 2 } else { 1 });
        if !block {
            // A package-directory change lists the nonblocking dependent hourly.
            repo.write("leaf/edit.txt", "changed dependency directory\n");
            let selected = repo.gate();
            assert_eq!(selected.passed_units.len(), 1, "{selected:?}");
            assert!(selected.hourly.iter().any(|u| u.command.contains("app/src")));
            assert_eq!(reuse(&all(&repo)), [true, true]);
        } else {
            repo.write("leaf/edit.txt", "changed dependency directory\n");
            assert_eq!(reuse(&all(&repo)), [false, false]);
        }
    }
}

#[test]
fn a_control_file_invalidates_every_receipt() {
    let repo = fixture(false);
    all(&repo);
    repo.write(".cargo/config.toml", "[net]\noffline = true\n");
    assert_eq!(reuse(&all(&repo)), [false, false]);
}

#[test]
fn a_dot_path_invalidates_on_an_unread_change() {
    let repo = fixture(false);
    let table = fs::read_to_string(repo.directory.path().join("loop/tables/units.toml")).unwrap();
    repo.write("loop/tables/units.toml", &table.replace("data/leaf.txt", "."));
    repo.commit();
    all(&repo);
    repo.write("notes.md", "changed\n");
    assert_eq!(reuse(&all(&repo)), [false, true]);
}

#[test]
fn untracked_inputs_and_mode_changes_invalidate_the_reader() {
    use std::os::unix::fs::PermissionsExt;
    let repo = fixture(false);
    repo.command(&["git", "config", "core.filemode", "true"]);
    all(&repo);
    repo.write("leaf/untracked.txt", "new input\n");
    assert_eq!(reuse(&all(&repo)), [false, true]);
    fs::set_permissions(
        repo.directory.path().join("leaf/src/lib.rs"),
        fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    assert_eq!(reuse(&all(&repo)), [false, true]);
}

#[test]
fn hourly_executes_even_when_every_blocking_receipt_exists() {
    let repo = fixture(false);
    all(&repo);
    let before = repo.receipts();
    let mut commands = Vec::new();
    let (record, _) =
        hourly::hourly_with(repo.directory.path(), repo.cache.path(), |root, command, _| {
            assert_eq!(root, repo.directory.path().canonicalize().unwrap());
            commands.push(command.to_string());
            Ok(process::Output {
                success: true,
                timed_out: false,
                code: Some(0),
                log: String::new(),
                elapsed_ms: 1,
            })
        })
        .unwrap();
    assert!(record.passed, "{record:?}");
    assert!(commands.iter().any(|c| c == "test -s leaf/src/lib.rs"));
    assert!(commands.iter().any(|c| c == "test -s app/src/lib.rs"));
    assert_eq!(repo.receipts(), before);
}

#[test]
fn the_queue_reuses_worktree_receipts_after_an_unrelated_main_change() {
    let repo = fixture(false);
    let owners: String = [
        ".gitignore",
        "Cargo.toml",
        "Cargo.lock",
        "leaf",
        "app",
        "spare",
        "data",
        "loop",
        "owners.toml",
        "notes.md",
    ]
    .iter()
    .map(|p| format!("[[owner]]\npath = {p:?}\nowner = \"fixture\"\n"))
    .collect();
    repo.write("owners.toml", &owners);
    repo.commit();
    repo.command(&["git", "checkout", "-qb", "lane/fixture"]);
    repo.write("leaf/edit.txt", "lane input\n");
    repo.write("app/edit.txt", "lane input\n");
    repo.commit();
    assert_eq!(reuse(&all(&repo)), [false, false]);
    let other = tempfile::tempdir().unwrap();
    repo.command(&["git", "worktree", "add", "--detach", other.path().to_str().unwrap(), "main"]);
    fs::write(other.path().join("notes.md"), "unrelated main input\n").unwrap();
    for args in
        [vec!["add", "."], vec!["-c", "commit.gpgsign=false", "commit", "-qm", "Prose holds."]]
    {
        let mut git = vec!["git", "-C", other.path().to_str().unwrap()];
        git.extend(args);
        repo.command(&git);
    }
    let parent = process::capture(other.path(), &["git", "rev-parse", "HEAD"], &[], None).unwrap();
    repo.command(&["git", "update-ref", "refs/heads/main", parent.trim()]);
    repo.command(&["git", "worktree", "remove", other.path().to_str().unwrap()]);
    let result = crate::queue::submit(&crate::queue::SubmitOptions {
        root: repo.directory.path().into(),
        branch: "lane/fixture".into(),
        message: "The package inputs hold.".into(),
        owner: "fixture".into(),
        owner_override: None,
        cache: repo.cache.path().into(),
        deny: Some(repo.cache.path().join("deny.txt")),
    });
    assert!(result.passed, "{result:?}");
    assert_eq!(result.cost.units_run, 0, "{result:?}");
    assert_eq!(result.cost.units_reused, 2, "{result:?}");
    let record: serde_json::Value =
        serde_json::from_slice(&fs::read(result.qualification.unwrap()).unwrap()).unwrap();
    assert_eq!(record["cost"]["units_run"], 0);
    assert!(record["wall_ms"].is_u64(), "{record}");
    assert_eq!(
        process::capture(repo.directory.path(), &["git", "rev-parse", "main"], &[], None)
            .unwrap()
            .trim(),
        result.landed.unwrap()
    );
}

#[test]
fn a_tool_version_change_invalidates_the_receipt() {
    use std::os::unix::fs::PermissionsExt;
    let repo = fixture(false);
    repo.write("leaf/edit.txt", "select the reader\n");
    let bin = repo.cache.path().join("bin");
    fs::create_dir(&bin).unwrap();
    let os = if cfg!(target_os = "macos") { "sw_vers" } else { "uname" };
    let tools =
        if cfg!(target_os = "macos") { vec!["bun", os, "xcodebuild"] } else { vec!["bun", os] };
    for tool in &tools {
        let path = bin.join(tool);
        fs::write(&path, "#!/bin/sh\nprintf 'fixture-v1\\nBuild version fixture-v1\\n'\n").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let run = || {
        let output = Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "tests::signal_child_gate", "--nocapture"])
            .env("LOOP_SIGNAL_ROOT", repo.directory.path())
            .env("LOOP_SIGNAL_CACHE", repo.cache.path())
            .env(
                "PATH",
                std::env::join_paths(
                    std::iter::once(bin.clone())
                        .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
                )
                .unwrap(),
            )
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
        let stdout = String::from_utf8(output.stdout).unwrap();
        serde_json::from_str::<Verdict>(stdout.lines().find(|l| l.starts_with('{')).unwrap())
            .unwrap()
    };
    assert_eq!(reuse(&run()), [false]);
    assert_eq!(reuse(&run()), [true]);
    let mut stale = Vec::new();
    for tool in tools {
        fs::write(bin.join(tool), "#!/bin/sh\nprintf 'fixture-v1\\nBuild version fixture-v2\\n'\n")
            .unwrap();
        if reuse(&run()) != [false] {
            stale.push(tool);
        }
        assert_eq!(reuse(&run()), [true], "{tool}");
    }
    if cfg!(target_os = "macos") {
        fs::write(bin.join("xcodebuild"), "#!/bin/sh\nexit 1\n").unwrap();
        if reuse(&run()) != [false] {
            stale.push("absent xcodebuild");
        }
        assert_eq!(reuse(&run()), [true]);
    }
    assert!(stale.is_empty(), "stale receipts for {stale:?}");
}

#[test]
fn a_shared_command_runs_once_and_receipts_cover_each_units_inputs() {
    for check in ["true", "false"] {
        let repo = fixture(false);
        let table =
            fs::read_to_string(repo.directory.path().join("loop/tables/units.toml")).unwrap();
        repo.write(
            "loop/tables/units.toml",
            &table
                .replace("test -s leaf/src/lib.rs", check)
                .replace("test -s app/src/lib.rs", check),
        );
        repo.commit();
        let mut options = repo.options();
        options.all = true;
        let result = gate(&options);
        assert_eq!(result.passed, check == "true", "{result:?}");
        assert_eq!(result.cost.units_run, 1, "{result:?}");
        if check == "true" {
            assert_eq!(repo.receipts(), 2);
            assert_eq!(reuse(&all(&repo)), [true, true]);
        } else {
            assert_eq!(repo.receipts(), 0);
            assert_eq!(result.failures.len(), 2, "{result:?}");
        }
    }
}

#[test]
fn a_copy_source_and_a_packages_shared_declarations_are_inputs() {
    let repo = fixture(false);
    repo.write(
        "copied/leaf.toml",
        "[[copy]]\ncheck = 'test -s data/leaf.txt'\ngate = true\npackage = 'leaf'\n",
    );
    repo.commit();
    all(&repo);
    repo.write("data/leaf.txt", "changed input declared by another unit\n");
    let changed = all(&repo);
    assert_eq!(changed.cost.units_run, 2, "{changed:?}");
    assert_eq!(changed.cost.units_reused, 1, "{changed:?}");
    repo.write("copied/leaf.toml", "# source changed\n[[copy]]\ncheck = 'test -s data/leaf.txt'\ngate = true\npackage = 'leaf'\n");
    let changed = all(&repo);
    assert_eq!(changed.cost.units_run, 1, "{changed:?}");
    assert_eq!(changed.cost.units_reused, 2, "{changed:?}");
}

#[test]
fn a_worktree_deletion_and_its_index_removal_invalidate_the_reader() {
    let repo = fixture(false);
    repo.write("leaf/input.txt", "tracked input\n");
    repo.commit();
    all(&repo);
    fs::remove_file(repo.directory.path().join("leaf/input.txt")).unwrap();
    assert_eq!(reuse(&all(&repo)), [false, true]);
    repo.command(&["git", "add", "leaf/input.txt"]);
    assert_eq!(reuse(&all(&repo)), [false, true]);
    assert_eq!(reuse(&all(&repo)), [true, true]);
}
