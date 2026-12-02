//! A cue is numbered in constant time (LLP 1183.000 F2, LLP 1177.010 W10): its
//! place among its source's cues of its kind in its tick is kept in a table for
//! that tick, not found by counting every earlier cue or searching the cues of
//! earlier ticks.
//!
//! The law, stated before the run, at 1,000 and 8,000 cues in one tick: numbering
//! them visits at most 8 earlier cues or table slots a cue (a probe of a table at
//! most half full, each entry moved once more by each growth, and the slots each
//! growth fills). One cue a tick visits the same however many earlier cues are
//! retained. And every
//! cue's key, order, delivery and the emitted digest are those the count of every
//! earlier cue gives, across ticks, a cue sent between ticks, a delivery that
//! takes part of a tick and a restore.

use exact_game_core::*;

/// A cue every source sends.
pub const RANG: CueKind = CueKind::named("cues.rang");
/// A cue some send twice.
pub const ECHOED: CueKind = CueKind::named("cues.echoed");

/// A source of cues.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Bell(pub u32);

components! {
    saved: [Bell],
    cues: [RANG, ECHOED],
}

/// `n` bells; each tick every bell rings, every third echoes twice, and the world
/// rings once with no source.
struct Belfry;

impl Game for Belfry {
    type Args = u32;
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(w: &mut World, n: &u32) {
        for i in 0..*n {
            w.spawn(Bell(i));
        }
    }
    fn tick(w: &mut World, _: &Input, _: &u32) {
        let mut bells = Vec::new();
        w.query::<&Bell>()
            .for_each_entity(|e, b| bells.push((e, b.0)));
        for (e, i) in bells {
            w.cue(RANG, Some(e), i);
            if i % 3 == 0 {
                w.cue(ECHOED, Some(e), i);
                w.cue(ECHOED, Some(e), i + 1);
            }
        }
        w.cue(RANG, None, 0u32);
    }
}

/// A world that rings `n` times in its first tick and once in each tick after.
#[cfg(debug_assertions)]
struct Tower;

#[cfg(debug_assertions)]
impl Game for Tower {
    type Args = u32;
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(_: &mut World, _: &u32) {}
    fn tick(w: &mut World, _: &Input, n: &u32) {
        let rings = if w.tick() == Tick(0) { *n } else { 1 };
        for i in 0..rings {
            w.cue(RANG, None, i);
        }
    }
}

/// What a run delivers, with each cue's key, and the emitted digest.
fn run(n: u32, fault: Option<Fault>) -> (Vec<Outbound>, Vec<CueKey>, u64) {
    let mut sim = Sim::new::<Belfry>(n, 1, Identity::default()).unwrap();
    #[cfg(debug_assertions)]
    fault.into_iter().for_each(|f| sim.inject(f));
    #[cfg(not(debug_assertions))]
    let _ = fault;
    let mut delivery = Delivery::new(sim.lifetime());
    let mut out = Vec::new();
    let mut keys = Vec::new();
    sim.hold_confirmation();
    sim.step(2);
    keys.push(sim.edit(|w| w.cue(RANG, None, 7u32)));
    keys.push(sim.edit(|w| w.cue(ECHOED, None, 8u32)));
    sim.confirm(Tick(sim.tick().0 - 1)).unwrap();
    out.extend(sim.deliver(&mut delivery, Policy::Live).unwrap());
    let checkpoint = sim.checkpoint();
    sim.step(1);
    sim.restore(&checkpoint).unwrap();
    keys.push(sim.edit(|w| w.cue(RANG, None, 9u32)));
    sim.step(2);
    sim.confirm(Tick(sim.tick().0 - 1)).unwrap();
    out.extend(sim.deliver(&mut delivery, Policy::Live).unwrap());
    keys.push(sim.edit(|w| w.cue(RANG, None, 10u32)));
    sim.step(1);
    sim.confirm(Tick(sim.tick().0 - 1)).unwrap();
    out.extend(sim.deliver(&mut delivery, Policy::Live).unwrap());
    (out, keys, sim.emitted_digest())
}

#[test]
fn every_cue_keeps_the_key_order_and_delivery_a_count_of_earlier_cues_gives() {
    let (out, keys, digest) = run(40, None);
    assert!(out.len() > 100, "{} delivered", out.len());
    let n = |k: &CueKey| k.n;
    assert_eq!(keys.iter().map(n).collect::<Vec<_>>(), [0, 0, 1, 0]);
    if cfg!(debug_assertions) {
        assert_eq!(run(40, Some(Fault::CountEveryCue)), (out, keys, digest));
    }
}

/// Earlier cues and table slots one tick of `n` bells' cues visited, and its cues.
#[cfg(debug_assertions)]
fn steps(n: u32, fault: Option<Fault>) -> (u64, u64) {
    let mut sim = Sim::new::<Belfry>(n, 1, Identity::default()).unwrap();
    fault.into_iter().for_each(|f| sim.inject(f));
    sim.step(1);
    sim.reset_counters();
    sim.step(1);
    (sim.counters().cue_steps(), sim.counters().cues())
}

#[cfg(debug_assertions)]
fn law(fault: Option<Fault>) -> Result<(), String> {
    if !Counters::COUNTED {
        return Ok(());
    }
    for target in [1_000u32, 8_000] {
        // A third of the bells echo twice: five cues for each three bells.
        let n = target * 3 / 5;
        let (steps, cues) = steps(n, fault);
        if steps > 8 * cues {
            return Err(format!(
                "{cues} cues in a tick: {steps} cues and slots visited; the law is at most {}",
                8 * cues
            ));
        }
    }
    Ok(())
}

/// Cues and slots one cue at a new tick visited, with `history` earlier cues
/// retained, and the cues the run holds.
#[cfg(debug_assertions)]
fn sparse(history: u32, fault: Option<Fault>) -> (u64, usize) {
    let mut sim = Sim::new::<Tower>(history, 1, Identity::default()).unwrap();
    fault.into_iter().for_each(|f| sim.inject(f));
    sim.hold_confirmation();
    sim.step(2);
    sim.reset_counters();
    sim.step(1);
    let steps = sim.counters().cue_steps();
    sim.confirm(Tick(sim.tick().0 - 1)).unwrap();
    let held = sim
        .deliver(&mut Delivery::new(sim.lifetime()), Policy::Live)
        .unwrap();
    (steps, held.len())
}

/// The law for one cue a tick, stated before the run: with 1,000 or 8,000
/// earlier cues retained, numbering it visits the same number of cues and slots
/// (the last cue, a new table's 16 slots and one probe: 18).
#[cfg(debug_assertions)]
fn sparse_law(fault: Option<Fault>) -> Result<(), String> {
    if !Counters::COUNTED {
        return Ok(());
    }
    let mut seen = Vec::new();
    for history in [1_000u32, 8_000] {
        let (steps, held) = sparse(history, fault);
        assert_eq!(held, history as usize + 2, "the history was not retained");
        if steps > 18 || seen.iter().any(|&(_, s)| s != steps) {
            return Err(format!(
                "one cue after {history} retained: {steps} cues and slots visited, \
                 after {seen:?}; the law is 18 at every size"
            ));
        }
        seen.push((history, steps));
    }
    Ok(())
}

#[cfg(debug_assertions)]
#[test]
fn numbering_one_cue_a_tick_visits_the_same_however_many_are_retained() {
    sparse_law(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_searching_the_retained_cues_at_a_new_tick_is_refused() {
    let found = sparse_law(Some(Fault::SearchCueHistory)).expect_err("the law passed the seed");
    assert!(
        found.contains("one cue after 1000 retained: 29 cues"),
        "refused, but not by a search of the history: {found}"
    );
}

#[cfg(debug_assertions)]
#[test]
fn numbering_a_tick_of_cues_visits_a_bounded_number_for_each() {
    law(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_numbering_by_counting_every_earlier_cue_is_refused() {
    let found = law(Some(Fault::CountEveryCue)).expect_err("the law passed the seed");
    assert!(
        found.contains("1001 cues in a tick"),
        "refused, but not at a thousand cues: {found}"
    );
}

/// One tick of cues at each size, in milliseconds: a measurement, not a check.
/// `cargo test --release -p exact-game-core --test suite cues:: -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement"]
fn measure() {
    for cues in [6_568u32, 52_568] {
        let mut sim = Sim::new::<Belfry>(cues * 3 / 5, 1, Identity::default()).unwrap();
        sim.step(1);
        let t = std::time::Instant::now();
        sim.step(1);
        println!(
            "{cues} cues in a tick: {:.2} ms",
            t.elapsed().as_secs_f64() * 1e3
        );
    }
}
