//! The pinned rustfmt refuses a hunk that overlaps a line the change adds, and only that.
use super::*;
use crate::test_environment::command;
use crate::Finding;

const ABSENT: &str = "absent-fixture-toolchain";

pub(super) fn git(repo: &Repo, args: &[&str]) -> String {
    let output = command("git").args(args).current_dir(repo.directory.path()).output();
    String::from_utf8(output.unwrap().stdout).unwrap().trim().into()
}

/// A fixture pinned to `channel`, whose crates hold old drift (their one-line functions).
fn pinned(channel: &str) -> Repo {
    let repo = Repo::new();
    repo.write("rust-toolchain.toml", &format!("[toolchain]\nchannel = \"{channel}\"\n"));
    repo.write("leaf/src/shift.rs", "pub fn a() {}\n\npub fn b() {}\n");
    repo.write("leaf/src/gone.rs", "pub fn gone() {}\n");
    repo.commit();
    repo
}

pub(super) fn channel() -> String {
    let pin = Path::new(env!("CARGO_MANIFEST_DIR")).join("../rust-toolchain.toml");
    let pin: toml::Value = toml::from_str(&fs::read_to_string(pin).unwrap()).unwrap();
    pin["toolchain"]["channel"].as_str().unwrap().into()
}

/// The gate's revision-check failures for `change`, committed over the fixture's head.
pub(super) fn revision_refusals(repo: &Repo, change: impl FnOnce(&Repo)) -> Vec<Finding> {
    revision_refusals_with_work(repo, change, std::rc::Rc::default())
}

pub(super) fn revision_refusals_with_work(
    repo: &Repo,
    change: impl FnOnce(&Repo),
    work: std::rc::Rc<crate::work::Work>,
) -> Vec<Finding> {
    let base = git(repo, &["rev-parse", "HEAD"]);
    change(repo);
    repo.commit();
    let tree = git(repo, &["rev-parse", "HEAD^{tree}"]);
    let changed = git(repo, &["diff-tree", "-r", "--name-only", "--no-renames", &base, &tree]);
    let changed: Vec<_> = changed.lines().map(str::to_string).collect();
    let root = repo.directory.path().canonicalize().unwrap();
    let units = Units::load(&root, None).unwrap();
    let change = (base.as_str(), tree.as_str());
    let (_, failures) = for_gate(
        &root,
        "main..HEAD",
        change,
        &changed,
        &None,
        repo.cache.path(),
        Some(&units),
        None,
        None,
        work,
    );
    failures
}

fn refusals(repo: &Repo, change: impl FnOnce(&Repo)) -> Vec<Finding> {
    let failures = revision_refusals(repo, change);
    let ours = |f: &Finding| f.unit == "revision:rustfmt" || f.unit == "revision:discovery";
    failures.into_iter().filter(ours).collect()
}

#[test]
fn the_gate_refuses_an_added_misformatted_line_beside_old_drift() {
    // Seed: skipping a file whose old lines already differ lets this line through.
    let repo = pinned(&channel());
    fs::write(
        repo.directory.path().join("leaf/src/lib.rs"),
        "pub fn value() -> u8 { 1 }\n#[test] fn valid() { assert_eq!(value(), 1); }\nfn added( ) {}\n",
    )
    .unwrap();
    let verdict = crate::gate(&repo.options());
    let found: Vec<_> = verdict.failures.iter().filter(|f| f.unit == "revision:rustfmt").collect();
    assert_eq!(found.len(), 1, "{:?}", verdict.failures);
    let fix = format!("rustfmt +{} --edition 2021 leaf/src/lib.rs", channel());
    assert!(found[0].reason.contains("leaf/src/lib.rs:3:"), "{}", found[0].reason);
    assert!(found[0].reason.contains(&fix), "{}", found[0].reason);
}

#[test]
fn added_formatted_lines_pass_beside_old_drift() {
    let repo = pinned(&channel());
    let refused = refusals(&repo, |repo| {
        let lib = fs::read_to_string(repo.directory.path().join("leaf/src/lib.rs")).unwrap();
        repo.write("leaf/src/lib.rs", &format!("{lib}\npub fn added() -> u8 {{\n    2\n}}\n"));
    });
    assert!(refused.is_empty(), "{refused:?}");
}

#[test]
fn seeded_overlap_is_read_in_the_new_files_line_numbers() {
    // Seed: the old file's numbers put this hunk at line 3, which is unchanged.
    let repo = pinned(&channel());
    let refused = refusals(&repo, |repo| {
        let text = "pub fn x() {}\n\npub fn y() {}\n\npub fn a() {}\n\npub fn b() {}\nfn z( ) {}\n";
        repo.write("leaf/src/shift.rs", text);
    });
    assert_eq!(refused.len(), 1, "{refused:?}");
    assert!(refused[0].reason.contains("leaf/src/shift.rs:8:"), "{}", refused[0].reason);
}

#[test]
fn each_file_is_formatted_with_its_crates_edition() {
    let repo = pinned(&channel());
    repo.write(
        "spare/Cargo.toml",
        "[package]\nname = \"spare\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    repo.commit();
    // The 2021 style accepts this order; the 2024 style sorts by version.
    let refused = refusals(&repo, |repo| repo.write("spare/src/order.rs", "use std::{u16, u8};\n"));
    assert_eq!(refused.len(), 1, "{refused:?}");
    assert!(refused[0].reason.contains("--edition 2024 spare/src/order.rs"), "{refused:?}");
}

#[test]
fn a_change_without_rust_files_runs_no_formatter() {
    let repo = pinned(ABSENT);
    let refused = refusals(&repo, |repo| repo.write("leaf/notes.txt", "fn z( ) {}\n"));
    assert!(refused.is_empty(), "{refused:?}");
}

#[test]
fn seeded_formatter_is_the_pinned_toolchains() {
    // Seed: a formatter found on the path formats this, and the absent pin goes unnoticed.
    let repo = pinned(ABSENT);
    let refused = refusals(&repo, |repo| repo.write("leaf/src/new.rs", "pub fn new() {}\n"));
    assert_eq!(refused.len(), 1, "{refused:?}");
    let fix = format!("rustup toolchain install {ABSENT} --component rustfmt");
    assert!(refused[0].reason.contains(&fix), "{}", refused[0].reason);
}

#[test]
fn deleted_and_renamed_files_do_not_break_it() {
    let repo = pinned(&channel());
    let refused = refusals(&repo, |repo| {
        repo.command(&["git", "rm", "-q", "leaf/src/gone.rs"]);
        repo.command(&["git", "mv", "leaf/src/shift.rs", "leaf/src/moved.rs"]);
    });
    assert!(refused.is_empty(), "{refused:?}");
}

#[test]
fn a_file_rustfmt_cannot_parse_is_refused_saying_so() {
    let repo = pinned(&channel());
    let refused =
        refusals(&repo, |repo| repo.write("leaf/src/broken.rs", "pub fn a() {}\nfn b( {\n"));
    assert_eq!(refused.len(), 1, "{refused:?}");
    let reason = &refused[0].reason;
    assert!(
        reason.contains("leaf/src/broken.rs:2:") && reason.contains("cannot parse"),
        "{reason}"
    );
}

#[test]
fn a_formatter_in_the_source_directory_uses_the_explicit_fixture_toolchain() {
    let repo = pinned(&channel());
    let base = git(&repo, &["rev-parse", "HEAD"]);
    repo.write("leaf/src/new.rs", "pub fn formatted() {}\n");
    repo.commit();
    let tree = git(&repo, &["rev-parse", "HEAD^{tree}"]);
    let root = repo.directory.path().canonicalize().unwrap();
    let units = Units::load(&root, None).unwrap();
    let inputs = inputs::inventory(&root, None).unwrap();
    let fixture = tempfile::tempdir().unwrap();
    crate::test_environment::isolate_cargo(fixture.path());
    let cargo = crate::test_environment::cargo_home(fixture.path());
    let rustup = cargo.join("rustup");
    let absent = tempfile::tempdir().unwrap();
    for (home, installed) in [(rustup.as_path(), true), (absent.path(), false)] {
        let findings = super::super::format::refusals(
            &root,
            (&base, &tree),
            &units,
            &inputs,
            Some(Instant::now() + crate::tests::FIXTURE_WAIT),
            &crate::work::Work::default(),
            &[("CARGO_HOME", &cargo), ("RUSTUP_HOME", home)],
        )
        .unwrap();
        if installed {
            assert!(findings.is_empty(), "{findings:?}");
        } else {
            assert_eq!(findings.len(), 1, "{findings:?}");
            let (file, _, category, reason) = &findings[0];
            assert_eq!(file, "leaf/src/new.rs");
            assert_eq!(*category, "rustfmt");
            assert!(reason.contains("did not run"), "{reason}");
            println!("{reason}");
        }
    }
}

#[test]
fn the_formatter_writes_plain_hunks_under_a_colour_terminal() {
    // Seed: without `--color never` each hunk line starts with an escape sequence and none is read.
    let directory = tempfile::tempdir().unwrap();
    fs::write(directory.path().join("a.rs"), "fn added( ) {}\n").unwrap();
    let mut rustfmt = command("sh");
    rustfmt.args(["-c", super::super::format::SCRIPT, &channel(), "2021", "a.rs"]);
    let output = rustfmt.env("TERM", "xterm").current_dir(directory.path()).output().unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.lines().any(|line| line == "-fn added( ) {}"), "{text:?}");
}

#[test]
fn the_gate_refuses_added_code_golfed_swift_beside_old_drift() {
    // Seed: skipping Swift files lets semicolon-packed, space-stripped lines pass the gate.
    let repo = pinned(&channel());
    repo.write("apple/a.swift", "let old=1;let older=2\n");
    repo.commit();
    let refused: Vec<_> = revision_refusals(&repo, |repo| {
        repo.write("apple/a.swift", "let old=1;let older=2\nif let x=Optional(1){let y=x+1;_=y}\n");
    })
    .into_iter()
    .filter(|f| f.unit == "revision:swift-format")
    .collect();
    assert_eq!(refused.len(), 1, "{refused:?}");
    assert!(refused[0].reason.contains("apple/a.swift:2:"), "{}", refused[0].reason);
    assert!(
        refused[0].reason.contains("xcrun swift-format format -i apple/a.swift"),
        "{}",
        refused[0].reason
    );
}

#[test]
fn added_formatted_swift_passes_beside_old_drift() {
    let repo = pinned(&channel());
    repo.write("apple/a.swift", "let old=1;let older=2\n");
    repo.commit();
    let refused: Vec<_> = revision_refusals(&repo, |repo| {
        repo.write(
            "apple/a.swift",
            "let old=1;let older=2\n\nfunc clean(_ value: Int) -> Int {\n  return value + 1\n}\n",
        );
    })
    .into_iter()
    .filter(|f| f.unit == "revision:swift-format")
    .collect();
    assert!(refused.is_empty(), "{refused:?}");
}
