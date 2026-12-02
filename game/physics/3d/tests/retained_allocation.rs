mod common;
use common::*;

#[path = "../../core/tests/shared/heap.rs"]
mod heap;

/// D8: all allocations reachable from 33 checkpoints of the packed pile, and the
/// bytes one tick may copy.
const WINDOW_BAR: i64 = 96 << 20;
const TICK_BAR: i64 = 2 << 20;
/// D6 step 5: the hot pages 32 inputs of the scattered fixture may hold above the live map.
const SCATTERED_BAR: i64 = 32 * 320 * 1024;

fn hot(value: f32) -> ManifoldImpulse3D {
    ManifoldImpulse3D {
        jn: [value; 4],
        ..Default::default()
    }
}

fn packed_pile(w: &mut World) -> Entity {
    measured_pile(w).0
}

fn swept(w: &mut World, e: Entity) {
    let mut row = *w.require::<RigidBody3D>(e);
    row.ccd_mode = CcdMode::SWEPT;
    set(w, e, row);
}

fn sleep(w: &mut World, e: Entity) {
    set(
        w,
        e,
        Velocity3D {
            flags: FLAG_ASLEEP,
            quiet_ticks: u16::MAX,
            ..Default::default()
        },
    );
}
