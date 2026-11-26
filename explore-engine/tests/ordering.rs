#[path = "ordering/engine.rs"]
mod engine;
#[path = "ordering/model.rs"]
mod model;

use Step::{Deliver, Drive, Post, ReadQueue, ReplayFirst, Resize, Show};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fixture {
    Timer,
    Reply,
    Resize,
    Polls,
    Tied,
    Clockless,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Show(u32),
    Post(u32, &'static str, bool),
    Deliver(u32),
    Resize(u32),
    Drive(u32),
    ReadQueue,
    ReplayFirst,
}

struct Schedule {
    name: &'static str,
    fixture: Fixture,
    steps: &'static [Step],
}

const SCHEDULES: &[Schedule] = &[
    Schedule {
        name: "two-posts-around-timer",
        fixture: Fixture::Timer,
        steps: &[Post(1, "first", false), Post(6, "second", false), Drive(10)],
    },
    Schedule {
        name: "reply-opens-change",
        fixture: Fixture::Reply,
        steps: &[Post(1, "first", false), Deliver(5), Drive(5)],
    },
    Schedule {
        name: "resize-opens-change",
        fixture: Fixture::Resize,
        steps: &[Resize(5), Post(5, "first", false), Drive(5)],
    },
    Schedule {
        name: "polls-straddle-post",
        fixture: Fixture::Polls,
        steps: &[Post(5, "first", false), Drive(10)],
    },
    Schedule {
        name: "shown-time-precedes-timer",
        fixture: Fixture::Timer,
        steps: &[Show(1), Post(6, "first", true), Drive(10)],
    },
    Schedule {
        name: "same-deadline-first-prefix",
        fixture: Fixture::Tied,
        steps: &[Drive(5), ReplayFirst],
    },
    Schedule {
        name: "queue-read-between-post-and-run",
        fixture: Fixture::Timer,
        steps: &[Post(1, "first", false), ReadQueue, Drive(10)],
    },
    Schedule {
        name: "two-clockless-posts",
        fixture: Fixture::Clockless,
        steps: &[Post(1, "first", false), Post(6, "second", false), Drive(10)],
    },
];

type Trace = Vec<String>;

fn mark(slot: &str, value: impl std::fmt::Display) -> String {
    format!("{slot}={value}")
}

fn result(input: &str, verdict: impl std::fmt::Debug) -> String {
    format!("{input}:{verdict:?}")
}

fn trace_diff(want: &Trace, got: &Trace) -> Option<String> {
    (want != got).then(|| {
        let index = want.iter().zip(got).take_while(|(a, b)| a == b).count();
        format!(
            "record {index}: expected {:?}, got {:?}",
            want.get(index),
            got.get(index)
        )
    })
}

fn rows<'a>(table: &'a toml::Value, kind: &str) -> BTreeMap<&'a str, &'a toml::Value> {
    let mut rows = BTreeMap::new();
    for row in table[kind].as_array().expect("declared trace table") {
        let name = row["schedule"].as_str().expect("schedule name");
        assert!(
            rows.insert(name, row).is_none(),
            "duplicate {kind} schedule {name}"
        );
    }
    rows
}

fn read_trace(row: &toml::Value, column: &str) -> Trace {
    row[column]
        .as_array()
        .expect("declared trace column")
        .iter()
        .map(|line| line.as_str().expect("trace record").to_owned())
        .collect()
}

fn findings() -> toml::Value {
    include_str!("../findings.toml").parse().unwrap()
}

#[test]
fn ordering_schedules_match_their_recorded_traces() {
    let table = findings();
    let mut rows = rows(&table, "ordering");
    let mut failures = Vec::new();
    for schedule in SCHEDULES {
        let Some(row) = rows.remove(schedule.name) else {
            failures.push(format!("{}: no recorded schedule", schedule.name));
            continue;
        };
        let actual = engine::observe(schedule);
        let decided = model::decided(schedule);
        let agenda = read_trace(row, "agenda");
        let host = read_trace(row, "host_call");
        println!(
            "{}\n  engine: {actual:?}\n  one agenda: {agenda:?}\n  host-call order: {host:?}\n  decided: {decided:?}",
            schedule.name
        );
        if let Err(error) = check_decided(row, &decided) {
            failures.push(format!("{}: {error}", schedule.name));
        }
        if let Err(error) = check_awaited(&actual, &decided, row.get("awaited")) {
            failures.push(format!("{}: {error}", schedule.name));
        }
    }
    failures.extend(rows.keys().map(|name| format!("{name}: unknown schedule")));
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn probes_match_the_recorded_engine_behavior() {
    type OrderingProbe = (&'static str, fn() -> Trace);

    let table = findings();
    let mut rows = rows(&table, "ordering_probe");
    let mut failures = Vec::new();
    let probes: [OrderingProbe; 2] = [
        ("resize-while-ack-is-held", engine::resize_while_ack_is_held),
        (
            "reply-after-retiring-press-is-posted",
            engine::reply_after_retiring_press_is_posted,
        ),
    ];
    for (name, observe) in probes {
        let observed = observe();
        println!("{name}\n  engine: {observed:?}");
        let Some(row) = rows.remove(name) else {
            failures.push(format!("{name}: no recorded probe"));
            continue;
        };
        if let Some(diff) = trace_diff(&read_trace(row, "trace"), &observed) {
            failures.push(format!("{name}: changed probe trace: {diff}"));
        }
    }
    failures.extend(rows.keys().map(|name| format!("{name}: unknown probe")));
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn check_decided(row: &toml::Value, decided: &Trace) -> Result<(), String> {
    match trace_diff(&read_trace(row, "decided"), decided) {
        Some(diff) => Err(format!("changed decided trace: {diff}")),
        None => Ok(()),
    }
}

fn check_awaited(
    actual: &Trace,
    decided: &Trace,
    awaited: Option<&toml::Value>,
) -> Result<(), String> {
    match (trace_diff(decided, actual), awaited) {
        (Some(diff), None) => Err(format!("undeclared decided disagreement: {diff}")),
        (None, Some(_)) => Err("closed decided disagreement: remove its awaited entry".into()),
        (Some(_), Some(entry)) => {
            if entry["reason"]
                .as_str()
                .is_none_or(|reason| reason.trim().is_empty())
            {
                return Err("explain the awaited disagreement".into());
            }
            match trace_diff(&read_trace(entry, "trace"), actual) {
                Some(diff) => Err(format!("changed awaited trace: {diff}")),
                None => Ok(()),
            }
        }
        (None, None) => Ok(()),
    }
}

#[test]
fn undeclared_closed_and_changed_disagreements_are_refused() {
    let table = findings();
    let rows = rows(&table, "ordering");
    let schedule = &SCHEDULES[0];
    let row = rows[schedule.name];
    let decided = model::decided(schedule);
    let mut actual = decided.clone();
    actual[5] = mark("firstAt", 10);
    let awaited = toml::Value::Table(toml::Table::from_iter([
        ("reason".into(), "the press reads the live sample".into()),
        (
            "trace".into(),
            toml::Value::Array(actual.iter().cloned().map(toml::Value::String).collect()),
        ),
    ]));
    let missing = check_awaited(&actual, &decided, None).unwrap_err();
    assert_eq!(
        missing,
        "undeclared decided disagreement: record 5: expected Some(\"firstAt=1\"), got Some(\"firstAt=10\")"
    );
    println!("removed finding for {} refused: {missing}", schedule.name);

    let closed = check_awaited(&decided, &decided, Some(&awaited)).unwrap_err();
    assert_eq!(
        closed,
        "closed decided disagreement: remove its awaited entry"
    );
    println!("closed finding for {} refused: {closed}", schedule.name);

    let changed =
        check_awaited(&read_trace(row, "host_call"), &decided, Some(&awaited)).unwrap_err();
    assert_eq!(
        changed,
        "changed awaited trace: record 5: expected Some(\"firstAt=10\"), got Some(\"timerAt=10\")"
    );
    println!("changed finding for {} refused: {changed}", schedule.name);
}

#[test]
fn earlier_rules_are_refused_as_the_decided_trace() {
    let table = findings();
    let rows = rows(&table, "ordering");
    for (schedule, old_rule, record) in [
        ("two-posts-around-timer", "agenda", 5),
        ("two-posts-around-timer", "host_call", 5),
        ("reply-opens-change", "agenda", 3),
        ("polls-straddle-post", "host_call", 3),
        ("shown-time-precedes-timer", "agenda", 4),
        ("queue-read-between-post-and-run", "host_call", 5),
    ] {
        let row = rows[schedule];
        let error = check_decided(row, &read_trace(row, old_rule)).unwrap_err();
        assert!(
            error.starts_with(&format!("changed decided trace: record {record}:")),
            "{schedule}: {error}"
        );
        println!("{schedule} with {old_rule} refused: {error}");
    }
}

#[test]
fn a_resize_change_after_equal_ingress_is_refused() {
    let table = findings();
    let rows = rows(&table, "ordering");
    let row = rows["resize-opens-change"];
    let mut seed = read_trace(row, "decided");
    let change = seed.remove(5);
    assert_eq!(change, "changeAt=5");
    seed.insert(8, change);
    let error = check_decided(row, &seed).unwrap_err();
    assert_eq!(
        error,
        "changed decided trace: record 5: expected Some(\"changeAt=5\"), got Some(\"firstAt=5\")"
    );
    println!("equal-ingress press ahead of resize change refused: {error}");
}
