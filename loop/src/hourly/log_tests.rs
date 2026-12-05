use super::{commands_for, dispatch, record_run, Dispatch, Platform, Record, Units};
use crate::tests::Repo;
use serde_json::Value;
use std::{fs, path::PathBuf, time::Duration};

fn record(repo: &Repo) -> (Record, PathBuf, Value) {
    let root = repo.directory.path().canonicalize().unwrap();
    let units = Units::load(&root, None).unwrap();
    let commands = commands_for(&units, Platform::Macos)
        .into_iter()
        .filter(|command| command.units.iter().any(|id| id.starts_with("row-")))
        .collect();
    let (record, path) = record_run(
        &root,
        &repo.cache.path().join("hourly"),
        &units,
        super::subset::Selection::full(commands),
        (2, 1),
        |root, units, commands, start, class| {
            let mut layout = Dispatch::new(root, units, commands);
            for (command, limits) in commands.iter().zip(&mut layout.limits) {
                if command.command.ends_with("# deadline fixture") {
                    limits.run = Duration::from_secs(1);
                }
            }
            dispatch(root, units, commands, start, (2, 1), class, layout)
        },
    )
    .unwrap();
    let json = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    (record, path, json)
}

fn row<'a>(json: &'a Value, unit: &str) -> &'a Value {
    json["commands"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["units"].as_array().unwrap().iter().any(|id| id == unit))
        .unwrap()
}

#[test]
fn hourly_log_keeps_early_output_and_names_the_first_unit() {
    let repo = Repo::new();
    let failure = "comparison refused at fixture line 3";
    let rest = "later case passed\n".repeat(600);
    let command = format!(
        "---\ncheck = \"printf '%s\\\\n' '{failure}' >&2; cat fixture.log; exit 1\"\ngate = false\n"
    );
    repo.write("fixture.log", &rest);
    repo.write_units(&format!("{command}package = 'leaf'\n{command}package = 'app'\n"));
    repo.commit();
    let (record, path, json) = record(&repo);
    let row = row(&json, "row-000");
    assert_eq!(row["status"], "failed");
    assert_eq!(row["units"], serde_json::json!(["row-000", "row-001"]));
    assert!(!row["log_tail"].as_str().unwrap().contains(failure));
    let relative = format!("{}/row-000.log", record.revision);
    assert_eq!(row["log_file"], relative);
    let directory = path.with_extension("");
    assert_eq!(
        fs::read_to_string(directory.join("row-000.log")).unwrap(),
        format!("{failure}\n{rest}")
    );
    assert!(!directory.join("row-001.log").exists());
}

#[test]
fn hourly_log_is_absent_for_passed_skipped_and_awaited_rows() {
    let repo = Repo::new();
    repo.write_units(
        r#"
---
check = 'if test -f target/fail-once; then echo failing; exit 1; fi; echo passing'
gate = false
paths = ['leaf']
---
check = 'echo skipping; exit 75'
gate = false
paths = ['leaf']
unavailable_exit = 75
---
check = 'echo waiting; exit 1'
gate = false
paths = ['leaf']
awaited = { reason = 'fixture', until = 'the fix' }
"#,
    );
    repo.commit();
    let flag = repo.directory.path().join("target/fail-once");
    fs::create_dir_all(flag.parent().unwrap()).unwrap();
    fs::write(&flag, "").unwrap();
    let (_, failed, _) = record(&repo);
    assert!(failed.with_extension("").join("row-000.log").is_file());
    fs::remove_file(flag).unwrap();
    let (_, path, json) = record(&repo);
    assert_eq!(failed, path);
    for (id, status) in [("row-000", "passed"), ("row-001", "skipped"), ("row-002", "awaited")] {
        let row = row(&json, id);
        assert_eq!(row["status"], status);
        assert!(row.get("log_file").is_none(), "{status}: {row}");
        assert!(!path.with_extension("").join(format!("{id}.log")).exists());
    }
}

#[test]
fn hourly_log_survives_the_deadline() {
    let repo = Repo::new();
    repo.write_units(
        "---\ncheck = 'echo before deadline >&2; exec sleep 60 # deadline fixture'\ngate = false\npaths = ['leaf']\n",
    );
    repo.commit();
    let (record, path, json) = record(&repo);
    let row = row(&json, "row-000");
    assert_eq!(row["status"], "timed-out");
    assert_eq!(row["timeout"]["phase"], "run");
    assert_eq!(row["log_tail"], "before deadline\n");
    assert_eq!(row["log_file"], format!("{}/row-000.log", record.revision));
    assert_eq!(
        fs::read_to_string(path.with_extension("").join("row-000.log")).unwrap(),
        "before deadline\n"
    );
}

#[test]
fn hourly_log_keeps_output_from_failed_preparation() {
    let repo = Repo::new();
    let log =
        format!("comparison refused during preparation\n{}", "later case passed\n".repeat(600));
    repo.write("fixture.log", &log);
    repo.write_units(
        r#"
---
check = 'touch target/unexpected'
build_prepare = 'cat fixture.log; exit 7'
builds = 'The fixture has a separate preparation step.'
gate = false
paths = ['leaf']
"#,
    );
    repo.commit();
    let (record, path, json) = record(&repo);
    let row = row(&json, "row-000");
    assert_eq!(row["status"], "failed");
    assert_eq!(row["exit_code"], 7);
    assert!(row["log_tail"].as_str().unwrap().starts_with("build-prepare: "));
    assert_eq!(row["log_file"], format!("{}/row-000.log", record.revision));
    assert_eq!(fs::read_to_string(path.with_extension("").join("row-000.log")).unwrap(), log);
    assert!(!repo.directory.path().join("target/unexpected").exists());
}

const FAILED_ROW: &str = "---\ncheck = 'cat fixture.log; exit 1'\ngate = false\npaths = ['leaf']\n";

#[test]
fn hourly_log_keeps_both_ends_within_sixteen_mib() {
    const MIB: usize = 1024 * 1024;
    let repo = Repo::new();
    let fixture = format!("{}{}{}", "h".repeat(4 * MIB), "d".repeat(10), "t".repeat(12 * MIB));
    repo.write("fixture.log", &fixture);
    repo.write_units(FAILED_ROW);
    repo.commit();
    let (_, path, _) = record(&repo);
    let saved = fs::read_to_string(path.with_extension("").join("row-000.log")).unwrap();
    assert_eq!(saved.len(), 16 * MIB);
    assert_eq!(&saved[..4 * MIB], &fixture[..4 * MIB]);
    let (notice, end) = saved[4 * MIB + 1..].split_once('\n').unwrap();
    let dropped = fixture.len() - 4 * MIB - end.len();
    assert!(notice.contains(&format!("{dropped} bytes dropped")), "{notice}");
    assert_eq!(end, &fixture[fixture.len() - end.len()..]);
    println!(
        "{} input bytes, {} retained bytes, {dropped} dropped bytes",
        fixture.len(),
        saved.len()
    );
}

#[test]
fn hourly_log_prunes_only_directories_of_records_older_than_the_newest_eight() {
    let repo = Repo::new();
    repo.write("fixture.log", "fixture failure\n");
    repo.write_units(FAILED_ROW);
    let directory = repo.cache.path().join("hourly");
    let orphan = directory.join("a".repeat(40));
    let foreign = directory.join("b".repeat(40));
    for path in [&orphan, &foreign] {
        fs::create_dir_all(path).unwrap();
        fs::write(path.join("foreign.log"), "keep this").unwrap();
    }
    fs::write(foreign.with_extension("json"), "{}").unwrap();
    let mut records = Vec::new();
    for i in 0..9 {
        repo.write("revision.txt", &i.to_string());
        repo.commit();
        records.push(record(&repo).1);
        if i < 8 {
            assert!(records[0].with_extension("").join("row-000.log").is_file());
        }
    }
    assert!(records[0].is_file());
    assert!(!records[0].with_extension("").exists());
    for path in &records[1..] {
        assert!(path.with_extension("").join("row-000.log").is_file(), "{}", path.display());
    }
    assert!(orphan.join("foreign.log").is_file());
    assert!(foreign.join("foreign.log").is_file());
}
