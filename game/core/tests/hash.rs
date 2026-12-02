//! What the world's hash and a save depend on: not on when a host takes delivery,
//! and not on the rows a page holds.

use exact_game_core::*;
use exact_game_drift::{Args, Drift};

use crate::games::{self, started, text, Check, Narrow};

macro_rules! ensure {
    ($cond:expr, $($why:tt)+) => {
        if !$cond {
            return Err(format!($($why)+));
        }
    };
}

#[track_caller]
fn refused(check: Check, why: &str) {
    let found = check.expect_err("the check passed a seeded failure");
    assert!(
        found.contains(why),
        "refused, but not because {why:?}: {found}"
    );
}

fn inject(_sim: &Sim, _fault: Option<Fault>) {
    #[cfg(debug_assertions)]
    if let Some(fault) = _fault {
        _sim.inject(fault);
    }
}

/// Every body moves, so bodies cross the line and messages and cues are emitted.
fn busy() -> Args {
    Args {
        bodies: 200,
        movers: 1,
        ..Args::default()
    }
}

/// Two runs of one script, one delivering after every tick and one never, hash
/// alike at every tick.
fn delivery_does_not_move_the_hash(fault: Option<Fault>) -> Check {
    let (mut taken, mut held) = (started::<Drift>(busy()), started::<Drift>(busy()));
    inject(&taken, fault);
    inject(&held, fault);
    let (mut delivery, mut delivered) = (Delivery::new(taken.lifetime()), 0);
    for tick in 1..=300 {
        taken.step(1);
        held.step(1);
        delivered += taken
            .deliver(&mut delivery, Policy::Live)
            .map_err(text)?
            .len();
        ensure!(
            taken.hash() == held.hash(),
            "after tick {tick}, a delivery moved the hash"
        );
    }
    ensure!(
        delivered > 0,
        "nothing was delivered, so the check shows nothing"
    );
    ensure!(
        taken.save() != held.save(),
        "a save does not hold what was emitted and not handed over"
    );
    let reloaded = Sim::load::<Drift>(&held.save()).map_err(text)?;
    let kept = reloaded
        .clone_outbox_len()
        .ok_or("a loaded save lost what was not handed over")?;
    ensure!(
        kept == delivered,
        "a save held {kept} of {delivered} entries"
    );
    Ok(())
}

/// What a simulation that never delivered still holds, read by handing it over.
trait Outbox {
    fn clone_outbox_len(self) -> Option<usize>;
}

impl Outbox for Sim {
    fn clone_outbox_len(mut self) -> Option<usize> {
        let mut delivery = Delivery::new(self.lifetime());
        let out = self.deliver(&mut delivery, Policy::Live).ok()?;
        (!out.is_empty()).then_some(out.len())
    }
}

#[test]
fn a_delivery_does_not_move_the_hash_and_a_save_keeps_what_was_not_taken() {
    delivery_does_not_move_the_hash(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_hash_that_covers_the_outbox_is_refused() {
    refused(
        delivery_does_not_move_the_hash(Some(Fault::HashCoversOutbox)),
        "a delivery moved the hash",
    );
}

/// The fixture hashes alike in pages of 512 rows and of 64, a save is the same
/// bytes at either size, and a save written at one loads at the other and continues
/// to the same hash.
fn the_page_size_is_in_no_hash_and_no_save(fault: Option<Fault>) -> Check {
    let (mut wide, mut narrow) = (started::<Drift>(busy()), started::<Narrow>(busy()));
    inject(&wide, fault);
    inject(&narrow, fault);
    wide.step(300);
    narrow.step(300);
    ensure!(
        wide.hash() == narrow.hash(),
        "the hash is {:#018x} at 512 rows a page and {:#018x} at 64",
        wide.hash(),
        narrow.hash()
    );
    ensure!(
        wide.hash() == wide.hash_uncached() && narrow.hash() == narrow.hash_uncached(),
        "a cached page hash is not the uncached one"
    );
    ensure!(
        wide.save() == narrow.save(),
        "a save at 64 rows a page is other bytes than one at 512"
    );
    let mut widened = Sim::load::<Drift>(&narrow.save())
        .map_err(|e| format!("a save written at 64 rows a page does not load at 512: {e}"))?;
    let mut narrowed = Sim::load::<Narrow>(&wide.save())
        .map_err(|e| format!("a save written at 512 rows a page does not load at 64: {e}"))?;
    for sim in [&mut wide, &mut narrow, &mut widened, &mut narrowed] {
        sim.step(300);
    }
    let hashes = [wide.hash(), narrow.hash(), widened.hash(), narrowed.hash()];
    ensure!(
        hashes.iter().all(|hash| *hash == hashes[0]),
        "a save loaded at another page size continues to another hash: {hashes:x?}"
    );
    ensure!(
        widened.save() == narrowed.save(),
        "a save loaded at another page size continues to other bytes"
    );
    Ok(())
}

#[test]
fn the_fixture_hashes_and_saves_alike_at_both_page_sizes() {
    the_page_size_is_in_no_hash_and_no_save(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_page_hash_that_covers_its_page_number_is_refused() {
    refused(
        the_page_size_is_in_no_hash_and_no_save(Some(Fault::HashPageNumber)),
        "at 512 rows a page and",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_save_whose_runs_follow_pages_is_refused() {
    refused(
        the_page_size_is_in_no_hash_and_no_save(Some(Fault::SaveRunsByPage)),
        "is other bytes than one at 512",
    );
}

/// A game with a capability and the fixture without it, run side by side: they
/// hash and save alike at every tick, and the save of the first loads and
/// continues to the same hash.
fn a_capability_adds_nothing<G: Game<Args = Args>>() -> Check {
    let (mut with, mut without) = (started::<G>(busy()), started::<Drift>(busy()));
    for tick in 0..40 {
        ensure!(
            with.hash() == without.hash(),
            "at tick {tick}, the capability moved the hash"
        );
        ensure!(
            with.save() == without.save(),
            "at tick {tick}, the capability is in the save"
        );
        with.step(1);
        without.step(1);
    }
    let mut loaded = Sim::load::<G>(&with.save()).map_err(text)?;
    loaded.step(5);
    without.step(5);
    ensure!(
        loaded.hash() == without.hash(),
        "a loaded save continues to another hash"
    );
    Ok(())
}

#[test]
fn a_capability_that_saves_nothing_is_in_no_hash_and_no_save() {
    a_capability_adds_nothing::<games::Opened>().unwrap();
}

#[test]
fn seeded_a_capability_that_saves_something_is_refused() {
    refused(
        a_capability_adds_nothing::<games::Counted>(),
        "the capability moved the hash",
    );
}
