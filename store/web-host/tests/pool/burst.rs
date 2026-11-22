//! A burst over a store at rest, counted in two units (LLP 1172.026.004 §5): the
//! worker's own calls between two replies, and the file flushes inside them. A call
//! that flushes a file costs a phone several calls that do not, so a count of calls
//! alone does not bound a wait there. The hourly checks print both counts and assert
//! nothing of the pace; the check that the count is whole is in every build.
use super::even::{arrivals, at, filled, Burst, Clock, Mix, Reading, Worker};
use super::pace::{Call, Shape};
use crate::debt::Seed;
use exact_store_api::Durability;
use std::collections::BTreeMap;

/// The gaps between the replies of one reading, each as the worker's calls in it.
pub(super) fn gaps(reading: &Reading) -> Vec<&[Call]> {
    let ends = reading.cuts.iter().skip(1).copied();
    let ends =
        ends.chain((reading.cuts.len() == reading.inside.len()).then_some(reading.trace.len()));
    reading
        .cuts
        .iter()
        .zip(ends)
        .map(|(from, to)| &reading.trace[*from..to])
        .collect()
}

/// The file flushes of a gap's calls, and the calls among them that flushed.
pub(super) fn flushes(gap: &[Call]) -> (u64, u64) {
    let flushed = gap.iter().map(Call::flushed);
    (
        flushed.clone().sum(),
        flushed.filter(|flushes| *flushes != 0).count() as u64,
    )
}

pub(super) fn spread(sorted: &[u64]) -> String {
    format!(
        "{} / {} / {} / {}",
        at(sorted, 50),
        at(sorted, 95),
        at(sorted, 99),
        at(sorted, 100)
    )
}

fn sorted(mut counts: Vec<u64>) -> Vec<u64> {
    counts.sort_unstable();
    counts
}

/// The calls of a gap that flushed, in order: what each published, and its flushes of
/// a slot, of a log or a run, and of its pool step, with the calls between them counted.
fn written(gap: &[Call]) -> String {
    let (mut line, mut quiet) = (String::new(), 0);
    for call in gap {
        if call.flushed() == 0 {
            quiet += 1;
            continue;
        }
        let [slot, file, step] = call.flushes;
        line += &format!("{quiet}. {}{slot}{file}{step} ", call.what);
        quiet = 0;
    }
    format!("{line}{quiet}.")
}

/// The jobs whose flushes fall in one gap: the calls that flushed, as what each
/// published, a run's own flush `r` and a pool step alone `s`.
fn jobs(gap: &[Call]) -> String {
    let name = |call: &Call| match (call.what, call.flushes) {
        ('-', [_, 0, _]) => 's',
        ('-', _) => 'r',
        (what, _) => what,
    };
    let flushed = gap.iter().filter(|call| call.flushed() != 0);
    flushed.map(name).collect()
}

/// One reading's two distributions, and where its flushes cluster.
pub(super) fn print(name: &str, reading: &Reading) {
    let gaps = gaps(reading);
    let calls = sorted(gaps.iter().map(|gap| gap.len() as u64).collect());
    let counted: Vec<_> = gaps.iter().map(|gap| flushes(gap)).collect();
    let flushed = sorted(counted.iter().map(|count| count.0).collect());
    let flushing = sorted(counted.iter().map(|count| count.1).collect());
    let inside = sorted(reading.inside.clone());
    println!(
        "| {name} | {} | {} | calls {} | file flushes {} | calls that flush {} | flushes inside the commit {} | sum {} calls, {} flushes | refused {} | written {}.{:02} | rest {} calls |",
        reading.rows,
        gaps.len(),
        spread(&calls),
        spread(&flushed),
        spread(&flushing),
        spread(&inside),
        calls.iter().sum::<u64>(),
        flushed.iter().sum::<u64>(),
        reading.refused,
        reading.written / 100,
        reading.written % 100,
        reading.settle,
    );
    let most = at(&flushed, 100);
    let mut clusters = BTreeMap::<(u64, String), (u64, String)>::new();
    for (gap, count) in gaps.iter().zip(&counted) {
        if count.0 + 1 >= most.max(3) {
            let cluster = clusters.entry((count.0, jobs(gap))).or_default();
            (cluster.0, cluster.1) = (cluster.0 + 1, written(gap));
        }
    }
    for ((flushes, jobs), (gaps, example)) in clusters.iter().rev().take(6) {
        println!("    {flushes} flushes in one gap, {gaps} gaps, jobs {jobs}: {example}");
    }
}

/// Which rows a burst's batches write: new ones, rows the store holds at a scattered
/// place, or rows it holds in the order they were written.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Over {
    New,
    Scattered,
    InOrder,
}

impl Over {
    /// The first row of the batch that is counted on to `next`, over a store of `rows`.
    pub(super) fn from(self, next: u64, rows: u64) -> u64 {
        match self {
            Over::New => next,
            Over::Scattered => (next / 100 * 7919) % (rows / 100) * 100,
            Over::InOrder => (next - rows) % (rows - 200),
        }
    }
}

/// A burst of `batches` strict batches of 100 rows of the marks over `burst`, each of
/// the rows `over` says, counted on from `next`, and the rest behind it.
pub(super) fn burst(
    burst: &mut Burst,
    rows: u64,
    next: &mut u64,
    over: Over,
    batches: u64,
) -> Reading {
    let pace = burst.store.store.written();
    let before = pace.added + pace.maintained;
    burst.store.trace = Some(Vec::new());
    (burst.reading, burst.logical) = (Reading::default(), 0);
    for _ in 0..batches {
        burst.commit(
            Shape::Marks,
            over.from(*next, rows),
            100,
            Durability::Strict,
        );
        *next += 100;
    }
    let pace = burst.store.store.written();
    let written = (pace.added + pace.maintained - before) * 100 / burst.logical;
    let held = [rows, *next][usize::from(over == Over::New)];
    Reading {
        written,
        ..burst.rest(held)
    }
}

/// `times` bursts in turn over a store of `rows` rows filled and left at rest, under
/// `seed`.
pub(super) fn bursts(seed: Seed, rows: u64, over: Over, times: u64) -> Vec<Reading> {
    let mut store = filled(seed, rows);
    let mut next = rows;
    (0..times)
        .map(|_| burst(&mut store, rows, &mut next, over, 300))
        .collect()
}

fn printed(seed: Seed, rows: u64) {
    for over in [Over::New, Over::Scattered, Over::InOrder] {
        let began = std::time::Instant::now();
        let name = format!("{seed:?}, rows {over:?}");
        for (turn, reading) in bursts(seed, rows, over, 3).iter().enumerate() {
            print(&format!("{name}, burst {turn}"), reading);
        }
        println!("{name} at {rows} rows in {:?}", began.elapsed());
    }
}

fn sustained(seed: Seed, rows: u64, clock: Clock) {
    let reading = arrivals(seed, Worker::Sound, rows, 90, clock, Mix::Marks);
    print(
        &format!("{seed:?}, the sustained arrival, {} µs a call", clock.call),
        &reading,
    );
    println!(
        "    commits behind more than one call: {}, of up to {} calls",
        reading.lumps,
        reading.lumped.iter().map(|lump| lump.1).max().unwrap_or(0)
    );
}

#[test]
#[ignore = "hourly: prints the calls and the file flushes of a burst at 64,000 rows"]
fn hourly_prints_a_bursts_calls_and_flushes_at_64_000_rows() {
    printed(Seed::Sound, 64_000);
    sustained(Seed::Sound, 64_000, super::even::CLOCK);
}

#[test]
#[ignore = "hourly: prints the calls and the file flushes of a burst at 512,000 rows"]
fn hourly_prints_a_bursts_calls_and_flushes_at_512_000_rows() {
    printed(Seed::Sound, 512_000);
    sustained(Seed::Sound, 512_000, super::even::CLOCK);
}

#[test]
#[ignore = "hourly: prints the calls and the file flushes of a burst at 1,000,000 rows"]
fn hourly_prints_a_bursts_calls_and_flushes_at_1_000_000_rows() {
    printed(Seed::Sound, 1_000_000);
}

/// The instrument's own check (W1), over a fill of 4,000 rows, a burst of 100 batches
/// and its rest. The flushes it counts, in the worker's calls and inside the commits,
/// are all the flushes the file layer was asked for; the gaps, the rest and the call
/// that ends it hold every call once; each call it names a flush's publication is one that left the logs
/// holding less; and every strict commit flushed its log. A count that leaves out the
/// pool steps' flushes, the seed, is short of the file layer's.
#[test]
fn seeded_count_without_the_pool_steps_is_refused_by_the_file_layers_flushes() {
    let mut store = filled(Seed::Sound, 4_000);
    let (before, published) = (store.store.flushed(), store.store.flushes);
    let reading = burst(&mut store, 4_000, &mut 4_000, Over::New, 100);
    let after = store.store.flushed();
    let files = after[0] + after[1] - before[0] - before[1];
    let inside = reading.inside.iter().sum::<u64>();
    let counted = |count: fn(&Call) -> u64| reading.trace.iter().map(count).sum::<u64>() + inside;
    assert_eq!(counted(Call::flushed), files);
    let seeded = counted(|call| call.flushes[0] + call.flushes[1]);
    println!("{files} file flushes, {inside} of them inside the commits; without the pool steps' the count is {seeded}");
    assert!(seeded < files);
    let gaps = gaps(&reading);
    let held = gaps.iter().map(|gap| gap.len() as u64).sum::<u64>();
    // The rest is followed by the one call that finds nothing owed.
    let all = held + reading.settle + 1;
    assert_eq!((gaps.len(), all), (100, reading.trace.len() as u64));
    let named = reading.trace.iter().filter(|call| call.what == 'P').count() as u64;
    assert_eq!(named, store.store.flushes - published);
    assert!(named > 0 && reading.inside.iter().all(|flushes| *flushes >= 1));
}
