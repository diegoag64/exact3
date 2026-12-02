#![forbid(unsafe_code)]
use crate::common;
use exact_game_core::{math::Vec3, *};
use exact_game_physics_kinematic as kinematic;
use exact_game_tiles::{Rect, *};
fn step(height: f32) -> f32 {
    let mut sim = Sim::new::<common::Level>((), 0, Identity::default()).unwrap();
    sim.edit(|w| {
        let actor = w.query::<&common::Actor>().iter().next().unwrap().0;
        let terrain = w.query::<&common::Terrain>().iter().next().unwrap().0;
        let mut layer = common::fixture_layer();
        layer.set(
            [4, 1],
            Cell {
                tile: 1,
                flags: SOLID,
            },
        );
        w.require_mut::<kinematic::Character>(actor).step = height;
        let obstacles = Obstacles {
            layer: &layer,
            entity: terrain,
            on: 1,
        };
        for _ in 0..50 {
            kinematic::walk_against(w, actor, Vec3::new(0.1, -0.05, 0.0), &obstacles);
        }
    });
    common::actor_position(&sim).x
}
#[test]
fn character_step_height_decides_whether_one_tile_is_walkable() {
    assert!(step(1.1) > 5.0);
    assert!(step(0.5) < 4.0);
}
fn one_way(solid: bool) {
    let mut sim = Sim::new::<common::Level>((), 0, Identity::default()).unwrap();
    sim.edit(|w| {
        let actor = w.query::<&common::Actor>().iter().next().unwrap().0;
        let terrain = w.query::<&common::Terrain>().iter().next().unwrap().0;
        let mut layer = Layer::default();
        layer.fill(
            Rect {
                min: [0, 3],
                max: [8, 4],
            },
            Cell {
                tile: 1,
                flags: if solid { SOLID } else { ONE_WAY },
            },
        );
        let obstacles = Obstacles {
            layer: &layer,
            entity: terrain,
            on: 1,
        };
        kinematic::walk_against(w, actor, Vec3::new(0.0, 4.0, 0.0), &obstacles);
        assert!(
            w.require::<Transform>(actor).0.translation.y > 5.0,
            "one-way platform permits rising"
        );
        let fall = kinematic::walk_against(w, actor, Vec3::new(0.0, -4.0, 0.0), &obstacles);
        assert!(fall.grounded);
        assert!(w.require::<Transform>(actor).0.translation.y > 4.7);
    });
}
#[test]
fn character_passes_upward_and_lands_on_one_way_tiles() {
    one_way(false);
}
#[test]
#[cfg(debug_assertions)]
fn seeded_solid_one_way_platform_is_refused() {
    assert!(std::panic::catch_unwind(|| one_way(true)).is_err());
}
