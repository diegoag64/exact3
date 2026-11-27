mod common;
use common::*;

#[path = "../../core/tests/shared/heap.rs"]
mod heap;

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
