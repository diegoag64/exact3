use super::format::{revision_refusals, revision_refusals_with_work};
use crate::hourly::apple_trace::Observation;
use crate::tests::Repo;
use crate::work::Work;
use serde_json::json;
use std::rc::Rc;

const FILE: &str = "loop/src/hourly/apple-trace.json";
const REFRESH: &str = "scripts/hourly refresh-apple-trace";

fn path(id: &str) -> String {
    format!("loop/tables/units/{id}.toml")
}

fn unit(repo: &Repo, id: &str, command: &str) {
    repo.write(&path(id), &format!("check = {command:?}\ngate = false\npaths = ['leaf']\n"));
}

fn trace(repo: &Repo, rows: &[(&str, &str)]) {
    let rows: Vec<_> = rows
        .iter()
        .map(|(id, command)| {
            let mut row: Observation = serde_json::from_value(json!({
                "id": id, "command": command, "writes": []
            }))
            .unwrap();
            row.recording = row.recording();
            row
        })
        .collect();
    repo.write(FILE, &serde_json::to_string(&rows).unwrap());
}

fn fixture() -> Repo {
    let repo = Repo::new();
    unit(&repo, "apple-first", "true # first");
    unit(&repo, "apple-second", "true # second");
    trace(&repo, &[("apple-first", "true # first"), ("apple-second", "true # second")]);
    repo.commit();
    repo
}

fn stale_commands(ids: &[&str]) {
    let repo = fixture();
    let failures = revision_refusals(&repo, |repo| {
        for id in ids {
            unit(repo, id, &format!("false # {id}"));
        }
    });
    assert_eq!(failures.len(), ids.len(), "{failures:?}");
    for id in ids {
        let fix = format!("{REFRESH} {id}");
        assert!(
            failures.iter().any(|f| {
                f.unit == "revision:apple-trace" && f.reason.contains(id) && f.reason.contains(&fix)
            }),
            "{failures:?}"
        );
    }
}

#[test]
fn one_stale_command_names_the_row_and_its_refresh() {
    stale_commands(&["apple-first"]);
}

#[test]
fn two_stale_commands_name_both_rows_and_their_refreshes() {
    stale_commands(&["apple-first", "apple-second"]);
}

#[test]
fn a_changed_copy_row_names_its_full_id_and_runnable_refresh() {
    let repo = Repo::new();
    let file = "copied/trace-fixture.toml";
    let id = "copied/trace-fixture.toml#copy[0]";
    let declaration =
        |check| format!("[[copy]]\ncheck = {check:?}\ngate = false\npaths = ['leaf']\n");
    repo.write(file, &declaration("true # copied check"));
    trace(&repo, &[(id, "true # copied check")]);
    repo.commit();

    let failures = revision_refusals(&repo, |repo| {
        repo.write(file, &declaration("false # changed copied check"));
    });
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert_eq!(failures[0].unit, "revision:apple-trace");
    let (diagnostic, refresh) = failures[0].reason.rsplit_once("; run ").unwrap();
    assert!(diagnostic.contains(id), "{diagnostic}");
    assert_eq!(shlex::split(refresh).unwrap(), ["scripts/hourly", "refresh-apple-trace", id]);
}

#[test]
fn changed_command_requires_a_recording_or_a_provisional_entry() {
    let check = |replacement: Option<&str>, provisional: bool| {
        revision_refusals(&fixture(), |repo| {
            unit(repo, "apple-first", "false # changed");
            let mut rows: serde_json::Value =
                serde_json::from_slice(&std::fs::read(repo.directory.path().join(FILE)).unwrap())
                    .unwrap();
            if let Some(command) = replacement {
                rows[0]["command"] = json!(command);
            }
            if provisional {
                rows[0]["provisional"] = json!(true);
            }
            repo.write(FILE, &rows.to_string());
        })
    };
    let failures = check(Some("false # changed"), false);
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert!(failures[0].reason.contains(&format!("{REFRESH} apple-first")), "{failures:?}");
    assert!(check(None, true).is_empty(), "a provisional row may land");
}

#[test]
fn changing_any_preparation_stales_the_recorded_identity() {
    let id = "apple-first";
    let declaration =
        "check = 'true # first'\ngate = false\npaths = ['leaf']\nbuilds = 'fixture'\n";
    let missed: Vec<_> = [
        ("prepare", "true # preparation"),
        ("build_prepare", "true # preparation"),
        ("tool_build", "cargo build -p leaf"),
    ]
    .into_iter()
    .filter_map(|(field, preparation)| {
        let failures = revision_refusals(&fixture(), |repo| {
            repo.write(&path(id), &format!("{declaration}{field} = {preparation:?}\n"));
        });
        (!failures.iter().any(|f| {
            f.unit == "revision:apple-trace" && f.reason.contains(&format!("{REFRESH} {id}"))
        }))
        .then_some(field)
    })
    .collect();
    assert!(missed.is_empty(), "missing trace refusals for {missed:?}");
}

#[test]
fn refreshed_entries_pass_and_rows_without_a_trace_are_allowed() {
    let repo = fixture();
    let work = Rc::new(Work::default());
    let failures = revision_refusals_with_work(
        &repo,
        |repo| {
            unit(repo, "apple-first", "false # refreshed");
            unit(repo, "apple-new", "true # new");
            trace(repo, &[("apple-first", "false # refreshed"), ("apple-second", "true # second")]);
        },
        work.clone(),
    );
    assert!(failures.is_empty(), "{failures:?}");
    assert_eq!((work.counts().apple_trace_files, work.counts().apple_trace_rows), (2, 4));
}

#[test]
fn an_unrelated_landing_skips_even_a_malformed_trace() {
    let repo = fixture();
    repo.write(FILE, "malformed");
    repo.commit();
    let work = Rc::new(Work::default());
    let failures = revision_refusals_with_work(
        &repo,
        |repo| {
            repo.write("leaf/label.txt", "unrelated");
        },
        work.clone(),
    );
    assert!(failures.is_empty(), "{failures:?}");
    assert_eq!((work.counts().apple_trace_files, work.counts().apple_trace_rows), (0, 0));
}

#[test]
fn removing_a_unit_retires_its_trace_but_dropping_a_live_entry_is_refused() {
    let repo = fixture();
    let work = Rc::new(Work::default());
    let failures = revision_refusals_with_work(
        &repo,
        |repo| {
            repo.command(&["git", "rm", &path("apple-first")]);
            trace(repo, &[("apple-second", "true # second")]);
        },
        work.clone(),
    );
    assert!(failures.is_empty(), "{failures:?}");
    assert_eq!((work.counts().apple_trace_files, work.counts().apple_trace_rows), (2, 3));
    let failures = revision_refusals(&repo, |repo| trace(repo, &[]));
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert!(failures[0].reason.contains(&format!("{REFRESH} apple-second")), "{failures:?}");
}

#[test]
fn command_keyed_base_traces_can_gain_ids_once() {
    let repo = Repo::new();
    unit(&repo, "apple-first", "true # first");
    unit(&repo, "apple-second", "true # second");
    let legacy = json!([
        {"command": "true # first", "writes": []},
        {"command": "true # second", "writes": []},
    ]);
    repo.write(FILE, &legacy.to_string());
    repo.commit();
    let failures = revision_refusals(&repo, |repo| {
        trace(repo, &[("apple-first", "true # first"), ("apple-second", "true # second")]);
    });
    assert!(failures.is_empty(), "{failures:?}");

    let failures = revision_refusals(&repo, |repo| repo.write(FILE, &legacy.to_string()));
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert!(failures[0].reason.contains("missing id"), "{failures:?}");
}

#[test]
fn renaming_a_unit_requires_moving_its_trace() {
    let rename = |repo: &Repo| {
        repo.command(&["git", "mv", &path("apple-first"), &path("apple-renamed")]);
    };
    let findings: Vec<_> = [false, true]
        .into_iter()
        .map(|delete_old| {
            revision_refusals(&fixture(), |repo| {
                rename(repo);
                if delete_old {
                    trace(repo, &[("apple-second", "true # second")]);
                }
            })
        })
        .collect();
    for failures in &findings {
        assert_eq!(failures.len(), 1, "{findings:?}");
        assert!(
            failures[0].reason.contains("apple-first")
                && failures[0].reason.contains(&format!("{REFRESH} apple-renamed")),
            "{failures:?}"
        );
    }
    let failures = revision_refusals(&fixture(), |repo| {
        rename(repo);
        trace(repo, &[("apple-renamed", "true # first"), ("apple-second", "true # second")]);
    });
    assert!(failures.is_empty(), "{failures:?}");

    let failures = revision_refusals(&fixture(), |repo| {
        rename(repo);
        unit(repo, "apple-renamed", "true # changed");
    });
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert!(failures[0].reason.contains("apple-first: no hourly unit of the Mac"), "{failures:?}");
}

#[test]
fn trace_audit_bounds_decoding_and_rename_visits() {
    for size in [8, 64] {
        for seed in [false, true] {
            let repo = Repo::new();
            let ids: Vec<_> = (0..size).map(|i| format!("apple-{i}")).collect();
            let commands: Vec<_> = ids.iter().map(|id| format!("true # {id}")).collect();
            let rows: Vec<_> = ids
                .iter()
                .zip(&commands)
                .map(|(id, command)| (id.as_str(), command.as_str()))
                .collect();
            for (id, command) in &rows {
                unit(&repo, id, command);
            }
            trace(&repo, &rows);
            repo.commit();
            let mut work = Work::default();
            work.seed_apple_trace_scans = seed;
            let work = Rc::new(work);
            let start = std::time::Instant::now();
            let failures = revision_refusals_with_work(
                &repo,
                |repo| {
                    repo.command(&["git", "mv", &path(&ids[0]), &path("apple-renamed")]);
                },
                work.clone(),
            );
            assert_eq!(failures.len(), 1, "{failures:?}");
            assert!(failures[0].reason.contains(&format!("{REFRESH} apple-renamed")));
            let counts = work.counts();
            assert_eq!((counts.apple_trace_files, counts.apple_trace_rows), (1, size));
            let visits = counts.apple_trace_rename_visits;
            let within_bound = visits <= size + 1;
            assert_eq!(within_bound, !seed, "{size} rows, {visits} rename visits, seed={seed}");
            eprintln!(
                "Apple trace audit: files=1 rows={size} rename visits={visits} seed={seed} fixture wall={:?}",
                start.elapsed(),
            );
        }
    }
}
