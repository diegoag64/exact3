mod common;
#[path = "../../core/tests/shared/durable_save.rs"]
mod shared;

use common::*;

/// Written by a build of `main` (`record_scene`, run there).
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
