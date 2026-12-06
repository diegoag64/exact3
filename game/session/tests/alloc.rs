//! A pointer's move allocates nothing once warm, from the device event to the
//! input the world queues (counted on this thread by the allocator).
mod script;

use exact_game_core::data;
use exact_game_core::{Identity, PointerPhase};
use exact_game_drift::{Args, Drift, SEED};
use exact_game_session::{Origin, Seed, Session};
use script::page;
use script::{POINTS, SCALE, VIEW};
#[path = "alloc/counter.rs"]
mod counter;

/// Allocations during `n` moves of a contact, after a tick of as many.
fn moves(seed: Option<Seed>, n: usize) -> Result<usize, String> {
    let mut session = Session::new(1, 0);
    session.seed = seed;
    let args = data::encode(&Args::default());
    session.make(|| Ok(Origin::of::<Drift>(Identity::default(), args, SEED, |_| {})))?;
    session.attach(VIEW, POINTS, SCALE)?;
    session.devices(script::bindings())?;
    session.device(page([1.0, 1.0], PointerPhase::Down))?;
    let events: Vec<_> = (0..n)
        .map(|at| page([at as f64, 2.0], PointerPhase::Move))
        .collect();
    for event in events.iter().cloned() {
        session.device(event)?;
    }
    session.advance(1)?;
    let (result, allocated) = counter::measure(|| {
        for event in events {
            session.device(event)?;
        }
        Ok::<(), exact_game_session::Refusal>(())
    });
    result?;
    Ok(allocated)
}

fn check(seed: Option<Seed>) -> Result<(), String> {
    for n in [8, 64] {
        let counted = moves(seed, n)?;
        if counted != 0 {
            return Err(format!("{n} warm moves allocated {counted} times"));
        }
    }
    Ok(())
}

#[test]
fn a_pointers_move_allocates_nothing_once_warm() {
    check(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_move_that_makes_a_list_of_its_own_is_refused() {
    let error = check(Some(Seed::RawAllocates)).expect_err("not refused");
    assert!(error.contains("8 warm moves allocated 8"), "{error}");
}
