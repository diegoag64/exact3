//! What a tick of Cairn costs, in counted work: the solver's, the store's, and the
//! game's own queries (the plinth's overlap and the level sight, counted through
//! the tier's counted query on the requests the tick asks).
//!
//! The law: a tick with no input while every body sleeps writes no row, copies no
//! page and does no solver work, and its queries' work does not grow with bodies
//! asleep away from what they ask; a throw wakes the same bodies and does the same
//! work whatever sleeps beside it. Both are counted with 8 and with 64 more boxes
//! asleep in rows along the west wall, on the level's layer, away from what the
//! game's queries ask about. Counting is development-only.
//!
//! What a checkpoint owes the physics is nothing (`checkpoint_cost`), and what a
//! rollback copies is printed by `tests/rollback.rs`. Neither is the bound on bytes
//! retained across a rollback window's snapshots, which LLP 1188 D1 budgets: that
//! bound is not read here.
//!
//! `cargo test -p exact-game-cairn --test cost -- --nocapture` prints the readings.
#[cfg(debug_assertions)]
use exact_game_cairn::asked;
use exact_game_cairn::{at, limits, Args, Seeded, BALL, LEVEL, STONE};
use exact_game_core::math::Vec3;
use exact_game_core::{Capability, Cost, InputEvent, InputKind, Player, Sim};
use exact_game_physics_3d::{self as physics, BodyDef, BodyShape, Motion, Physics3D, Work};

#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct Tick1 {
    active_bodies: u64,
    manifolds: u64,
    work: Work,
    rows_written: u64,
    pages_copied: u64,
    /// The game's queries: index entries read beside the index, candidates, parts and
    /// feature tests, summed over what the tick asked.
    queries: [u64; 4],
}

/// The work of the queries the last tick asked, asked again of the world it left:
/// index entries read beside the index, candidates, parts and feature tests.
#[cfg(debug_assertions)]
fn query_work(sim: &mut Sim, seeded: Seeded) -> [u64; 4] {
    let run = *sim.world().resource::<exact_game_cairn::Cairn>();
    let mut sum = [0; 4];
    for q in asked(&run, seeded) {
        let (_, work) = physics::query_counted(sim, q.request, q.filter, q.budget).unwrap();
        let read = [
            work.refreshed,
            work.candidates,
            work.parts,
            work.feature_tests,
        ];
        sum = std::array::from_fn(|i| sum[i] + read[i]);
    }
    sum
}

/// Counting is development-only: a release build reads no query work.
#[cfg(not(debug_assertions))]
fn query_work(_: &mut Sim, _: Seeded) -> [u64; 4] {
    [0; 4]
}

/// One tick with no input, and what it cost.
fn one_tick(sim: &mut Sim, seeded: Seeded) -> Tick1 {
    sim.reset_counters();
    sim.step(1);
    let counters = sim.counters();
    let tools = physics::tool_report(sim);
    let report = tools.report;
    let queries = query_work(sim, seeded);
    Tick1 {
        active_bodies: report.active_bodies,
        manifolds: report.manifolds,
        work: tools.work,
        rows_written: counters.rows_written(),
        pages_copied: counters.pages_copied(),
        queries,
    }
}

/// Cairn with `extra` boxes settled and asleep in rows along the west wall.
fn with_sleepers(args: Args, extra: usize) -> Sim {
    let mut sim =
        Sim::new::<exact_game_cairn::CairnGame>(args, 1, exact_game_cairn::IDENTITY).unwrap();
    sim.edit(|w| {
        w.insert_resource(physics::Limits {
            max_entity_slots: 1024,
            max_bodies: 160,
            max_colliders: 160,
            max_active_pairs: 4096,
            max_manifolds: 4096,
            max_touching_pairs: 4096,
            max_constraint_rows: 65536,
            max_scratch_bytes: 32 << 20,
            max_map_row_slots: 8192,
            ..limits()
        });
        for i in 0..extra {
            let (column, row) = ((i % 4) as f32, (i / 4) as f32);
            let pose = at(-4.6 + column * 0.6, 0.2, -2. + row * 0.6);
            let shape = BodyShape {
                layers: LEVEL,
                touches: LEVEL | STONE | BALL,
                ..BodyShape::new(physics::Shape::Box {
                    half: Vec3::new(0.2, 0.2, 0.2),
                })
            };
            physics::spawn_body(w, BodyDef::new(Motion::Dynamic, pose), &[shape]).unwrap();
        }
    });
    sim.step(240);
    sim
}

/// A tick with no input once everything sleeps, and the busiest of the hundred
/// after a straight throw.
fn readings(args: Args, extra: usize) -> (Tick1, Tick1) {
    let mut sim = with_sleepers(args, extra);
    let idle = one_tick(&mut sim, args.seeded);
    let at = sim.tick();
    let kind = InputKind::Pressed("throw".into());
    let player = Player(0);
    sim.input(InputEvent { at, player, kind }).unwrap();
    let mut active = Tick1::default();
    for _ in 0..100 {
        let tick = one_tick(&mut sim, args.seeded);
        let key = |t: &Tick1| (t.active_bodies, t.manifolds, t.work.constraint_rows);
        if key(&tick) > key(&active) {
            active = tick;
        }
    }
    (idle, active)
}

#[test]
fn work_follows_the_bodies_awake_at_8_and_64_sleepers() {
    let (small, small_active) = readings(Args::default(), 8);
    let (large, large_active) = readings(Args::default(), 64);
    println!("8: {small:?}\n   {small_active:?}\n64: {large:?}\n   {large_active:?}");
    for idle in [small, large] {
        assert_eq!(idle.active_bodies, 0, "{idle:?}");
        assert_eq!(idle.rows_written, 0, "{idle:?}");
        assert_eq!(idle.pages_copied, 0, "{idle:?}");
        assert_eq!(idle.work, Work::default(), "{idle:?}");
    }
    // The game's queries at rest read what they ask about, not the sleepers.
    assert_eq!(small.queries, large.queries);
    // A straight throw scatters the cairn: the same bodies wake at either size.
    assert_eq!(small_active.active_bodies, large_active.active_bodies);
    assert_eq!(small_active.work, large_active.work);
    assert_eq!(small_active.queries, large_active.queries);
    // Three stones and the ball, each awake, a few manifolds apiece.
    assert!(
        (1..=4).contains(&small_active.active_bodies),
        "{small_active:?}"
    );
    assert!(small_active.manifolds <= 24, "{small_active:?}");
    if cfg!(debug_assertions) {
        assert!(small_active.work.constraint_rows > 0, "{small_active:?}");
        assert!(small.queries[1] > 0, "the queries are counted: {small:?}");
    }
}

/// A game that writes the stones' poses back unchanged each tick changes
/// nothing (LLP 1188 D3): its idle tick wakes nothing at either size. Seed: a
/// resting pose moved by a hair is an edit, and wakes bodies.
#[test]
fn seeded_rewriting_resting_poses_breaks_the_law() {
    let args = Args {
        seeded: Seeded::RewritesResting,
        ..Args::default()
    };
    for extra in [8, 64] {
        let (idle, _) = readings(args, extra);
        println!("unchanged, {extra}: {idle:?}");
        assert_eq!(idle.active_bodies, 0, "{idle:?}");
        let mut sim = with_sleepers(Args::default(), extra);
        sim.edit(nudge_resting);
        let idle = one_tick(&mut sim, Seeded::None);
        println!("seeded, {extra}: {idle:?}");
        assert!(idle.active_bodies > 0, "{idle:?}");
        assert!(idle.rows_written > 0 || !cfg!(debug_assertions), "{idle:?}");
    }
}

/// Moves every dynamic body by a thousandth along X.
fn nudge_resting(w: &mut exact_game_core::World) {
    let mut moved = Vec::new();
    w.query::<(&physics::RigidBody3D, &exact_game_core::Transform)>()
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

/// A checkpoint owes the physics nothing to install (LLP 1188 D1); this is not the
/// bound on bytes a rollback window retains, which is not read here.
#[test]
fn a_checkpoint_owes_the_physics_nothing() {
    let mut sim = with_sleepers(Args::default(), 8);
    let cost = sim.edit(|w| w.capability::<Physics3D>().checkpoint_cost());
    assert_eq!(cost, Cost::Bytes(0), "nothing owed at a checkpoint");
}
