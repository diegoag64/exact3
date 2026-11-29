mod common;
#[path = "../../core/tests/shared/durable_save.rs"]
mod shared;

use common::*;

/// Written by a build of `main` (`record_scene`, run there).
const CURRENT: Option<&str> = Some(include_str!("main-durable/rolling.ticks"));
const SCENE: &str = include_str!("main-durable/scene.txt");

/// The seeded reader: every body's two dampings exchanged.
fn exchange_dampings(w: &mut World) {
    let mut bodies = Vec::new();
    w.query::<&RigidBody2D>()
        .for_each_entity(|e, _| bodies.push(e));
    for e in bodies {
        let mut row = *w.require::<RigidBody2D>(e);
        std::mem::swap(&mut row.linear_damping, &mut row.angular_damping);
        set(w, e, row);
    }
}

#[test]
fn the_saved_scene_continues_with_each_pinned_tick() {
    shared::check_scene(CURRENT.map(|text| (17, text)));
}

#[test]
fn saved_positions_remain_within_the_continuation_bound() {
    let mut sim = Sim::load::<Scene>(&shared::parse(SCENE).save).unwrap();
    let rows: Vec<_> = include_str!("main-durable/scene.xy").lines().collect();
    assert_eq!(rows.len(), 120);
    let mut peak = 0f32;
    for (i, row) in rows.into_iter().enumerate() {
        sim.step(1);
        let delta = common::position_difference(&sim, &[1, 3], row);
        if i + 1 < 17 {
            assert_eq!(delta, 0.);
        }
        if i + 1 == 17 {
            assert!(delta > 0.);
        }
        peak = peak.max(delta);
    }
    println!("120-tick scene maximum displacement {peak}");
    assert!(peak <= 0.031, "displacement {peak} exceeds 0.031");
}
