//! Worlds built from raw rows only, as an earlier tree admitted them: every
//! reserved byte value on a resting body, compounds with and without a mass
//! row, and a raw kinematic target. Each is stepped and its saved bytes or
//! refusal digested every tick; the digests are compared with those an
//! earlier tree's build recorded (`earlier_rows.txt` beside the tier's tests).
use super::tier::*;
use exact_game_collide::{Collider, Shape};
use exact_game_core::{Entity, Game, Identity, Input, Sim, Transform, World};
use exact_game_math::{Pose, Vec3};

struct Raw;
impl Game for Raw {
    type Args = ();
    fn registration() -> exact_game_core::Registration {
        physics::register(exact_game_core::Registration::new())
    }
    fn setup(w: &mut World, _: &()) {
        let limits = physics::Limits {
            max_bodies: 16,
            max_colliders: 16,
            max_entity_slots: 32,
            max_active_pairs: 64,
            max_manifolds: 64,
            max_touching_pairs: 64,
            max_map_row_slots: 64,
            max_constraint_rows: 256,
            max_scratch_bytes: 1 << 20,
            ..physics::Limits::default()
        };
        physics::initialize(w, Some(limits));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

fn at(x: f32, y: f32) -> Transform {
    Transform(Pose {
        translation: Vec3::new(x, y, 0.),
        ..Pose::IDENTITY
    })
}

fn body(w: &mut World, x: f32, y: f32, kind: u8, shape: Shape, mass: bool) -> Entity {
    let e = w.spawn((
        at(x, y),
        Collider::new(shape),
        physics::Material {
            friction: 0.5,
            restitution: 0.,
        },
    ));
    physics::set(w, e, rigid(kind, [0, 0]));
    if mass {
        physics::set(w, e, unit_mass());
    }
    physics::set(w, e, Velocity::default());
    e
}

fn floor(w: &mut World) {
    let half = Vec3::new(20., 0.5, 20.);
    body(w, 0., -0.5, 0, Shape::Box { half }, true);
}

type Case = (String, Box<dyn Fn(&mut World)>);

/// The cases, each built in one edit.
fn cases() -> Vec<Case> {
    let mut out: Vec<Case> = Vec::new();
    for r0 in [0u8, 1, 2, 0x80, 0xff] {
        for r1 in [0u8, 1] {
            out.push((
                format!("resting reserved [{r0}, {r1}]"),
                Box::new(move |w| {
                    floor(w);
                    let e = body(w, 0., 0.5, 2, Shape::Sphere { radius: 0.5 }, true);
                    physics::set(w, e, rigid(2, [r0, r1]));
                }),
            ));
        }
    }
    for mass in [true, false] {
        out.push((
            format!("compound with mass row {mass}"),
            Box::new(move |w| {
                floor(w);
                let root = w.spawn((at(0., 1.),));
                physics::set(w, root, rigid(2, [0, 0]));
                if mass {
                    physics::set(w, root, unit_mass());
                }
                physics::set(w, root, Velocity::default());
                for x in [-0.5, 0.5] {
                    let half = Vec3::new(0.25, 0.25, 0.25);
                    let child = w.spawn((at(x, 0.), Collider::new(Shape::Box { half })));
                    w.set_parent(child, Some(root)).unwrap();
                }
            }),
        ));
    }
    out.push((
        "raw kinematic target".into(),
        Box::new(|w| {
            floor(w);
            let half = Vec3::new(1., 0.25, 1.);
            let platform = body(w, 0., 1., 1, Shape::Box { half }, false);
            body(w, 0., 1.75, 2, Shape::Sphere { radius: 0.5 }, true);
            let pose = Pose {
                translation: Vec3::new(0.25, 1., 0.),
                ..Pose::IDENTITY
            };
            w.insert(platform, physics::KinematicTarget { pose, active: 1 });
        }),
    ));
    out
}

fn digest(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
    })
}

/// One line a case: its name, then each tick's save digest or refusal.
pub fn record(ticks: usize) -> Vec<String> {
    cases()
        .into_iter()
        .map(|(name, build)| {
            let mut sim = Sim::new::<Raw>((), 3, Identity::default()).unwrap();
            sim.edit(|w| build(w));
            let mut line = name;
            for _ in 0..ticks {
                let word = match sim.edit(physics::step) {
                    Ok(_) => format!("{:016x}", digest(&sim.save())),
                    Err(e) => format!("{e:?}").replace(' ', "_"),
                };
                line.push(' ');
                line.push_str(&word);
            }
            line
        })
        .collect()
}

#[cfg(test)]
#[allow(dead_code)]
pub(crate) fn rolling_platform() -> Sim {
    let (_, build) = cases()
        .into_iter()
        .find(|case| case.0 == "raw kinematic target")
        .unwrap();
    let mut sim = Sim::new::<Raw>((), 3, Identity::default()).unwrap();
    sim.edit(|w| build(w));
    sim
}
