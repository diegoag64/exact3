//! Generated free-flight worlds. Momentum and twice the energy per unit mass
//! are reconstructed from a uniform solid's dimensions and its public pose
//! and velocity. No solver mass row or angular integration code enters the oracle.
use exact_game_core::{
    math::{Pose, Quat, Vec3},
    *,
};
use exact_game_physics_3d::{self as p, BodyDef, BodyShape, Motion, Shape, Velocity3D};

struct Free<const HZ: u32>;
impl<const HZ: u32> Game for Free<HZ> {
    type Args = ();
    fn registration() -> Registration {
        p::register(Registration::new().hz(HZ))
    }
    fn setup(w: &mut World, _: &()) {
        let mut limits = p::Limits::sized(64, 64, 0);
        limits.max_substeps = 8;
        p::initialize(w, Some(limits));
        let mut config = w.resource_mut::<p::PhysicsConfig>();
        config.dt = 1. / HZ as f32;
        config.contact_hertz = 1.;
    }
    fn tick(w: &mut World, _: &Input, _: &()) {
        assert_eq!(p::step(w).unwrap().scalar_visits, 0);
    }
}

fn diagonal(a: Vec3, v: Vec3) -> Vec3 {
    Vec3::new(a.x * v.x, a.y * v.y, a.z * v.z)
}

fn moments(half: Vec3) -> Vec3 {
    let h = diagonal(half, half);
    Vec3::new(h.y + h.z, h.z + h.x, h.x + h.y) / 3.
}

#[derive(Clone, Copy)]
struct Top {
    root: Entity,
    inertia: Vec3,
    initial: Vec3,
    twice_energy: f32,
}

impl Top {
    fn errors(self, q: Quat, spin: Vec3) -> [f32; 2] {
        let l = q.rotate(diagonal(self.inertia, q.inverse().rotate(spin)));
        [
            (l - self.initial).length() / self.initial.length(),
            spin.dot(l) / self.twice_energy - 1.,
        ]
    }
}

#[derive(Default)]
struct Range {
    momentum: f32,
    loss: f32,
    gain: f32,
}

impl Range {
    fn conserved(&self, limit: f32) -> bool {
        self.momentum <= limit && self.loss >= -limit && self.gain <= limit
    }

    fn observe(&mut self, [momentum, energy]: [f32; 2]) {
        assert!(momentum.is_finite() && energy.is_finite());
        self.momentum = self.momentum.max(momentum);
        self.loss = self.loss.min(energy);
        self.gain = self.gain.max(energy);
    }
}

fn measure<const HZ: u32>(
    hash: &mut data::Hasher,
    ranges: &mut [Range; 3],
    ticks: u32,
    configure: fn(&mut World),
) -> usize {
    let mut returns = 0;
    for substeps in [1, 2, 4, 8] {
        let mut game = Sim::new::<Free<HZ>>((), 0, Identity::default()).unwrap();
        let (tops, middle) = game.edit(|w| {
            configure(w);
            w.resource_mut::<p::PhysicsConfig>().substeps = substeps;
            let mut tops = Vec::new();
            let mut middle = None;
            for half in [
                Vec3::ONE,
                Vec3::new(0.1, 0.3, 0.5),
                Vec3::new(0.025, 0.7, 1.),
                Vec3::new(1., 0.07, 0.05),
            ] {
                let (shape, inertia) = if half == Vec3::ONE {
                    (Shape::Sphere { radius: 1. }, Vec3::splat(0.4))
                } else {
                    (Shape::Box { half }, moments(half))
                };
                for axis in [
                    Vec3::X,
                    Vec3::Y,
                    Vec3::Z,
                    Vec3::new(2., 3., 7.) / 7.,
                    Vec3::new(0.01, 1., 0.01),
                ] {
                    for speed in [0.25, 7., 21.] {
                        let pose = Pose {
                            translation: Vec3::X * (4 * tops.len()) as f32,
                            ..Pose::IDENTITY
                        };
                        let mut def = BodyDef::new(Motion::Dynamic, pose);
                        def.gravity_scale = 0.;
                        def.angular_velocity = axis * speed;
                        def.sleep_allowed = false;
                        let mut part = BodyShape::new(shape);
                        part.touches = 0;
                        let root = p::spawn_body(w, def, &[part]).unwrap();
                        let initial = diagonal(inertia, def.angular_velocity);
                        let top = Top {
                            root,
                            inertia,
                            initial,
                            twice_energy: initial.dot(def.angular_velocity),
                        };
                        if half == Vec3::new(0.1, 0.3, 0.5)
                            && axis == Vec3::new(0.01, 1., 0.01)
                            && speed == 21.
                        {
                            middle = Some(top);
                        }
                        tops.push(top);
                    }
                }
            }
            (tops, middle.unwrap())
        });
        let mut flipped = false;
        let mut returned = false;
        for tick in 1..=ticks {
            game.step(1);
            let world = game.world();
            for top in &tops {
                let q = world.require::<Transform>(top.root).0.rotation;
                let [x, y, z] = world.require::<Velocity3D>(top.root).angular;
                let w = Vec3::new(x, y, z);
                let errors = top.errors(q, w);
                ranges[2].observe(errors);
                if tick == 1 || tick == 1000 {
                    ranges[usize::from(tick == 1000)].observe(errors);
                }
                for scalar in [q.w, q.x, q.y, q.z, x, y, z] {
                    hash.bytes(&scalar.to_bits().to_le_bytes());
                }
            }
            // Perturb the middle axis of the (0.1, 0.3, 0.5) box. Its
            // material Y axis reverses relative to the fixed world momentum.
            let q = world.require::<Transform>(middle.root).0.rotation;
            let alignment = q.rotate(Vec3::Y).dot(middle.initial.normalize_or_zero());
            flipped |= alignment < -0.95;
            returned |= flipped && alignment > 0.95;
        }
        returns += usize::from(returned);
    }
    returns
}

// Each tick's public spin and pose must match the declared spin advanced
// over the same four substeps.
pub fn soft_lock_flights(ticks: u32, lift: f32, configure: fn(&mut World)) -> (usize, usize) {
    let mut sim = Sim::new::<Free<60>>((), 0, Identity::default()).unwrap();
    let spin = Vec3::new(2., 3., 7.);
    let mut flights = sim.edit(|w| {
        configure(w);
        let mut flights = Vec::new();
        for rotation in [
            Quat::from_axis_angle(Vec3::new(1., -2., 3.).normalize_or_zero(), 0.8),
            Quat::from_axis_angle(Vec3::new(2., 3., -1.).normalize_or_zero(), 1.9),
        ] {
            for inverse in [
                [1e-9, 2., 3., 0., 0., 0.],
                [3., 1e-9, 2., 0., 0., 0.],
                [2., 3., 1e-9, 0., 0., 0.],
                [1., 1. + f32::EPSILON, 2., 1., 0., 0.],
            ] {
                for scale in [1., 1e-16] {
                    let pose = Pose {
                        translation: Vec3::X * (4 * flights.len()) as f32,
                        rotation,
                        ..Pose::IDENTITY
                    };
                    let mut def = BodyDef::new(Motion::Dynamic, pose);
                    def.gravity_scale = 0.;
                    def.sleep_allowed = false;
                    def.angular_velocity = spin;
                    let mut inertia = inverse;
                    for value in &mut inertia[..3] {
                        *value += lift;
                    }
                    def.mass = p::BodyMass::Explicit(p::MassProps3D {
                        inv_mass: 1.,
                        inv_inertia: inertia.map(|x| x * scale),
                        ..Default::default()
                    });
                    let part = BodyShape::new(Shape::Sphere { radius: 0.5 });
                    let root = p::spawn_body(w, def, &[part]).unwrap();
                    flights.push((root, rotation, true));
                }
            }
        }
        flights
    });
    for _ in 0..ticks {
        sim.step(1);
        for (root, rotation, held) in &mut flights {
            for _ in 0..4 {
                *rotation = p::integrate_quat(*rotation, spin, 1. / 240.).unwrap();
            }
            *held &= sim.world().require::<Transform>(*root).0.rotation == *rotation
                && sim.world().require::<Velocity3D>(*root).angular == [spin.x, spin.y, spin.z];
        }
    }
    (flights.iter().filter(|f| f.2).count(), flights.len())
}

/// Return the first-tick momentum error and number of flips that returned
/// when the momentum, energy or middle-axis checks fail.
pub fn read_family(ticks: u32, configure: fn(&mut World)) -> Result<u64, (f32, usize)> {
    let (held, total) = soft_lock_flights(ticks, 0., configure);
    assert_eq!(held, total, "soft locks holding the declared spin and pose");
    let mut hash = data::Hasher::new();
    let mut ranges = std::array::from_fn(|_| Range::default());
    let mut returns = 0;
    for measure in [measure::<30>, measure::<60>, measure::<120>, measure::<240>] {
        returns += measure(&mut hash, &mut ranges, ticks, configure);
    }
    let first_momentum = ranges[0].momentum;
    let mut accepted = ticks == 1 || returns == 16;
    for (time, r) in ["first", "thousandth", "all"].into_iter().zip(ranges) {
        if time == "thousandth" && ticks < 1000 {
            continue;
        }
        #[cfg(not(target_arch = "wasm32"))]
        eprintln!(
            "{time}: |dL|/|L| {} dE/E [{}, {}]",
            r.momentum, r.loss, r.gain
        );
        accepted &= r.conserved(if time == "first" { 2e-6 } else { 8e-5 });
    }
    if accepted {
        Ok(hash.finish())
    } else {
        Err((first_momentum, returns))
    }
}
