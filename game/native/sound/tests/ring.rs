//! The handoff's ring: a receive never waits for the sender. A sender stopped by a
//! gate inside its publication, its value in the slot and not yet published, leaves
//! the receiver's receive returning nothing at once, without going back to the
//! slot; once the sender goes on, the value arrives, once and in order.
mod common;

use common::Check;
use exact_game_native_sound::ring::ring;
use exact_game_native_sound::Seed;
use std::sync::mpsc;
use std::time::Duration;

/// A hang's watchdog, and nothing else.
const WATCHDOG: Duration = Duration::from_secs(60);

/// What a receive came to while the sender was stopped inside publication, the
/// times it went back to the slot, and what the receives after it came to.
fn gated(seed: Option<Seed>) -> Result<(Option<u32>, u64, Vec<u32>), String> {
    let (mut sender, mut receiver) = ring::<u32>(4, seed);
    let ((reached, at_gate), (open, gate)) = (mpsc::channel(), mpsc::channel());
    let sending = std::thread::spawn(move || {
        sender.send(1).map_err(|_| "the ring was full")?;
        sender
            .send_during(2, || {
                let _ = reached.send(());
                let _ = gate.recv();
            })
            .map_err(|_| "the ring was full")?;
        Ok::<_, &str>(sender)
    });
    at_gate.recv_timeout(WATCHDOG).map_err(|e| e.to_string())?;
    let first = receiver.recv();
    let stopped = receiver.recv();
    let spins = receiver.spins();
    open.send(()).map_err(|e| e.to_string())?;
    let mut sender = sending.join().map_err(|_| "the sender panicked")??;
    let mut after: Vec<u32> = first.into_iter().collect();
    after.extend(std::iter::from_fn(|| receiver.recv()));
    for n in 3..=6 {
        sender
            .send(n)
            .map_err(|_| format!("the ring refused {n}"))?;
    }
    let full = sender.send(7).is_err();
    after.extend(std::iter::from_fn(|| receiver.recv()));
    after.extend([0].into_iter().filter(|_| !full));
    Ok((stopped, spins, after))
}

/// The check: a receive while the sender is inside publication returns nothing,
/// having gone back to the slot never; every value arrives once, in order, and a
/// full ring hands a value back.
fn check(seed: Option<Seed>) -> Check {
    let (stopped, spins, after) = gated(seed)?;
    ensure!(
        stopped.is_none() && spins == 0 && after == [1, 2, 3, 4, 5, 6],
        "stopped inside publication, a receive came to {stopped:?} having gone back to the slot {spins} times; then {after:?}"
    );
    Ok(())
}

#[test]
fn one_a_receive_returns_at_once_while_the_sender_is_inside_publication() -> Check {
    check(None)
}

#[cfg(debug_assertions)]
#[test]
fn seeded_one_a_receive_that_waits_for_the_slot_is_refused() {
    let error = check(Some(Seed::Waits)).expect_err("the seeded ring was not refused");
    println!("refused: {error}");
    assert!(error.contains("having gone back to the slot"), "{error}");
}
