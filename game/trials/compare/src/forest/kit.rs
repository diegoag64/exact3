//! What exact2's engine does for the forest and exact3's core does not, ported as
//! game code so both engines do the same work: the world's generator, the
//! character's `Move`, the exponential ease, the camera's follow (which exact2
//! runs after every tick), the emitters' saved step (which the forest calls in its
//! tick) and the nearest entity in the plane.

use crate::geom::{looking_at, normalize};
use exact_game_core::math::{exp, sqrt, Pose, Vec3};
use exact_game_core::{Data, Entity, Stored, Transform, World, WorldPose};

/// exact2's world generator: PCG-XSH-RR 64/32 with a fixed odd increment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
pub struct Rng {
    pub state: u64,
}

impl Rng {
    /// Seeded with PCG's two-step initialization.
    pub fn new(seed: u64) -> Rng {
        let mut r = Rng { state: 0 };
        r.next_u32();
        r.state = r.state.wrapping_add(seed);
        r.next_u32();
        r
    }

    pub fn next_u32(&mut self) -> u32 {
        let old = self.state;
        self.state = old
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (((old >> 18 ^ old) >> 27) as u32).rotate_right((old >> 59) as u32)
    }

    fn next_f32(&mut self) -> f32 {
        (self.next_u32() >> 8) as f32 * (1.0 / 16777216.0)
    }

    /// A number in `start..end`, mixed in double precision.
    pub fn range(&mut self, start: f32, end: f32) -> f32 {
        assert!(start.is_finite() && end.is_finite() && start < end);
        let t = self.next_f32() as f64;
        let n = ((1.0 - t) * start as f64 + t * end as f64) as f32;
        n.min(below(end)).max(start)
    }

    /// A trial that succeeds with probability `p`.
    pub fn chance(&mut self, p: f32) -> bool {
        assert!((0.0..=1.0).contains(&p), "a probability is in [0, 1]");
        self.next_f32() < p
    }
}

/// The largest float below a finite `x`.
fn below(x: f32) -> f32 {
    match x {
        0.0 => -f32::from_bits(1),
        _ if x > 0.0 => f32::from_bits(x.to_bits() - 1),
        _ => f32::from_bits(x.to_bits() + 1),
    }
}

/// A draw from the world's generator.
pub fn rand(w: &World, start: f32, end: f32) -> f32 {
    w.resource_mut::<Rng>().range(start, end)
}

/// A trial on the world's generator.
pub fn chance(w: &World, p: f32) -> bool {
    w.resource_mut::<Rng>().chance(p)
}

/// Accelerates a planar velocity toward a wish at `accel`, or brakes at `brake`
/// when the wish is zero, arriving exactly. `y` is untouched.
pub struct Move {
    pub speed: f32,
    pub accel: f32,
    pub brake: f32,
}

impl Move {
    pub fn step(&self, velocity: &mut Vec3, wish: Vec3, dt: f32) {
        let wish = clamp_length_max(Vec3::new(wish.x, 0.0, wish.z), 1.0);
        let target = wish * self.speed;
        let current = Vec3::new(velocity.x, 0.0, velocity.z);
        let delta = target - current;
        let distance = delta.length();
        let step = if wish == Vec3::ZERO {
            self.brake
        } else {
            self.accel
        } * dt;
        let next = match distance <= step {
            true => target,
            false => current + delta * (step / distance),
        };
        velocity.x = next.x;
        velocity.z = next.z;
    }
}

fn clamp_length_max(v: Vec3, max: f32) -> Vec3 {
    let squared = v.length_squared();
    match squared > max * max {
        true => v / sqrt(squared) * max,
        false => v,
    }
}

/// Approaches `target` with time constant `lag`, snapping within 0.1 mm. exact2
/// computes the fraction as `-expm1(-dt / lag)`; the core has no `expm1`, so this
/// is `1 - exp(-dt / lag)`, which differs in the last bits.
pub fn ease(current: Vec3, target: Vec3, lag: f32, dt: f32) -> Vec3 {
    if lag == 0.0 {
        return target;
    }
    let fraction = 1.0 - exp(-dt / lag);
    let next = current + (target - current) * fraction;
    match (target - next).length_squared() <= 1e-8 {
        true => target,
        false => next,
    }
}

/// A camera that trails an entity: exact2's `Follow`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Follow {
    pub target: Entity,
    pub offset: Vec3,
    pub look_at_offset: Vec3,
    pub lag: f32,
    pub initialized: bool,
}

/// Steps every follower, as exact2 does after each tick and, with
/// `placement_only`, once after setup. Every follower and target here is a root,
/// so its transform is its place in the world.
pub fn follow(w: &World, placement_only: bool) {
    let mut followers = Vec::new();
    w.query::<&Follow>()
        .for_each_entity(|e, f| followers.push((e, *f)));
    for (e, f) in followers {
        if placement_only && f.initialized {
            continue;
        }
        let target = w.require::<Transform>(f.target).0.translation + f.offset;
        let current = w.require::<Transform>(e).0;
        let next = match f.initialized {
            true => ease(current.translation, target, f.lag, w.dt()),
            false => target,
        };
        let aim = next - f.offset + f.look_at_offset;
        let mut pose = Pose {
            translation: next,
            ..current
        };
        if next != aim {
            let forward = normalize(aim - next);
            let previous_up = match f.initialized {
                true => current.rotation.rotate(Vec3::Y),
                false => Vec3::Y,
            };
            let transported = previous_up - forward * previous_up.dot(forward);
            let up = if transported.length_squared() > 1e-12 {
                normalize(transported)
            } else if forward.cross(Vec3::Y).length_squared() > 1e-6 {
                Vec3::Y
            } else {
                Vec3::Z
            };
            pose = looking_at(pose, aim, up);
        }
        *w.require_mut::<Transform>(e) = Transform(pose);
        w.require_mut::<Follow>(e).initialized = true;
    }
}

/// The world-wide budget of live particles.
const PARTICLE_BUDGET: u32 = 65_536;

/// One tick's admitted births.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Birth {
    pub tick: u64,
    pub count: u32,
    pub key: u64,
    pub lifetime: f32,
}

/// An emitter's saved intent and state: what exact2 saves of an `Emitter`. Its
/// look (shape, speed, colours) is a renderer's, and left out.
#[derive(Clone, Debug, Default, PartialEq, Data)]
pub struct Emitter {
    pub running: bool,
    pub rate: f32,
    pub lifetime: f32,
    pub seed: u64,
    pub age: u64,
    pub stream: u64,
    pub fraction: f64,
    pub burst: u32,
    pub bursts: u64,
    pub alive: u32,
    pub dropped: u64,
    #[data(owned)]
    pub births: Vec<Birth>,
}

impl Emitter {
    /// exact2's `Emitter::sparks()`, with a rate, a lifetime and a seed.
    pub fn sparks(rate: f32, lifetime: f32, seed: u64) -> Emitter {
        Emitter {
            running: true,
            rate,
            lifetime,
            seed,
            ..Emitter::default()
        }
    }

    fn valid(&self) -> bool {
        self.rate.is_finite() && self.rate >= 0.0 && self.lifetime.is_finite()
    }
}

fn mix(mut n: u64) -> u64 {
    n = (n ^ (n >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    n = (n ^ (n >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    n ^ (n >> 31)
}

/// Advances every emitter's saved state once: births that outlived their lifetime
/// retire, and this tick's births are admitted under the budget, in entity order.
pub fn emit_step(w: &World) {
    let hz = w.hz() as f64;
    let mut alive = 0u32;
    w.query::<&mut Emitter>().for_each(|mut e| {
        if !e.valid() {
            return;
        }
        let idle = !(e.running && e.rate > 0.0) && e.alive == 0 && e.burst == 0;
        if idle && e.births.is_empty() {
            return;
        }
        e.age += 1;
        let age = e.age;
        let lived = |b: &Birth, since: u64| (since - b.tick.min(since)) as f64 / hz;
        e.births
            .retain(|b| lived(b, age.saturating_sub(1)) < b.lifetime as f64);
        e.alive = e
            .births
            .iter()
            .filter(|b| lived(b, age) < b.lifetime as f64)
            .map(|b| b.count)
            .sum();
        alive = alive.saturating_add(e.alive);
    });
    let mut left = PARTICLE_BUDGET.saturating_sub(alive);
    w.query::<&mut Emitter>().for_each(|mut e| {
        if !e.valid() {
            return;
        }
        if e.running {
            e.fraction += e.rate as f64 / hz;
        }
        let rate = e.fraction as u32;
        e.fraction -= rate as f64;
        let wanted = rate.saturating_add(e.burst);
        e.bursts += u64::from(e.burst > 0);
        e.burst = 0;
        let count = wanted.min(left);
        if count > 0 {
            let (tick, key, lifetime) = (e.age, mix(e.seed).wrapping_add(e.stream), e.lifetime);
            e.births.push(Birth {
                tick,
                count,
                key,
                lifetime,
            });
        }
        e.stream = e.stream.wrapping_add(u64::from(wanted) * 8);
        e.alive += count;
        e.dropped = e.dropped.saturating_add(u64::from(wanted - count));
        left -= count;
    });
}

/// The nearest entity with a `C` that `keep` accepts within `radius` of `origin`
/// in the plane, ties to the lower entity: exact2's `nearest_xz_where`. The
/// origin is a root, so its transform is its place; each candidate's place is its
/// world pose.
pub fn nearest_xz<C: Stored>(
    w: &World,
    origin: Entity,
    radius: f32,
    keep: impl Fn(&C) -> bool,
) -> Option<Entity> {
    let at = w.require::<Transform>(origin).0.translation;
    let mut best: Option<(Entity, f32)> = None;
    w.query::<(&C, &WorldPose)>()
        .for_each_entity(|e, (c, pose)| {
            if e == origin {
                return;
            }
            let mut delta = pose.0.translation - at;
            delta.y = 0.0;
            let distance = delta.length_squared();
            let nearer = best.is_none_or(|(_, d)| distance.total_cmp(&d).is_lt());
            if distance <= radius * radius && keep(c) && nearer {
                best = Some((e, distance));
            }
        });
    best.map(|(e, _)| e)
}
