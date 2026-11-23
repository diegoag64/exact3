use exact_game_camera::{Blend, Clearance, Director, Follow, Frame, Orbit, Rig, Shake};
fn transferable<T: Send>() {}
#[test]
fn all_rigs_and_clearance_cross_threads() {
    transferable::<Box<dyn Rig>>();
    transferable::<Box<dyn Clearance>>();
    transferable::<Follow>();
    transferable::<Orbit>();
    transferable::<Frame>();
    transferable::<Blend>();
    transferable::<Director>();
    transferable::<Shake<Follow>>();
}
