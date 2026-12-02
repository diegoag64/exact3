mod common;
use common::*;

#[path = "../../core/tests/shared/heap.rs"]
mod heap;

/// D8: all allocations reachable from 33 checkpoints of the packed pile, and the
/// bytes one tick may copy.
const WINDOW_BAR: i64 = 64 << 20;
const TICK_BAR: i64 = 1 << 20;
/// D6 step 5: the hot pages 32 inputs of the scattered fixture may hold above the live map.
const SCATTERED_BAR: i64 = 32 * 192 * 1024;

fn hot(value: f32) -> ManifoldImpulse2D {
    ManifoldImpulse2D {
        jn: [value; 2],
        ..Default::default()
    }
}

fn packed_pile(w: &mut World) -> Entity {
    w.resource_mut::<PhysicsConfig>().quiet_ticks = 65535;
    stack(w, 100, 20, true).0
}

fn swept(w: &mut World, e: Entity) {
    let mut row = *w.require::<RigidBody2D>(e);
    row.ccd_mode = CcdMode::SWEPT;
    set(w, e, row);
}

fn sleep(w: &mut World, e: Entity) {
    set(
        w,
        e,
        Velocity2D {
            flags: FLAG_ASLEEP,
            quiet_ticks: u16::MAX,
            ..Default::default()
        },
    );
}
