use super::format::revision_refusals;
use crate::{hourly::timings::FILE, tests::Repo};

const FIRST: &str = "loop/tables/units/first.toml";
const SECOND: &str = "copied/second.toml";
const OLD: &str = r#"{"command":"true # old","seconds":1,"build_seconds":0}"#;
const NEW: &str = r#"{"command":"false # first","build_prepare":"true # build","seconds":13.0,"build_seconds":0.0,"evidence":"apportioned"}"#;
const OTHER: &str =
    r#"{"command":"false # second","seconds":0.0,"build_seconds":0.0,"evidence":"apportioned"}"#;

const FMT: &str = "cargo fmt --all -- --check";
const BARE_FMT: &str = r#"{"command":"cargo fmt --all -- --check","seconds":0.0,"build_seconds":0.0,"evidence":"apportioned"}"#;

fn fixture() -> Repo {
    let repo = Repo::new();
    repo.write(FIRST, "check = 'true # old'\ngate = false\npaths = ['leaf']\n");
    let mut records = format!("{OLD}\n");
    for command in [
        "cargo test -p leaf",
        "cargo test -p app",
        "cargo test -p spare",
        "cargo test --workspace --no-fail-fast",
        "cargo clippy --workspace --all-targets --keep-going -- -D warnings",
        FMT,
    ] {
        records.push_str(&format!(r#"{{"command":{command:?},"seconds":1,"build_seconds":0}}"#));
        records.push('\n');
    }
    repo.write(FILE, &records);
    repo.commit();
    repo
}

fn changed(repo: &Repo) {
    repo.write(FIRST, "check = 'false # first'\nbuild_prepare = 'true # build'\nbuilds = 'fixture'\nhourly_seconds = 13\ngate = false\npaths = ['leaf']\n");
}

fn check(repo: &Repo, change: impl FnOnce(&Repo), expected: &[&str]) {
    let failures = revision_refusals(repo, change);
    let actual: Vec<_> = failures
        .iter()
        .map(|f| {
            assert_eq!(f.unit, "revision:hourly-timing");
            let append = f.append.as_ref().unwrap();
            assert_eq!(append.file, FILE);
            append.line.as_str()
        })
        .collect();
    assert_eq!(actual, expected, "{failures:?}");
}

#[test]
fn changed_hourly_commands_need_readings() {
    check(&fixture(), changed, &[NEW]);
}

#[test]
fn a_configured_replay_refuses_a_missing_index() {
    let repo = Repo::new();
    repo.write(crate::pieces::REPLAY, include_str!("../../hourly/replay-ceilings.toml"));
    repo.commit();
    let failures = revision_refusals(&repo, changed);
    assert_eq!(failures.len(), 7, "{failures:?}");
    assert!(failures.iter().all(|f| f.unit == "revision:hourly-timing"));
    assert!(failures.iter().any(|f| f.append.as_ref().is_some_and(|append| append.line == NEW)));
}

#[test]
fn the_gate_prints_appendable_json_for_commands_with_paths() {
    let repo = fixture();
    let command = r"false # \\fixture\share";
    repo.write(FIRST, &format!("check = '{command}'\ngate = false\npaths = ['leaf']\n"));
    let printed = serde_json::to_value(crate::gate_report(&repo.options())).unwrap();
    assert_eq!(printed["passed"], false, "{printed}");
    let failure = printed["failures"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["unit"] == "revision:hourly-timing")
        .unwrap();
    assert_eq!(failure["append"]["file"], FILE);
    let line = failure["append"]["line"].as_str().unwrap();
    assert_eq!(serde_json::from_str::<serde_json::Value>(line).unwrap()["command"], command);
    let records = std::fs::read_to_string(repo.directory.path().join(FILE)).unwrap();
    repo.write(FILE, &format!("{records}{line}\n"));
    let result = crate::gate(&repo.options());
    assert!(result.passed, "{:?}", result.failures);
}

#[test]
fn missing_hourly_readings_are_reported_together() {
    check(
        &fixture(),
        |repo| {
            changed(repo);
            repo.write(
                SECOND,
                "[[copy]]\ncheck = 'false # second'\ngate = false\npaths = ['leaf']\n",
            );
        },
        &[NEW, OTHER],
    );
}

#[test]
fn appended_timings_supply_evidence_and_retired_identities_are_kept() {
    let repo = fixture();
    let records = std::fs::read_to_string(repo.directory.path().join(FILE)).unwrap();
    check(
        &repo,
        |repo| {
            changed(repo);
            repo.write(FILE, &format!("{records}{NEW}\n"));
        },
        &[],
    );
    let changed_preparation = NEW.replace("# build", "# next build");
    check(
        &repo,
        |repo| {
            let file = repo.directory.path().join(FIRST);
            let declaration = std::fs::read_to_string(file).unwrap();
            repo.write(FIRST, &declaration.replace("# build", "# next build"));
        },
        &[&changed_preparation],
    );
    check(&repo, changed, &[]);
    check(&repo, |repo| repo.write("leaf/readme.md", "Changed prose.\n"), &[]);
    check(&repo, |repo| repo.command(&["git", "rm", FIRST]), &[]);
}

fn joined_formatter() -> Repo {
    let repo = fixture();
    let records = std::fs::read_to_string(repo.directory.path().join(FILE)).unwrap();
    let updated: String = records
        .lines()
        .map(|line| {
            let mut row: serde_json::Value = serde_json::from_str(line).unwrap();
            if row["command"] == FMT {
                row["build_prepare"] = "true".into();
            }
            format!("{row}\n")
        })
        .collect();
    repo.write(
        SECOND,
        &format!("[[copy]]\ncheck = '{FMT}'\nbuild_prepare = 'true'\nbuilds = 'fixture'\ngate = false\npaths = ['leaf']\n"),
    );
    repo.write(FILE, &updated);
    repo.commit();
    repo
}

#[test]
fn dropping_a_workspace_joiner_requires_the_bare_reading() {
    check(&joined_formatter(), |repo| repo.command(&["git", "rm", SECOND]), &[BARE_FMT]);
}

#[test]
fn a_requirement_on_a_workspace_joiner_requires_the_bare_reading() {
    check(
        &joined_formatter(),
        |repo| {
            let row = std::fs::read_to_string(repo.directory.path().join(SECOND)).unwrap();
            repo.write(SECOND, &format!("{row}requires = ['true']\n"));
        },
        &[BARE_FMT],
    );
}

#[test]
fn a_workspace_member_without_a_declaration_needs_a_reading() {
    let repo = fixture();
    repo.write(
        "extra/Cargo.toml",
        "[package]\nname = 'extra'\nversion = '0.1.0'\nedition = '2021'\n",
    );
    repo.write("extra/src/lib.rs", "");
    repo.commit();
    check(
        &repo,
        |repo| {
            repo.write(
                "Cargo.toml",
                "[workspace]\nmembers = ['leaf', 'app', 'spare', 'extra']\nresolver = '2'\n",
            );
            repo.command(&["cargo", "generate-lockfile", "--offline"]);
        },
        &[
            r#"{"command":"cargo test -p extra","seconds":0.0,"build_seconds":0.0,"evidence":"apportioned"}"#,
        ],
    );
}

#[test]
fn editing_workspace_commands_checks_the_schedule() {
    let repo = fixture();
    let records = std::fs::read_to_string(repo.directory.path().join(FILE)).unwrap();
    repo.write(
        FILE,
        &records.lines().filter(|line| !line.contains(FMT)).collect::<Vec<_>>().join("\n"),
    );
    repo.write("loop/src/hourly.rs", "// workspace commands\n");
    repo.commit();
    check(
        &repo,
        |repo| {
            repo.write("loop/src/hourly.rs", &format!("const WORKSPACE: [&str; 1] = [{FMT:?}];\n"))
        },
        &[BARE_FMT],
    );
}

#[test]
fn unrelated_and_nested_copy_edits_read_no_timing_input() {
    let repo = fixture();
    repo.write(FILE, "{bad json}\n");
    repo.commit();
    let work = std::rc::Rc::new(crate::work::Work::default());
    let root = repo.directory.path();
    let tree = super::format::git(&repo, &["rev-parse", "HEAD^{tree}"]);
    let inputs = crate::tree::inventory_with(root, &tree, None, work.clone()).unwrap();
    let units = crate::units::Units::load(root, None).unwrap();
    for path in ["leaf/readme.md", "copied/notes/example.toml"] {
        #[cfg(debug_assertions)]
        let before = work.counts();
        assert!(crate::hourly::timings::refusals(&units, &inputs, &[path.into()], || panic!(
            "read base timings"
        ))
        .unwrap()
        .is_empty());
        #[cfg(debug_assertions)]
        assert_eq!(work.counts(), before, "{path} read the timing input");
    }
}

#[test]
fn distinct_jobs_cannot_share_a_reading() {
    let failures = revision_refusals(&fixture(), |repo| {
        repo.write(
            SECOND,
            "[[copy]]\ncheck = 'true # old'\nrequires = ['true']\ngate = false\npaths = ['leaf']\n",
        );
    });
    assert_eq!(failures.len(), 1, "{failures:?}");
    let failure = &failures[0];
    assert_eq!(failure.unit, "revision:hourly-timing");
    for text in ["share hourly timing identity", FIRST, "copied/second.toml#copy[0]", "true # old"]
    {
        assert!(failure.reason.contains(text), "{failure:?}");
    }
}

fn restore_measured_line(replacement: &str) {
    let repo = fixture();
    let records = std::fs::read_to_string(repo.directory.path().join(FILE)).unwrap();
    let provisional = OLD.replace('}', ",\"evidence\":\"apportioned\"}");
    let records = format!("{records}{provisional}\n");
    repo.write(FILE, &records);
    repo.commit();
    let failures = revision_refusals(&repo, |repo| {
        repo.write(FILE, &records.replacen(&format!("{OLD}\n"), replacement, 1));
    });
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert_eq!(failures[0].unit, "revision:hourly-timing");
    assert!(failures[0].reason.contains("restore base timing line 1"), "{failures:?}");
}

#[test]
fn a_provisional_line_cannot_replace_measured_evidence() {
    restore_measured_line("");
}

#[test]
fn a_candidate_cannot_edit_a_measured_line() {
    restore_measured_line(&format!("{}\n", OLD.replace("\"seconds\":1", "\"seconds\":2")));
}

#[test]
fn malformed_timings_print_a_reproducer_that_reads_them() {
    let repo = fixture();
    repo.write(FILE, "{bad json}\n");
    let mut options = repo.options();
    let verdict = crate::gate(&options);
    let failure = verdict.failures.iter().find(|f| f.reason.contains(FILE)).unwrap();
    let base = failure.command.strip_prefix("scripts/gate --base ").expect(&failure.command);
    options.base = base.into();
    let reproduced = crate::gate(&options);
    assert!(reproduced.failures.iter().any(|f| f.reason == failure.reason), "{reproduced:?}");
}

#[test]
fn losing_the_last_package_unit_needs_a_default_reading() {
    let repo = fixture();
    let records = std::fs::read_to_string(repo.directory.path().join(FILE)).unwrap();
    repo.write(
        FILE,
        &records
            .lines()
            .filter(|line| !line.contains("cargo test -p leaf"))
            .collect::<Vec<_>>()
            .join("\n"),
    );
    let declaration = std::fs::read_to_string(repo.directory.path().join(FIRST)).unwrap();
    repo.write(FIRST, &format!("{declaration}package = 'leaf'\n"));
    repo.commit();
    check(
        &repo,
        |repo| repo.command(&["git", "rm", FIRST]),
        &[
            r#"{"command":"cargo test -p leaf","seconds":0.0,"build_seconds":0.0,"evidence":"apportioned"}"#,
        ],
    );
}
