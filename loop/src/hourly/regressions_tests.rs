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
        "fn main() { std::thread::sleep(std::time::Duration::from_millis(900)); }\n",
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
build_prepare = "sleep 0.9"
gate = false
paths = ["leaf"]
builds = "Preparation holds the fixture cache."
exclusive = ["build-directory", "cache:held"]
"#,
    );
    repo.command(&["cargo", "fmt", "--all"]);
    repo.commit();
    let (record, _) = super::hourly_run(
        repo.directory.path(),
        repo.cache.path(),
        3,
        1,
        |root, units, commands, start| super::parallel(root, units, commands, start, 3, 1),
    )
    .unwrap();
    assert!(record.passed, "{record:?}");
    let prepared =
        record.commands.iter().find(|c| c.command == "cargo test --offline -p leaf --lib").unwrap();
    let early = record.commands.iter().find(|c| c.command.starts_with("cargo run")).unwrap();
    assert!(
        prepared.build_start_offset_seconds + prepared.build_seconds
            <= early.build_start_offset_seconds
            || early.start_offset_seconds + early.seconds <= prepared.build_start_offset_seconds,
        "preparation overlaps the same resource: {prepared:?}\n{early:?}"
    );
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
    let missing: Vec<_> = rows
        .iter()
        .filter(|u| !u.exclusive.iter().any(|r| r == "build-directory"))
        .map(|u| &u.check)
        .collect();
    assert!(
        missing.is_empty(),
        "fixed-target executable readers cannot use private builds: {missing:?}"
    );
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
        repo.write("nested.sh", &format!("cargo build --offline -p leaf {target}\n"));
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
        assert_eq!(row.status, "passed", "{row:?}");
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
    rows.extend(
        serde_json::from_str::<Vec<serde_json::Value>>(include_str!("recorded-additions.json"))
            .unwrap(),
    );
    assert!(
        rows.iter().all(|r| r.as_object().unwrap().keys().all(|k| [
            "command",
            "build_prepare",
            "seconds",
            "build_seconds"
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
