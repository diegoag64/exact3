//! Smoothing where a tick's step is below a float's resolution: a camera moves one
//! representable step a tick toward its goal there, and snaps only inside its rest
//! tolerance. At ordinary coordinates every shot is the bits it was.

#[macro_use]
mod common;

use common::script::{hash_shot, Aim, Focus, Wall};
use common::*;
#[cfg(debug_assertions)]
use exact_game_camera::CameraFault;
use exact_game_camera::*;
use exact_game_core::data::Hasher;
use exact_game_core::math::{cos, sin, Vec3};
use exact_game_core::*;

const SIZE: Size = Size {
    width: 800.0,
    height: 600.0,
};

/// Every shot of a Follow, an Orbit and two Frames, at half-lives either side of 64
/// ticks, while their target moves near (10, 10, 10) and then rests until all of
/// them do: the tails where a step falls below the resolution are in it.
fn settling_digest() -> u64 {
    let (mut sim, hero) = new_stage();
    move_hero(&mut sim, hero, Vec3::new(10.0, 10.0, 10.0));
    sim.step(1);
    let mut rigs: Vec<Box<dyn Rig>> = Vec::new();
    for h in [3.0f32, 8.0, 100.0] {
        rigs.push(Box::new(
            Follow::new(hero, Lens::orthographic(20.0)).half_life(h),
        ));
        rigs.push(Box::new(
            Follow::new(hero, Lens::perspective(1.0, 0.1))
                .look_from(Vec3::new(0.0, 4.0, 12.0), Vec3::Y)
                .half_life(h)
                .look_ahead(4.0, h),
        ));
        rigs.push(Box::new(
            Orbit::new::<Aim>(hero, Lens::perspective(1.0, 0.1), |a| (a.yaw, a.pitch))
                .distance(10.0)
                .aim_half_life(h)
                .distance_half_lives(h, h)
                .clearance(|w: &Read, _: Vec3, _: Vec3| w.resource::<Wall>().fraction),
        ));
        rigs.push(Box::new(
            Frame::new::<Focus>(Lens::orthographic(10.0)).half_life(h),
        ));
        rigs.push(Box::new(
            Frame::new::<Focus>(Lens::perspective(1.0, 0.1))
                .rotation(look_rotation(Vec3::new(0.15, -0.45, -1.0), Vec3::Y))
                .half_life(h),
        ));
    }
    let mut hasher = Hasher::new();
    for t in 0..4000u64 {
        if t < 400 && t % 50 == 0 {
            let k = t as f32 * 0.02;
            let at = Vec3::new(
                10.0 + sin(k) * 1.5,
                10.0 + cos(k * 0.7) * 0.25,
                10.0 - sin(k * 0.3) * 0.75,
            );
            sim.edit(|w| {
                w.require_mut::<Transform>(hero).0.translation = at;
                *w.require_mut::<Aim>(hero) = Aim {
                    yaw: sin(k) * 2.0,
                    pitch: cos(k) * 0.5,
                };
                w.resource_mut::<Wall>().fraction = if t == 150 { 0.5 } else { 1.0 };
            });
        }
        sim.step(1);
        for rig in rigs.iter_mut() {
            hash_shot(&mut hasher, &rig.step(&sim.world(), &full_tick(t, SIZE)));
        }
    }
    hasher.finish()
}

/// Pinned before smoothing learned to step at the resolution.
const SETTLING: u64 = 0x52eb_13ba_a5a3_b531;

#[test]
fn at_ordinary_coordinates_every_shot_is_the_bits_it_was() {
    assert_eq!(settling_digest(), SETTLING, "{:#018x}", settling_digest());
}

// ---- Steps below the resolution ----

/// A value read a tick at a time on its way from `from` to `to` (with whether its
/// shot is moving): it never moves away or past `to`, moves every tick until it
/// rests, rests at `to`, and takes more than a hundred ticks to get there.
fn eases(what: &str, from: f64, to: f64, mut read: impl FnMut() -> (f64, bool)) -> Check {
    let toward = (to - from).signum();
    let mut last = from;
    for tick in 1..=20_000u32 {
        let (now, moving) = read();
        ensure!(
            (now - last) * toward >= 0.0,
            "{what} moves away from its target at tick {tick}: {last} to {now}"
        );
        ensure!(
            (to - now) * toward >= 0.0,
            "{what} passes its target at tick {tick}: {now}"
        );
        if !moving {
            ensure!(now == to, "{what} rests at {now}, short of {to}");
            ensure!(tick > 100, "{what} jumps to its target at tick {tick}");
            println!("{what} arrives at tick {tick}");
            return Ok(());
        }
        ensure!(
            now != last,
            "{what} stops short of its target at tick {tick}: {now}"
        );
        last = now;
    }
    Err(format!("{what} has not arrived in 20,000 ticks"))
}

/// A Follow at (8192, 0, 0) with a half-life of 2,048 ticks whose target moves a
/// unit along x: its step, about 0.00034, is below half the spacing of floats there.
fn a_far_follow_eases(seed: Seed) -> Check {
    let (mut sim, hero) = new_stage();
    move_hero(&mut sim, hero, Vec3::new(8192.0, 0.0, 0.0));
    sim.step(1);
    let rig = Follow::new(hero, Lens::orthographic(20.0)).half_life(2048.0);
    #[cfg(debug_assertions)]
    let rig = match seed {
        Some(fault) => rig.seeded(fault),
        None => rig,
    };
    #[cfg(not(debug_assertions))]
    let _ = seed;
    let mut rig = rig;
    let start = rig.step(&sim.world(), &full_tick(0, SIZE)).camera;
    ensure!(start.pose.translation.x == 8192.0, "starts at {start:?}");
    move_hero(&mut sim, hero, Vec3::new(8193.0, 0.0, 0.0));
    sim.step(1);
    let mut tick = 0;
    eases("the follow", 8192.0, 8193.0, || {
        tick += 1;
        let shot = rig.step(&sim.world(), &full_tick(tick, SIZE));
        (f64::from(shot.camera.pose.translation.x), shot.moving)
    })
}

#[test]
fn a_follow_whose_step_is_below_the_resolution_eases_to_its_target() {
    a_far_follow_eases(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_follow_that_snaps_below_the_resolution_is_refused() {
    refused(
        a_far_follow_eases(Some(CameraFault::SnapBelowResolution)),
        "jumps to its target at tick 1",
    );
}

#[test]
fn a_frame_whose_step_is_below_the_resolution_eases_to_its_target() {
    let (mut sim, hero) = new_stage();
    move_hero(&mut sim, hero, Vec3::new(8192.0, 0.0, 0.0));
    sim.step(1);
    let mut rig = Frame::new::<Focus>(Lens::orthographic(10.0)).half_life(2048.0);
    let start = rig.step(&sim.world(), &full_tick(0, SIZE)).camera;
    assert_eq!(start.pose.translation.x, 8192.0, "{start:?}");
    move_hero(&mut sim, hero, Vec3::new(8193.0, 0.0, 0.0));
    sim.step(1);
    let mut tick = 0;
    eases("the frame's focus", 8192.0, 8193.0, || {
        tick += 1;
        let shot = rig.step(&sim.world(), &full_tick(tick, SIZE));
        (f64::from(shot.camera.pose.translation.x), shot.moving)
    })
    .unwrap();
}

/// An orbit's yaw and arm, read back from its camera: the yaw as the angle of its
/// rotation about y, the arm as its distance from the pivot.
fn yaw_and_arm(shot: &Shot) -> (f64, f64) {
    let (q, t) = (shot.camera.pose.rotation, shot.camera.pose.translation);
    let yaw = 2.0 * f64::from(q.y).atan2(f64::from(q.w));
    let arm = [t.x, t.y, t.z].map(f64::from);
    (yaw, arm.iter().map(|c| c * c).sum::<f64>().sqrt())
}

/// An orbit at `yaw` with an arm of `distance · fraction`, at rest.
fn orbit_at(yaw: f32, distance: f32, fraction: f32, h: f32) -> (Sim, Orbit) {
    let (mut sim, hero) = new_stage();
    sim.edit(|w| {
        *w.require_mut::<Aim>(hero) = Aim { yaw, pitch: 0.0 };
        w.resource_mut::<Wall>().fraction = fraction;
    });
    sim.step(1);
    let mut rig = Orbit::new::<Aim>(hero, Lens::perspective(1.0, 0.1), |a| (a.yaw, a.pitch))
        .distance(distance)
        .aim_half_life(h)
        .distance_half_lives(h, h)
        .clearance(|w: &Read, _: Vec3, _: Vec3| w.resource::<Wall>().fraction);
    rig.step(&sim.world(), &full_tick(0, SIZE));
    (sim, rig)
}

/// An orbit's yaw at 100 radians, 0.001 from its aim under a half-life of 100,000
/// ticks.
#[test]
fn an_orbit_whose_yaw_step_is_below_the_resolution_eases_to_its_aim() {
    let (yaw, to_yaw) = (100.0f32, 100.001f32);
    let (mut sim, mut rig) = orbit_at(yaw, 10.0, 1.0, 1e5);
    let hero = common::script::hero_of(&sim.world());
    let from = yaw_and_arm(&rig.step(&sim.world(), &full_tick(1, SIZE))).0;
    let (end, mut end_rig) = orbit_at(to_yaw, 10.0, 1.0, 0.0);
    let to = yaw_and_arm(&end_rig.step(&end.world(), &full_tick(1, SIZE))).0;
    sim.edit(|w| w.require_mut::<Aim>(hero).yaw = to_yaw);
    sim.step(1);
    let mut tick = 1;
    eases("the orbit's yaw", from, to, || {
        tick += 1;
        let shot = rig.step(&sim.world(), &full_tick(tick, SIZE));
        (yaw_and_arm(&shot).0, shot.moving)
    })
    .unwrap();
}

/// An orbit's arm of 12,288 a unit and a half from its clearance under a half-life
/// of 10,000 ticks: its step, about 0.0001, is below half the spacing of floats
/// there (going down from a power of two, the spacing halves, and it would not be).
#[test]
fn an_orbit_whose_arm_step_is_below_the_resolution_eases_to_its_clearance() {
    let fraction = 1.0 - 1.0 / 8192.0;
    let (mut sim, mut rig) = orbit_at(0.0, 12288.0, 1.0, 1e4);
    let from = yaw_and_arm(&rig.step(&sim.world(), &full_tick(1, SIZE))).1;
    let (end, mut end_rig) = orbit_at(0.0, 12288.0, fraction, 0.0);
    let to = yaw_and_arm(&end_rig.step(&end.world(), &full_tick(1, SIZE))).1;
    assert_eq!((from, to), (12288.0, 12286.5));
    sim.edit(|w| w.resource_mut::<Wall>().fraction = fraction);
    sim.step(1);
    let mut tick = 1;
    eases("the orbit's arm", from, to, || {
        tick += 1;
        let shot = rig.step(&sim.world(), &full_tick(tick, SIZE));
        (yaw_and_arm(&shot).1, shot.moving)
    })
    .unwrap();
}

/// An orbit at rest whose aim then sits a whole turn from its yaw, where a float's
/// spacing at the yaw is wider than what is left of the turn: the yaw cannot come
/// closer, and rests at its aim instead of stepping either side of it for ever.
fn an_aim_a_turn_away_is_reached(seed: Seed) -> Check {
    let turn = core::f32::consts::TAU;
    for (yaw, aim, h) in [
        (300.0f32, 300.0 + turn, 3.0f32),
        (256.0, 256.0 - turn, 8.0),
        (256.0, 256.0 - turn, 100.0),
    ] {
        let (mut sim, rig) = orbit_at(yaw, 10.0, 1.0, h);
        #[cfg(debug_assertions)]
        let rig = match seed {
            Some(fault) => rig.seeded(fault),
            None => rig,
        };
        #[cfg(not(debug_assertions))]
        let _ = seed;
        let mut rig = rig;
        let hero = common::script::hero_of(&sim.world());
        sim.edit(|w| w.require_mut::<Aim>(hero).yaw = aim);
        sim.step(1);
        let (end, mut end_rig) = orbit_at(aim, 10.0, 1.0, 0.0);
        let rest = yaw_and_arm(&end_rig.step(&end.world(), &full_tick(1, SIZE)));
        let arrived = (1..=64u64).find_map(|tick| {
            let shot = rig.step(&sim.world(), &full_tick(tick, SIZE));
            (!shot.moving).then(|| yaw_and_arm(&shot))
        });
        ensure!(
            arrived.is_some(),
            "an orbit at yaw {yaw} aimed at {aim} is still moving after 64 ticks"
        );
        ensure!(
            arrived == Some(rest),
            "an orbit at yaw {yaw} rests at {arrived:?}, not at its aim {rest:?}"
        );
    }
    Ok(())
}

#[test]
fn an_orbit_whose_aim_is_a_turn_away_comes_to_rest_at_it() {
    an_aim_a_turn_away_is_reached(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_an_orbit_that_steps_past_its_aim_is_refused() {
    refused(
        an_aim_a_turn_away_is_reached(Some(CameraFault::StepPastAim)),
        "is still moving after 64 ticks",
    );
}
