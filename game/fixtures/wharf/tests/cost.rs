//! What a tick of Wharf costs, in counted work: while every crate sleeps and
//! while a dropped crate shakes the pile; and that a checkpoint owes the physics
//! nothing to install. What a rollback copies is printed by `tests/rollback.rs`.
//! Neither is the bound on bytes retained across a rollback window's snapshots,
//! which LLP 1188 D1 budgets: that bound is not read here.
//!
//! The law: a tick at rest writes no row and copies no page, and a tick in
//! motion does work for the bodies awake, whatever sleeps beside them; both are
//! counted with 8 and with 64 more bodies asleep on the seabed.
//!
//! `cargo test -p exact-game-wharf --test cost -- --nocapture` prints the readings.
mod hashes;
use exact_game_core::{Capability, Cost, InputEvent, InputKind, Player, Sim};
use exact_game_physics_2d::{self as physics, BodyDef, BodyShape, Motion, Physics2D, Work};
use exact_game_wharf::{at, limits, Args, Phase, Wharf, CARGO, GROUND};
use hashes::*;

#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct Tick1 {
    active_bodies: u64,
    manifolds: u64,
    work: Work,
    rows_written: u64,
    pages_copied: u64,
}

fn run_to(sim: &mut Sim, end: u64) {
    while sim.tick().0 < end {
        for e in inputs(sim.tick().0) {
            sim.input(e).unwrap();
        }
        sim.step(1);
    }
}

/// One tick's physics report and store counters.
fn one_tick(sim: &mut Sim) -> Tick1 {
    sim.reset_counters();
    run_to(sim, sim.tick().0 + 1);
    let counters = sim.counters();
    let tools = physics::tool_report(sim);
    let report = tools.report;
    Tick1 {
        active_bodies: report.active_bodies,
        manifolds: report.manifolds,
        work: tools.work,
        rows_written: counters.rows_written(),
        pages_copied: counters.pages_copied(),
    }
}

/// The tick after the run is won, and the busiest of the hundred after tick 700.
fn readings(args: Args) -> (Tick1, Tick1) {
    let mut sim = start(args);
    // The sixth crate, dropped at tick 700, lands on the five-crate stack and wakes
    // it: the busiest tick of the hundred after the drop.
    run_to(&mut sim, 700);
    let mut active = Tick1::default();
    for _ in 0..100 {
        let tick = one_tick(&mut sim);
        let key = |t: &Tick1| (t.active_bodies, t.manifolds, t.work.constraint_rows);
        if key(&tick) > key(&active) {
            active = tick;
        }
    }
    run_to(&mut sim, END);
    let run = *sim.world().resource::<Wharf>();
    assert_eq!(run.phase, Phase::Won);
    (one_tick(&mut sim), active)
}

#[test]
fn a_sleeping_wharf_does_no_physics_work_and_an_active_pile_is_bounded() {
    let (asleep, active) = readings(Args::default());
    println!("asleep {asleep:?}\nactive {active:?}");
    assert_eq!(asleep.active_bodies, 0, "{asleep:?}");
    // Counting is development-only: a release build reads zero work.
    if cfg!(debug_assertions) {
        assert_eq!(asleep.rows_written, 0, "{asleep:?}");
        assert_eq!(asleep.work.constraint_rows, 0, "{asleep:?}");
        assert_eq!(asleep.work.written_rows, 0, "{asleep:?}");
        assert_eq!(asleep.pages_copied, 0, "{asleep:?}");
        assert!(active.work.constraint_rows > 0, "{active:?}");
    }
    // Six crates and the pier: every awake crate, at most two manifolds a crate.
    assert!((1..=6).contains(&active.active_bodies), "{active:?}");
    assert!(active.manifolds <= 12, "{active:?}");
}

/// A checkpoint owes the physics nothing to install; this is not the bound on
/// bytes a rollback window retains, which is not read here.
#[test]
fn a_checkpoint_owes_the_physics_nothing() {
    let mut sim = start(Args::default());
    run_to(&mut sim, LATE);
    let cost = sim.edit(|w| w.capability::<Physics2D>().checkpoint_cost());
    assert_eq!(cost, Cost::Bytes(0), "nothing owed at a checkpoint");
}

/// Wharf with `extra` bodies settled and asleep on the seabed, on the ground's
/// layer, which no rule of the game reads.
fn with_sleepers(args: Args, extra: usize) -> Sim {
    let mut sim = start(args);
    sim.edit(|w| {
        w.insert_resource(physics::Limits {
            max_entity_slots: 1024,
            max_bodies: 160,
            max_colliders: 160,
            max_active_pairs: 2048,
            max_manifolds: 2048,
            max_touching_pairs: 2048,
            max_constraint_rows: 32768,
            max_scratch_bytes: 16 << 20,
            max_map_row_slots: 8192,
            ..limits()
        });
        for i in 0..extra {
            let (column, row) = ((i % 32) as f32, (i / 32) as f32);
            let def = BodyDef::new(
                Motion::Dynamic,
                at(-11.4 + column * 0.72, -3.7 + row * 0.62),
            );
            let shape = BodyShape {
                layers: GROUND,
                touches: GROUND | CARGO,
                ..BodyShape::new(physics::Shape::Box {
                    half: exact_game_core::math::Vec3::new(0.3, 0.3, 0.5),
                })
            };
            physics::spawn_body(w, def, &[shape]).unwrap();
        }
    });
    sim.step(240);
    sim
}

/// A tick once everything sleeps, and the busiest of the hundred after a drop.
fn law_readings(args: Args, extra: usize) -> (Tick1, Tick1) {
    let mut sim = with_sleepers(args, extra);
    let asleep = one_tick(&mut sim);
    let at = sim.tick();
    let kind = InputKind::Pressed("drop".into());
    sim.input(InputEvent {
        at,
        player: Player(0),
        kind,
    })
    .unwrap();
    let mut active = Tick1::default();
    for _ in 0..100 {
        let tick = one_tick(&mut sim);
        let key = |t: &Tick1| (t.active_bodies, t.manifolds, t.work.constraint_rows);
        if key(&tick) > key(&active) {
            active = tick;
        }
    }
    (asleep, active)
}

#[test]
fn work_follows_the_bodies_awake_at_8_and_64_sleepers() {
    let (small, small_active) = law_readings(Args::default(), 8);
    let (large, large_active) = law_readings(Args::default(), 64);
    println!("8: {small:?}\n   {small_active:?}\n64: {large:?}\n   {large_active:?}");
    for asleep in [small, large] {
        assert_eq!(asleep.active_bodies, 0, "{asleep:?}");
        assert_eq!(asleep.rows_written, 0, "{asleep:?}");
        assert_eq!(asleep.pages_copied, 0, "{asleep:?}");
    }
    // One crate falls onto the pier: the same bodies wake at either size.
    assert_eq!(small_active.active_bodies, large_active.active_bodies);
    assert_eq!(small_active.work, large_active.work);
    // The falling crate and the next on the hook.
    assert!(small_active.active_bodies <= 2, "{small_active:?}");
}

/// A pose written back unchanged each tick changes nothing (LLP 1188 D3): the
/// law holds at either size. Seed: a resting pose moved by a hair is an edit,
/// and work at rest. The work is counted only in development builds.
#[cfg(debug_assertions)]
#[test]
fn seeded_rewriting_resting_poses_breaks_the_law() {
    let args = Args {
        seeded: exact_game_wharf::Seeded::RewritesResting,
        ..Args::default()
    };
    for extra in [8, 64] {
        let (asleep, _) = law_readings(args, extra);
        println!("unchanged, {extra}: {asleep:?}");
        assert_eq!(
            (asleep.active_bodies, asleep.work.active_gathers),
            (0, 0),
            "{asleep:?}"
        );
        let mut sim = with_sleepers(Args::default(), extra);
        sim.edit(nudge_resting);
        let asleep = one_tick(&mut sim);
        println!("seeded, {extra}: {asleep:?}");
        assert!(
            asleep.rows_written > 0 && asleep.work.active_gathers > 0,
            "{asleep:?}"
        );
    }
}

/// Moves every dynamic body by a thousandth along X.
#[cfg(debug_assertions)]
fn nudge_resting(w: &mut exact_game_core::World) {
    let mut moved = Vec::new();
    w.query::<(&physics::RigidBody2D, &exact_game_core::Transform)>()
        .for_each_entity(|e, (body, pose)| {
            if body.motion_kind == physics::MotionKind::DYNAMIC {
                moved.push((e, *pose));
            }
        });
    for (e, mut pose) in moved {
        pose.0.translation.x += 1e-3;
        w.insert(e, pose);
    }
}
