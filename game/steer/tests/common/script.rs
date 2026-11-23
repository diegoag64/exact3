//! 600-tick, 300-mover deterministic game exercising every steering behaviour
//! and hashing every produced [`Steer`] into a single digest.

use exact_game_core::data::Hasher;
use exact_game_core::math::{sin_cos, Pose, Quat, Vec3};
use exact_game_core::{
    components, Data, Entity, Game, Identity, Input, Registration, Sim, Transform, World, WorldPose,
};
use exact_game_spatial::{self as spatial, Extent, Filter, Grid};
use exact_game_steer::{
    arrive, avoid, blend_priority, blend_weighted, evade, flee, follow, pursue, school_each, seek,
    wander, Limits, Plane, SchoolRule, Steer,
};

struct CellFour;
impl Grid for CellFour {
    const CELL: f32 = 4.0;
    const COARSE: u32 = 64;
}

/// Mover role in the 300-entity script (saved component).
#[derive(Clone, Copy, Debug, PartialEq, Data)]
#[data(name = "exact.steer.test.role")]
pub struct Role {
    /// 0=seek, 1=arrive, 2=flee, 3=pursue, 4=evade, 5=wander, 6=follow, 7=avoid_prio,
    /// 8=avoid_weight, 9=school.
    pub kind: u8,
    /// 0=Xy, 1=Xz, 2=3D.
    pub space: u8,
    pub waypoint: u32,
    pub velocity: Vec3,
    pub target: Vec3,
}

/// Running digest of every [`Steer`] produced across all ticks (saved resource).
#[derive(Clone, Copy, Debug, PartialEq, Data)]
#[data(name = "exact.steer.test.digest")]
pub struct SteerDigest(pub u64);

components! {
    saved: [Role],
    resources: [SteerDigest],
}

fn space_plane(space: u8) -> Option<Plane> {
    match space {
        0 => Some(Plane::Xy),
        1 => Some(Plane::Xz),
        _ => None,
    }
}

fn hash_steer(h: &mut Hasher, s: Steer) {
    let f = |h: &mut Hasher, x: f32| h.raw(&x.to_bits().to_le_bytes());
    f(h, s.velocity.x);
    f(h, s.velocity.y);
    f(h, s.velocity.z);
    f(h, s.facing.x);
    f(h, s.facing.y);
    f(h, s.facing.z);
    f(h, s.facing.w);
}

fn pose_at(pos: Vec3, angle: f32, plane: Option<Plane>) -> Pose {
    let rotation = match plane {
        Some(Plane::Xy) => Quat::from_axis_angle(Vec3::Z, angle),
        _ => Quat::from_axis_angle(Vec3::Y, angle),
    };
    Pose {
        translation: pos,
        rotation,
        scale: Vec3::ONE,
    }
}

struct SteerDemo;

impl Game for SteerDemo {
    type Args = ();

    fn registration() -> Registration {
        spatial::register::<CellFour>(Registration::new().list(list()))
    }

    fn setup(w: &mut World, _: &()) {
        // 300 movers: 150 individual (15..30 per behaviour) + 150 schoolers.
        for i in 0..300u32 {
            let angle = (i as f32 * 0.73) - 3.0;
            let (s, c) = sin_cos(angle);
            let (kind, space, pos, target) = if i < 150 {
                let kind = (i / 15) as u8;
                // 0..=8 cover seek, arrive, flee, pursue, evade, wander, follow, avoid_prio, avoid_weight.
                let kind = kind.min(8);
                let space = (i % 3) as u8;
                let base = Vec3::new(
                    (i as f32 % 15.0) * 2.5 - 18.0,
                    (i / 15) as f32 * 2.0 - 9.0,
                    ((i * 7) % 11) as f32 - 5.0,
                );
                let pos = match space {
                    0 => Vec3::new(base.x, base.y, 0.0),
                    1 => Vec3::new(base.x, 0.0, base.z),
                    _ => base,
                };
                let target = pos
                    + Vec3::new(
                        c * 14.0,
                        if space == 1 { 0.0 } else { s * 14.0 },
                        if space == 0 { 0.0 } else { -c * 10.0 },
                    );
                (kind, space, pos, target)
            } else {
                let idx = i - 150;
                let gx = (idx % 15) as f32 * 1.8 - 12.6;
                let gy = (idx / 15) as f32 * 1.8 - 8.1;
                (9, 0, Vec3::new(gx, gy, 0.0), Vec3::ZERO)
            };
            let plane = space_plane(space);
            let p = pose_at(pos, angle, plane);
            let role = Role {
                kind,
                space,
                waypoint: 0,
                velocity: Vec3::new(c * 2.0, if space == 1 { 0.0 } else { s * 2.0 }, 0.0),
                target,
            };
            if kind == 9 {
                w.spawn((Transform(p), Extent { half: Vec3::ZERO }, role));
            } else {
                w.spawn((Transform(p), role));
            }
        }
        w.insert_resource(SteerDigest(0));
    }

    fn tick(w: &mut World, _: &Input, _: &()) {
        let prev = w.resource::<SteerDigest>().0;
        let mut h = Hasher::new();
        h.raw(&prev.to_le_bytes());
        step_and_hash(w, Some(&mut h));
        *w.resource_mut::<SteerDigest>() = SteerDigest(h.finish());
    }
}

fn step_and_hash(w: &mut World, mut hasher: Option<&mut Hasher>) {
    let hz = w.hz();
    let dt = w.dt();
    let mut actors: Vec<(Entity, Pose, Role)> = Vec::with_capacity(300);
    let mut schoolers: Vec<Entity> = Vec::with_capacity(150);
    w.query::<(&Transform, &Role)>()
        .for_each_entity(|e, (tf, role)| {
            actors.push((e, tf.0, *role));
            if role.kind == 9 {
                schoolers.push(e);
            }
        });

    let mut updates: Vec<(Entity, Steer, Option<u32>)> = Vec::with_capacity(300);

    // Individual behaviours (0..=8).
    let tick_f = w.tick().0 as f32 * dt;
    let (ts, tc) = sin_cos(tick_f * 0.7);
    let moving_anchor = Vec3::new(tc * 8.0, ts * 8.0, tc * 6.0);
    let moving_vel = Vec3::new(-ts * 5.6, tc * 5.6, -ts * 4.2);

    for &(e, pose, role) in &actors {
        if role.kind == 9 {
            continue;
        }
        let plane = space_plane(role.space);
        let limits = Limits::new(6.0, 4.0, hz).with_plane(plane);
        let mut next_wp = None;
        let steer = match role.kind {
            0 => seek(pose, role.target, 0.05, limits),
            1 => arrive(pose, role.target, 4.0, 0.05, limits),
            2 => flee(pose, moving_anchor, 18.0, limits),
            3 => pursue(pose, moving_anchor, moving_vel, 120, 0.05, limits),
            4 => evade(pose, moving_anchor, moving_vel, 22.0, 120, limits),
            5 => wander(pose, |i| w.roll_n(e, "exact.steer.wander", i), limits),
            6 => {
                let path = [
                    role.target,
                    role.target + Vec3::new(0.0, 6.0, 4.0),
                    role.target + Vec3::new(-8.0, 6.0, -4.0),
                    Vec3::ZERO,
                ];
                let (s, idx) = follow(pose, &path, role.waypoint as usize, 0.6, 0.05, limits);
                next_wp = Some(idx as u32);
                s
            }
            7 => {
                let obs = (pose.translation + role.target) * 0.5;
                let av = avoid(pose, obs, 1.5, 60, limits);
                let sk = seek(pose, role.target, 0.05, limits);
                blend_priority(pose, &[av, sk], 0.1, limits)
            }
            _ => {
                let obs = (pose.translation + role.target) * 0.5;
                let av = avoid(pose, obs, 1.5, 60, limits);
                let sk = seek(pose, role.target, 0.05, limits);
                blend_weighted(pose, &[(av, 2.5), (sk, 1.0)], limits)
            }
        };
        updates.push((e, steer, next_wp));
    }

    // Batched school (150 movers in XY plane).
    let school_rule = SchoolRule::new(4.5, 10, Limits::new(5.0, 4.0, hz).in_plane(Plane::Xy))
        .with_separation(1.5, 6.0)
        .with_weights(6.0, 2.0, 1.0)
        .with_filter(Filter::ALL);
    let mut school_out = vec![Steer::ZERO; schoolers.len()];
    {
        let view = spatial::of(w);
        school_each(&view, &schoolers, &school_rule, &mut school_out);
    }
    for (&e, &steer) in schoolers.iter().zip(school_out.iter()) {
        updates.push((e, steer, None));
    }

    // Apply all steers after reading every pose.
    for (e, steer, next_wp) in updates {
        if let Some(h) = hasher.as_deref_mut() {
            hash_steer(h, steer);
        }
        if let Some(mut tf) = w.get_mut::<Transform>(e) {
            tf.0.translation += steer.velocity * dt;
            tf.0.rotation = steer.facing;
        }
        if let Some(mut role) = w.get_mut::<Role>(e) {
            role.velocity = steer.velocity;
            if let Some(wp) = next_wp {
                role.waypoint = wp;
            }
        }
    }
    // Verify WorldPose is readable on schoolers after propagate (next tick).
    let _ = w.query::<&WorldPose>().iter().next();
}

/// Runs the 600-tick, 300-mover script and returns `(world_hash, steer_digest)`.
pub fn run_600() -> (u64, u64) {
    let mut sim = Sim::new::<SteerDemo>((), 0x57ee_0600, Identity::default()).unwrap();
    sim.step(600);
    let digest = sim.world().resource::<SteerDigest>().0;
    (sim.hash(), digest)
}

/// Returns only the 600-tick steer digest, for cross-architecture binaries.
#[allow(dead_code)]
pub fn digest_600() -> u64 {
    run_600().1
}
