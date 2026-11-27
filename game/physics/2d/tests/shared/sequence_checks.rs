//! The hourly sequence matrix: every ordered pair of operations, asleep and
//! awake, 120 closing steps, with its seeds.
use super::edit_tier::*;
use super::fixture::{Edit, TICKS};
use super::sequences::*;

/// Every ordered pair of operations, asleep and awake.
fn every_sequence() -> Vec<(Edit, Edit, bool)> {
    let ops = operations();
    let mut all = Vec::new();
    for &first in &ops {
        for &second in &ops {
            for asleep in [false, true] {
                all.push((first, second, asleep));
            }
        }
    }
    all
}

/// Runs hourly, with the rest of this suite, in `game/scripts/check`.
#[test]
fn every_sequence_continues_alike_from_every_capture() {
    let cases = every_sequence();
    let found = run(&cases, Seed::None, TICKS);
    report(&found);
    let ops = operations().len();
    assert_eq!(cases.len(), ops * ops * 2);
    let sequences: std::collections::BTreeSet<_> = found.iter().map(|d| &d.sequence).collect();
    println!(
        "{TIER}: {} sequences of {ops} operations, {} cases (5 captures, 4 paths), {} sequences differ in {} cases",
        cases.len(),
        cases.len() * 20,
        sequences.len(),
        found.len()
    );
    assert!(found.is_empty(), "{} cases differ", found.len());
}

#[test]
fn the_sequences_the_readings_found_continue_alike() {
    let (ran, found) = readings(TICKS);
    assert_eq!(ran, if CHILDREN { 6 } else { 5 });
    assert!(found.is_empty(), "{} cases differ", found.len());
}

/// The tier's blocking sequence, as the library's unit tests run it.
#[test]
fn the_blocking_sequence_continues_alike() {
    assert!(blocking().is_empty());
}

/// Seeds: a load without the owed record, and a fork that misses the repair,
/// each refused by the comparison, for its own reason.
#[test]
fn seeded_sequences_are_refused() {
    let dropped = named("add_free_joint", "remove_added").unwrap();
    let dropped = run(&[dropped], Seed::DropOwed, TICKS);
    report(&dropped);
    assert!(
        dropped
            .iter()
            .any(|d| d.path == "loaded" && d.what.starts_with("digest")),
        "a load without its owed record continues alike"
    );
    assert!(dropped.iter().all(|d| d.path == "loaded"));
    let unrepaired = named("invalid_dt", "velocity").unwrap();
    let unrepaired = run(&[unrepaired], Seed::SkipRepair, TICKS);
    report(&unrepaired);
    assert!(
        unrepaired
            .iter()
            .any(|d| d.path == "forked" && d.what.starts_with("step Some(Err(Invalid(\"dt\")))")),
        "a fork that keeps its refusal steps alike"
    );
}
