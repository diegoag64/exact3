use crate::fallback_tests::common;
use crate::*;
use common::{block, body, circle, scene, velocity, Sim};

#[path = "../../../core/tests/shared/phase_laws.rs"]
mod laws;
pub(crate) use laws::{bytes, Seed};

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

fn reading(w: &mut World) -> ([u64; 4], usize) {
    let (d, b, s) = &w.capability::<Physics3D>().state;
    (
        [
            d.broad_visits.get() + d.tree.visits.get(),
            b.part_visits,
            s.solver_visits,
            s.ccd.phase_sweep,
        ],
        d.held_bytes() + b.held_bytes() + s.held_bytes(),
    )
}

fn inject(w: &mut World, seed: Seed) {
    w.capability_mut::<Physics3D>().state.1.seed = seed;
}
