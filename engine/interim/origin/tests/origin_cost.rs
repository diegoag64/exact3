//! The origin slice's cost law (LLP 1177.010 W10), counted at 1,000 and 8,000 rows.
//!
//! Per committed edit of one point: one port edit, one use of the settled head, one window
//! read of at most the limit (the viewport's rows at the pitch and a 128-row lead, at most
//! 256), rows keyed at most the window, and the rebinding of one row's nodes for each
//! entering or changed row (one entering row: at most 8 nodes visited and 6 bindings
//! evaluated). The projection visits each presented and each incoming row once: at most
//! twice the limit (272 rows here). Each answer publishes its projection in one commit. A
//! quiet frame does no collection work and publishes nothing. The counts do not depend on
//! how many rows the origin holds.
mod support;
use exact_engine_api::*;
use exact_runner::runner::Draws;
use support::*;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
struct Reading {
    port_edits: usize,
    head_uses: usize,
    port_reads: usize,
    port_rows: usize,
    moved: (usize, usize, usize),
    projected: usize,
    publications: usize,
    rows_keyed: usize,
    answered: usize,
    nodes_visited: usize,
    bindings: usize,
    quiet: (usize, usize, usize),
}

/// The counts for Notes whose measured add is named.
fn reading(rows: usize, worker: Worker) -> (Reading, usize, std::time::Duration) {
    let named = once(
        &notes(true),
        "    write notes.add(",
        "    write added = notes.add(",
    );
    reading_of(&named, rows, worker)
}

/// The counts for `source`, whose add is named or not.
fn reading_of(source: &str, rows: usize, worker: Worker) -> (Reading, usize, std::time::Duration) {
    // Every draw is zero, so the added row sorts first and enters the mounted rows.
    let mut world = World::with_rows(source, Draws::Live(Box::new(|| [0; 16])), rows);
    world.open();
    world.serve();
    // The worker misbehaves from the edit on; the door refuses an over-long first window.
    world.worker = worker;
    let limit = world.engine.window_limit().unwrap();
    world.type_draft("first");
    let (before, reads, rows_read, edits) = (
        world.engine.counts(),
        world.port_reads,
        world.port_rows,
        world.port_edits,
    );
    let start = std::time::Instant::now();
    assert_eq!(world.press("add"), Verdict::Accepted);
    let served = world.serve();
    let elapsed = start.elapsed();
    let work = world.engine.runner().unwrap().last_instance_work();
    let after = world.engine.counts();
    let quiet = (world.port_reads + world.port_edits, world.engine.counts());
    assert_eq!(world.engine.run(), Verdict::Idle);
    world.present();
    let released = world.take();
    let reading = Reading {
        port_edits: world.port_edits - edits,
        head_uses: after.head_uses - before.head_uses,
        port_reads: world.port_reads - reads,
        port_rows: world.port_rows - rows_read,
        moved: (
            after.entering - before.entering,
            after.changed - before.changed,
            after.leaving - before.leaving,
        ),
        projected: after.projected - before.projected,
        publications: after.publications - before.publications,
        rows_keyed: work.rows_keyed,
        answered: served.iter().filter(|v| **v == Verdict::Accepted).count(),
        nodes_visited: work.nodes_visited,
        bindings: work.bindings_evaluated,
        quiet: (
            world.port_reads + world.port_edits - quiet.0,
            released,
            world.engine.counts().read_rows - quiet.1.read_rows
                + world.engine.counts().publications
                - quiet.1.publications,
        ),
    };
    (reading, limit, elapsed)
}

fn within_law(reading: &Reading, limit: usize) -> Result<(), String> {
    let checks = [
        (reading.port_edits == 1, "one port edit"),
        (reading.head_uses == 1, "one use of the settled head"),
        (reading.port_reads == 1, "one window read"),
        (reading.port_rows <= limit, "at most the limit read"),
        (
            reading.moved == (1, 0, 1),
            "one entering and one leaving row",
        ),
        (
            reading.projected <= 2 * limit,
            "the projection visits at most twice the window",
        ),
        (reading.publications == 2, "one publication per answer"),
        (reading.rows_keyed <= limit, "keys at most the window"),
        (
            reading.answered == 2,
            "the edit's and the window's answers accepted",
        ),
        (reading.nodes_visited <= 8, "one row's nodes visited"),
        (reading.bindings <= 6, "one row's bindings evaluated"),
        (reading.quiet == (0, 0, 0), "nothing on a quiet frame"),
    ];
    let failed: Vec<_> = checks
        .iter()
        .filter(|(ok, _)| !ok)
        .map(|(_, what)| *what)
        .collect();
    if failed.is_empty() {
        Ok(())
    } else {
        Err(format!("{failed:?} in {reading:?}"))
    }
}

#[test]
fn origin_named_edit_cost_is_bounded_at_two_sizes() {
    let mut readings = Vec::new();
    for rows in [1_000, 8_000] {
        let (reading, limit, elapsed) = reading(rows, Worker::Faithful);
        println!("named, {rows} rows: {reading:?}, limit {limit}, {elapsed:?}");
        assert_eq!(limit, 136);
        within_law(&reading, limit).unwrap();
        readings.push(reading);
    }
    assert_eq!(
        readings[0], readings[1],
        "the counts depend on the origin's size"
    );
}

#[test]
fn origin_unnamed_edit_cost_is_bounded_at_two_sizes() {
    let mut readings = Vec::new();
    for rows in [1_000, 8_000] {
        let (reading, limit, elapsed) = reading_of(&notes(false), rows, Worker::Faithful);
        println!("unnamed, {rows} rows: {reading:?}, limit {limit}, {elapsed:?}");
        assert_eq!(limit, 136);
        within_law(&reading, limit).unwrap();
        readings.push(reading);
    }
    assert_eq!(
        readings[0], readings[1],
        "the counts depend on the origin's size"
    );
}

#[test]
fn the_cost_law_refuses_a_worker_that_reads_twice() {
    let (reading, limit, _) = reading(1_000, Worker::ReadsTwice);
    let refused = within_law(&reading, limit).unwrap_err();
    assert!(refused.contains("one window read"), "{refused}");
}

#[test]
fn the_cost_law_refuses_a_worker_that_reads_everything() {
    let (reading, limit, _) = reading(1_000, Worker::ReadsAll);
    let refused = within_law(&reading, limit).unwrap_err();
    assert!(refused.contains("at most the limit read"), "{refused}");
}
