//! The blocking subset of the sequence matrix (`tests/continuation.rs` runs
//! the whole of it hourly): the tier's `BLOCKING` sequence, saved and loaded
//! at every position and compared over two closing steps.
use crate::step::retained::common;
#[allow(dead_code)]
#[path = "../common/tier.rs"]
mod edit_tier;
#[allow(dead_code)]
#[path = "../shared/fixture.rs"]
mod fixture;
#[allow(dead_code)]
#[path = "../shared/sequences.rs"]
mod sequences;

#[test]
fn the_blocking_sequence_continues_alike() {
    let found = sequences::blocking();
    assert!(found.is_empty(), "{} cases differ", found.len());
}
