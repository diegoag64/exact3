//! Acceptance checks for `exact-game-steer` (checks 1 to 8; check 9 lives in
//! `src/lib.rs` doc tests), written first with every seeded failure retained
//! as a test (LLP 1177.010 W1, W10).

#[path = "common/script.rs"]
mod script;

#[cfg(debug_assertions)]
use exact_game_core::engine::EngineKey;
use exact_game_core::math::{acos, atan2, cos, sqrt, Pose, Quat, Vec3};
#[cfg(debug_assertions)]
use exact_game_core::{data, Capability, Cost};
use exact_game_core::{
    Entity, Game, Identity, Input, Registration, Sim, Transform, World, WorldPose,
};
use exact_game_spatial::{self as spatial, Extent, Filter, Grid};
use exact_game_steer::{
    arrive, avoid, blend_priority, blend_weighted, evade, flee, follow, pursue, school_each,
    school_each_buffered, seek, wander, Limits, Plane, SchoolRule, SchoolScratch, Steer,
    UNIT_TOLERANCE,
};
#[cfg(debug_assertions)]
use exact_game_steer::{school_each_counted, Fault, SchoolWork};

// Pinned 600-tick, 300-mover digest; agrees natively and under wasm32.
const PINNED_DIGEST: u64 = 0x2660_73a9_1a09_ee08;

struct SplitMix(u64);
impl SplitMix {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        let u = (self.next_u64() >> 40) as f32 / 16_777_216.0;
        lo + (hi - lo) * u
    }
    fn vec3(&mut self, lo: f32, hi: f32) -> Vec3 {
        Vec3::new(self.range(lo, hi), self.range(lo, hi), self.range(lo, hi))
    }
    fn quat(&mut self) -> Quat {
        Quat {
            x: self.range(-1.0, 1.0),
            y: self.range(-1.0, 1.0),
            z: self.range(-1.0, 1.0),
            w: self.range(-1.0, 1.0),
        }
        .normalize()
    }
}

fn entities(sim: &Sim) -> Vec<Entity> {
    sim.world()
        .query::<&Transform>()
        .iter()
        .map(|(e, _)| e)
        .collect()
}

fn pose(translation: Vec3, rotation: Quat) -> Pose {
    Pose {
        translation,
        rotation,
        scale: Vec3::ONE,
    }
}
fn step_pose(mut p: Pose, s: Steer, dt: f32) -> Pose {
    p.translation += s.velocity * dt;
    p.rotation = s.facing;
    p
}
fn plane_project(v: Vec3, plane: Option<Plane>) -> Vec3 {
    match plane {
        Some(Plane::Xy) => Vec3::new(v.x, v.y, 0.0),
        Some(Plane::Xz) => Vec3::new(v.x, 0.0, v.z),
        _ => v,
    }
}
fn steer_bits(s: Steer) -> [u32; 7] {
    [
        s.velocity.x,
        s.velocity.y,
        s.velocity.z,
        s.facing.x,
        s.facing.y,
        s.facing.z,
        s.facing.w,
    ]
    .map(f32::to_bits)
}
fn pose_bits(p: Pose) -> [u32; 10] {
    [
        p.translation.x,
        p.translation.y,
        p.translation.z,
        p.rotation.x,
        p.rotation.y,
        p.rotation.z,
        p.rotation.w,
        p.scale.x,
        p.scale.y,
        p.scale.z,
    ]
    .map(f32::to_bits)
}

// ---------------------------------------------------------------------------
// Check 1: Seek and arrive
// ---------------------------------------------------------------------------

fn check_seek_and_arrive(mutate: impl Fn(Limits) -> Limits) -> Result<(), String> {
    // 1a. Hand-computed seek positions at stated ticks (Plane::Xz, hz=10, speed=4).
    let lim = mutate(Limits::new(4.0, 2.0, 10).in_plane(Plane::Xz));
    let target = Vec3::new(0.0, 0.0, -1.0);
    let mut p = Pose::IDENTITY;
    let expected_z = [-0.4f32, -0.8, -1.0, -1.0, -1.0];
    let mut arrived_bits = None;
    for (tick, &ez) in expected_z.iter().enumerate() {
        let s = seek(p, target, 0.01, lim);
        p = step_pose(p, s, lim.dt());
        if (p.translation.z - ez).abs() > 1e-5 || p.translation.x != 0.0 || p.translation.y != 0.0 {
            return Err(format!(
                "seek tick {}: expected (0,0,{ez}), got {:?}",
                tick + 1,
                p.translation
            ));
        }
        if tick == 2 {
            arrived_bits = Some(pose_bits(p));
        } else if tick > 2 && Some(pose_bits(p)) != arrived_bits {
            return Err(format!("seek pose drifted at tick {}", tick + 1));
        }
    }

    // 1b. Hand-computed arrive positions (Plane::Xy, hz=10, speed=10, slow=5).
    let alim = mutate(Limits::new(10.0, 2.0, 10).in_plane(Plane::Xy));
    let atarget = Vec3::new(7.0, 0.0, 0.0);
    let mut ap = Pose::IDENTITY;
    let expected_x = [1.0f32, 2.0, 3.0, 3.8, 4.44, 4.952];
    for (tick, &ex) in expected_x.iter().enumerate() {
        let s = arrive(ap, atarget, 5.0, 0.01, alim);
        ap = step_pose(ap, s, alim.dt());
        if (ap.translation.x - ex).abs() > 1e-4 {
            return Err(format!(
                "arrive tick {}: expected x={ex}, got {}",
                tick + 1,
                ap.translation.x
            ));
        }
    }
    for _ in 0..80 {
        let s = arrive(ap, atarget, 5.0, 0.01, alim);
        ap = step_pose(ap, s, alim.dt());
    }
    let frozen = pose_bits(ap);
    for _ in 0..10 {
        let s = arrive(ap, atarget, 5.0, 0.01, alim);
        ap = step_pose(ap, s, alim.dt());
        if pose_bits(ap) != frozen {
            return Err("arrive pose changed after reaching target".into());
        }
    }

    // 1c. Never passes target at any speed, tick rate, distance, or space.
    for &plane in &[Some(Plane::Xy), Some(Plane::Xz), None] {
        for &hz in &[1u32, 2, 10, 30, 60, 120, 240, 1000] {
            for &speed in &[0.5f32, 10.0, 500.0, 50_000.0] {
                for &dist in &[0.002f32, 0.1, 0.3, 1.0, 7.77] {
                    let l = mutate(Limits::new(speed, 20.0, hz).with_plane(plane));
                    let dir = match plane {
                        Some(Plane::Xy) => Vec3::new(0.6, 0.8, 0.0),
                        _ => Vec3::new(0.6, 0.0, -0.8),
                    };
                    let origin = Vec3::new(13.25, -4.5, 2.75);
                    let goal = origin + dir * dist;
                    let start = pose(origin, Quat::IDENTITY);
                    for mode in [false, true] {
                        let mut cur = start;
                        for step in 0..20 {
                            let s = if mode {
                                arrive(cur, goal, dist * 2.0, 1e-4, l)
                            } else {
                                seek(cur, goal, 1e-4, l)
                            };
                            let away = plane_project(goal - cur.translation, plane);
                            let next = step_pose(cur, s, l.dt());
                            let rem = plane_project(goal - next.translation, plane);
                            if rem.dot(away) < 0.0 {
                                return Err(format!(
                                    "overshoot mode={mode} plane={plane:?} hz={hz} speed={speed} dist={dist} step={step}: rem={rem:?}"
                                ));
                            }
                            cur = next;
                        }
                    }
                }
            }
        }
    }

    // 1d. Facing away turns in place first (zero speed past right angle).
    let turn_lim = mutate(Limits::new(5.0, 3.0, 10).in_plane(Plane::Xz));
    let mut tp = Pose::IDENTITY; // faces -Z
    let behind = Vec3::new(0.0, 0.0, 5.0);
    for tick in 1..=5 {
        let s = seek(tp, behind, 0.01, turn_lim);
        if s.velocity != Vec3::ZERO {
            return Err(format!(
                "tick {tick}: mover facing away moved before clearing right angle: {:?}",
                s.velocity
            ));
        }
        tp = step_pose(tp, s, turn_lim.dt());
        if tp.translation != Vec3::ZERO {
            return Err(format!(
                "tick {tick}: position changed while turning in place"
            ));
        }
    }
    let s6 = seek(tp, behind, 0.01, turn_lim);
    let expected_speed = 5.0 * cos(core::f32::consts::PI - 1.8);
    if (s6.velocity.length() - expected_speed).abs() > 1e-3 {
        return Err(format!(
            "tick 6: expected speed ~{expected_speed}, got {}",
            s6.velocity.length()
        ));
    }
    Ok(())
}

#[test]
fn check_1_seek_and_arrive() {
    check_seek_and_arrive(|l| l).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_1_overshoot_refused() {
    let err = check_seek_and_arrive(|l| l.seeded(Fault::Overshoot)).unwrap_err();
    assert!(
        err.contains("overshoot") || err.contains("seek tick"),
        "{err}"
    );
}

// ---------------------------------------------------------------------------
// Check 2: In a plane (10,000 random calls of every behaviour)
// ---------------------------------------------------------------------------

struct EmptyGrid;
impl Grid for EmptyGrid {
    const CELL: f32 = 4.0;
    const COARSE: u32 = 32;
}

struct PlaneWorld;
impl Game for PlaneWorld {
    type Args = ();
    fn registration() -> Registration {
        spatial::register::<EmptyGrid>(Registration::new())
    }
    fn setup(w: &mut World, _: &()) {
        for i in 0..8u32 {
            let p = pose(
                Vec3::new(
                    (i % 4) as f32 * 2.0,
                    (i / 4) as f32 * 2.0,
                    (i % 3) as f32 - 1.0,
                ),
                Quat::from_axis_angle(Vec3::Z, i as f32 * 0.7),
            );
            w.spawn((Transform(p), Extent { half: Vec3::ZERO }));
        }
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

fn check_steer_finite_unit(s: Steer, label: &str) -> Result<(), String> {
    let vf = s.velocity.x.is_finite() && s.velocity.y.is_finite() && s.velocity.z.is_finite();
    if !vf {
        return Err(format!("{label}: non-finite velocity {:?}", s.velocity));
    }
    let q = s.facing;
    let qf = q.x.is_finite() && q.y.is_finite() && q.z.is_finite() && q.w.is_finite();
    if !qf {
        return Err(format!("{label}: non-finite facing {q:?}"));
    }
    let (x, y, z, w) = (
        f64::from(q.x),
        f64::from(q.y),
        f64::from(q.z),
        f64::from(q.w),
    );
    let len = (x * x + y * y + z * z + w * w).sqrt();
    if (len - 1.0).abs() > f64::from(UNIT_TOLERANCE) {
        return Err(format!("{label}: non-unit facing {q:?} (len={len})"));
    }
    Ok(())
}

fn check_steer_in_plane(s: Steer, plane: Plane, label: &str) -> Result<(), String> {
    check_steer_finite_unit(s, label)?;
    let n = plane.normal();
    let vn = s.velocity.dot(n);
    if vn != 0.0 {
        return Err(format!("{label}: velocity.dot(normal) = {vn} != 0.0"));
    }
    let rn = s.facing.rotate(n);
    if rn != n {
        return Err(format!("{label}: facing.rotate(normal) = {rn:?} != {n:?}"));
    }
    let fn_dot = s.facing.rotate(plane.forward()).dot(n);
    if fn_dot != 0.0 {
        return Err(format!("{label}: forward.dot(normal) = {fn_dot} != 0.0"));
    }
    let tilt_zero = match plane {
        Plane::Xy => s.facing.x == 0.0 && s.facing.y == 0.0,
        Plane::Xz => s.facing.x == 0.0 && s.facing.z == 0.0,
        _ => false,
    };
    if !tilt_zero {
        return Err(format!(
            "{label}: non-zero off-normal quat components {:?}",
            s.facing
        ));
    }
    Ok(())
}

fn check_in_plane(mutate: impl Fn(Limits) -> Limits) -> Result<(), String> {
    let mut rng = SplitMix(0x2222_1000);
    let mut sim = Sim::new::<PlaneWorld>((), 99, Identity::default()).unwrap();
    let entities = entities(&sim);

    let mut result = Ok(());
    sim.edit(|w| {
        let mut school_out = vec![Steer::ZERO; entities.len()];
        for i in 0..10_000usize {
            let plane = if i % 2 == 0 { Plane::Xy } else { Plane::Xz };
            let lim =
                mutate(Limits::new(rng.range(0.5, 20.0), rng.range(0.0, 12.0), 60).in_plane(plane));
            // Half in-plane rotations, half arbitrary 3D rotations.
            let rot = if i % 2 == 0 {
                Quat::from_axis_angle(
                    plane.normal(),
                    rng.range(-core::f32::consts::PI, core::f32::consts::PI),
                )
            } else {
                rng.quat()
            };
            let from = pose(rng.vec3(-50.0, 50.0), rot);
            let a = rng.vec3(-50.0, 50.0);
            let b = rng.vec3(-10.0, 10.0);
            let (s, label) = match i % 11 {
                0 => (seek(from, a, rng.range(0.0, 1.0), lim), "seek"),
                1 => {
                    let reached = rng.range(0.0, 1.0);
                    let slow = if i % 4 == 0 {
                        0.0
                    } else {
                        reached + rng.range(0.01, 10.0)
                    };
                    (arrive(from, a, slow, reached, lim), "arrive")
                }
                2 => (flee(from, a, rng.range(0.0, 80.0), lim), "flee"),
                3 => (
                    pursue(from, a, b, (i % 120) as u32, rng.range(0.0, 1.0), lim),
                    "pursue",
                ),
                4 => (
                    evade(from, a, b, rng.range(0.0, 80.0), (i % 120) as u32, lim),
                    "evade",
                ),
                5 => (
                    wander(
                        from,
                        |k| w.roll_n(entities[i % entities.len()], "exact.steer.wander", k),
                        lim,
                    ),
                    "wander",
                ),
                6 => {
                    let path = [a, a + b, b];
                    (
                        follow(
                            from,
                            &path,
                            i % 3,
                            rng.range(0.0, 2.0),
                            rng.range(0.0, 1.0),
                            lim,
                        )
                        .0,
                        "follow",
                    )
                }
                7 => (
                    avoid(from, a, rng.range(0.1, 5.0), ((i % 90) + 1) as u32, lim),
                    "avoid",
                ),
                8 => {
                    let s1 = seek(from, a, 0.05, lim);
                    let s2 = avoid(from, b, 2.0, 60, lim);
                    (
                        blend_weighted(
                            from,
                            &[(s1, rng.range(0.0, 3.0)), (s2, rng.range(0.0, 3.0))],
                            lim,
                        ),
                        "blend_weighted",
                    )
                }
                9 => {
                    let s1 = avoid(from, a, 2.0, 60, lim);
                    let s2 = seek(from, b, 0.05, lim);
                    (
                        blend_priority(from, &[s1, s2], rng.range(0.0, 2.0), lim),
                        "blend_priority",
                    )
                }
                _ => {
                    let rule = SchoolRule::new(6.0, 4, lim)
                        .with_separation(2.0, 6.0)
                        .with_weights(6.0, 2.0, 1.0)
                        .with_filter(Filter::ALL);
                    let view = spatial::of(w);
                    school_each(&view, &entities, &rule, &mut school_out);
                    (school_out[i % entities.len()], "school_each")
                }
            };
            if let Err(e) = check_steer_in_plane(s, plane, label) {
                result = Err(e);
                return;
            }
        }
    });
    result
}

#[test]
fn check_2_in_a_plane() {
    check_in_plane(|l| l).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_2_pitch_in_plane_refused() {
    let err = check_in_plane(|l| l.seeded(Fault::PitchInPlane)).unwrap_err();
    assert!(
        err.contains("normal") || err.contains("off-normal"),
        "{err}"
    );
}

// ---------------------------------------------------------------------------
// Check 3: Flee, pursue, evade (by ticks to contact, stated before the run)
// ---------------------------------------------------------------------------

fn check_flee_pursue_evade(mutate: impl Fn(Limits) -> Limits) -> Result<(), String> {
    let hz = 60u32;
    let dt = 1.0 / hz as f32;
    let contact = 0.5f32;
    let chaser_lim = mutate(Limits::new(10.0, 12.0, hz).in_plane(Plane::Xz));

    // Part A: Pursuer vs Seeker chasing a quarry moving straight along +X.
    let run_chase = |use_pursue: bool| -> Option<u32> {
        let mut chaser = Pose::IDENTITY;
        let mut quarry_pos = Vec3::new(0.0, 0.0, -20.0);
        let quarry_vel = Vec3::new(6.0, 0.0, 0.0);
        for tick in 1..=400u32 {
            let s = if use_pursue {
                pursue(chaser, quarry_pos, quarry_vel, 300, 0.01, chaser_lim)
            } else {
                seek(chaser, quarry_pos, 0.01, chaser_lim)
            };
            chaser = step_pose(chaser, s, dt);
            quarry_pos += quarry_vel * dt;
            if (quarry_pos - chaser.translation).length() <= contact {
                return Some(tick);
            }
        }
        None
    };

    let pursue_ticks = run_chase(true).ok_or("pursuer never caught straight-line mover")?;
    let seek_ticks = run_chase(false).ok_or("seeker never caught straight-line mover")?;
    if pursue_ticks > 160 {
        return Err(format!("pursuer took {pursue_ticks} ticks (> 160 bound)"));
    }
    if !(175..=210).contains(&seek_ticks) {
        return Err(format!(
            "seeker took {seek_ticks} ticks (outside 175..=210)"
        ));
    }
    if pursue_ticks + 20 > seek_ticks {
        return Err(format!(
            "pursuer ({pursue_ticks}) did not close at least 20 ticks faster than seeker ({seek_ticks})"
        ));
    }

    // Part B: Evader vs Fleer escaping that same pursuer (chaser_lim) with finite
    // threat radius 8.0. Evader reacts as soon as the pursuer's led position enters
    // the radius and sidesteps its rush; Fleer waits until the pursuer itself arrives.
    let prey_lim = mutate(Limits::new(6.0, 6.0, hz).in_plane(Plane::Xz));
    let run_escape = |use_evade: bool| -> Option<u32> {
        let mut pursuer = pose(
            Vec3::ZERO,
            Quat::from_axis_angle(Vec3::Y, -core::f32::consts::FRAC_PI_2),
        ); // faces +X
        let mut pursuer_vel = Vec3::new(10.0, 0.0, 0.0);
        let mut prey = pose(Vec3::new(10.0, 0.0, -2.0), Quat::IDENTITY); // faces -Z
        let mut prey_vel = Vec3::ZERO;
        for tick in 1..=400u32 {
            let sp = pursue(pursuer, prey.translation, prey_vel, 180, 0.01, chaser_lim);
            let sq = if use_evade {
                evade(prey, pursuer.translation, pursuer_vel, 8.0, 180, prey_lim)
            } else {
                flee(prey, pursuer.translation, 8.0, prey_lim)
            };
            pursuer = step_pose(pursuer, sp, dt);
            pursuer_vel = sp.velocity;
            prey = step_pose(prey, sq, dt);
            prey_vel = sq.velocity;
            if (prey.translation - pursuer.translation).length() <= contact {
                return Some(tick);
            }
        }
        None
    };

    let evade_ticks = run_escape(true).ok_or("evader was never caught within 400 ticks")?;
    let flee_ticks = run_escape(false).ok_or("fleer was never caught within 400 ticks")?;
    if evade_ticks < flee_ticks + 10 {
        return Err(format!(
            "evader ({evade_ticks}) was not caught at least 10 ticks later than fleer ({flee_ticks})"
        ));
    }
    println!(
        "check_3: pursue={pursue_ticks} seek={seek_ticks} evade={evade_ticks} flee={flee_ticks}"
    );
    Ok(())
}

#[test]
fn check_3_flee_pursue_evade() {
    check_flee_pursue_evade(|l| l).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_3_no_lead_refused() {
    let err = check_flee_pursue_evade(|l| l.seeded(Fault::NoLead)).unwrap_err();
    assert!(err.contains("pursuer") || err.contains("evader"), "{err}");
}

// ---------------------------------------------------------------------------
// Check 4: Wander (bounded turn, replay/save-load, distinct entity, 100k circle)
// ---------------------------------------------------------------------------

struct WanderGame;
impl Game for WanderGame {
    type Args = ();
    fn registration() -> Registration {
        Registration::new().hz(20)
    }
    fn setup(w: &mut World, _: &()) {
        w.spawn((Transform(Pose::IDENTITY),));
        w.spawn((Transform(Pose::IDENTITY),));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

type PosePair = ([u32; 10], [u32; 10]);

fn check_wander(
    mutate: impl Fn(Limits) -> Limits,
    roll_word: impl Fn(&World, Entity, u32) -> u64,
) -> Result<(), String> {
    let lim = mutate(Limits::new(4.0, 6.0, 20).in_plane(Plane::Xy)); // max turn = 0.3 rad/tick
    let max_turn = lim.turn_rate() * lim.dt();

    let run_sim =
        |sim: &mut Sim, ticks: u32, e0: Entity, e1: Entity| -> Result<Vec<PosePair>, String> {
            let mut trace = Vec::with_capacity(ticks as usize);
            for t in 0..ticks {
                let mut err = None;
                sim.edit(|w| {
                    for e in [e0, e1] {
                        let prev = w.require::<Transform>(e).0;
                        let s = wander(prev, |i| roll_word(w, e, i), lim);
                        if let Err(msg) = check_steer_finite_unit(s, "wander") {
                            err = Some(msg);
                            return;
                        }
                        let f0 = prev.rotation.rotate(Vec3::X);
                        let f1 = s.facing.rotate(Vec3::X);
                        let turned = acos(f0.dot(f1).clamp(-1.0, 1.0));
                        if turned > max_turn + 1e-4 {
                            err = Some(format!("tick {t}: turn {turned} > {max_turn}"));
                            return;
                        }
                        let next = step_pose(prev, s, lim.dt());
                        w.require_mut::<Transform>(e).0 = next;
                    }
                });
                if let Some(e) = err {
                    return Err(e);
                }
                sim.step(1);
                let p0 = pose_bits(sim.world().require::<Transform>(e0).0);
                let p1 = pose_bits(sim.world().require::<Transform>(e1).0);
                trace.push((p0, p1));
            }
            Ok(trace)
        };

    let mut sim_a = Sim::new::<WanderGame>((), 42, Identity::default()).unwrap();
    let ents = entities(&sim_a);
    let (e0, e1) = (ents[0], ents[1]);

    // Continuous 200-tick run.
    let trace_a = run_sim(&mut sim_a, 200, e0, e1)?;

    // Save at tick 100, load into a fresh Sim, run 100..200.
    let mut sim_c = Sim::new::<WanderGame>((), 42, Identity::default()).unwrap();
    let first_half = run_sim(&mut sim_c, 100, e0, e1)?;
    let bytes = sim_c.save();
    let mut sim_loaded = Sim::load::<WanderGame>(&bytes).unwrap();
    let second_half = run_sim(&mut sim_loaded, 100, e0, e1)?;
    let mut combined = first_half;
    combined.extend(second_half);
    if combined != trace_a {
        return Err("wander diverged after save and load in the middle".into());
    }

    // Second independent run must match bit for bit.
    let mut sim_b = Sim::new::<WanderGame>((), 42, Identity::default()).unwrap();
    let trace_b = run_sim(&mut sim_b, 200, e0, e1)?;
    if trace_a != trace_b {
        return Err("wander differed between two runs with the same seed".into());
    }

    // Two distinct entities must follow different paths.
    if trace_a.iter().all(|(a, b)| a == b) {
        return Err("two entities followed identical wander paths".into());
    }

    // 100,000-tick heading histogram across 16 equal bins of the circle.
    let mut sim_h = Sim::new::<WanderGame>((), 777, Identity::default()).unwrap();
    let mut bins = [0u32; 16];
    let mut p = Pose::IDENTITY;
    for _ in 0..100_000u32 {
        sim_h.edit(|w| {
            let s = wander(p, |i| roll_word(w, e0, i), lim);
            p = step_pose(p, s, lim.dt());
        });
        sim_h.step(1);
        let fwd = p.rotation.rotate(Vec3::X);
        let angle = atan2(fwd.y, fwd.x); // [-pi, pi]
        let frac = (angle + core::f32::consts::PI) / core::f32::consts::TAU;
        let idx = ((frac * 16.0) as usize).min(15);
        bins[idx] += 1;
    }
    for (b, &count) in bins.iter().enumerate() {
        if !(2_500..=10_000).contains(&count) {
            return Err(format!(
                "wander 100k histogram bin {b} = {count}, outside [2500, 10000]: {bins:?}"
            ));
        }
    }
    println!(
        "check_4: wander 100k bins min={} max={}",
        bins.iter().min().unwrap(),
        bins.iter().max().unwrap()
    );
    Ok(())
}

#[test]
fn check_4_wander() {
    check_wander(|l| l, |w, e, i| w.roll_n(e, "exact.steer.wander", i)).unwrap();
}

#[test]
fn seeded_4_external_wander_state_refused() {
    let state = std::cell::Cell::new(0u64);
    let err = check_wander(
        |l| l,
        |w, e, i| {
            let s = state.get().wrapping_add(0x9e37_79b9_7f4a_7c15);
            state.set(s);
            let z = (s ^ (s >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            let z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            w.roll_n(e, "exact.steer.wander", i) ^ (z ^ (z >> 31))
        },
    )
    .unwrap_err();
    assert!(
        err.contains("save and load") || err.contains("two runs"),
        "{err}"
    );
}

// ---------------------------------------------------------------------------
// Check 5: A school costs what is near it (W10: N = 1,000 and 16,000)
// ---------------------------------------------------------------------------

struct Grid4;
impl Grid for Grid4 {
    const CELL: f32 = 4.0;
    const COARSE: u32 = 64;
}

#[cfg(debug_assertions)]
struct Meter(EngineKey);
#[cfg(debug_assertions)]
impl Capability for Meter {
    fn name(&self) -> &'static str {
        "steer-cost-meter"
    }
    fn checkpoint(&self) -> Box<dyn std::any::Any> {
        Box::new(())
    }
    fn restore(&mut self, _: &dyn std::any::Any) {}
    fn save(&self, _: &mut data::Writer) {}
    fn load(&mut self, _: &mut data::Reader) -> Result<(), data::DecodeError> {
        Ok(())
    }
    fn checkpoint_cost(&self) -> Cost {
        Cost::Bytes(0)
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

struct LatticeSchool;
impl Game for LatticeSchool {
    type Args = u32;
    fn registration() -> Registration {
        let r = spatial::register::<Grid4>(Registration::new());
        #[cfg(debug_assertions)]
        let r = r.capability(None, |key| Box::new(Meter(key)));
        r
    }
    fn setup(w: &mut World, &n: &u32) {
        let n = n as usize;
        let side = sqrt(n as f32) as usize + 1;
        for i in 0..n {
            let x = (i % side) as f32 * 2.0;
            let y = (i / side) as f32 * 2.0;
            let rot = Quat::from_axis_angle(Vec3::Z, (i as f32 * 0.37) % core::f32::consts::TAU);
            w.spawn((
                Transform(pose(Vec3::new(x, y, 0.0), rot)),
                Extent { half: Vec3::ZERO },
            ));
        }
    }
    fn tick(_: &mut World, _: &Input, _: &u32) {}
}

#[cfg(debug_assertions)]
#[derive(Clone, Copy, Debug)]
struct CostReading {
    school: SchoolWork,
    spatial_entries: u64,
    spatial_cells: u64,
}

#[cfg(debug_assertions)]
fn measure_school_work(n: usize, fault: Fault, spatial_scan_all: bool) -> CostReading {
    let mut sim = Sim::new::<LatticeSchool>(n as u32, 1, Identity::default()).unwrap();
    let movers = entities(&sim);
    let mut out = vec![Steer::ZERO; n];
    // Spacing 2.0: the disk contains 4 orthogonal and 4 diagonal neighbours.
    let rule = SchoolRule::new(
        3.2,
        16,
        Limits::new(5.0, 4.0, 60).in_plane(Plane::Xy).seeded(fault),
    )
    .with_separation(1.5, 6.0)
    .with_weights(6.0, 2.0, 1.0)
    .with_filter(Filter::ALL);
    let mut reading = CostReading {
        school: SchoolWork::default(),
        spatial_entries: 0,
        spatial_cells: 0,
    };
    sim.edit(|w| {
        let _ = spatial::of(w); // warm index build before metering query work
        if spatial_scan_all {
            spatial::inject(w, spatial::Seed::QueryScansAll);
        }
        let key = w.capability::<Meter>().0;
        spatial::reset_work(w, &key);
        let view = spatial::of(w);
        reading.school = school_each_counted(&view, &movers, &rule, &mut out);
        let sw = spatial::work(w, &key);
        reading.spatial_entries = sw.entries;
        reading.spatial_cells = sw.cells;
    });
    reading
}

#[cfg(debug_assertions)]
fn check_school_cost(
    sizes: &[usize],
    fault: Fault,
    spatial_scan_all: bool,
) -> Result<Vec<(usize, CostReading)>, String> {
    let mut counts = Vec::new();
    for &n in sizes {
        let r = measure_school_work(n, fault, spatial_scan_all);
        let (ret_upper, ret_lower) = (8 * n as u64, 7 * n as u64);
        let (vis_upper, vis_lower) = (8 * n as u64, 7 * n as u64);
        let entries_upper = 40 * n as u64;
        if r.school.returned > ret_upper {
            return Err(format!(
                "N={n}: returned {} exceeded bound {ret_upper} (8*N)",
                r.school.returned
            ));
        }
        if r.school.returned < ret_lower {
            return Err(format!(
                "N={n}: returned {} below {ret_lower} (expected 7*N..=8*N)",
                r.school.returned
            ));
        }
        if r.school.visits > vis_upper || r.school.visits < vis_lower {
            return Err(format!(
                "N={n}: visits {} outside [{vis_lower}, {vis_upper}]",
                r.school.visits
            ));
        }
        if r.spatial_entries > entries_upper {
            return Err(format!(
                "N={n}: spatial entries {} exceeded bound {entries_upper} (40*N)",
                r.spatial_entries
            ));
        }
        counts.push((n, r));
    }
    Ok(counts)
}

#[cfg(debug_assertions)]
#[test]
fn check_5_school_cost_law() {
    let counts = check_school_cost(&[1_000, 16_000], Fault::None, false).unwrap();
    assert_eq!(counts.len(), 2);
    for (n, r) in counts {
        println!(
            "check_5: N={n} returned={} ({:.3}/m, <= {}) visits={} ({:.3}/m, <= {}) spatial_entries={} ({:.3}/m, <= {}) spatial_cells={}",
            r.school.returned,
            r.school.returned as f64 / n as f64,
            8 * n as u64,
            r.school.visits,
            r.school.visits as f64 / n as f64,
            8 * n as u64,
            r.spatial_entries,
            r.spatial_entries as f64 / n as f64,
            40 * n as u64,
            r.spatial_cells
        );
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_5_all_pairs_scan_refused() {
    let err = check_school_cost(&[1_000], Fault::ScanAllMovers, false).unwrap_err();
    println!("seeded_5(1000): {err}");
    assert!(err.contains("exceeded bound"), "{err}");
    let err16 = check_school_cost(&[16_000], Fault::ScanAllMovers, false).unwrap_err();
    println!("seeded_5(16000): {err16}");
    assert!(err16.contains("exceeded bound"), "{err16}");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_5_spatial_full_scan_refused() {
    let err = check_school_cost(&[1_000], Fault::None, true).unwrap_err();
    println!("seeded_5_spatial(1000): {err}");
    assert!(
        err.contains("spatial entries") && err.contains("exceeded bound"),
        "{err}"
    );
}

// ---------------------------------------------------------------------------
// Check 6: A school behaves (alignment, spacing, cohesion, coincident,
//          mover-order invariance, cell-size invariance, entity-order ref)
// ---------------------------------------------------------------------------

struct Grid2;
impl Grid for Grid2 {
    const CELL: f32 = 2.0;
    const COARSE: u32 = 64;
}

struct Grid75;
impl Grid for Grid75 {
    const CELL: f32 = 7.5;
    const COARSE: u32 = 64;
}

struct BoxSchool<G: Grid>(core::marker::PhantomData<G>);
impl<G: Grid + 'static> Game for BoxSchool<G> {
    type Args = ();
    fn registration() -> Registration {
        spatial::register::<G>(Registration::new())
    }
    fn setup(w: &mut World, _: &()) {
        let mut rng = SplitMix(0x6006_0200);
        // 200 movers on a 20x10 jittered lattice inside [-7.5, 7.5] x [-7.5, 7.5].
        for i in 0..200u32 {
            let x = (i % 20) as f32 * 0.8 - 7.6 + rng.range(-0.1, 0.1);
            let y = (i / 20) as f32 * 1.5 - 6.75 + rng.range(-0.1, 0.1);
            let heading = rng.range(-core::f32::consts::PI, core::f32::consts::PI);
            w.spawn((
                Transform(pose(
                    Vec3::new(x, y, 0.0),
                    Quat::from_axis_angle(Vec3::Z, heading),
                )),
                Extent { half: Vec3::ZERO },
            ));
        }
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

struct CoincidentPair;
impl Game for CoincidentPair {
    type Args = ();
    fn registration() -> Registration {
        spatial::register::<Grid2>(Registration::new())
    }
    fn setup(w: &mut World, _: &()) {
        let p = pose(Vec3::new(5.0, 5.0, 0.0), Quat::IDENTITY);
        w.spawn((Transform(p), Extent { half: Vec3::ZERO }));
        w.spawn((Transform(p), Extent { half: Vec3::ZERO }));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

fn school_rule_xy(mutate: impl Fn(Limits) -> Limits) -> SchoolRule {
    SchoolRule::new(
        8.0,
        16,
        mutate(Limits::new(6.0, 4.5, 60).in_plane(Plane::Xy)),
    )
    .with_separation(1.6, 10.0)
    .with_weights(10.0, 3.0, 0.8)
    .with_filter(Filter::ALL)
}

/// Independent entity-order reference accumulation for a single mover's nearest
/// neighbours (proving neighbours are summed strictly in ascending entity order).
fn reference_school_steer_xy(view: &spatial::View<'_>, entity: Entity, rule: &SchoolRule) -> Steer {
    let reader = view.reader();
    let from = reader.get::<WorldPose>(entity).unwrap().0;
    let mut near = view.nearest(
        from.translation,
        Some(rule.radius),
        rule.max_neighbours,
        rule.filter.except(entity),
    );
    near.sort_unstable_by_key(|n| n.entity.index);
    let unit2 = |x: f64, y: f64| {
        let l = (x * x + y * y).sqrt();
        if l > 0.0 {
            Vec3::new((x / l) as f32, (y / l) as f32, 0.0)
        } else {
            Vec3::ZERO
        }
    };
    let ahead_raw = from.rotation.unit().rotate(Vec3::X);
    let ahead = unit2(f64::from(ahead_raw.x), f64::from(ahead_raw.y));
    let (fx, fy) = (f64::from(from.translation.x), f64::from(from.translation.y));
    let sep_r = f64::from(rule.separation_radius);
    let (mut ax, mut ay, mut hx, mut hy, mut cx, mut cy) = (0.0f64, 0.0, 0.0, 0.0, 0.0, 0.0);
    let mut count = 0u32;
    for n in near {
        let other = reader.get::<WorldPose>(n.entity).unwrap().0;
        let (ox, oy) = (
            f64::from(other.translation.x),
            f64::from(other.translation.y),
        );
        let (dx, dy) = (fx - ox, fy - oy);
        let d = (dx * dx + dy * dy).sqrt();
        if d > 0.0 && d < sep_r {
            let k = (1.0 - d / sep_r) / d;
            ax += dx * k;
            ay += dy * k;
        }
        let oh = other.rotation.unit().rotate(Vec3::X);
        let ou = unit2(f64::from(oh.x), f64::from(oh.y));
        hx += f64::from(ou.x);
        hy += f64::from(ou.y);
        cx += ox - fx;
        cy += oy - fy;
        count += 1;
    }
    let (w_sep, w_ali, w_coh) = (
        f64::from(rule.separation),
        f64::from(rule.alignment),
        f64::from(rule.cohesion),
    );
    let mut wx = f64::from(ahead.x) + ax * w_sep;
    let mut wy = f64::from(ahead.y) + ay * w_sep;
    if count > 0 {
        let hl = (hx * hx + hy * hy).sqrt();
        if hl > 1e-6 {
            wx += hx * (w_ali / hl);
            wy += hy * (w_ali / hl);
        }
        let cl = (cx * cx + cy * cy).sqrt();
        if cl > 0.0 {
            wx += cx * (w_coh / cl);
            wy += cy * (w_coh / cl);
        }
    }
    let wl = (wx * wx + wy * wy).sqrt();
    let scale = 1.0 + (ax * ax + ay * ay).sqrt() * w_sep + w_ali + w_coh;
    let dir = if wl > 1e-6 && wl > 1e-12 * scale {
        unit2(wx, wy)
    } else {
        ahead
    };
    seek(
        pose(Vec3::ZERO, from.rotation),
        dir * 64.0,
        0.0,
        rule.limits,
    )
}

struct HugeGrid;
impl Grid for HugeGrid {
    const CELL: f32 = 2e16;
    const COARSE: u32 = 64;
}

struct OrderSchool;
impl Game for OrderSchool {
    type Args = ();
    fn registration() -> Registration {
        spatial::register::<HugeGrid>(Registration::new())
    }
    fn setup(w: &mut World, _: &()) {
        let up = Quat::from_axis_angle(Vec3::Z, core::f32::consts::FRAC_PI_2);
        for p in [
            pose(Vec3::ZERO, up),
            pose(Vec3::new(-2e16, 0.0, 0.0), Quat::IDENTITY),
            pose(Vec3::new(2e16, 0.0, 0.0), Quat::IDENTITY),
            pose(Vec3::new(1.0, 0.0, 0.0), Quat::IDENTITY),
        ] {
            w.spawn((Transform(p), Extent { half: Vec3::ZERO }));
        }
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

fn check_school_behaves(mutate: impl Fn(Limits) -> Limits + Copy) -> Result<(), String> {
    let rule = school_rule_xy(mutate);
    let dt = rule.limits.dt();

    // 6a-0. Even in f64, entity-index order vs distance order changes cohesion under cancellation.
    let mut ord_sim = Sim::new::<OrderSchool>((), 1, Identity::default()).unwrap();
    let ord_e0 = entities(&ord_sim)[0];
    let base_l = Limits::new(5.0, 100.0, 1).in_plane(Plane::Xy);
    let ord_rule = SchoolRule::new(3e16, 3, mutate(base_l)).with_weights(0.0, 0.0, 100.0);
    let ref_ord = SchoolRule::new(3e16, 3, base_l).with_weights(0.0, 0.0, 100.0);
    let (mut ord_out, mut ord_err) = ([Steer::ZERO], None);
    ord_sim.edit(|w| {
        let view = spatial::of(w);
        school_each(&view, &[ord_e0], &ord_rule, &mut ord_out);
        if steer_bits(ord_out[0]) != steer_bits(reference_school_steer_xy(&view, ord_e0, &ref_ord))
        {
            ord_err =
                Some("OrderSchool: school_each did not match entity-order accumulation".into());
        }
    });
    if let Some(e) = ord_err {
        return Err(e);
    }

    // 6a. Flocking over 300 ticks: align, keep spacing, stay together.
    let mut sim = Sim::new::<BoxSchool<Grid2>>((), 1, Identity::default()).unwrap();
    let movers = entities(&sim);
    let mut out = vec![Steer::ZERO; movers.len()];

    // Before stepping: check entity-order bit-for-bit match against reference.
    let mut order_err = None;
    sim.edit(|w| {
        let view = spatial::of(w);
        school_each(&view, &movers, &rule, &mut out);
        // Compare against entity-order reference (unmutated limits).
        let ref_rule = school_rule_xy(|l| l);
        for (&e, &got) in movers.iter().zip(out.iter()) {
            let expected = reference_school_steer_xy(&view, e, &ref_rule);
            if steer_bits(got) != steer_bits(expected) {
                order_err = Some(format!(
                    "entity {e:?}: school_each did not match entity-order accumulation"
                ));
                break;
            }
        }
    });
    if let Some(e) = order_err {
        return Err(e);
    }

    // 6b. Mover slice order invariance & cell-size invariance.
    let mut shuffled = movers.clone();
    shuffled.reverse();
    let mut out_shuf = vec![Steer::ZERO; movers.len()];
    let mut out_cell75 = vec![Steer::ZERO; movers.len()];
    sim.edit(|w| {
        let view = spatial::of(w);
        school_each(&view, &shuffled, &rule, &mut out_shuf);
    });
    for (i, &got) in out.iter().enumerate() {
        let j = movers.len() - 1 - i;
        if steer_bits(got) != steer_bits(out_shuf[j]) {
            return Err("school_each result depended on mover slice order".into());
        }
    }
    let mut sim75 = Sim::new::<BoxSchool<Grid75>>((), 1, Identity::default()).unwrap();
    sim75.edit(|w| {
        let view = spatial::of(w);
        school_each(&view, &movers, &rule, &mut out_cell75);
    });
    for (i, (&a, &b)) in out.iter().zip(out_cell75.iter()).enumerate() {
        if steer_bits(a) != steer_bits(b) {
            return Err(format!(
                "school_each differed across cell sizes at mover {i}"
            ));
        }
    }

    // 6c. Simulate 300 ticks: align by tick 180, keep least spacing after that, stay together.
    let mut min_spacing_after_align = f32::INFINITY;
    let mut align_at_180 = 0.0f32;
    for tick in 1..=300u32 {
        sim.edit(|w| {
            let view = spatial::of(w);
            school_each(&view, &movers, &rule, &mut out);
            for (&e, &s) in movers.iter().zip(out.iter()) {
                let mut tf = w.require_mut::<Transform>(e);
                tf.0.translation += s.velocity * dt;
                tf.0.rotation = s.facing;
            }
            w.propagate();
        });
        if tick == 180 {
            let mut sum = Vec3::ZERO;
            for &e in &movers {
                sum += sim
                    .world()
                    .require::<Transform>(e)
                    .0
                    .rotation
                    .rotate(Vec3::X);
            }
            align_at_180 = (sum / movers.len() as f32).length();
        }
        if tick >= 180 {
            let poses: Vec<Vec3> = movers
                .iter()
                .map(|&e| sim.world().require::<Transform>(e).0.translation)
                .collect();
            for i in 0..poses.len() {
                for j in (i + 1)..poses.len() {
                    let d = (poses[i] - poses[j]).length();
                    if d < min_spacing_after_align {
                        min_spacing_after_align = d;
                    }
                }
            }
        }
    }
    let mut mean_heading = Vec3::ZERO;
    let mut centroid = Vec3::ZERO;
    let positions: Vec<Vec3> = movers
        .iter()
        .map(|&e| {
            let p = sim.world().require::<Transform>(e).0;
            mean_heading += p.rotation.rotate(Vec3::X);
            centroid += p.translation;
            p.translation
        })
        .collect();
    let align_len = (mean_heading / movers.len() as f32).length();
    if align_at_180 < 0.85 || align_len < 0.85 {
        return Err(format!(
            "mean heading length at 180={align_at_180}, at 300={align_len} (< 0.85)"
        ));
    }
    if min_spacing_after_align < 0.50 {
        return Err(format!(
            "least spacing after alignment (ticks 180..=300) was {min_spacing_after_align} < 0.50"
        ));
    }
    centroid = centroid / movers.len() as f32;
    let rms = sqrt(
        positions
            .iter()
            .map(|&p| (p - centroid).length_squared())
            .sum::<f32>()
            / movers.len() as f32,
    );
    if rms > 16.0 {
        return Err(format!("school spread RMS {rms} > 16.0 after 300 ticks"));
    }

    // 6d. Two movers started at one point separate deterministically.
    let mut pair_sim = Sim::new::<CoincidentPair>((), 1, Identity::default()).unwrap();
    let pair = entities(&pair_sim);
    let mut pair_out = [Steer::ZERO; 2];
    for _ in 0..30 {
        pair_sim.edit(|w| {
            let view = spatial::of(w);
            school_each(&view, &pair, &rule, &mut pair_out);
            for (&e, &s) in pair.iter().zip(pair_out.iter()) {
                let mut tf = w.require_mut::<Transform>(e);
                tf.0.translation += s.velocity * dt;
                tf.0.rotation = s.facing;
            }
            w.propagate();
        });
    }
    let d_pair = (pair_sim.world().require::<Transform>(pair[0]).0.translation
        - pair_sim.world().require::<Transform>(pair[1]).0.translation)
        .length();
    if d_pair < 1.0 {
        return Err(format!("coincident pair only separated by {d_pair} < 1.0"));
    }
    println!(
        "check_6: align@180={align_at_180:.4} align@300={align_len:.4} min_spacing={min_spacing_after_align:.4} rms={rms:.3} pair_sep={d_pair:.3}"
    );
    Ok(())
}

#[test]
fn check_6_school_behaves() {
    check_school_behaves(|l| l).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_6_index_order_refused() {
    let err = check_school_behaves(|l| l.seeded(Fault::IndexOrder)).unwrap_err();
    assert!(err.contains("entity-order"), "{err}");
}

// ---------------------------------------------------------------------------
// Check 7: Blends, avoid, and follow
// ---------------------------------------------------------------------------

fn check_weighted_blend(mutate: impl Fn(Limits) -> Limits) -> Result<(), String> {
    let mut rng = SplitMix(0x7001);
    for i in 0..1_000usize {
        let plane = match i % 3 {
            0 => Some(Plane::Xy),
            1 => Some(Plane::Xz),
            _ => None,
        };
        let lim =
            mutate(Limits::new(rng.range(0.5, 15.0), rng.range(1.0, 10.0), 60).with_plane(plane));
        let from = pose(rng.vec3(-10.0, 10.0), Quat::IDENTITY);
        let n = (i % 5) + 1;
        let mut items: Vec<(Steer, f32)> = (0..n)
            .map(|_| {
                let s = seek(from, rng.vec3(-20.0, 20.0), 0.01, lim);
                (s, rng.range(0.5, 5.0))
            })
            .collect();
        if i % 10 == 0 {
            let fast = plane_project(Vec3::new(lim.max_speed() * 2.0, 0.0, 0.0), plane);
            items.push((Steer::new(fast, Quat::IDENTITY), 3.0));
        }
        let blended = blend_weighted(from, &items, lim);
        check_steer_finite_unit(blended, "blend_weighted")?;
        if blended.velocity.length() > lim.max_speed() {
            return Err(format!(
                "case {i}: weighted blend speed {} > max_speed {}",
                blended.velocity.length(),
                lim.max_speed()
            ));
        }
    }
    Ok(())
}

fn check_priority_blend(mutate: impl Fn(Limits) -> Limits) -> Result<(), String> {
    let lim = mutate(Limits::new(6.0, 60.0, 60).in_plane(Plane::Xy));
    let s0 = Steer::new(Vec3::new(0.05, 0.0, 0.0), Quat::IDENTITY);
    let s1 = Steer::new(
        Vec3::new(2.3, -1.7, 0.0),
        Quat::from_axis_angle(Vec3::Z, 0.42),
    );
    let s2 = Steer::new(
        Vec3::new(5.0, 0.0, 0.0),
        Quat::from_axis_angle(Vec3::Z, -0.8),
    );
    let got = blend_priority(Pose::IDENTITY, &[s0, s1, s2], 0.1, lim);
    check_steer_finite_unit(got, "blend_priority")?;
    if steer_bits(got) != steer_bits(s1) {
        return Err(format!(
            "priority blend returned {got:?}, expected s1 {s1:?}"
        ));
    }
    let fallback = blend_priority(Pose::IDENTITY, &[s0, s0], 1.0, lim);
    if steer_bits(fallback) != steer_bits(s0) {
        return Err("priority blend did not return last steer when none exceeded threshold".into());
    }
    Ok(())
}

fn check_avoid_while_seeking(mutate: impl Fn(Limits) -> Limits) -> Result<(), String> {
    let lim = mutate(Limits::new(6.0, 5.0, 60).in_plane(Plane::Xy));
    let obstacle = Vec3::new(10.0, 0.0, 0.0);
    let obstacle_radius = 2.0f32;
    let target = Vec3::new(22.0, 0.0, 0.0);
    for use_weighted in [false, true] {
        let mut p = Pose::IDENTITY; // at (0,0,0) facing +X, dead-center on obstacle
        let mut min_dist = f32::INFINITY;
        let mut arrived = false;
        for _ in 0..1_200 {
            let av = avoid(p, obstacle, obstacle_radius, 90, lim);
            let sk = seek(p, target, 0.05, lim);
            let s = if use_weighted {
                blend_weighted(p, &[(av, 4.0), (sk, 1.0)], lim)
            } else {
                blend_priority(p, &[av, sk], 0.05, lim)
            };
            p = step_pose(p, s, lim.dt());
            let d = (p.translation - obstacle).length();
            if d < min_dist {
                min_dist = d;
            }
            if (target - p.translation).length() <= 0.05 {
                arrived = true;
                break;
            }
        }
        if min_dist < obstacle_radius {
            return Err(format!(
                "weighted={use_weighted}: hit obstacle (min_dist={min_dist} < {obstacle_radius})"
            ));
        }
        if !arrived {
            return Err(format!(
                "weighted={use_weighted}: did not arrive at target (ended at {:?})",
                p.translation
            ));
        }
    }
    Ok(())
}

fn check_follow_path(mutate: impl Fn(Limits) -> Limits) -> Result<(), String> {
    let lim = mutate(Limits::new(8.0, 8.0, 60).in_plane(Plane::Xy));
    let path = [
        Vec3::new(5.0, 0.0, 0.0),
        Vec3::new(5.0, 5.0, 0.0),
        Vec3::new(0.0, 5.0, 0.0),
        Vec3::new(0.0, 10.0, 0.0),
    ];
    let mut p = Pose::IDENTITY;
    let mut idx = 0usize;
    for _ in 0..400 {
        let (s, next) = follow(p, &path, idx, 0.4, 0.05, lim);
        idx = next;
        p = step_pose(p, s, lim.dt());
    }
    if idx != path.len() - 1 {
        return Err(format!(
            "follow stopped at waypoint {idx}, expected {}",
            path.len() - 1
        ));
    }
    if (p.translation - path[3]).length() > 0.05 {
        return Err(format!(
            "follow ended at {:?}, not {:?}",
            p.translation, path[3]
        ));
    }
    Ok(())
}

#[test]
fn check_7_blends_avoid_and_follow() {
    check_weighted_blend(|l| l).unwrap();
    check_priority_blend(|l| l).unwrap();
    check_avoid_while_seeking(|l| l).unwrap();
    check_follow_path(|l| l).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_7_unclamped_blend_refused() {
    let err = check_weighted_blend(|l| l.seeded(Fault::UnclampedBlend)).unwrap_err();
    assert!(err.contains("max_speed"), "{err}");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_7_priority_last_wins_refused() {
    let err = check_priority_blend(|l| l.seeded(Fault::PriorityLastWins)).unwrap_err();
    assert!(err.contains("expected s1"), "{err}");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_7_avoid_ignored_refused() {
    let err = check_avoid_while_seeking(|l| l.seeded(Fault::AvoidIgnored)).unwrap_err();
    assert!(err.contains("hit obstacle"), "{err}");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_7_follow_stuck_refused() {
    let err = check_follow_path(|l| l.seeded(Fault::FollowStuck)).unwrap_err();
    assert!(err.contains("waypoint 0"), "{err}");
}

// ---------------------------------------------------------------------------
// Check 8: Determinism (600 ticks, 300 movers, pinned digest)
// ---------------------------------------------------------------------------

#[test]
fn check_8_determinism_and_pinned_digest() {
    let (h1, d1) = script::run_600();
    let (h2, d2) = script::run_600();
    assert_eq!(h1, h2, "world hash differed between two identical runs");
    assert_eq!(d1, d2, "steer digest differed between two identical runs");
    assert_eq!(
        d1, PINNED_DIGEST,
        "steer digest {d1:#018x} != pinned {PINNED_DIGEST:#018x}"
    );
}

// ---------------------------------------------------------------------------
// Release timing measurement for Report: 16,000 movers, median of 30 runs
// ---------------------------------------------------------------------------

fn measure_school(n: usize) {
    let mut sim = Sim::new::<LatticeSchool>(n as u32, 1, Identity::default()).unwrap();
    let movers = entities(&sim);
    let mut out = vec![Steer::ZERO; n];
    let mut scratch = SchoolScratch::new();
    let rule = SchoolRule::new(3.2, 16, Limits::new(5.0, 4.0, 60).in_plane(Plane::Xy))
        .with_separation(1.5, 6.0)
        .with_weights(6.0, 2.0, 1.0)
        .with_filter(Filter::ALL);
    let mut times_ms = Vec::with_capacity(30);
    sim.edit(|w| {
        let view = spatial::of(w);
        // Warm up once.
        school_each_buffered(&view, &movers, &rule, &mut scratch, &mut out);
        for _ in 0..30 {
            let start = std::time::Instant::now();
            school_each_buffered(&view, &movers, &rule, &mut scratch, &mut out);
            times_ms.push(start.elapsed().as_secs_f64() * 1e3);
        }
    });
    times_ms.sort_by(f64::total_cmp);
    let median = (times_ms[14] + times_ms[15]) * 0.5;
    println!(
        "school_each N={n}: median={median:.3} ms (min={:.3} ms, max={:.3} ms)",
        times_ms[0], times_ms[29]
    );
}

#[test]
#[ignore]
fn measure_school_each_1000() {
    measure_school(1_000);
}

#[test]
#[ignore]
fn measure_school_each_16000() {
    measure_school(16_000);
}
