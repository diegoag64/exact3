//! Acceptance checks 1–8 for `exact-game-camera` (LLP 1183.000 F3, C3; LLP 1177.010 W1).
//! Check 9 is the compile-fail doctest in `src/lib.rs`; checks 10–12 live in
//! `tests/director_copies.rs`, and edge, rest, limit and work-law checks live in `tests/fixes.rs`.

#[macro_use]
mod common;

use common::script::{self, hero_of, Aim, Focus, Stage, StageArgs, Trauma, Wall};
use common::Shared as Cell;
use common::*;
use exact_game_camera::*;
use exact_game_core::math::{acos, atan2, sqrt, Lerp, Pose, Quat, Vec2, Vec3};
use exact_game_core::*;
use std::sync::Arc as Rc;

/// Pinned SipHash-1-3 digest of the 600-tick script under every rig (`common/script.rs`).
/// `scripts/two-architectures` reads this line and compares host and wasm32.
const PINNED_DIGEST: u64 = 0x3855_fe38_68e4_e617;

// 1. Follow: dead zone, catch-up, eight half-lives settle and bit-exact rest, 3D look-ahead.

fn check_follow(#[allow(unused_variables)] fault: Seed) -> Check {
    let (mut sim, hero) = new_stage();
    let size = Size {
        width: 800.0,
        height: 600.0,
    };
    let offset = Vec3::new(0.0, 0.0, 10.0);
    let dz = Vec2::new(0.3, 0.3);
    let mut rig = Follow::new(hero, Lens::orthographic(20.0))
        .offset(offset)
        .dead_zone(dz)
        .half_life(4.0);
    #[cfg(debug_assertions)]
    if let Some(f) = fault {
        rig = rig.seeded(f);
    }

    sim.step(1);
    let s0 = rig.step(&sim.world(), &full_tick(0, size));
    let cam0 = s0.camera;
    ensure!(
        (cam0.pose.translation - offset).length() < 1e-5,
        "initial follow camera {:?} did not start at target offset {:?}",
        cam0.pose.translation,
        offset
    );

    let inside_moves = [
        Vec3::new(1.5, 0.5, 0.0),
        Vec3::new(-2.8, 2.0, 0.0),
        Vec3::new(3.2, -2.2, 0.0),
        Vec3::new(-1.0, -1.5, 0.0),
        Vec3::new(2.5, 1.8, 0.0),
    ];
    for (i, pos) in inside_moves.into_iter().enumerate() {
        move_hero(&mut sim, hero, pos);
        sim.step(1);
        let shot = rig.step(&sim.world(), &full_tick(i as u64 + 1, size));
        ensure!(
            same_pose_bits(shot.camera.pose, cam0.pose),
            "camera pose moved while target moved inside dead zone at step {}: {:?} != {:?}",
            i + 1,
            shot.camera.pose,
            cam0.pose
        );
    }

    let rest_target = Vec3::new(16.0, 6.0, 0.0);
    move_hero(&mut sim, hero, rest_target);
    let mut tick = 10u64;
    let mut back_inside_at = None;
    let mut cam_at_8_hl = None;
    for step in 1..=120u32 {
        sim.step(1);
        let cam = rig.step(&sim.world(), &full_tick(tick, size)).camera;
        tick += 1;
        if back_inside_at.is_none() {
            let [sx, sy, _] = project_point(&cam, size, rest_target)
                .ok_or_else(|| "target failed to project".to_string())?;
            let in_x = (sx - size.width * 0.5).abs() <= size.width * dz.x * 0.5;
            let in_y = (sy - size.height * 0.5).abs() <= size.height * dz.y * 0.5;
            if in_x && in_y {
                back_inside_at = Some(step);
            }
        }
        if step == 32 {
            cam_at_8_hl = Some(cam);
        }
    }
    let caught = back_inside_at
        .ok_or_else(|| "target was never brought back inside dead zone".to_string())?;
    ensure!(
        caught <= 16,
        "target took {caught} ticks to re-enter dead zone, expected <= 16"
    );
    let cam_8 = cam_at_8_hl.unwrap();
    let dist_8 = (cam_8.pose.translation - (rest_target + offset)).length();
    ensure!(
        dist_8 <= 0.1,
        "after 8 half-lives camera is {dist_8} from target offset (expected <= 0.1)"
    );

    sim.step(1);
    let settled = rig.step(&sim.world(), &full_tick(tick, size));
    tick += 1;
    ensure!(
        (settled.camera.pose.translation - (rest_target + offset)).length() < 1e-4,
        "settled camera {:?} did not reach target offset {:?}",
        settled.camera.pose.translation,
        rest_target + offset
    );
    ensure!(!settled.moving, "settled follow still reported moving");
    for _ in 0..20 {
        sim.step(1);
        let next = rig.step(&sim.world(), &full_tick(tick, size));
        tick += 1;
        ensure!(
            same_shot_bits(next, settled),
            "settled camera kept changing bit for bit at rest"
        );
    }

    let (mut sim3, hero3) = new_stage();
    let offset3 = Vec3::new(0.0, 6.0, 12.0);
    let mut rig3 = Follow::new(hero3, Lens::perspective(1.0, 0.1))
        .look_from(offset3, Vec3::Y)
        .half_life(3.0)
        .look_ahead(10.0, 3.0);
    sim3.step(1);
    let _ = rig3.step(&sim3.world(), &full_tick(0, size));
    let mut pos3 = Vec3::ZERO;
    let vel3 = Vec3::new(0.5, 0.0, 0.0);
    let mut last_cam3 = Camera::new(Pose::IDENTITY, Lens::perspective(1.0, 0.1));
    for t in 1..=40u64 {
        pos3 += vel3;
        move_hero(&mut sim3, hero3, pos3);
        sim3.step(1);
        last_cam3 = rig3.step(&sim3.world(), &full_tick(t, size)).camera;
    }
    ensure!(
        last_cam3.pose.translation.x > pos3.x + offset3.x + 1.5,
        "3D follow look-ahead did not lead ahead of moving target: cam.x={}, target.x={}",
        last_cam3.pose.translation.x,
        pos3.x
    );
    Ok(())
}

#[test]
fn check_1_follow_dead_zone_catchup_and_rest() {
    check_follow(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_1_follow_ignoring_dead_zone_is_refused() {
    refused(
        check_follow(Some(CameraFault::IgnoreDeadZone)),
        "inside dead zone",
    );
}

// 2. Bounds: no orthographic view corner outside bounds at any view size; wide views centre.

fn check_bounds(#[allow(unused_variables)] fault: Seed) -> Check {
    let bounds = Bounds::new(Vec2::new(10.0, -5.0), Vec2::new(70.0, 35.0));
    let bounds_w = bounds.max.x - bounds.min.x;
    let bounds_h = bounds.max.y - bounds.min.y;
    let center = Vec2::new(
        0.5 * (bounds.min.x + bounds.max.x),
        0.5 * (bounds.min.y + bounds.max.y),
    );
    let cases = [
        (
            Size {
                width: 800.0,
                height: 600.0,
            },
            18.0f32,
        ),
        (
            Size {
                width: 1200.0,
                height: 400.0,
            },
            25.0f32,
        ),
        (
            Size {
                width: 400.0,
                height: 800.0,
            },
            50.0f32,
        ),
    ];

    let mut rng = Rng::new(0xB00D_5123);
    for (case_idx, (size, ortho_h)) in cases.into_iter().enumerate() {
        let (mut sim, hero) = new_stage();
        let mut rig = Follow::new(hero, Lens::orthographic(ortho_h))
            .offset(Vec3::new(0.0, 0.0, 10.0))
            .half_life(2.0)
            .bounds(bounds);
        #[cfg(debug_assertions)]
        if let Some(f) = fault {
            rig = rig.seeded(f);
        }
        let aspect = size.width / size.height;
        let half_h = ortho_h * 0.5;
        let half_w = half_h * aspect;
        let mut min_seen_x = f32::INFINITY;
        let mut max_seen_x = f32::NEG_INFINITY;

        for t in 0..60u64 {
            let target = Vec3::new(rng.range(-40.0, 120.0), rng.range(-60.0, 90.0), 0.0);
            move_hero(&mut sim, hero, target);
            sim.step(1);
            let cam = rig.step(&sim.world(), &full_tick(t, size)).camera;
            let cx = cam.pose.translation.x;
            let cy = cam.pose.translation.y;
            min_seen_x = min_seen_x.min(cx);
            max_seen_x = max_seen_x.max(cx);

            if half_w * 2.0 >= bounds_w {
                ensure!(
                    (cx - center.x).abs() <= 1e-4,
                    "case {case_idx} tick {t}: view wider than bounds was not centred on X: {cx} != {}",
                    center.x
                );
            } else {
                ensure!(
                    cx - half_w >= bounds.min.x - 1e-4 && cx + half_w <= bounds.max.x + 1e-4,
                    "case {case_idx} tick {t}: view X [{}, {}] went outside bounds [{}, {}]",
                    cx - half_w,
                    cx + half_w,
                    bounds.min.x,
                    bounds.max.x
                );
            }
            if half_h * 2.0 >= bounds_h {
                ensure!(
                    (cy - center.y).abs() <= 1e-4,
                    "case {case_idx} tick {t}: view taller than bounds was not centred on Y: {cy} != {}",
                    center.y
                );
            } else {
                ensure!(
                    cy - half_h >= bounds.min.y - 1e-4 && cy + half_h <= bounds.max.y + 1e-4,
                    "case {case_idx} tick {t}: view Y [{}, {}] went outside bounds [{}, {}]",
                    cy - half_h,
                    cy + half_h,
                    bounds.min.y,
                    bounds.max.y
                );
            }
        }
        if half_w * 2.0 < bounds_w {
            ensure!(
                max_seen_x - min_seen_x > 10.0,
                "case {case_idx}: bounded camera did not move across the interior"
            );
        }
    }
    Ok(())
}

#[test]
fn check_2_bounds_hold_corners_inside_and_centre_wide_views() {
    check_bounds(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_2_bounds_on_camera_center_is_refused() {
    refused(
        check_bounds(Some(CameraFault::BoundsOnCenter)),
        "outside bounds",
    );
}

// 3. Orbit: yaw/pitch smoothing, pitch clamp, clearance shortening and slower return.

fn check_orbit(#[allow(unused_variables)] fault: Seed) -> Check {
    let (mut sim, hero) = new_stage();
    let hero_pos = Vec3::new(2.0, 0.0, -3.0);
    let pivot_offset = Vec3::new(0.0, 1.5, 0.0);
    let pivot = hero_pos + pivot_offset;
    let dist = 10.0f32;
    let min_pitch = -1.0f32;
    let max_pitch = 0.6f32;
    let size = Size {
        width: 800.0,
        height: 600.0,
    };

    move_hero(&mut sim, hero, hero_pos);
    let mut rig = Orbit::new::<Aim>(hero, Lens::perspective(1.0, 0.1), |a| (a.yaw, a.pitch))
        .pivot_offset(pivot_offset)
        .distance(dist)
        .aim_half_life(6.0)
        .pitch_limits(min_pitch, max_pitch)
        .clearance(|w: &Read, _from: Vec3, _to: Vec3| w.resource::<Wall>().fraction)
        .distance_half_lives(1.0, 10.0);
    #[cfg(debug_assertions)]
    if let Some(f) = fault {
        rig = rig.seeded(f);
    }

    sim.step(1);
    let cam0 = rig.step(&sim.world(), &full_tick(0, size)).camera;
    ensure!(
        ((cam0.pose.translation - pivot).length() - dist).abs() < 1e-4,
        "initial orbit distance was {}, expected {dist}",
        (cam0.pose.translation - pivot).length()
    );

    sim.edit(|w| {
        *w.require_mut::<Aim>(hero) = Aim {
            yaw: 1.2,
            pitch: 2.5,
        };
    });
    let mut tick = 1u64;
    let mut yaw_at_1_hl = 0.0f32;
    for step in 1..=48u32 {
        sim.step(1);
        let cam = rig.step(&sim.world(), &full_tick(tick, size)).camera;
        tick += 1;
        let back = (cam.pose.translation - pivot).normalize_or_zero();
        let cur_yaw = atan2(back.x, back.z);
        let horiz = sqrt(back.x * back.x + back.z * back.z);
        let cur_pitch = atan2(-back.y, horiz);
        ensure!(
            cur_pitch >= min_pitch - 1e-4 && cur_pitch <= max_pitch + 1e-4,
            "orbit pitch {cur_pitch} passed limits [{min_pitch}, {max_pitch}] at step {step}"
        );
        if step == 6 {
            yaw_at_1_hl = cur_yaw;
        }
        if step == 48 {
            ensure!(
                (cur_yaw - 1.2).abs() < 0.02,
                "after 8 half-lives yaw was {cur_yaw}, expected ~1.2"
            );
            ensure!(
                (cur_pitch - max_pitch).abs() < 0.02,
                "after 8 half-lives clamped pitch was {cur_pitch}, expected ~{max_pitch}"
            );
        }
    }
    ensure!(
        (yaw_at_1_hl - 0.6).abs() < 0.03,
        "after 1 half-life yaw was {yaw_at_1_hl}, expected ~0.6"
    );

    sim.edit(|w| {
        w.require_mut::<Aim>(hero).pitch = -2.8;
    });
    for _ in 0..30 {
        sim.step(1);
        let cam = rig.step(&sim.world(), &full_tick(tick, size)).camera;
        tick += 1;
        let back = (cam.pose.translation - pivot).normalize_or_zero();
        let cur_pitch = atan2(-back.y, sqrt(back.x * back.x + back.z * back.z));
        ensure!(
            cur_pitch >= min_pitch - 1e-4 && cur_pitch <= max_pitch + 1e-4,
            "orbit pitch {cur_pitch} passed lower limit {min_pitch}"
        );
    }

    sim.edit(|w| {
        w.resource_mut::<Wall>().fraction = 0.4;
    });
    let mut shorten_ticks = None;
    for step in 1..=20u32 {
        sim.step(1);
        let cam = rig.step(&sim.world(), &full_tick(tick, size)).camera;
        tick += 1;
        let d = (cam.pose.translation - pivot).length();
        if shorten_ticks.is_none() && (d - 4.0).abs() <= 0.15 {
            shorten_ticks = Some(step);
        }
    }
    let shorten = shorten_ticks.ok_or_else(|| {
        "orbit distance did not shorten to 40% clearance within 20 ticks".to_string()
    })?;
    ensure!(
        shorten <= 8,
        "orbit took {shorten} ticks to shorten to clearance (expected <= 8)"
    );

    sim.edit(|w| {
        w.resource_mut::<Wall>().fraction = 1.0;
    });
    let mut recover_ticks = None;
    for step in 1..=120u32 {
        sim.step(1);
        let cam = rig.step(&sim.world(), &full_tick(tick, size)).camera;
        tick += 1;
        let d = (cam.pose.translation - pivot).length();
        if recover_ticks.is_none() && (d - dist).abs() <= 0.15 {
            recover_ticks = Some(step);
        }
    }
    let recover = recover_ticks.ok_or_else(|| {
        "orbit distance did not recover to full distance within 120 ticks".to_string()
    })?;
    ensure!(
        recover > shorten * 3,
        "orbit recovered in {recover} ticks, not slower than shorten ({shorten} ticks)"
    );

    sim.edit(|w| {
        w.resource_mut::<Wall>().fraction = 0.4;
    });
    let mut clear_rig = Orbit::new::<Aim>(hero, Lens::perspective(1.0, 0.1), |a| (a.yaw, a.pitch))
        .pivot_offset(pivot_offset)
        .distance(dist);
    let cam_clear = clear_rig.step(&sim.world(), &full_tick(tick, size)).camera;
    ensure!(
        ((cam_clear.pose.translation - pivot).length() - dist).abs() < 1e-4,
        "orbit with no clearance did not stay at full distance"
    );
    Ok(())
}

#[test]
fn check_3_orbit_follows_aim_clamps_pitch_and_respects_clearance() {
    check_orbit(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_3_orbit_ignoring_clearance_is_refused() {
    refused(check_orbit(Some(CameraFault::IgnoreClearance)), "clearance");
}

// 4. Frame: 1..=16 random targets, three unequal-inset views, both lenses, ViewMath oracle.

fn check_frame(#[allow(unused_variables)] fault: Seed) -> Check {
    let views = [
        (
            Size {
                width: 800.0,
                height: 600.0,
            },
            Insets {
                top: 60.0,
                right: 30.0,
                bottom: 100.0,
                left: 140.0,
            },
        ),
        (
            Size {
                width: 1280.0,
                height: 720.0,
            },
            Insets {
                top: 20.0,
                right: 240.0,
                bottom: 90.0,
                left: 40.0,
            },
        ),
        (
            Size {
                width: 480.0,
                height: 840.0,
            },
            Insets {
                top: 120.0,
                right: 24.0,
                bottom: 180.0,
                left: 64.0,
            },
        ),
    ];
    let margin = 0.08f32;
    let lenses = [
        ("orthographic", Lens::orthographic(20.0), Quat::IDENTITY),
        (
            "perspective",
            Lens::perspective(1.0, 0.1),
            look_rotation(Vec3::new(0.2, -0.5, -1.0), Vec3::Y),
        ),
    ];
    let counts = [1usize, 2, 3, 5, 8, 12, 16];
    let mut rng = Rng::new(0xF8A3_9901);

    for (lens_name, lens, rot) in lenses {
        for (v_idx, (size, insets)) in views.into_iter().enumerate() {
            let safe = safe_rect(size, insets);
            let left = safe.x + safe.width * margin;
            let right = safe.x + safe.width * (1.0 - margin);
            let top = safe.y + safe.height * margin;
            let bottom = safe.y + safe.height * (1.0 - margin);

            let mut rig = Frame::new::<Focus>(lens)
                .rotation(rot)
                .margin(margin)
                .limits(2.0, 600.0)
                .half_life(0.0);
            #[cfg(debug_assertions)]
            if let Some(f) = fault {
                rig = rig.seeded(f);
            }

            for (trial, count) in counts.into_iter().enumerate() {
                let mut sim =
                    Sim::new::<Stage>(StageArgs { scripted: false }, 1, Identity::default())
                        .expect("stage");
                let mut positions = Vec::with_capacity(count);
                sim.edit(|w| {
                    let old: Vec<Entity> = w.query::<&Focus>().iter().map(|(e, _)| e).collect();
                    for e in old {
                        w.despawn(e);
                    }
                    for _ in 0..count {
                        let p = Vec3::new(
                            rng.range(-40.0, 40.0),
                            rng.range(-30.0, 30.0),
                            rng.range(-20.0, 20.0),
                        );
                        positions.push(p);
                        w.spawn((
                            Focus,
                            Transform(Pose {
                                translation: p,
                                ..Pose::IDENTITY
                            }),
                        ));
                    }
                });
                sim.step(1);
                rig.cut();
                let at = inset_tick(trial as u64, size, insets);
                let cam = rig.step(&sim.world(), &at).camera;
                ensure!(
                    rig.outside_count() == 0,
                    "{lens_name} view {v_idx} count {count} reported {} targets outside",
                    rig.outside_count()
                );

                for (i, p) in positions.iter().copied().enumerate() {
                    let projected = project_point(&cam, size, p).ok_or_else(|| {
                        format!("{lens_name} view {v_idx} count {count} target {i} behind camera")
                    })?;
                    let [sx, sy, depth] = projected;
                    ensure!(
                        depth > 0.0,
                        "{lens_name} view {v_idx} count {count} target {i} clipped in depth ({depth})"
                    );
                    ensure!(
                        sx >= left - 1e-2 && sx <= right + 1e-2 && sy >= top - 1e-2 && sy <= bottom + 1e-2,
                        "{lens_name} view {v_idx} count {count} target {i} projected at ({sx:.2}, {sy:.2}) outside safe rectangle with margin [{left:.2}..{right:.2}] x [{top:.2}..{bottom:.2}]"
                    );
                }
            }
        }

        let (size, insets) = views[0];
        let mut sim = Sim::new::<Stage>(StageArgs { scripted: false }, 1, Identity::default())
            .expect("stage");
        let far = sim.edit(|w| {
            let old: Vec<Entity> = w.query::<&Focus>().iter().map(|(e, _)| e).collect();
            for e in old {
                w.despawn(e);
            }
            for p in [
                Vec3::new(-2.0, -1.0, 0.0),
                Vec3::new(2.0, 1.0, 0.0),
                Vec3::new(0.0, 2.0, -1.0),
            ] {
                w.spawn((
                    Focus,
                    Transform(Pose {
                        translation: p,
                        ..Pose::IDENTITY
                    }),
                ));
            }
            w.spawn((
                Focus,
                Transform(Pose {
                    translation: Vec3::new(45.0, 28.0, -8.0),
                    ..Pose::IDENTITY
                }),
            ))
        });
        let mut rig = Frame::new::<Focus>(lens)
            .rotation(rot)
            .margin(margin)
            .limits(2.0, 600.0)
            .half_life(0.0);
        #[cfg(debug_assertions)]
        if let Some(f) = fault {
            rig = rig.seeded(f);
        }
        sim.step(1);
        let cam_wide = rig.step(&sim.world(), &inset_tick(0, size, insets)).camera;
        sim.edit(|w| {
            w.despawn(far);
        });
        sim.step(1);
        let cam_close = rig.step(&sim.world(), &inset_tick(1, size, insets)).camera;
        match (cam_wide.lens, cam_close.lens) {
            (Lens::Orthographic { height: hw, .. }, Lens::Orthographic { height: hc, .. }) => {
                ensure!(
                    hc < hw * 0.5,
                    "orthographic frame did not zoom in after removing far target: {hw} -> {hc}"
                );
            }
            (Lens::Perspective { .. }, Lens::Perspective { .. }) => {
                let back = rot.rotate(Vec3::Z);
                let bw = back.dot(cam_wide.pose.translation);
                let bc = back.dot(cam_close.pose.translation);
                ensure!(
                    bc < bw - 10.0,
                    "perspective frame did not zoom in after removing far target: back {bw} -> {bc}"
                );
            }
            _ => return Err("lens kind changed unexpectedly".into()),
        }

        sim.edit(|w| {
            let rest: Vec<Entity> = w.query::<&Focus>().iter().map(|(e, _)| e).collect();
            for e in rest {
                w.despawn(e);
            }
        });
        sim.step(1);
        let cam_empty = rig.step(&sim.world(), &inset_tick(2, size, insets)).camera;
        ensure!(
            same_camera_bits(cam_empty, cam_close),
            "{lens_name} frame did not hold its last camera when no targets remained"
        );
    }
    Ok(())
}

#[test]
fn check_4_frame_projects_targets_inside_safe_rect_with_margin() {
    check_frame(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_4_frame_using_whole_view_is_refused() {
    refused(
        check_frame(Some(CameraFault::FrameWholeView)),
        "outside safe rectangle",
    );
}

// 5. Shake: bounded for a long run, zero under reduced_motion, stateless function of (seed, tick).

fn check_shake(#[allow(unused_variables)] fault: Seed) -> Check {
    let (mut sim, hero) = new_stage();
    let size = Size {
        width: 800.0,
        height: 600.0,
    };
    let max_t = Vec3::new(0.6, 0.4, 0.2);
    let max_r = Vec3::new(0.03, 0.04, 0.05);
    let max_angle = max_r.x + max_r.y + max_r.z;
    let seed = 0xCAFE_BABE_1234_5678;

    let make_shake = |h: Entity| {
        let base = Follow::new(h, Lens::perspective(1.0, 0.1))
            .look_from(Vec3::new(0.0, 4.0, 10.0), Vec3::Y);
        let rig = Shake::new::<Trauma>(base, h, |t| t.0, seed)
            .max_translation(max_t)
            .max_rotation(max_r)
            .frequency(0.25);
        #[cfg(debug_assertions)]
        let rig = match fault {
            Some(f) => rig.seeded(f),
            None => rig,
        };
        rig
    };

    let mut base_ref = Follow::new(hero, Lens::perspective(1.0, 0.1))
        .look_from(Vec3::new(0.0, 4.0, 10.0), Vec3::Y);
    let mut rig = make_shake(hero);
    let mut nonzero_count = 0u32;

    for t in 0..1000u64 {
        let trauma = match t % 100 {
            0..=19 => 0.0,
            20..=39 => 0.5,
            40..=69 => 1.0,
            _ => 1.5,
        };
        sim.edit(|w| {
            *w.require_mut::<Trauma>(hero) = Trauma(trauma);
        });
        sim.step(1);
        let at = full_tick(t, size);
        let w = sim.world();
        let base_shot = base_ref.step(&w, &at);
        let shaken_shot = rig.step(&w, &at);
        let (base_cam, shaken) = (base_shot.camera, shaken_shot.camera);
        ensure!(
            shaken_shot.moving == (trauma > 0.0),
            "tick {t}: shake moving was {}, expected {}",
            shaken_shot.moving,
            trauma > 0.0
        );

        let local_t = base_cam
            .pose
            .rotation
            .inverse()
            .rotate(shaken.pose.translation - base_cam.pose.translation);
        ensure!(
            local_t.x.abs() <= max_t.x + 1e-5
                && local_t.y.abs() <= max_t.y + 1e-5
                && local_t.z.abs() <= max_t.z + 1e-5,
            "tick {t}: shake translation {local_t:?} exceeded limit {max_t:?}"
        );
        let dot = base_cam
            .pose
            .rotation
            .dot(shaken.pose.rotation)
            .abs()
            .clamp(0.0, 1.0);
        let angle = 2.0 * acos(dot);
        ensure!(
            angle <= max_angle + 1e-4,
            "tick {t}: shake rotation angle {angle} exceeded limit {max_angle}"
        );
        if trauma > 0.0 && (local_t.length() > 1e-4 || angle > 1e-4) {
            nonzero_count += 1;
        }
    }
    ensure!(
        nonzero_count > 500,
        "shake was non-zero on only {nonzero_count} of 800 active ticks"
    );

    sim.edit(|w| {
        *w.require_mut::<Trauma>(hero) = Trauma(1.0);
    });
    for t in 1000..1020u64 {
        let mut at = full_tick(t, size);
        at.settings.reduced_motion = true;
        let w = sim.world();
        let base_shot = base_ref.step(&w, &at);
        let shaken = rig.step(&w, &at);
        ensure!(
            same_shot_bits(shaken, base_shot),
            "tick {t}: shake was not zero under reduced_motion"
        );
    }

    let mut rig_a = make_shake(hero);
    let mut rig_b = make_shake(hero);
    let mut rig_c = make_shake(hero);
    let w = sim.world();
    for t in 0..100u64 {
        let _ = rig_a.step(&w, &full_tick(t, size));
    }
    for t in 0..37u64 {
        let _ = rig_c.step(&w, &full_tick(t * 9 + 5, size));
    }
    for t in 100..200u64 {
        let at = full_tick(t, size);
        let ca = rig_a.step(&w, &at);
        let cb = rig_b.step(&w, &at);
        let cc = rig_c.step(&w, &at);
        ensure!(
            same_shot_bits(ca, cb) && same_shot_bits(ca, cc),
            "tick {t}: shake offset depended on prior steps"
        );
    }
    Ok(())
}

#[test]
fn check_5_shake_bounded_reduced_motion_and_stateless() {
    check_shake(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_5_stateful_shake_is_refused() {
    refused(check_shake(Some(CameraFault::StatefulShake)), "prior steps");
}

// 6. Blend and cut: curve interpolation, shorter arc, both stepped, first dropped, cut resets.

fn check_blend_and_cut(#[allow(unused_variables)] fault: Seed) -> Check {
    let (mut sim, hero) = new_stage();
    let size = Size {
        width: 800.0,
        height: 600.0,
    };

    let steps_a = Rc::new(Cell::new(0));
    let steps_b = Rc::new(Cell::new(0));
    let dropped_a = Rc::new(Cell::new(false));
    let dropped_b = Rc::new(Cell::new(false));

    let pos_a = Vec3::new(0.0, 0.0, 10.0);
    let pos_b = Vec3::new(20.0, 10.0, 10.0);
    let rot_a = Quat::from_axis_angle(Vec3::Y, -0.3);
    let rot_b_pos = Quat::from_axis_angle(Vec3::Y, 0.3);
    let rot_b = Quat {
        x: -rot_b_pos.x,
        y: -rot_b_pos.y,
        z: -rot_b_pos.z,
        w: -rot_b_pos.w,
    };
    let cam_a = Camera::new(
        Pose {
            translation: pos_a,
            rotation: rot_a,
            scale: Vec3::ONE,
        },
        Lens::perspective(0.8, 0.1),
    );
    let cam_b = Camera::new(
        Pose {
            translation: pos_b,
            rotation: rot_b,
            scale: Vec3::ONE,
        },
        Lens::perspective(1.2, 0.2),
    );

    let probe_a = ProbeRig::new(cam_a, steps_a.clone(), dropped_a.clone());
    let probe_b = ProbeRig::new(cam_b, steps_b.clone(), dropped_b.clone());

    let mut blend = Blend::between(probe_a, probe_b, 10, Curve::EaseInOut);
    #[cfg(debug_assertions)]
    if let Some(f) = fault {
        blend = blend.seeded(f);
    }

    let w = sim.world();
    for step in 1..=10u32 {
        let shot = blend.step(&w, &full_tick(step as u64, size));
        let cam = shot.camera;
        ensure!(
            steps_a.get() == step && steps_b.get() == step,
            "step {step}: expected both rigs stepped {step} times, got a={}, b={}",
            steps_a.get(),
            steps_b.get()
        );
        ensure!(
            shot.moving == (step < 10),
            "step {step}: blend moving was {}, expected {}",
            shot.moving,
            step < 10
        );
        if step == 3 {
            let expected = pos_a.lerp(pos_b, 0.216);
            ensure!(
                (cam.pose.translation - expected).length() < 1e-4,
                "step 3 position {:?} did not follow EaseInOut curve {:?}",
                cam.pose.translation,
                expected
            );
        }
        if step == 5 {
            let expected_pos = pos_a.lerp(pos_b, 0.5);
            ensure!(
                (cam.pose.translation - expected_pos).length() < 1e-4,
                "blend midpoint position {:?} != {:?}",
                cam.pose.translation,
                expected_pos
            );
            let fwd = cam.pose.rotation.rotate(-Vec3::Z);
            ensure!(
                (fwd - (-Vec3::Z)).length() < 1e-4,
                "blend midpoint rotation did not take shorter arc: forward={fwd:?}"
            );
            ensure!(
                !dropped_a.get(),
                "first rig was dropped before the blend ended"
            );
        }
        if step == 10 {
            ensure!(
                same_camera_bits(cam, cam_b),
                "final blend tick did not match destination camera"
            );
        }
    }
    ensure!(
        dropped_a.get() && !dropped_b.get() && !blend.is_blending(),
        "first rig was not dropped when the blend ended"
    );
    let _ = blend.step(&w, &full_tick(11, size));
    ensure!(
        steps_a.get() == 10 && steps_b.get() == 11,
        "dropped first rig was still stepped after blend ended"
    );

    let offset = Vec3::new(0.0, 0.0, 10.0);
    let mut lagging = Follow::new(hero, Lens::orthographic(20.0))
        .offset(offset)
        .half_life(10.0);
    move_hero(&mut sim, hero, Vec3::ZERO);
    sim.step(1);
    let _ = lagging.step(&sim.world(), &full_tick(0, size));
    move_hero(&mut sim, hero, Vec3::new(40.0, -15.0, 0.0));
    sim.step(1);
    let _ = lagging.step(&sim.world(), &full_tick(1, size));

    blend.cut_to(lagging);
    let mut fresh = Follow::new(hero, Lens::orthographic(20.0))
        .offset(offset)
        .half_life(10.0);
    let w2 = sim.world();
    let at = full_tick(2, size);
    let after_cut = blend.step(&w2, &at);
    let from_fresh = fresh.step(&w2, &at);
    ensure!(
        after_cut.cut,
        "Blend::cut_to did not set Shot::cut on the next shot"
    );
    ensure!(
        same_camera_bits(after_cut.camera, from_fresh.camera)
            && after_cut.moving == from_fresh.moving,
        "camera after cut {after_cut:?} did not equal fresh rig's {from_fresh:?}"
    );
    let next_after = blend.step(&w2, &full_tick(3, size));
    ensure!(
        !next_after.cut,
        "Blend::cut_to left Shot::cut set on the following shot"
    );
    Ok(())
}

#[test]
fn check_6_blend_and_cut() {
    check_blend_and_cut(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_6_blend_long_arc_is_refused() {
    refused(
        check_blend_and_cut(Some(CameraFault::BlendLongArc)),
        "shorter arc",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_6_blend_skipping_from_is_refused() {
    refused(
        check_blend_and_cut(Some(CameraFault::BlendSkipsFrom)),
        "both rigs stepped",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_6_cut_skipping_reset_is_refused() {
    refused(
        check_blend_and_cut(Some(CameraFault::CutSkipsReset)),
        "fresh rig",
    );
}

// 7. Draw rate independence (single-tick vs batched checkpoint replay) and view-size save invariance.

fn make_composite_rig(hero: Entity) -> Shake<Blend> {
    let base = Follow::new(hero, Lens::perspective(1.0, 0.1))
        .look_from(Vec3::new(0.0, 6.0, 12.0), Vec3::Y)
        .dead_zone(Vec2::new(0.2, 0.2))
        .half_life(5.0)
        .look_ahead(5.0, 3.0);
    Shake::new::<Trauma>(Blend::of(base), hero, |t| t.0, 0x4242)
        .max_translation(Vec3::new(0.3, 0.2, 0.1))
        .max_rotation(Vec3::new(0.02, 0.02, 0.03))
}

fn check_rate_and_view_invariance(skip_intermediate: bool) -> Check {
    let size = Size {
        width: 800.0,
        height: 600.0,
    };
    let insets = Insets {
        top: 30.0,
        right: 20.0,
        bottom: 50.0,
        left: 80.0,
    };

    let mut sim_one =
        Sim::new::<Stage>(StageArgs { scripted: true }, 9, Identity::default()).expect("stage");
    let hero_one = hero_of(&sim_one.world());
    let mut rig_one = make_composite_rig(hero_one);
    let mut shots_one = Vec::with_capacity(120);
    for t in 0..120u64 {
        sim_one.step(1);
        if t == 40 {
            let orbit =
                Orbit::new::<Aim>(hero_one, Lens::perspective(1.0, 0.1), |a| (a.yaw, a.pitch))
                    .distance(10.0)
                    .aim_half_life(4.0);
            rig_one.inner_mut().blend_to(orbit, 20, Curve::EaseInOut);
        }
        shots_one.push(rig_one.step(&sim_one.world(), &inset_tick(t, size, insets)));
    }

    let mut sim_batch =
        Sim::new::<Stage>(StageArgs { scripted: true }, 9, Identity::default()).expect("stage");
    let hero_batch = hero_of(&sim_batch.world());
    let mut rig_batch = make_composite_rig(hero_batch);
    let batches = [
        1u64, 4, 2, 7, 3, 5, 1, 6, 8, 3, 5, 10, 4, 6, 9, 2, 7, 11, 8, 12, 6,
    ];
    assert_eq!(batches.iter().sum::<u64>(), 120);
    let mut shots_batch = Vec::with_capacity(120);
    let mut tick = 0u64;
    for batch in batches {
        let cp = sim_batch.checkpoint();
        sim_batch.step(batch);
        if skip_intermediate {
            let end_t = tick + batch - 1;
            if (tick..=end_t).contains(&40) {
                let orbit = Orbit::new::<Aim>(hero_batch, Lens::perspective(1.0, 0.1), |a| {
                    (a.yaw, a.pitch)
                })
                .distance(10.0)
                .aim_half_life(4.0);
                rig_batch.inner_mut().blend_to(orbit, 20, Curve::EaseInOut);
            }
            let shot = rig_batch.step(&sim_batch.world(), &inset_tick(end_t, size, insets));
            for _ in 0..batch {
                shots_batch.push(shot);
            }
        } else {
            let mut replay = cp.open();
            for offset in 0..batch {
                let t = tick + offset;
                replay.step(1);
                if t == 40 {
                    let orbit = Orbit::new::<Aim>(hero_batch, Lens::perspective(1.0, 0.1), |a| {
                        (a.yaw, a.pitch)
                    })
                    .distance(10.0)
                    .aim_half_life(4.0);
                    rig_batch.inner_mut().blend_to(orbit, 20, Curve::EaseInOut);
                }
                shots_batch.push(rig_batch.step(&replay.world(), &inset_tick(t, size, insets)));
            }
        }
        tick += batch;
    }

    for (t, (a, b)) in shots_one.iter().zip(&shots_batch).enumerate() {
        ensure!(
            same_shot_bits(*a, *b),
            "batched camera differed from single-tick camera at tick {t}"
        );
    }

    let mut sim_a =
        Sim::new::<Stage>(StageArgs { scripted: true }, 11, Identity::default()).expect("stage");
    let mut sim_b =
        Sim::new::<Stage>(StageArgs { scripted: true }, 11, Identity::default()).expect("stage");
    let mut frame_a = Frame::new::<Focus>(Lens::orthographic(20.0)).margin(0.1);
    let mut frame_b = Frame::new::<Focus>(Lens::orthographic(20.0)).margin(0.1);
    let size_a = Size {
        width: 800.0,
        height: 600.0,
    };
    let size_b = Size {
        width: 1440.0,
        height: 500.0,
    };
    let mut differed = false;
    for t in 0..60u64 {
        sim_a.step(1);
        sim_b.step(1);
        let ca = frame_a.step(&sim_a.world(), &inset_tick(t, size_a, insets));
        let cb = frame_b.step(&sim_b.world(), &inset_tick(t, size_b, insets));
        if !same_camera_bits(ca.camera, cb.camera) {
            differed = true;
        }
    }
    ensure!(
        sim_a.save() == sim_b.save() && sim_a.hash() == sim_b.hash(),
        "driving with two view sizes changed the simulation's save or hash"
    );
    ensure!(
        differed,
        "two different view sizes produced identical cameras"
    );
    Ok(())
}

#[test]
fn check_7_host_draw_rate_and_view_size_invariance() {
    check_rate_and_view_invariance(false).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_7_skipping_intermediate_ticks_is_refused() {
    refused(
        check_rate_and_view_invariance(true),
        "batched camera differed",
    );
}

// 8. Two architectures: 600-tick script digest under every rig is pinned.

fn check_pinned_digest(#[allow(unused_variables)] fault: Seed) -> Check {
    #[cfg(debug_assertions)]
    let got = script::digest_600_seeded(fault);
    #[cfg(not(debug_assertions))]
    let got = script::digest_600();
    ensure!(
        got == PINNED_DIGEST,
        "600-tick camera digest {got:#018x} does not match pinned digest {PINNED_DIGEST:#018x}"
    );
    Ok(())
}

#[test]
fn check_8_pinned_600_tick_digest_matches() {
    check_pinned_digest(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_8_perturbed_digest_is_refused() {
    refused(
        check_pinned_digest(Some(CameraFault::IgnoreDeadZone)),
        "pinned digest",
    );
}

// Additional edge-case and refusal checks.

#[test]
fn safe_rect_centering_places_follow_and_orbit_targets_at_safe_center() {
    let (mut sim, hero) = new_stage();
    let target = Vec3::new(3.0, -2.0, 0.0);
    move_hero(&mut sim, hero, target);
    sim.step(1);

    let size = Size {
        width: 1000.0,
        height: 600.0,
    };
    let insets = Insets {
        top: 100.0,
        right: 40.0,
        bottom: 20.0,
        left: 260.0,
    };
    let safe = safe_rect(size, insets);
    let safe_cx = safe.x + safe.width * 0.5;
    let safe_cy = safe.y + safe.height * 0.5;
    let at = inset_tick(0, size, insets);
    let w = sim.world();

    let mut follow_ortho =
        Follow::new(hero, Lens::orthographic(20.0)).offset(Vec3::new(0.0, 0.0, 10.0));
    let [sx, sy, _] = project_point(&follow_ortho.step(&w, &at).camera, size, target).unwrap();
    assert!(
        (sx - safe_cx).abs() < 1e-3 && (sy - safe_cy).abs() < 1e-3,
        "ortho follow ({sx}, {sy}) != ({safe_cx}, {safe_cy})"
    );

    let mut follow_persp = Follow::new(hero, Lens::perspective(1.0, 0.1))
        .look_from(Vec3::new(0.0, 4.0, 10.0), Vec3::Y);
    let [sx, sy, _] = project_point(&follow_persp.step(&w, &at).camera, size, target).unwrap();
    assert!(
        (sx - safe_cx).abs() < 1e-2 && (sy - safe_cy).abs() < 1e-2,
        "persp follow ({sx}, {sy}) != ({safe_cx}, {safe_cy})"
    );

    let mut orbit =
        Orbit::new::<Aim>(hero, Lens::perspective(1.0, 0.1), |a| (a.yaw, a.pitch)).distance(10.0);
    let [sx, sy, _] = project_point(&orbit.step(&w, &at).camera, size, target).unwrap();
    assert!(
        (sx - safe_cx).abs() < 1e-2 && (sy - safe_cy).abs() < 1e-2,
        "orbit ({sx}, {sy}) != ({safe_cx}, {safe_cy})"
    );
}

#[test]
fn orbit_yaw_wraps_shortest_way_across_pi() {
    let (mut sim, hero) = new_stage();
    let size = Size {
        width: 800.0,
        height: 600.0,
    };
    sim.edit(|w| {
        *w.require_mut::<Aim>(hero) = Aim {
            yaw: 3.0,
            pitch: 0.0,
        };
    });
    sim.step(1);
    let mut rig = Orbit::new::<Aim>(hero, Lens::perspective(1.0, 0.1), |a| (a.yaw, a.pitch))
        .distance(10.0)
        .aim_half_life(4.0);
    let _ = rig.step(&sim.world(), &full_tick(0, size));

    sim.edit(|w| {
        w.require_mut::<Aim>(hero).yaw = -3.0;
    });
    for t in 1..=24u64 {
        sim.step(1);
        let cam = rig.step(&sim.world(), &full_tick(t, size)).camera;
        assert!(
            cam.pose.translation.z < -8.0,
            "tick {t}: orbit yaw swung the long way round: pos={:?}",
            cam.pose.translation
        );
    }
}

#[test]
fn frame_clamps_zoom_limits_and_smooths_to_rest() {
    let (mut sim, hero) = new_stage();
    let size = Size {
        width: 800.0,
        height: 600.0,
    };
    move_hero(&mut sim, hero, Vec3::ZERO);
    sim.step(1);

    let mut rig = Frame::new::<Focus>(Lens::orthographic(20.0))
        .limits(6.0, 40.0)
        .half_life(4.0);
    let c0 = rig.step(&sim.world(), &full_tick(0, size)).camera;
    assert!(matches!(c0.lens, Lens::Orthographic { height, .. } if (height - 6.0).abs() < 1e-4));

    sim.edit(|w| {
        w.spawn((
            Focus,
            Transform(Pose {
                translation: Vec3::new(0.0, 200.0, 0.0),
                ..Pose::IDENTITY
            }),
        ));
    });
    let mut last = c0;
    for t in 1..=120u64 {
        sim.step(1);
        last = rig.step(&sim.world(), &full_tick(t, size)).camera;
    }
    assert!(matches!(last.lens, Lens::Orthographic { height, .. } if (height - 40.0).abs() < 1e-4));
    sim.step(1);
    let next = rig.step(&sim.world(), &full_tick(121, size));
    assert!(!next.moving && same_camera_bits(last, next.camera));
}

#[test]
#[should_panic(expected = "bounds require orthographic")]
fn refuses_bounds_on_perspective_follow() {
    let (_sim, hero) = new_stage();
    let _ =
        Follow::new(hero, Lens::perspective(1.0, 0.1)).bounds(Bounds::new(Vec2::ZERO, Vec2::ONE));
}

#[test]
#[should_panic(expected = "recover must be >= shorten")]
fn refuses_orbit_recover_faster_than_shorten() {
    let (_sim, hero) = new_stage();
    let _ = Orbit::new::<Aim>(hero, Lens::perspective(1.0, 0.1), |a| (a.yaw, a.pitch))
        .distance_half_lives(5.0, 2.0);
}

#[test]
#[should_panic(expected = "margin must be in 0.0..0.5")]
fn refuses_frame_margin_half_or_more() {
    let _ = Frame::new::<Focus>(Lens::orthographic(10.0)).margin(0.5);
}

#[test]
#[should_panic(expected = "dead zone fractions")]
fn refuses_follow_dead_zone_above_one() {
    let (_sim, hero) = new_stage();
    let _ = Follow::new(hero, Lens::orthographic(10.0)).dead_zone(Vec2::new(1.01, 0.2));
}
