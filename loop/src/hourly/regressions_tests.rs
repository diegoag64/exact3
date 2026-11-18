use crate::{tests::Repo, units::Units};

#[test]
fn resource_settings_cannot_hide_compound_or_script_cargo_writes_or_quiet() {
    let repo = Repo::new();
    repo.write("driver.sh", "#!/bin/sh\ncargo test --offline -p leaf\n");
    for command in [
        "cargo test --manifest-path leaf/Cargo.toml --target-dir target/private && cargo test -p leaf",
        "sh driver.sh",
    ] {
        repo.write("loop/tables/units.toml", &format!(r#"
[settings.hourly_resources]
{command:?} = ["independent"]
[[unit]]
check = {command:?}
gate = false
paths = ["leaf"]
builds = "The driver compiles its fixture."
quiet = true
exclusive = ["build-directory"]
"#));
        let units = Units::load(repo.directory.path(), None).unwrap();
        let row = units.units.iter().find(|u| u.check == command).unwrap();
        assert!(row.quiet, "explicit quiet must survive settings: {command}");
        assert!(row.exclusive.iter().any(|r| r == "build-directory"), "shared Cargo must retain ownership: {command}");
    }
}

#[test]
fn preparation_and_early_check_share_resource_admission() {
    let repo = Repo::new();
    repo.write(
        "leaf/src/main.rs",
        r#"fn main() {
    std::fs::create_dir("target/cache-held").unwrap();
    std::fs::write("target/early-ran", "checked").unwrap();
    std::fs::remove_dir("target/cache-held").unwrap();
}
"#,
    );
    repo.write(
        "loop/tables/units.toml",
        r#"
[[unit]]
check = "cargo run --offline -p leaf --bin leaf"
gate = false
paths = ["leaf"]
builds = "The fixture uses its private output directory."
exclusive = ["cache:held"]
[[unit]]
check = "cargo test --offline -p leaf --lib"
build_prepare = "mkdir target/cache-held && touch target/prepared && rmdir target/cache-held"
gate = false
paths = ["leaf"]
builds = "Preparation holds the fixture cache."
exclusive = ["build-directory", "cache:held"]
"#,
    );
    repo.command(&["cargo", "fmt", "--all"]);
    repo.commit();
    let root = repo.directory.path();
    let units = Units::load(root, None).unwrap();
    let commands = super::commands_for(&units);
    let mut jobs = super::jobs_for(&units, &commands);
    let command = |name| commands.iter().position(|row| row.command == name).unwrap();
    let early = command("cargo run --offline -p leaf --bin leaf");
    let prepared = command("cargo test --offline -p leaf --lib");
    assert_eq!(super::schedule::next(&jobs, &[prepared], &[early]), None);
    jobs[prepared].exclusive.retain(|name| name != "cache:held");
    assert_eq!(
        super::schedule::next(&jobs, &[prepared], &[early]),
        Some(prepared),
        "removing the shared resource must admit an overlap"
    );
    let (record, _) =
        super::hourly_run(root, repo.cache.path(), 3, 1, |root, units, commands, start| {
            super::parallel(root, units, commands, start, 3, 1)
        })
        .unwrap();
    assert!(record.passed, "{record:?}");
    assert_eq!(record.commands[prepared].test_cases, 1);
    assert!(root.join("target/prepared").is_file());
    assert_eq!(std::fs::read_to_string(root.join("target/early-ran")).unwrap(), "checked");
    assert!(!root.join("target/cache-held").exists());
}

#[test]
fn real_rows_opening_fixed_target_products_keep_shared_ownership() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let units = Units::load(root, None).unwrap();
    let packages = [
        "exact-apple-tool",
        "exact-session-ios",
        "exact-session-verify",
        "exact-engine-interim",
        "exact-engine-shell",
    ];
    let reaches_prebuild = |u: &&crate::units::Unit| {
        let words = shlex::split(&u.check).unwrap();
        let words: Vec<_> = words.iter().map(String::as_str).collect();
        let selected = super::artifacts::option_values(&words, "--package", "-p");
        // These commands run only hostless checks or the isolated Swift image loader.
        let isolated = words.iter().any(|w| matches!(*w, "--lib" | "--doc"))
            || u.check.ends_with(" schema_operations_cover_records_and_every_ordered_pair")
            || u.check.ends_with(" image_decode_flights_keep_live_interests_and_key_by_scale");
        !isolated && selected.iter().any(|p| packages.contains(p))
    };
    let rows: Vec<_> = units.units.iter().filter(reaches_prebuild).collect();
    for required in
        ["image_product_compares", "feature_bytes_follow_the_image_plan", "--test text_styles"]
    {
        assert!(
            rows.iter().any(|u| u.check.contains(required)),
            "prebuild command omitted: {required}"
        );
    }
    println!("FIXED_TARGET_ROWS {:?}", rows.iter().map(|u| &u.check).collect::<Vec<_>>());
    crate::units::table_checks::tool_paths::audit(root, &units);
}

#[test]
fn build_preparation_cannot_skip_a_declared_prepare() {
    let repo = Repo::new();
    repo.write(
        "loop/tables/units.toml",
        r#"
[[unit]]
check = "true"
prepare = "exit 7"
build_prepare = "true"
builds = "The fixture prepares its product."
exclusive = ["build-directory"]
gate = false
paths = ["leaf"]
"#,
    );
    let refusal = Units::load(repo.directory.path(), None).err();
    assert!(
        refusal.as_deref().is_some_and(|r| r.contains("prepare and build_prepare")),
        "both preparations must execute or the combination must be refused: {refusal:?}"
    );
}

#[test]
fn nested_explicit_target_directory_fallback_keeps_shared_ownership() {
    for target in ["--target-dir target", "--target-dir=target"] {
        let repo = Repo::new();
        repo.write(
            "nested.sh",
            &format!(
                "cargo build --offline -p leaf {target} && printf '%s' \"$CARGO_HOME\" > target/cargo-home.used\n"
            ),
        );
        repo.write(
            "loop/tables/units.toml",
            "[[unit]]\ncheck = 'sh nested.sh'\ngate = false\npaths = ['leaf']\n",
        );
        repo.command(&["cargo", "fmt", "--all"]);
        repo.commit();
        let (record, _) = super::hourly_run(
            repo.directory.path(),
            repo.cache.path(),
            2,
            1,
            |root, units, commands, start| super::parallel(root, units, commands, start, 2, 1),
        )
        .unwrap();
        let row = record.commands.iter().find(|c| c.command == "sh nested.sh").unwrap();
        assert_eq!(
            row.status,
            "passed",
            "{target} exited {:?}\n{}",
            row.exit_code,
            row.log_tail.as_deref().unwrap_or("No command output was recorded.")
        );
        let home =
            std::fs::read_to_string(repo.directory.path().join("target/cargo-home.used")).unwrap();
        let root = repo.directory.path().canonicalize().unwrap();
        assert!(std::path::Path::new(&home).starts_with(root), "{home}");
        assert!(repo.directory.path().join("target/debug/libleaf.rlib").exists());
        assert!(row.resources.iter().any(|r| r == "build-directory"),
            "explicit target flags can override fallback isolation, so ownership stays shared: {row:?}");
    }
}

fn selected_doctest_row(selection: &str) -> super::Command {
    let repo = Repo::new();
    repo.write(
        "Cargo.toml",
        "[workspace]\nmembers=['leaf','app','spare']\ndefault-members=['spare']\nresolver='2'\n",
    );
    repo.write(
        "leaf/src/lib.rs",
        "/// ```\n/// assert_eq!(2 + 2, 5);\n/// ```\npub fn value() -> u8 { 1 }\n",
    );
    repo.write(
        "loop/tables/units.toml",
        &format!("[[unit]]\ncheck = 'cargo test --offline {selection}'\ngate = false\npaths = ['leaf']\n"),
    );
    repo.command(&["cargo", "fmt", "--all"]);
    repo.commit();
    let (record, _) = super::hourly_run(
        repo.directory.path(),
        repo.cache.path(),
        2,
        1,
        |root, units, commands, start| super::parallel(root, units, commands, start, 2, 1),
    )
    .unwrap();
    record.commands.into_iter().find(|c| c.command.ends_with(selection)).unwrap()
}

#[test]
fn attached_package_selection_keeps_selected_doctest_failures() {
    let row = selected_doctest_row("-pleaf");
    assert_eq!(row.status, "failed", "selected doctest failure was omitted: {row:?}");
    assert!(row.log_tail.as_deref().unwrap().contains("FAILED"));
}

#[test]
fn equals_package_selection_keeps_selected_doctest_failures() {
    let row = selected_doctest_row("-p=leaf");
    assert_eq!(row.status, "failed", "selected doctest failure was omitted: {row:?}");
    assert!(row.log_tail.as_deref().unwrap().contains("FAILED"));
}

#[test]
fn unresolved_artifact_package_selection_is_an_error() {
    // Cargo accepts the version-qualified spelling; an unresolved projection must refuse it.
    let row = selected_doctest_row("-pleaf:0.1.0");
    assert_eq!(row.status, "failed", "unresolved selection omitted doctests: {row:?}");
    let log = row.log_tail.as_deref().unwrap();
    assert!(log.contains("artifact-package-selection") && log.contains("leaf:0.1.0"), "{row:?}");
}

#[test]
fn shell_check_runs_after_build_preparation_without_artifact_derivation() {
    let repo = Repo::new();
    repo.write(
        "loop/tables/units.toml",
        r#"
[[unit]]
check = "test -f target/shell-ready && touch target/shell-ran"
build_prepare = "touch target/shell-ready"
builds = "The shell preparation supplies the fixture."
exclusive = ["fixture-output"]
gate = false
paths = ["leaf"]
"#,
    );
    repo.command(&["cargo", "fmt", "--all"]);
    repo.commit();
    let (record, _) = super::hourly_run(
        repo.directory.path(),
        repo.cache.path(),
        2,
        1,
        |root, units, commands, start| super::parallel(root, units, commands, start, 2, 1),
    )
    .unwrap();
    let row = record.commands.iter().find(|c| c.command.contains("shell-ran")).unwrap();
    assert_eq!(row.status, "passed", "{row:?}");
    assert!(repo.directory.path().join("target/shell-ran").exists());
}

#[test]
fn early_private_target_cannot_be_overridden_by_nested_cargo() {
    let repo = Repo::new();
    let storage = tempfile::tempdir().unwrap();
    let mut guard =
        super::artifacts::Guard::new(repo.directory.path(), storage.path(), true, 1).unwrap();
    guard.own_target(&repo.directory.path().join("target/private"));
    for option in ["--target-dir target", "--target-dir=target"] {
        let output = guard
            .shell(
                &format!("cargo build --offline -p leaf {option}"),
                std::time::Instant::now() + std::time::Duration::from_secs(20),
            )
            .unwrap();
        assert!(!output.success, "nested target override escaped private ownership: {option}");
        assert!(output.log.contains("private-target-override"));
    }
    assert!(!repo.directory.path().join("target/debug/libleaf.rlib").exists());
}

#[test]
fn recorded_replay_fixture_contains_only_row_names_and_durations() {
    let mut rows: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("recorded.json")).unwrap();
    assert_eq!(rows.len(), 255, "the recorded run has 255 commands");
    let supplemental: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("recorded-additions.json")).unwrap();
    let has_evidence = |row: &serde_json::Value| {
        row.get("evidence")
            .is_none_or(|value| matches!(value.as_str(), Some("measured" | "apportioned")))
    };
    assert!(
        supplemental.iter().all(has_evidence),
        "evidence defaults to measured and accepts only measured or apportioned"
    );
    let mut unknown_evidence = supplemental[0].clone();
    unknown_evidence["evidence"] = "unknown".into();
    assert!(!has_evidence(&unknown_evidence));
    let mut identities = std::collections::BTreeSet::new();
    for row in &supplemental {
        let identity = (row["command"].as_str().unwrap(), row["build_prepare"].as_str());
        assert!(identities.insert(identity), "duplicate supplemental timing for {identity:?}");
    }
    rows.extend(supplemental);
    assert!(
        rows.iter().all(|r| r.as_object().unwrap().keys().all(|k| [
            "command",
            "build_prepare",
            "seconds",
            "build_seconds",
            "evidence"
        ]
        .contains(&k.as_str()))),
        "resource ownership comes from the current table, never the duration fixture"
    );
}

#[test]
fn fixed_tool_path_must_name_the_executable_this_row_built() {
    let repo = Repo::new();
    repo.write("leaf/src/main.rs", "fn main() { println!(\"fixture-tool\"); }\n");
    repo.write("leaf/tests/tool.rs", r#"
#[test]
fn opens_the_built_tool() {
    let opened = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/debug/leaf");
    let output = std::process::Command::new(&opened).output().expect("the shared tool exists");
    assert_eq!(output.stdout, b"fixture-tool\n");
    assert_eq!(opened.canonicalize().unwrap(), std::path::Path::new(env!("CARGO_BIN_EXE_leaf")).canonicalize().unwrap(), "the fixed path opens a different executable than this row built");
}
"#);
    for (resource, expected) in [("build-directory", "passed"), ("private-fixture", "failed")] {
        repo.write(
            "loop/tables/units.toml",
            &format!(
                r#"
[[unit]]
check = "cargo test --offline -p leaf --test tool"
builds = "The test opens a fixed shared executable."
exclusive = [{resource:?}]
gate = false
paths = ["leaf"]
"#
            ),
        );
        repo.command(&["cargo", "fmt", "--all"]);
        repo.commit();
        let (record, _) = super::hourly_run(
            repo.directory.path(),
            repo.cache.path(),
            2,
            1,
            |root, units, commands, start| super::parallel(root, units, commands, start, 2, 1),
        )
        .unwrap();
        let row = record.commands.iter().find(|c| c.command.ends_with("--test tool")).unwrap();
        assert_eq!(row.status, expected, "{row:?}");
        if expected == "failed" {
            assert!(row.log_tail.as_deref().unwrap().contains("a different executable"));
        }
    }
}

#[test]
fn tools_use_real_cargo_artifacts_and_refuse_a_missing_declared_tool() {
    let repo = crate::tests::Repo::new();
    repo.write("leaf/src/main.rs", "fn main() { println!(\"tool works\"); }\n");
    repo.write("leaf/tests/tool.rs", &format!(r#"
#[path = {:?}] mod tools;
#[test] fn tool() {{
    let path = tools::tool(std::path::Path::new(env!("CARGO_MANIFEST_DIR")), "leaf", &["--offline", "-p", "leaf", "--bin", "leaf"]);
    let output = std::process::Command::new(&path).output().unwrap();
    assert_eq!(output.stdout, b"tool works\n");
    assert_eq!(path, std::path::PathBuf::from(env!("CARGO_BIN_EXE_leaf")));
}}
"#, std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../tools/browser/cargo.rs")));
    // The helper's JSON reader is available in the fixture through the workspace dependency.
    let manifest = std::fs::read_to_string(repo.directory.path().join("leaf/Cargo.toml")).unwrap();
    repo.write("leaf/Cargo.toml", &format!("{manifest}\n[dependencies]\nserde_json = \"1\"\n"));
    repo.write(
        "leaf/src/bin/peer.rs",
        &format!(
            r#"
#[path = {:?}] mod tools;
fn main() {{
    let name = std::env::args().nth(1).unwrap_or("leaf".into());
    let path = tools::peer(&name, &["--offline", "-p", "leaf", "--bins"]);
    assert_eq!(std::process::Command::new(path).output().unwrap().stdout, b"tool works\n");
}}
"#,
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../tools/browser/cargo.rs")
        ),
    );
    crate::test_environment::link_registry(repo.directory.path()).unwrap();
    let mut command = crate::test_environment::command_in("cargo", repo.directory.path());
    command
        .args(["test", "--offline", "-p", "leaf", "--test", "tool"])
        .env("CARGO_TARGET_DIR", repo.directory.path().join("private"));
    let output = command.output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let peer = repo.directory.path().join("private/debug/peer");
    assert!(crate::test_environment::command(&peer).status().unwrap().success());
    let missing = crate::test_environment::command(&peer).arg("absent").output().unwrap();
    assert!(
        !missing.status.success()
            && String::from_utf8_lossy(&missing.stderr)
                .contains("tool absent is missing beside the running Cargo product")
    );
    let output = command
        .env("EXACT_TEST_TOOLS", r#"{"CARGO_BIN_EXE_leaf":"missing-tool"}"#)
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&output.stdout);
    assert!(
        !output.status.success()
            && log.contains("tool leaf is missing")
            && log.contains("cargo build --offline -p leaf --bin leaf"),
        "{log}"
    );
}

#[test]
fn preparation_provides_the_cross_package_tool_from_its_private_artifact() {
    let repo = Repo::new();
    repo.write("app/src/main.rs", "fn main() { println!(\"prepared-tool\"); }\n");
    repo.write(
        "leaf/tests/prepared.rs",
        r#"
#[test] fn prepared() {
    let tools = std::env::var("EXACT_TEST_TOOLS").expect("dispatcher provides tool paths");
    let path = tools.split('"').nth(3).unwrap();
    assert!(path.contains("target/hourly"), "tool was not built privately: {path}");
    let output = std::process::Command::new(path).output().unwrap();
    assert_eq!(output.stdout, b"prepared-tool\n");
}
"#,
    );
    repo.write(
        "loop/tables/units.toml",
        r#"
[[unit]]
check = "cargo test --offline -p leaf --test prepared"
build_prepare = "cargo build --offline -p app --bin app"
builds = "The row builds its tool privately."
exclusive = ["private-tool"]
gate = false
paths = ["leaf"]
"#,
    );
    repo.command(&["cargo", "fmt", "--all"]);
    repo.commit();
    let (record, _) =
        super::hourly_run(repo.directory.path(), repo.cache.path(), 2, 1, |r, u, c, s| {
            super::parallel(r, u, c, s, 2, 1)
        })
        .unwrap();
    let row = record.commands.iter().find(|c| c.command.ends_with("--test prepared")).unwrap();
    assert_eq!(row.status, "passed", "{row:?}");
    assert!(
        row.shared_resources.is_empty() && !row.resources.iter().any(|r| r == "build-directory")
    );
}

#[test]
fn private_rows_keep_only_declared_native_cache_outputs() {
    let repo = Repo::new();
    repo.write("apple/tool/release.toml", "[profile.dev]\nopt-level = 1\n");
    let storage = tempfile::tempdir().unwrap();
    let mut guard =
        super::artifacts::Guard::new(repo.directory.path(), storage.path(), true, 1).unwrap();
    guard.own_target(&repo.directory.path().join("target/private"));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let native = "cargo build --offline -p leaf --target-dir target/skelios/fixture --config apple/tool/release.toml";
    let refused = guard.shell(native, deadline).unwrap();
    assert!(!refused.success && refused.log.contains("private-target-override"));
    let target = repo.directory.path().join(".exact/carrier/target");
    let carrier = format!(
        "env -u CARGO_TARGET_DIR cargo build --offline -p leaf --target-dir '{}'",
        target.display()
    );
    assert!(!guard.shell(&carrier, deadline).unwrap().success);
    guard.native_cache = true;
    assert!(guard.shell(&carrier, deadline).unwrap().success);
    assert!(guard.shell(native, deadline).unwrap().success);
    let refused =
        guard.shell("cargo build --offline -p leaf --target-dir target", deadline).unwrap();
    assert!(!refused.success && refused.log.contains("private-target-override"));
    assert!(
        guard
            .shell("cargo build --offline -p leaf --config profile.dev.opt-level=1", deadline)
            .unwrap()
            .success
    );
}

#[test]
fn tool_maps_refuse_unknown_rows_and_opaque_builds() {
    let repo = Repo::new();
    let check = "cargo test --offline -p leaf --lib";
    let table = format!(
        r#"
[settings.hourly_tools]
{check:?} = "cargo build --offline -p app --bin app"
[settings.hourly_builds]
{check:?} = "The row builds its cross-package tool."
[[unit]]
check = {check:?}
gate = false
paths = ["leaf"]
"#
    );
    repo.write("loop/tables/units.toml", &table);
    let units = Units::load(repo.directory.path(), None).unwrap();
    assert_eq!(
        units.units[0].tool_build.as_deref(),
        Some("cargo build --offline -p app --bin app")
    );
    repo.write(
        "loop/tables/units.toml",
        &table.replacen(check, "cargo test --offline -p absent --lib", 1),
    );
    assert!(Units::load(repo.directory.path(), None)
        .err()
        .unwrap()
        .contains("name an existing command"));
    repo.write(
        "loop/tables/units.toml",
        &table.replace("cargo build --offline -p app --bin app", "sh opaque.sh"),
    );
    assert!(Units::load(repo.directory.path(), None)
        .err()
        .unwrap()
        .contains("tool_build requires"));
}

#[test]
fn private_cargo_keeps_an_outside_fixture_in_its_own_target() {
    let root = Repo::new();
    let fixture = Repo::new();
    let storage = tempfile::tempdir().unwrap();
    let mut guard =
        super::artifacts::Guard::new(root.directory.path(), storage.path(), true, 1).unwrap();
    guard.own_target(&root.directory.path().join("target/private"));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let cwd = fixture.directory.path().to_string_lossy().replace('\'', "'\\''");
    let output =
        guard.shell(&format!("cd '{cwd}' && cargo build --offline -p leaf"), deadline).unwrap();
    assert!(output.success, "{}", output.log);
    assert!(
        fixture.directory.path().join("target/debug/libleaf.rlib").exists(),
        "the outside fixture inherited the row's target"
    );
    let shared = root.directory.path().join("target").to_string_lossy().replace('\'', "'\\''");
    let refused = guard
        .shell(
            &format!("cd '{cwd}' && cargo build --offline -p leaf --target-dir '{shared}'"),
            deadline,
        )
        .unwrap();
    assert!(
        !refused.success && refused.log.contains("private-target-override"),
        "an outside cwd must not bypass root ownership: {}",
        refused.log
    );
}

#[test]
fn private_guards_keep_nested_fixture_domains_separate() {
    let repo = Repo::new();
    let root = repo.directory.path();
    let mut guard = super::artifacts::Guard::new(root, repo.cache.path(), true, 1).unwrap();
    guard.own_target(&root.join("target/private-guard"));
    let executable = std::env::current_exe().unwrap().to_string_lossy().replace('\'', "'\\''");
    let tests = [
        "hourly::regressions_tests::early_private_target_cannot_be_overridden_by_nested_cargo",
        "hourly::regressions_tests::fixed_tool_path_must_name_the_executable_this_row_built",
        "hourly::regressions_tests::private_rows_keep_only_declared_native_cache_outputs",
        "hourly::schedule::checks::resource_tests::an_independent_resource_starts_beside_real_compilation",
    ];
    for test in tests {
        let command = format!("'{executable}' --exact --nocapture {test}");
        let output = nested_guard(&guard, &command, test, crate::tests::FIXTURE_WAIT).unwrap();
        assert!(output.success && output.log.contains("1 passed; 0 failed"), "{}", output.log);
    }
}

fn nested_guard(
    guard: &super::artifacts::Guard,
    command: &str,
    event: &str,
    bound: std::time::Duration,
) -> Result<crate::process::Output, String> {
    let groups = crate::tests::FixtureGroups::new();
    let command = format!("EXACT_LOOP_FIXTURE_GROUPS='{}' {command}", groups.path().display());
    let output = guard.shell(&command, std::time::Instant::now() + bound)?;
    if output.timed_out {
        let stopped = groups.reap_abandoned();
        return Err(format!("nested guard completion was not published for {event} within {bound:?}; stopped {stopped} separate groups"));
    }
    Ok(output)
}

#[test]
fn a_nested_guard_without_completion_names_the_missing_event() {
    let repo = Repo::new();
    let guard =
        super::artifacts::Guard::new(repo.directory.path(), repo.cache.path(), true, 1).unwrap();
    let executable = std::env::current_exe().unwrap().to_string_lossy().replace('\'', "'\\''");
    let seed = "hourly::regressions_tests::nested_guard_never_completes";
    let command = format!("'{executable}' --ignored --exact {seed}");
    let error =
        nested_guard(&guard, &command, seed, std::time::Duration::from_secs(3)).err().unwrap();
    assert!(error.contains("nested guard completion was not published"), "{error}");
    assert!(error.ends_with("stopped 1 separate groups"), "{error}");
    println!("{error}");
}

#[test]
#[ignore = "subprocess entry for the missing nested-guard event"]
fn nested_guard_never_completes() {
    let root = std::env::current_dir().unwrap();
    let _ = crate::process::shell(
        &root,
        "sleep 60",
        std::time::Instant::now() + crate::tests::FIXTURE_WAIT,
    );
}

#[test]
#[ignore = "runs selected real platform rows through the hourly dispatcher"]
fn dispatch_real_rows() {
    let filter = std::env::var("EXACT_LOOP_TEST_ROWS").expect("name the check(s), separated by |");
    let names: Vec<_> = filter.split('|').collect();
    assert!(dispatch_named_rows(&names).iter().all(|c| c.status == "passed"));
}

fn dispatch_named_rows(names: &[&str]) -> Vec<super::Command> {
    use super::{commands_for, parallel, Instant};

    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let units = Units::load(root, None).unwrap();
    let mut commands: Vec<_> = commands_for(&units)
        .into_iter()
        .filter(|c| names.iter().any(|name| !name.is_empty() && c.command.contains(name)))
        .collect();
    assert_eq!(commands.len(), names.len(), "select each named row once");
    for command in &mut commands {
        command.status = "not_started".into();
    }
    assert!(!parallel(root, &units, &mut commands, Instant::now(), 3, 1));
    for command in &commands {
        println!("{}", serde_json::to_string(command).unwrap());
    }
    commands
}

#[test]
#[ignore = "builds both optimized linking rows through the real dispatcher"]
fn dispatch_linking_rows_own_their_outputs() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let paths = [
        "core-host-stripped",
        "shell-core-host-stripped",
        "all-host-stripped",
        "calls-host-stripped",
        "shell-host-hello.plan",
        "hostseam-hello.plan",
        "hostseam-hello.sites",
    ];
    let modified = |name: &str| {
        root.join("target").join(name).metadata().and_then(|file| file.modified()).ok()
    };
    let before = paths.map(modified);
    let commands = dispatch_named_rows(&[
        "-p exact-engine-shell --test linking",
        "-p exact-engine-interim --test linking",
    ]);
    let written: Vec<_> = paths
        .into_iter()
        .zip(before)
        .filter_map(|(name, time)| (modified(name) != time).then_some(name))
        .collect();
    assert!(written.is_empty(), "linking rows wrote shared files: {written:?}");
    let [shell, interim] = commands.as_slice() else {
        panic!("both linking rows must run");
    };
    assert!(shell.resources.is_empty() && interim.resources.is_empty());
    assert_ne!(shell.worker, interim.worker);
    assert_eq!(interim.status, "passed");
    assert_eq!(shell.status, "awaited");
    assert!(shell.log_tail.as_deref().unwrap().contains("copied code reached"));
}
