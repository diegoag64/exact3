//! A fixed script whose answers are digested: fifty characters walking among
//! boxes and ramps, and blocking one another; six sensors circling through them;
//! and rays, sweeps and overlaps from fixed places, every tick. Every contact
//! list, every `Walked` and every answer is folded into a saved digest. The test
//! pins it; the examples print it on this machine and as wasm32
//! (`scripts/three-architectures`).

use exact_game_collide::{self as collide, Cast, Collider, Filter, Hit, Phase, Probe, Ray, Shape};
use exact_game_core::data::Hasher;
use exact_game_core::math::{self, Pose, Quat, Vec3};
use exact_game_core::*;
use exact_game_physics_kinematic::{self as kinematic, touching, walk, Character, Limits, Walked};
use exact_game_spatial::Grid;

pub struct Cells;
impl Grid for Cells {
    const CELL: f32 = 2.0;
    const COARSE: u32 = 64;
}

pub struct Bound;
impl Limits for Bound {
    const PAIRS: usize = 256;
}

pub mod digest {
    use exact_game_core::Data;

    /// Everything the script has answered, folded.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
    pub struct Digest(pub u64);

    exact_game_core::components! { resources: [Digest] }
}

pub use digest::Digest;

/// The layers: the static world, the characters, the sensors.
const WORLD: u32 = 1;
const WALKERS: u32 = 2;
const SENSORS: u32 = 4;

/// A number in `[lo, hi)` from a roll at an address.
fn unit(w: &World, key: impl RollKey, purpose: &str, lo: f32, hi: f32) -> f32 {
    lo + (hi - lo) * ((w.roll(key, purpose) >> 40) as f32 / 16_777_216.0)
}

fn at(translation: Vec3, rotation: Quat) -> Transform {
    Transform(Pose {
        translation,
        rotation,
        ..Pose::IDENTITY
    })
}

pub struct Crowd;

impl Game for Crowd {
    type Args = ();
    fn registration() -> Registration {
        let r = collide::register::<Cells>(Registration::new()).list(digest::list());
        kinematic::register::<Bound>(r)
    }
    fn setup(w: &mut World, _: &()) {
        w.insert_resource(Digest(0));
        touching::begin(w);
        let floor = Shape::Box {
            half: Vec3::new(40.0, 0.5, 40.0),
        };
        w.spawn((
            at(Vec3::new(0.0, -0.5, 0.0), Quat::IDENTITY),
            Collider::new(floor),
        ));
        for i in 0..40u64 {
            let place = Vec3::new(
                unit(w, i, "x", -35.0, 35.0),
                0.0,
                unit(w, i, "z", -35.0, 35.0),
            );
            let turn = Quat::from_axis_angle(Vec3::Y, unit(w, i, "turn", 0.0, 3.0));
            let (shape, place, turn) = match i % 4 {
                0 => {
                    let tilt = Quat::from_axis_angle(Vec3::Z, 0.45);
                    (
                        Shape::Box {
                            half: Vec3::new(3.0, 0.5, 2.0),
                        },
                        place,
                        turn * tilt,
                    )
                }
                1 => (
                    Shape::Box {
                        half: Vec3::new(1.0, 0.15, 1.0),
                    },
                    place + Vec3::new(0.0, 0.15, 0.0),
                    turn,
                ),
                2 => (
                    Shape::Capsule {
                        radius: 0.6,
                        half_height: 1.0,
                    },
                    place + Vec3::new(0.0, 1.6, 0.0),
                    Quat::IDENTITY,
                ),
                _ => (
                    Shape::Box {
                        half: Vec3::new(1.5, 1.5, 0.5),
                    },
                    place + Vec3::new(0.0, 1.5, 0.0),
                    turn,
                ),
            };
            w.spawn((at(place, turn), Collider::new(shape).on(WORLD)));
        }
        for i in 0..50u64 {
            let place = Vec3::new(
                unit(w, i, "cx", -30.0, 30.0),
                3.0,
                unit(w, i, "cz", -30.0, 30.0),
            );
            let mut c = Character::new(0.4, 1.8);
            c.touches = WORLD | WALKERS;
            let body = Collider::new(Shape::Capsule {
                radius: 0.4,
                half_height: 0.5,
            })
            .on(WALKERS)
            .touches(0);
            w.spawn((at(place, Quat::IDENTITY), c, body));
        }
        for i in 0..6u64 {
            let ring = Collider::sensor(Shape::Sphere { radius: 3.0 })
                .on(SENSORS)
                .touches(WALKERS);
            w.spawn((
                at(Vec3::new(i as f32 * 8.0 - 20.0, 1.0, 0.0), Quat::IDENTITY),
                ring,
            ));
        }
    }
    fn tick(w: &mut World, _: &Input, _: &()) {
        let t = w.tick().0;
        let mut h = Hasher::new();
        h.u64(w.resource::<Digest>().0);
        let sensors: Vec<Entity> = w
            .query::<&Collider>()
            .iter()
            .filter(|(_, c)| c.sensor)
            .map(|r| r.0)
            .collect();
        for (i, s) in sensors.iter().enumerate() {
            let (sin, cos) = math::sin_cos(t as f32 * 0.02 + i as f32);
            w.require_mut::<Transform>(*s).0.translation =
                Vec3::new(i as f32 * 8.0 - 20.0 + 6.0 * cos, 1.0, 12.0 * sin);
        }
        for c in &touching::update(w) {
            fold_entity(&mut h, c.low);
            fold_entity(&mut h, c.high);
            h.u64(u64::from(c.phase == Phase::Began));
        }
        let walkers: Vec<Entity> = w.query::<&Character>().iter().map(|r| r.0).collect();
        for e in walkers {
            let leg = (t / 60) as u32;
            let angle = unit(w, e, &format!("heading {leg}"), 0.0, std::f32::consts::TAU);
            let (s, c) = math::sin_cos(angle);
            let walked = walk(w, e, Vec3::new(c * 0.08, -0.1, s * 0.08));
            fold_walked(&mut h, &walked);
        }
        let view = collide::of(w);
        for i in 0..4 {
            let origin = Vec3::new(i as f32 * 10.0 - 15.0, 0.9, -30.0);
            let ray = Ray {
                origin,
                direction: Vec3::new(0.1, 0.0, 1.0),
                max: 60.0,
                filter: Filter::layers(WORLD | WALKERS),
            };
            view.raycast_all(&ray)
                .iter()
                .for_each(|hit| fold_hit(&mut h, hit));
            let cast = Cast {
                shape: Shape::Sphere { radius: 0.5 },
                pose: at(origin + Vec3::new(0.0, 0.5, 0.0), Quat::IDENTITY).0,
                motion: Vec3::new(0.0, 0.0, 50.0),
                filter: Filter::ALL.sensors(),
            };
            if let Some(hit) = view.sweep(&cast) {
                fold_hit(&mut h, &hit);
            }
            let probe = Probe {
                shape: Shape::Box {
                    half: Vec3::new(4.0, 2.0, 4.0),
                },
                pose: at(Vec3::new(i as f32 * 12.0 - 18.0, 1.0, 5.0), Quat::IDENTITY).0,
                filter: Filter::ALL,
            };
            view.overlap(&probe)
                .iter()
                .for_each(|o| fold_entity(&mut h, o.entity));
        }
        drop(view);
        *w.resource_mut::<Digest>() = Digest(h.finish());
    }
}

fn fold_entity(h: &mut Hasher, e: Entity) {
    h.u64(u64::from(e.index) << 32 | u64::from(e.generation));
}

fn fold_vec(h: &mut Hasher, v: Vec3) {
    for x in [v.x, v.y, v.z] {
        h.u64(u64::from(x.to_bits()));
    }
}

fn fold_hit(h: &mut Hasher, hit: &Hit) {
    fold_entity(h, hit.entity);
    h.u64(u64::from(hit.distance.to_bits()));
    fold_vec(h, hit.point);
    fold_vec(h, hit.normal);
}

fn fold_walked(h: &mut Hasher, w: &Walked) {
    fold_vec(h, w.moved);
    h.u64(u64::from(w.grounded));
    w.ground
        .into_iter()
        .chain(w.hit)
        .for_each(|e| fold_entity(h, e));
    fold_vec(h, w.normal);
}

pub const TICKS: u64 = 600;

/// The digest of the script's 600 ticks, and of the world's hash after them.
pub fn digest() -> u64 {
    let mut sim = Sim::new::<Crowd>((), 7, Identity::default()).expect("the script's registration");
    sim.step(TICKS);
    let mut h = Hasher::new();
    h.u64(sim.world().resource::<Digest>().0);
    h.u64(sim.hash());
    h.finish()
}
