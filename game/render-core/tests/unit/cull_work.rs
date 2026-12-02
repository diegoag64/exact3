//! Work per edit is bounded by the affected order chunks.
use super::*;
use crate::producer::{Draw, Registered};
use crate::Registrar;
use exact_game_core::math::{Pose, Vec3};
use exact_game_core::Entity;

#[path = "cull_frame.rs"]
mod frame;

fn key(i: u32) -> Key {
    (
        None,
        Owner::Entity(Entity {
            index: i,
            generation: 0,
        }),
        0,
    )
}

fn work(store: &Store) -> [u64; 3] {
    store.spatial().unwrap().boxes.take_work()
}

#[test]
fn camera_and_edits_visit_only_their_chunks() {
    for n in [32_768, 262_144] {
        frame::check(n);
    }
}

#[test]
fn installing_spatial_order_twice_preserves_the_live_bound() {
    let mut registered = Registered::default();
    let mut r = Registrar {
        registered: &mut registered,
    };
    r.spatial_cull(16.);
    let wide = r.bound(-Vec3::ONE * 32., Vec3::ONE * 32.);
    let mut refused = |repeat: fn(&mut Registrar)| {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| repeat(&mut r))).is_err()
    };
    assert!(
        refused(|r| r.spatial_cull(8.)),
        "repeated installation must refuse"
    );
    assert!(
        !refused(|_| ()),
        "silent acceptance must fail the refusal check"
    );
    let table = r
        .registered
        .initial
        .as_ref()
        .unwrap()
        .spatial
        .as_ref()
        .unwrap()
        .spatial()
        .unwrap();
    assert_eq!(table.grid.width, 16.);
    let retained = table.bounds[wide.index()];
    assert_eq!(
        (retained.lo, retained.hi),
        (-Vec3::ONE * 32., Vec3::ONE * 32.)
    );
    let narrow = r.bound(-Vec3::ONE, Vec3::ONE);
    assert_ne!(wide, narrow, "a live bound ID aliases the new box");
}
