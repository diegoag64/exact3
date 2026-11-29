//! A box sliding down a frictionless ramp while it spins about the ramp's
//! normal, judged against the discrete closed form. Rotation about the
//! support normal moves no point of the box toward the ramp, but the sweep
//! charges the whole spin times the reach (LLP 1188 D4), so the slide loses
//! travel to clamps. The candidate that charges only the spin across the
//! normal keeps the drift; it is test-only until every pair's gap is a plane
//! over the whole shapes.
use crate::*;
use exact_game_collide::{Collider, Shape};
use exact_game_core::{Game, Identity, Input, Registration, Sim, Transform, World};
use exact_game_math::{Pose, Quat};

struct Ramp;
impl Game for Ramp {
    type Args = ();
    fn registration() -> Registration {
        register(Registration::new())
    }
    fn setup(w: &mut World, _: &()) {
        initialize(w, Some(Limits::sized(4, 4, 1)));
    }
    fn tick(w: &mut World, _: &Input, _: &()) {
        step(w).unwrap();
    }
}

const SLOPE: f32 = 0.15;
const SPEED: f32 = 120.;
const SPIN: f32 = 3.;

/// The tangential travel and the normal offset after each of `ticks`, and
/// the clamps the sweep counted.
fn slide(ticks: usize, reduced: bool) -> (Vec<(f64, f64)>, u64) {
    let mut sim = Sim::new::<Ramp>((), 0, Identity::default()).unwrap();
    let turn = Quat::from_axis_angle(Vec3::Z, SLOPE);
    let normal = turn.rotate(Vec3::Y);
    let down = -turn.rotate(Vec3::X);
    let start = normal * 0.5 - down * 10.;
    let ball = sim.edit(|w| {
        w.capability_mut::<Physics3D>()
            .state
            .2
            .ccd
            .geometry
            .reduced_spin_candidate = reduced;
        let place = |w: &mut World, at: Vec3, half: Vec3, kind: u8| {
            let e = w.spawn((
                Transform(Pose {
                    translation: at,
                    rotation: turn,
                    ..Pose::IDENTITY
                }),
                Collider::new(Shape::Box { half }),
                Material {
                    friction: 0.,
                    restitution: 0.,
                },
            ));
            set(
                w,
                e,
                RigidBody3D {
                    motion_kind: kind,
                    ccd_mode: CcdMode::SWEPT,
                    ..Default::default()
                },
            );
            set(
                w,
                e,
                MassProps3D {
                    inv_mass: 1.,
                    inv_inertia: [6., 6., 6., 0., 0., 0.],
                    ..Default::default()
                },
            );
            e
        };
        place(
            w,
            normal * -0.5,
            Vec3::new(40., 0.5, 5.),
            MotionKind::STATIC,
        );
        let e = place(w, start, Vec3::splat(0.5), MotionKind::DYNAMIC);
        let (v, s) = (down * SPEED, normal * SPIN);
        set(
            w,
            e,
            Velocity3D {
                linear: [v.x, v.y, v.z],
                angular: [s.x, s.y, s.z],
                ..Default::default()
            },
        );
        e
    });
    let mut readings = Vec::new();
    for _ in 0..ticks {
        sim.step(1);
        let p = sim.world().require::<Transform>(ball).0.translation - start;
        readings.push((f64::from(p.dot(down)), f64::from(p.dot(normal))));
    }
    let clamps = sim.world().resource::<SolverDiagnostics>().clamped_ccd;
    (readings, clamps)
}

/// Semi-implicit travel after `n` substeps of `h`: each substep adds the
/// slope's acceleration, then moves.
fn closed_form(substeps: usize) -> f64 {
    let h = 1. / 240.;
    let a = 10. * f64::from(SLOPE).sin();
    let n = substeps as f64;
    f64::from(SPEED) * n * h + a * h * h * n * (n + 1.) / 2.
}

fn worst(readings: &[(f64, f64)]) -> (f64, f64) {
    readings
        .iter()
        .enumerate()
        .fold((0., 0.), |(lag, lift), (tick, &(along, off))| {
            let expected = closed_form(4 * (tick + 1));
            (lag.max((along - expected).abs()), lift.max(off.abs()))
        })
}

/// The candidate charge keeps the drift.
#[test]
fn the_reduced_spin_candidate_keeps_the_drift() {
    let (readings, clamps) = slide(10, true);
    let (lag, lift) = worst(&readings);
    println!("candidate spinning slide: travel {:.6} of {:.6}, worst lag {lag:.6}, lift {lift:.6}, {clamps} clamps",
        readings[0].0, closed_form(4));
    assert_eq!(clamps, 0);
    assert!(lag < 1e-3, "lag {lag}");
    assert!(lift < 5e-3, "lift {lift}");
}

/// The sweep as it is charges the whole spin and clamps the slide on its
/// first tick; the candidate's check refuses it.
#[test]
fn charging_the_whole_spin_clamps_the_slide() {
    let (readings, clamps) = slide(10, false);
    let (lag, _) = worst(&readings);
    println!(
        "whole-spin slide: travel {:.6} of {:.6}, {clamps} clamps",
        readings[0].0,
        closed_form(4)
    );
    assert!(clamps > 0 && lag > 0.5, "lag {lag}, {clamps} clamps");
}
