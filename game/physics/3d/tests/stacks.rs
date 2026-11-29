mod common;
use common::*;
#[path = "common/top_load.rs"]
mod top_load;
use top_load::{column, swept_top_load};
fn mass_ratio(ratio: f32, g: f32, depth: f32, inverted: bool) {
    for swept in [false, true] {
        let (mut sim, bodies) = column(ratio, g, inverted, swept);
        sim.step(1200);
        let mut surface = 0.;
        let settled: Vec<_> = bodies
            .iter()
            .map(|&e| sim.world().get::<Transform>(e).unwrap().0)
            .collect();
        for &e in &bodies {
            let pose = sim.world().get::<Transform>(e).unwrap().0;
            let lo = pose.translation.y
                - 0.5
                    * (pose.rotation.rotate(Vec3::X).y.abs()
                        + pose.rotation.rotate(Vec3::Y).y.abs()
                        + pose.rotation.rotate(Vec3::Z).y.abs());
            assert!(
                (surface - lo) <= depth && lo - surface < 0.001,
                "mass {ratio} inverted {inverted} surface {surface} bottom {lo}"
            );
            surface = 2. * pose.translation.y - lo;
            assert_eq!(
                sim.world().get::<Velocity3D>(e).unwrap().flags,
                FLAG_ASLEEP,
                "mass {ratio} inverted {inverted}"
            );
        }
        sim.step(600);
        for (&e, pose) in bodies.iter().zip(settled) {
            assert_eq!(sim.world().get::<Transform>(e).unwrap().0, pose);
        }
    }
}
#[test]
fn ordinary_mass_ratios_keep_support() {
    for inverted in [false, true] {
        mass_ratio(1., 3.5, 0.01, inverted);
        mass_ratio(10., 3.5, 0.01, inverted);
    }
}
#[test]
fn heavy_mass_ratio_keeps_support() {
    mass_ratio(100., 9., 0.08, false);
}
#[test]
fn heavy_base_keeps_support() {
    mass_ratio(100., 9., 0.08, true);
}

#[test]
fn swept_top_load_holds_its_sleeping_pose() {
    assert_eq!(swept_top_load(|_| ()), Ok(()));
}
