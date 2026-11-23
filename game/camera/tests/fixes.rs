//! Edge, limit, rest-formula, interrupted-blend, and counted-work checks for `exact-game-camera`.
//! Every claimed behaviour has a seeded failure refused by the same check (LLP 1177.010 W1, W10).

#[macro_use]
mod common;

use common::script::{mode_of, Aim, Focus, Mode, Trauma, Wall};
#[cfg(debug_assertions)]
use common::script::{Stage, StageArgs};
use common::*;
use exact_game_camera::*;
use exact_game_core::math::{ceil, log2, Lerp, Pose, Quat, Vec2, Vec3};
use exact_game_core::*;
use std::cell::Cell;
use std::rc::Rc;

// ---------------------------------------------------------------------------
// Fix 1: Rolled bounds, tilted refusal, missing-target & resize bounds.
// ---------------------------------------------------------------------------

fn ortho_corners(cam: &Camera, size: Size) -> [Vec3; 4] {
    let Lens::Orthographic { height, .. } = cam.lens else {
        panic!("expected orthographic camera");
    };
    let hh = height * 0.5;
    let hw = hh * (size.width / size.height);
    let r = cam.pose.rotation.rotate(Vec3::X) * hw;
    let u = cam.pose.rotation.rotate(Vec3::Y) * hh;
    let c = cam.pose.translation;
    [c - r - u, c + r - u, c - r + u, c + r + u]
}

fn verify_corners_inside(cam: &Camera, size: Size, bounds: Bounds, label: &str) -> Check {
    let Lens::Orthographic { height, .. } = cam.lens else {
        return Err(format!("{label}: not orthographic"));
    };
    let hh = height * 0.5;
    let hw = hh * (size.width / size.height);
    let r = cam.pose.rotation.rotate(Vec3::X);
    let u = cam.pose.rotation.rotate(Vec3::Y);
    let ex = r.x.abs() * hw + u.x.abs() * hh;
    let ey = r.y.abs() * hw + u.y.abs() * hh;
    let bw = bounds.max.x - bounds.min.x;
    let bh = bounds.max.y - bounds.min.y;
    let cx = 0.5 * (bounds.min.x + bounds.max.x);
    let cy = 0.5 * (bounds.min.y + bounds.max.y);
    if 2.0 * ex >= bw {
        ensure!(
            (cam.pose.translation.x - cx).abs() <= 1e-3,
            "{label}: wide rolled view not centred on X ({} != {cx})",
            cam.pose.translation.x
        );
    }
    if 2.0 * ey >= bh {
        ensure!(
            (cam.pose.translation.y - cy).abs() <= 1e-3,
            "{label}: tall rolled view not centred on Y ({} != {cy})",
            cam.pose.translation.y
        );
    }
    for (i, corner) in ortho_corners(cam, size).into_iter().enumerate() {
        if 2.0 * ex < bw {
            ensure!(
                corner.x >= bounds.min.x - 1e-3 && corner.x <= bounds.max.x + 1e-3,
                "{label}: corner {i} X={} went outside bounds [{}, {}]",
                corner.x,
                bounds.min.x,
                bounds.max.x
            );
        }
        if 2.0 * ey < bh {
            ensure!(
                corner.y >= bounds.min.y - 1e-3 && corner.y <= bounds.max.y + 1e-3,
                "{label}: corner {i} Y={} went outside bounds [{}, {}]",
                corner.y,
                bounds.min.y,
                bounds.max.y
            );
        }
    }
    Ok(())
}

fn check_rolled_bounds(#[allow(unused_variables)] fault: Seed) -> Check {
    let bounds = Bounds::new(Vec2::new(0.0, 0.0), Vec2::new(100.0, 100.0));
    let frac_pi_2 = core::f32::consts::FRAC_PI_2;

    // Wide view rolled 90 deg: 200x100, height 10, bounds [0,100]^2, target (50, 95, 0).
    let (mut sim, hero) = new_stage();
    move_hero(&mut sim, hero, Vec3::new(50.0, 95.0, 0.0));
    sim.step(1);
    let size_a = Size {
        width: 200.0,
        height: 100.0,
    };
    let mut rig_a = Follow::new(hero, Lens::orthographic(10.0))
        .offset(Vec3::new(0.0, 0.0, 10.0))
        .rotation(Quat::from_axis_angle(Vec3::Z, frac_pi_2))
        .bounds(bounds);
    #[cfg(debug_assertions)]
    if let Some(f) = fault {
        rig_a = rig_a.seeded(f);
    }
    let cam_a = rig_a.step(&sim.world(), &full_tick(0, size_a)).camera;
    verify_corners_inside(&cam_a, size_a, bounds, "rolled-90-case-A")?;

    // Tall view rolled 90 deg: 100x800, height 20, bounds [0,100]^2, targets near edges.
    let size_b = Size {
        width: 100.0,
        height: 800.0,
    };
    let mut rig_b = Follow::new(hero, Lens::orthographic(20.0))
        .offset(Vec3::new(0.0, 0.0, 10.0))
        .rotation(Quat::from_axis_angle(Vec3::Z, frac_pi_2))
        .bounds(bounds);
    #[cfg(debug_assertions)]
    if let Some(f) = fault {
        rig_b = rig_b.seeded(f);
    }
    for (t, pos) in [
        Vec3::new(2.0, 50.0, 0.0),
        Vec3::new(98.0, 50.0, 0.0),
        Vec3::new(50.0, 1.0, 0.0),
        Vec3::new(50.0, 99.0, 0.0),
    ]
    .into_iter()
    .enumerate()
    {
        move_hero(&mut sim, hero, pos);
        sim.step(1);
        let cam = rig_b
            .step(&sim.world(), &full_tick(t as u64, size_b))
            .camera;
        verify_corners_inside(&cam, size_b, bounds, "rolled-90-case-B")?;
    }

    // Arbitrary roll angles (35 deg and -45 deg).
    let mut rng = Rng::new(0x5011_1234);
    for angle in [0.61f32, -core::f32::consts::FRAC_PI_4] {
        let mut rig = Follow::new(hero, Lens::orthographic(20.0))
            .offset(Vec3::new(0.0, 0.0, 10.0))
            .rotation(Quat::from_axis_angle(Vec3::Z, angle))
            .bounds(bounds);
        #[cfg(debug_assertions)]
        if let Some(f) = fault {
            rig = rig.seeded(f);
        }
        for t in 0..20u64 {
            move_hero(
                &mut sim,
                hero,
                Vec3::new(rng.range(-20.0, 120.0), rng.range(-20.0, 120.0), 0.0),
            );
            sim.step(1);
            let cam = rig.step(&sim.world(), &full_tick(t, size_a)).camera;
            verify_corners_inside(&cam, size_a, bounds, "rolled-arbitrary")?;
        }
    }

    // Missing target fallback and resize while target is missing must also respect bounds.
    let (mut sim_m, hero_m) = new_stage();
    let off_bounds = Bounds::new(Vec2::new(20.0, 10.0), Vec2::new(80.0, 70.0));
    let small = Size {
        width: 400.0,
        height: 400.0,
    };
    let wide = Size {
        width: 1200.0,
        height: 400.0,
    };
    move_hero(&mut sim_m, hero_m, Vec3::new(25.0, 15.0, 0.0));
    sim_m.step(1);
    let mut rig_m = Follow::new(hero_m, Lens::orthographic(20.0))
        .offset(Vec3::new(0.0, 0.0, 10.0))
        .bounds(off_bounds);
    #[cfg(debug_assertions)]
    if let Some(f) = fault {
        rig_m = rig_m.seeded(f);
    }
    let _ = rig_m.step(&sim_m.world(), &full_tick(0, small));
    sim_m.edit(|w| {
        w.despawn(hero_m);
    });
    sim_m.step(1);
    let held_resized = rig_m.step(&sim_m.world(), &full_tick(1, wide)).camera;
    verify_corners_inside(&held_resized, wide, off_bounds, "missing-target-resized")?;

    // Fresh rig with target already missing must clamp fallback to bounds too.
    let mut fresh_m = Follow::new(hero_m, Lens::orthographic(20.0))
        .offset(Vec3::new(-50.0, -50.0, 10.0))
        .bounds(off_bounds);
    #[cfg(debug_assertions)]
    if let Some(f) = fault {
        fresh_m = fresh_m.seeded(f);
    }
    let fallback = fresh_m.step(&sim_m.world(), &full_tick(2, small)).camera;
    verify_corners_inside(&fallback, small, off_bounds, "missing-target-fallback")?;
    Ok(())
}

#[test]
fn check_r1_1_rolled_bounds_missing_and_resize() {
    check_rolled_bounds(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_r1_1_unrotated_bounds_refused() {
    refused(
        check_rolled_bounds(Some(CameraFault::BoundsUnrotated)),
        "outside bounds",
    );
}

#[test]
#[should_panic(expected = "XY plane")]
fn refuses_tilted_follow_rotation_then_bounds() {
    let (_sim, hero) = new_stage();
    let _ = Follow::new(hero, Lens::orthographic(20.0))
        .rotation(Quat::from_axis_angle(Vec3::X, 0.3))
        .bounds(Bounds::new(Vec2::ZERO, Vec2::splat(100.0)));
}

#[test]
#[should_panic(expected = "XY plane")]
fn refuses_tilted_follow_bounds_then_rotation() {
    let (_sim, hero) = new_stage();
    let _ = Follow::new(hero, Lens::orthographic(20.0))
        .bounds(Bounds::new(Vec2::ZERO, Vec2::splat(100.0)))
        .rotation(Quat::from_axis_angle(Vec3::Y, 0.3));
}

// ---------------------------------------------------------------------------
// Fix 2: Clearance is asked along the shifted segment the camera actually sits on.
// ---------------------------------------------------------------------------

fn check_shifted_clearance(#[allow(unused_variables)] fault: Seed) -> Check {
    let (mut sim, hero) = new_stage();
    move_hero(&mut sim, hero, Vec3::ZERO);
    sim.step(1);

    // Square view, perspective FOV pi/2, distance 10, origin pivot,
    // zero aim, safe rect covering right half, wall plane at X = -1.
    let size = Size {
        width: 600.0,
        height: 600.0,
    };
    let insets = Insets {
        left: 300.0,
        top: 0.0,
        right: 0.0,
        bottom: 0.0,
    };
    let queried_to = Rc::new(Cell::new(Vec3::ZERO));
    let q_clone = queried_to.clone();
    let wall_x = -1.0f32;
    let clearance = move |_w: &Read, from: Vec3, to: Vec3| -> f32 {
        q_clone.set(to);
        if to.x < wall_x && from.x > wall_x {
            ((wall_x - from.x) / (to.x - from.x)).clamp(0.0, 1.0)
        } else {
            1.0
        }
    };

    let mut rig = Orbit::new::<Aim>(
        hero,
        Lens::perspective(core::f32::consts::FRAC_PI_2, 0.1),
        |a| (a.yaw, a.pitch),
    )
    .distance(10.0)
    .clearance(clearance)
    .distance_half_lives(0.0, 0.0);
    #[cfg(debug_assertions)]
    if let Some(f) = fault {
        rig = rig.seeded(f);
    }

    let at = inset_tick(0, size, insets);
    let cam = rig.step(&sim.world(), &at).camera;
    let asked = queried_to.get();
    ensure!(
        (asked - Vec3::new(-5.0, 0.0, 10.0)).length() < 1e-3,
        "clearance queried {asked:?} instead of shifted endpoint (-5, 0, 10)"
    );
    ensure!(
        cam.pose.translation.x >= wall_x - 1e-3,
        "camera crossed wall at X={wall_x}: landed at {:?}",
        cam.pose.translation
    );
    ensure!(
        (cam.pose.translation - Vec3::new(-1.0, 0.0, 2.0)).length() < 1e-3,
        "camera landed at {:?}, expected (-1, 0, 2)",
        cam.pose.translation
    );
    // Pivot must still project to the centre of the right-half safe rectangle (450, 300).
    let [sx, sy, _] = project_point(&cam, size, Vec3::ZERO)
        .ok_or_else(|| "pivot failed to project".to_string())?;
    ensure!(
        (sx - 450.0).abs() < 1e-2 && (sy - 300.0).abs() < 1e-2,
        "pivot projected to ({sx}, {sy}), expected safe centre (450, 300)"
    );

    // Orthographic Orbit with off-centre safe rect also asks along shifted segment and never crosses wall.
    let mut ortho_orbit = Orbit::new::<Aim>(hero, Lens::orthographic(20.0), |a| (a.yaw, a.pitch))
        .distance(10.0)
        .clearance(move |_w: &Read, from: Vec3, to: Vec3| -> f32 {
            if to.x < wall_x && from.x > wall_x {
                ((wall_x - from.x) / (to.x - from.x)).clamp(0.0, 1.0)
            } else {
                1.0
            }
        })
        .distance_half_lives(0.0, 0.0);
    #[cfg(debug_assertions)]
    if let Some(f) = fault {
        ortho_orbit = ortho_orbit.seeded(f);
    }
    let ortho_cam = ortho_orbit.step(&sim.world(), &at).camera;
    ensure!(
        ortho_cam.pose.translation.x >= wall_x - 1e-3,
        "orthographic orbit crossed wall at X={wall_x}: landed at {:?}",
        ortho_cam.pose.translation
    );
    Ok(())
}

#[test]
fn check_r1_2_orbit_clearance_uses_shifted_segment() {
    check_shifted_clearance(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_r1_2_unshifted_clearance_refused() {
    refused(
        check_shifted_clearance(Some(CameraFault::ClearanceUnshifted)),
        "shifted endpoint",
    );
}

// ---------------------------------------------------------------------------
// Fix 3: Cut forgets motion and held cameras, including missing target/pose/aim.
// ---------------------------------------------------------------------------

fn check_cut_missing(#[allow(unused_variables)] fault: Seed) -> Check {
    let size = Size {
        width: 800.0,
        height: 600.0,
    };

    // 1. Follow: step with target, despawn target, cut, compare against fresh rig.
    let (mut sim, hero) = new_stage();
    move_hero(&mut sim, hero, Vec3::new(35.0, -12.0, 0.0));
    sim.step(1);
    let mut follow = Follow::new(hero, Lens::orthographic(20.0))
        .offset(Vec3::new(1.0, 2.0, 10.0))
        .half_life(5.0);
    #[cfg(debug_assertions)]
    if let Some(f) = fault {
        follow = follow.seeded(f);
    }
    let _ = follow.step(&sim.world(), &full_tick(0, size));
    sim.edit(|w| {
        w.despawn(hero);
    });
    sim.step(1);
    follow.cut();
    let mut fresh_follow = Follow::new(hero, Lens::orthographic(20.0))
        .offset(Vec3::new(1.0, 2.0, 10.0))
        .half_life(5.0);
    let cut_shot = follow.step(&sim.world(), &full_tick(1, size));
    let fresh_shot = fresh_follow.step(&sim.world(), &full_tick(1, size));
    ensure!(
        cut_shot.cut,
        "Follow::cut did not set Shot::cut on missing target"
    );
    ensure!(
        same_camera_bits(cut_shot.camera, fresh_shot.camera)
            && cut_shot.moving == fresh_shot.moving,
        "Follow after cut with missing target {:?} != fresh {:?}",
        cut_shot.camera,
        fresh_shot.camera
    );

    // 2. Orbit: despawn target -> cut -> compare against fresh.
    let (mut sim, hero) = new_stage();
    move_hero(&mut sim, hero, Vec3::new(10.0, 4.0, -5.0));
    sim.edit(|w| {
        *w.require_mut::<Aim>(hero) = Aim {
            yaw: 1.1,
            pitch: 0.4,
        };
    });
    sim.step(1);
    let mut orbit = Orbit::new::<Aim>(hero, Lens::perspective(1.0, 0.1), |a| (a.yaw, a.pitch))
        .distance(9.0)
        .aim_half_life(4.0);
    #[cfg(debug_assertions)]
    if let Some(f) = fault {
        orbit = orbit.seeded(f);
    }
    let _ = orbit.step(&sim.world(), &full_tick(0, size));
    sim.edit(|w| {
        w.despawn(hero);
    });
    sim.step(1);
    orbit.cut();
    let mut fresh_orbit =
        Orbit::new::<Aim>(hero, Lens::perspective(1.0, 0.1), |a| (a.yaw, a.pitch))
            .distance(9.0)
            .aim_half_life(4.0);
    let cut_shot = orbit.step(&sim.world(), &full_tick(1, size));
    let fresh_shot = fresh_orbit.step(&sim.world(), &full_tick(1, size));
    ensure!(
        cut_shot.cut,
        "Orbit::cut did not set Shot::cut on missing pose"
    );
    ensure!(
        same_camera_bits(cut_shot.camera, fresh_shot.camera),
        "Orbit after cut with missing pose {:?} != fresh {:?}",
        cut_shot.camera,
        fresh_shot.camera
    );

    // 3. Orbit: keep pose, remove Aim component -> cut -> must not retain old yaw/pitch.
    let (mut sim, hero) = new_stage();
    move_hero(&mut sim, hero, Vec3::new(3.0, 1.0, -2.0));
    sim.edit(|w| {
        *w.require_mut::<Aim>(hero) = Aim {
            yaw: 1.3,
            pitch: 0.5,
        };
    });
    sim.step(1);
    let mut orbit2 = Orbit::new::<Aim>(hero, Lens::perspective(1.0, 0.1), |a| (a.yaw, a.pitch))
        .distance(8.0)
        .pitch_limits(-0.8, 0.8);
    #[cfg(debug_assertions)]
    if let Some(f) = fault {
        orbit2 = orbit2.seeded(f);
    }
    let _ = orbit2.step(&sim.world(), &full_tick(0, size));
    sim.edit(|w| {
        w.remove::<Aim>(hero);
    });
    sim.step(1);
    orbit2.cut();
    let mut fresh_orbit2 =
        Orbit::new::<Aim>(hero, Lens::perspective(1.0, 0.1), |a| (a.yaw, a.pitch))
            .distance(8.0)
            .pitch_limits(-0.8, 0.8);
    let cut_shot = orbit2.step(&sim.world(), &full_tick(1, size));
    let fresh_shot = fresh_orbit2.step(&sim.world(), &full_tick(1, size));
    ensure!(
        cut_shot.cut,
        "Orbit::cut did not set Shot::cut on missing aim"
    );
    ensure!(
        same_camera_bits(cut_shot.camera, fresh_shot.camera),
        "Orbit after cut with missing aim {:?} != fresh {:?}",
        cut_shot.camera,
        fresh_shot.camera
    );

    // 4. Frame: step with targets, despawn all targets, cut, compare against fresh.
    let (mut sim, hero) = new_stage();
    move_hero(&mut sim, hero, Vec3::new(25.0, 15.0, 0.0));
    sim.step(1);
    let mut frame = Frame::new::<Focus>(Lens::orthographic(20.0))
        .limits(4.0, 100.0)
        .half_life(4.0);
    #[cfg(debug_assertions)]
    if let Some(f) = fault {
        frame = frame.seeded(f);
    }
    let _ = frame.step(&sim.world(), &full_tick(0, size));
    sim.edit(|w| {
        w.despawn(hero);
    });
    sim.step(1);
    frame.cut();
    let mut fresh_frame = Frame::new::<Focus>(Lens::orthographic(20.0))
        .limits(4.0, 100.0)
        .half_life(4.0);
    let cut_shot = frame.step(&sim.world(), &full_tick(1, size));
    let fresh_shot = fresh_frame.step(&sim.world(), &full_tick(1, size));
    ensure!(
        cut_shot.cut,
        "Frame::cut did not set Shot::cut with no targets"
    );
    ensure!(
        same_camera_bits(cut_shot.camera, fresh_shot.camera),
        "Frame after cut with no targets {:?} != fresh {:?}",
        cut_shot.camera,
        fresh_shot.camera
    );
    Ok(())
}

#[test]
fn check_r1_3_cut_matches_fresh_with_missing_components() {
    check_cut_missing(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_r1_3_cut_keeping_history_refused() {
    refused(
        check_cut_missing(Some(CameraFault::CutSkipsReset)),
        "after cut",
    );
}

// ---------------------------------------------------------------------------
// Fix 4: Perspective Frame default limits for large near, far limit honored, outside_count.
// ---------------------------------------------------------------------------

fn check_frame_limits(#[allow(unused_variables)] fault: Seed) -> Check {
    let size = Size {
        width: 800.0,
        height: 600.0,
    };

    // Large near plane: Lens::perspective(1.0, 2000.0) default limits must not panic.
    let (mut sim, hero) = new_stage();
    move_hero(&mut sim, hero, Vec3::ZERO);
    sim.step(1);
    let mut large_near = Frame::new::<Focus>(Lens::perspective(1.0, 2000.0));
    let s = large_near.step(&sim.world(), &full_tick(0, size));
    ensure!(
        s.camera.pose.translation.z >= 2000.0,
        "large-near default frame placed camera at z={}",
        s.camera.pose.translation.z
    );
    ensure!(
        large_near.outside_count() == 0,
        "large-near default frame reported {} outside",
        large_near.outside_count()
    );

    // Wide Z spread: targets at Z = +-100 with limits (1, 10) -> max limit wins, 1 outside.
    let (mut sim, hero) = new_stage();
    sim.edit(|w| {
        w.require_mut::<Transform>(hero).0.translation = Vec3::new(0.0, 0.0, -100.0);
        w.spawn((
            Focus,
            Transform(Pose {
                translation: Vec3::new(0.0, 0.0, 100.0),
                ..Pose::IDENTITY
            }),
        ));
    });
    sim.step(1);
    let mut rig_a = Frame::new::<Focus>(Lens::perspective(1.0, 0.1)).limits(1.0, 10.0);
    #[cfg(debug_assertions)]
    if let Some(f) = fault {
        rig_a = rig_a.seeded(f);
    }
    let cam_a = rig_a.step(&sim.world(), &full_tick(0, size)).camera;
    ensure!(
        cam_a.pose.translation.z <= 10.0 + 1e-4,
        "perspective frame broke far limit 10: z={}",
        cam_a.pose.translation.z
    );
    ensure!(
        rig_a.outside_count() == 1,
        "expected 1 target outside for Z=+-100 at limit 10, got {}",
        rig_a.outside_count()
    );

    // Asymmetric Z spread: targets at (0,0,0) and (0,0,50) with limits (5, 20) -> b_mid=25, cb=45, 1 outside.
    let (mut sim, hero) = new_stage();
    sim.edit(|w| {
        w.require_mut::<Transform>(hero).0.translation = Vec3::ZERO;
        w.spawn((
            Focus,
            Transform(Pose {
                translation: Vec3::new(0.0, 0.0, 50.0),
                ..Pose::IDENTITY
            }),
        ));
    });
    sim.step(1);
    let mut rig_b = Frame::new::<Focus>(Lens::perspective(1.0, 0.1)).limits(5.0, 20.0);
    #[cfg(debug_assertions)]
    if let Some(f) = fault {
        rig_b = rig_b.seeded(f);
    }
    let cam_b = rig_b.step(&sim.world(), &full_tick(0, size)).camera;
    ensure!(
        (cam_b.pose.translation.z - 45.0).abs() <= 1e-3,
        "perspective frame broke far limit 20: z={}, expected 45.0",
        cam_b.pose.translation.z
    );
    ensure!(
        rig_b.outside_count() == 1,
        "expected 1 target outside for Z=0,50 at limit 20, got {}",
        rig_b.outside_count()
    );

    // Orthographic infeasible limits: two targets at X = +-50 with height limit 10 -> 2 outside.
    let (mut sim, hero) = new_stage();
    sim.edit(|w| {
        w.require_mut::<Transform>(hero).0.translation = Vec3::new(-50.0, 0.0, 0.0);
        w.spawn((
            Focus,
            Transform(Pose {
                translation: Vec3::new(50.0, 0.0, 0.0),
                ..Pose::IDENTITY
            }),
        ));
    });
    sim.step(1);
    let mut rig_o = Frame::new::<Focus>(Lens::orthographic(10.0)).limits(4.0, 10.0);
    let cam_o = rig_o.step(&sim.world(), &full_tick(0, size)).camera;
    ensure!(
        matches!(cam_o.lens, Lens::Orthographic { height, .. } if (height - 10.0).abs() <= 1e-4),
        "orthographic frame did not clamp to limit 10"
    );
    ensure!(
        rig_o.outside_count() == 2,
        "expected 2 targets outside for ortho X=+-50 at height 10, got {}",
        rig_o.outside_count()
    );
    Ok(())
}

#[test]
fn check_r1_4_frame_limits_and_outside_count() {
    check_frame_limits(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_r1_4_frame_breaking_limit_refused() {
    refused(
        check_frame_limits(Some(CameraFault::FrameBreaksLimit)),
        "broke far limit",
    );
}

// ---------------------------------------------------------------------------
// Fix 5: Empty view holds last shot (not moving) and cuts fresh when room returns.
// ---------------------------------------------------------------------------

#[test]
fn check_r1_5_empty_view_holds_and_cuts_on_room() {
    let (mut sim, hero) = new_stage();
    move_hero(&mut sim, hero, Vec3::new(4.0, 2.0, 0.0));
    sim.edit(|w| {
        *w.require_mut::<Trauma>(hero) = Trauma(0.8);
    });
    sim.step(1);

    let normal = Size {
        width: 800.0,
        height: 600.0,
    };
    let zero_size = full_tick(
        1,
        Size {
            width: 0.0,
            height: 0.0,
        },
    );
    let zero_safe = inset_tick(
        2,
        Size {
            width: 100.0,
            height: 100.0,
        },
        Insets {
            left: 60.0,
            right: 60.0,
            top: 0.0,
            bottom: 0.0,
        },
    );

    let mut rigs: Vec<(&str, Box<dyn Rig>)> = vec![
        (
            "Follow",
            Box::new(
                Follow::new(hero, Lens::orthographic(20.0))
                    .offset(Vec3::new(0.0, 0.0, 10.0))
                    .half_life(10.0),
            ),
        ),
        (
            "Orbit",
            Box::new(
                Orbit::new::<Aim>(hero, Lens::perspective(1.0, 0.1), |a| (a.yaw, a.pitch))
                    .distance(10.0)
                    .aim_half_life(10.0),
            ),
        ),
        (
            "Frame",
            Box::new(Frame::new::<Focus>(Lens::orthographic(20.0)).half_life(10.0)),
        ),
        (
            "Shake<Follow>",
            Box::new(Shake::new::<Trauma>(
                Follow::new(hero, Lens::orthographic(20.0)).half_life(10.0),
                hero,
                |t| t.0,
                77,
            )),
        ),
        (
            "Blend",
            Box::new(Blend::between(
                Follow::new(hero, Lens::orthographic(10.0)),
                Follow::new(hero, Lens::orthographic(30.0)),
                10,
                Curve::Linear,
            )),
        ),
        (
            "Director",
            Box::new(Director::new(
                vec![
                    Box::new(Follow::new(hero, Lens::orthographic(20.0)).half_life(10.0)),
                    Box::new(Follow::new(hero, Lens::orthographic(40.0)).half_life(10.0)),
                ],
                mode_of,
            )),
        ),
    ];

    let w0 = sim.world();
    let mut last_cams = Vec::new();
    for (name, rig) in &mut rigs {
        let s0 = rig.step(&w0, &full_tick(0, normal));
        last_cams.push(s0.camera);
        let s1 = rig.step(&w0, &zero_size);
        assert!(
            same_camera_bits(s1.camera, s0.camera) && !s1.cut && !s1.moving,
            "{name}: zero-size view did not hold last shot without moving: {s1:?}"
        );
        let s2 = rig.step(&w0, &zero_safe);
        assert!(
            same_camera_bits(s2.camera, s0.camera) && !s2.cut && !s2.moving,
            "{name}: zero-safe-rect view did not hold last shot without moving: {s2:?}"
        );
    }

    // Move target far away while view has no room; on first step with room, rig starts fresh with cut.
    move_hero(&mut sim, hero, Vec3::new(80.0, -30.0, 0.0));
    sim.step(1);
    let w3 = sim.world();
    for ((name, rig), old_cam) in rigs.iter_mut().zip(last_cams) {
        let s3 = rig.step(&w3, &full_tick(3, normal));
        assert!(
            s3.cut,
            "{name}: first step with room after empty view did not report cut"
        );
        assert!(
            !same_camera_bits(s3.camera, old_cam),
            "{name}: first step with room stayed on old camera instead of starting fresh"
        );
        let s4 = rig.step(&w3, &full_tick(4, normal));
        assert!(!s4.cut, "{name}: cut stayed set on the tick after recovery");
    }

    // Empty on very first tick (never had room) does not panic, holds, and cuts when room arrives.
    let mut fresh = Follow::new(hero, Lens::orthographic(20.0)).offset(Vec3::new(0.0, 0.0, 10.0));
    let e0 = fresh.step(&w3, &zero_size);
    assert!(!e0.cut && !e0.moving);
    let r1 = fresh.step(&w3, &full_tick(4, normal));
    assert!(r1.cut);
    assert!((r1.camera.pose.translation - Vec3::new(80.0, -30.0, 10.0)).length() < 1e-4);
}

#[test]
#[should_panic(expected = "view size")]
fn refuses_negative_view_size() {
    let (sim, hero) = new_stage();
    let mut rig = Follow::new(hero, Lens::orthographic(20.0));
    let bad = RigTick::new(
        Tick(0),
        Size {
            width: -10.0,
            height: 600.0,
        },
        Rect {
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 100.0,
        },
        Settings::default(),
    );
    let _ = rig.step(&sim.world(), &bad);
}

#[test]
#[should_panic(expected = "view size")]
fn refuses_non_finite_view_size() {
    let (sim, hero) = new_stage();
    let mut rig = Follow::new(hero, Lens::orthographic(20.0));
    let bad = RigTick::new(
        Tick(0),
        Size {
            width: f32::NAN,
            height: 600.0,
        },
        Rect {
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 100.0,
        },
        Settings::default(),
    );
    let _ = rig.step(&sim.world(), &bad);
}

#[test]
#[should_panic(expected = "safe rect")]
fn refuses_negative_safe_rect() {
    let (sim, hero) = new_stage();
    let mut rig = Follow::new(hero, Lens::orthographic(20.0));
    let bad = RigTick::new(
        Tick(0),
        Size {
            width: 800.0,
            height: 600.0,
        },
        Rect {
            x: 0.0,
            y: 0.0,
            width: -1.0,
            height: 100.0,
        },
        Settings::default(),
    );
    let _ = rig.step(&sim.world(), &bad);
}

#[test]
#[should_panic(expected = "safe rect")]
fn refuses_non_finite_safe_rect() {
    let (sim, hero) = new_stage();
    let mut rig = Follow::new(hero, Lens::orthographic(20.0));
    let bad = RigTick::new(
        Tick(0),
        Size {
            width: 800.0,
            height: 600.0,
        },
        Rect {
            x: 0.0,
            y: f32::INFINITY,
            width: 100.0,
            height: 100.0,
        },
        Settings::default(),
    );
    let _ = rig.step(&sim.world(), &bad);
}

// ---------------------------------------------------------------------------
// Fix 6: Dead zone of the whole safe rectangle (0..=1) is accepted.
// ---------------------------------------------------------------------------

#[test]
fn check_r1_6_dead_zone_whole_safe_rect() {
    let (mut sim, hero) = new_stage();
    let size = Size {
        width: 800.0,
        height: 600.0,
    };
    let mut rig = Follow::new(hero, Lens::orthographic(20.0))
        .offset(Vec3::new(0.0, 0.0, 10.0))
        .dead_zone(Vec2::ONE)
        .half_life(2.0);
    sim.step(1);
    let s0 = rig.step(&sim.world(), &full_tick(0, size));
    // View width is 26.67, height is 20 -> (12, 9) is inside the whole safe rect.
    move_hero(&mut sim, hero, Vec3::new(12.0, 9.0, 0.0));
    sim.step(1);
    let s1 = rig.step(&sim.world(), &full_tick(1, size));
    assert!(same_camera_bits(s1.camera, s0.camera) && !s1.moving);
    // Moving outside safe rect triggers tracking.
    move_hero(&mut sim, hero, Vec3::new(15.0, 0.0, 0.0));
    sim.step(1);
    let s2 = rig.step(&sim.world(), &full_tick(2, size));
    assert!(!same_camera_bits(s2.camera, s0.camera) && s2.moving);
}

// ---------------------------------------------------------------------------
// Fix 7: Exact rest tick formula checked for every rig.
// ---------------------------------------------------------------------------

fn formula_ticks(distance: f32, half_life: f32, eps: f32) -> u32 {
    if distance == 0.0 {
        0
    } else if half_life <= 0.0 || distance <= eps {
        1
    } else {
        ceil(half_life * log2(distance / eps)) as u32
    }
}

fn verify_exact_rest(
    rig: &mut dyn Rig,
    w: &Read,
    size: Size,
    prev_cam: Camera,
    (start_tick, expected_ticks): (u64, u32),
    is_step_curve: bool,
    label: &str,
) -> Check {
    let mut prev = prev_cam;
    for step in 1..expected_ticks {
        let shot = rig.step(w, &full_tick(start_tick + step as u64, size));
        ensure!(
            shot.moving,
            "{label}: moving turned false early at tick {step} (expected {expected_ticks})"
        );
        if !is_step_curve {
            ensure!(
                !same_camera_bits(shot.camera, prev),
                "{label}: camera stopped changing early at tick {step} (expected {expected_ticks})"
            );
        }
        prev = shot.camera;
    }
    let at_rest = rig.step(w, &full_tick(start_tick + expected_ticks as u64, size));
    ensure!(
        !same_camera_bits(at_rest.camera, prev),
        "{label}: camera had already stopped changing before tick {expected_ticks}"
    );
    ensure!(
        !at_rest.moving,
        "{label}: moving stayed true at expected rest tick {expected_ticks}"
    );
    for extra in 1..=10u64 {
        let later = rig.step(
            w,
            &full_tick(start_tick + expected_ticks as u64 + extra, size),
        );
        ensure!(
            !later.moving && same_camera_bits(later.camera, at_rest.camera),
            "{label}: shot changed or moved after rest tick {expected_ticks} (at +{extra})"
        );
    }
    Ok(())
}

fn check_rest_formulas(#[allow(unused_variables)] fault: Seed) -> Check {
    let size = Size {
        width: 800.0,
        height: 600.0,
    };

    // 1. Follow: D = 10, H = 4, eps = max(1e-4, 10 * 1e-4) = 1e-3 -> ceil(4 * log2(1e4)) = 54.
    let (mut sim, hero) = new_stage();
    sim.step(1);
    let mut follow = Follow::new(hero, Lens::orthographic(20.0))
        .offset(Vec3::new(0.0, 0.0, 10.0))
        .half_life(4.0);
    #[cfg(debug_assertions)]
    if let Some(f) = fault {
        follow = follow.seeded(f);
    }
    let s0 = follow.step(&sim.world(), &full_tick(0, size));
    ensure!(!s0.moving, "initial Follow shot should be at rest");
    move_hero(&mut sim, hero, Vec3::new(10.0, 0.0, 0.0));
    sim.step(1);
    let n_follow = formula_ticks(10.0, 4.0, 1e-3);
    verify_exact_rest(
        &mut follow,
        &sim.world(),
        size,
        s0.camera,
        (0, n_follow),
        false,
        "Follow",
    )?;

    // 2. Orbit aim: D = 1.0 rad, H = 4, eps = 1e-5 -> ceil(4 * log2(1e5)) = 67.
    let (mut sim, hero) = new_stage();
    sim.step(1);
    let mut orbit = Orbit::new::<Aim>(hero, Lens::perspective(1.0, 0.1), |a| (a.yaw, a.pitch))
        .distance(10.0)
        .aim_half_life(4.0)
        .clearance(|w: &Read, _, _| w.resource::<Wall>().fraction)
        .distance_half_lives(2.0, 8.0);
    #[cfg(debug_assertions)]
    if let Some(f) = fault {
        orbit = orbit.seeded(f);
    }
    let o0 = orbit.step(&sim.world(), &full_tick(0, size));
    sim.edit(|w| {
        w.require_mut::<Aim>(hero).yaw = 1.0;
    });
    sim.step(1);
    let n_aim = formula_ticks(1.0, 4.0, 1e-5);
    verify_exact_rest(
        &mut orbit,
        &sim.world(),
        size,
        o0.camera,
        (0, n_aim),
        false,
        "Orbit-aim",
    )?;

    // Orbit distance shorten: 10 -> 4 (D = 6, H = 2, eps = 4e-4) -> ceil(2 * log2(15000)) = 28.
    let o_pre_wall = orbit.step(&sim.world(), &full_tick(100, size)).camera;
    sim.edit(|w| {
        w.resource_mut::<Wall>().fraction = 0.4;
    });
    sim.step(1);
    let n_short = formula_ticks(6.0, 2.0, 4e-4);
    verify_exact_rest(
        &mut orbit,
        &sim.world(),
        size,
        o_pre_wall,
        (100, n_short),
        false,
        "Orbit-shorten",
    )?;

    // Orbit distance recover: 4 -> 10 (D = 6, H = 8, eps = 1e-3) -> ceil(8 * log2(6000)) = 101.
    let o_pre_rec = orbit.step(&sim.world(), &full_tick(200, size)).camera;
    sim.edit(|w| {
        w.resource_mut::<Wall>().fraction = 1.0;
    });
    sim.step(1);
    let n_rec = formula_ticks(6.0, 8.0, 1e-3);
    verify_exact_rest(
        &mut orbit,
        &sim.world(),
        size,
        o_pre_rec,
        (200, n_rec),
        false,
        "Orbit-recover",
    )?;

    // 3a. Frame (orthographic): single target shifts by D = 10 at H = 4, eps = 1e-3 -> 54 ticks.
    let (mut sim, hero) = new_stage();
    move_hero(&mut sim, hero, Vec3::ZERO);
    sim.step(1);
    let mut frame_o = Frame::new::<Focus>(Lens::orthographic(20.0))
        .limits(6.0, 100.0)
        .half_life(4.0);
    #[cfg(debug_assertions)]
    if let Some(f) = fault {
        frame_o = frame_o.seeded(f);
    }
    let fo0 = frame_o.step(&sim.world(), &full_tick(0, size));
    move_hero(&mut sim, hero, Vec3::new(10.0, 0.0, 0.0));
    sim.step(1);
    let n_fo = formula_ticks(10.0, 4.0, 1e-3);
    verify_exact_rest(
        &mut frame_o,
        &sim.world(),
        size,
        fo0.camera,
        (0, n_fo),
        false,
        "Frame-ortho",
    )?;

    // 3b. Frame (perspective): single target shifts by D = 10 at H = 4, eps = |goal| * 1e-4.
    let (mut sim, hero) = new_stage();
    move_hero(&mut sim, hero, Vec3::ZERO);
    sim.step(1);
    let mut frame_p = Frame::new::<Focus>(Lens::perspective(1.0, 0.1))
        .limits(5.0, 100.0)
        .half_life(4.0);
    #[cfg(debug_assertions)]
    if let Some(f) = fault {
        frame_p = frame_p.seeded(f);
    }
    let fp0 = frame_p.step(&sim.world(), &full_tick(0, size));
    move_hero(&mut sim, hero, Vec3::new(10.0, 0.0, 0.0));
    sim.step(1);
    let goal_mag = exact_game_core::math::sqrt(10.0 * 10.0 + 5.0 * 5.0);
    let n_fp = formula_ticks(10.0, 4.0, 1e-4_f32.max(goal_mag * 1e-4));
    verify_exact_rest(
        &mut frame_p,
        &sim.world(),
        size,
        fp0.camera,
        (0, n_fp),
        false,
        "Frame-persp",
    )?;

    // 4. Blend (Linear and Curve::Step): stationary destination rests at exact tick `duration`.
    let cam_a = Camera::new(
        Pose {
            translation: Vec3::new(0.0, 0.0, 10.0),
            ..Pose::IDENTITY
        },
        Lens::orthographic(10.0),
    );
    let cam_b = Camera::new(
        Pose {
            translation: Vec3::new(20.0, 0.0, 10.0),
            ..Pose::IDENTITY
        },
        Lens::orthographic(10.0),
    );
    for (curve, is_step, label) in [
        (Curve::Linear, false, "Blend-linear"),
        (Curve::Step, true, "Blend-step"),
    ] {
        let mut blend = Blend::between(
            ProbeRig::new(cam_a, Rc::new(Cell::new(0)), Rc::new(Cell::new(false))),
            ProbeRig::new(cam_b, Rc::new(Cell::new(0)), Rc::new(Cell::new(false))),
            8,
            curve,
        );
        #[cfg(debug_assertions)]
        if let Some(f) = fault {
            blend = blend.seeded(f);
        }
        verify_exact_rest(
            &mut blend,
            &sim.world(),
            size,
            cam_a,
            (0, 8),
            is_step,
            label,
        )?;
    }

    // 5. Shake: moving while trauma > 0, rests in 0 ticks once trauma == 0.
    let (mut sim, hero) = new_stage();
    sim.edit(|w| {
        *w.require_mut::<Trauma>(hero) = Trauma(0.7);
    });
    sim.step(1);
    let mut shake = Shake::new::<Trauma>(
        Follow::new(hero, Lens::orthographic(20.0)),
        hero,
        |t| t.0,
        11,
    );
    #[cfg(debug_assertions)]
    if let Some(f) = fault {
        shake = shake.seeded(f);
    }
    let sh_on = shake.step(&sim.world(), &full_tick(0, size));
    ensure!(sh_on.moving, "Shake with trauma > 0 did not report moving");
    sim.edit(|w| {
        *w.require_mut::<Trauma>(hero) = Trauma(0.0);
    });
    sim.step(1);
    let sh_off = shake.step(&sim.world(), &full_tick(1, size));
    ensure!(
        !sh_off.moving,
        "Shake with trauma == 0 did not rest immediately"
    );
    let sh_off2 = shake.step(&sim.world(), &full_tick(2, size));
    ensure!(
        !sh_off2.moving && same_camera_bits(sh_off.camera, sh_off2.camera),
        "Shake kept changing after trauma reached 0"
    );

    // 6. Director: switches on tick 1 with blend duration 6 -> rests at tick 6.
    let (mut sim, hero) = new_stage();
    sim.step(1);
    let mut dir = Director::new(
        vec![
            Box::new(ProbeRig::new(
                cam_a,
                Rc::new(Cell::new(0)),
                Rc::new(Cell::new(false)),
            )),
            Box::new(ProbeRig::new(
                cam_b,
                Rc::new(Cell::new(0)),
                Rc::new(Cell::new(false)),
            )),
        ],
        mode_of,
    )
    .blend(6, Curve::Linear);
    #[cfg(debug_assertions)]
    if let Some(f) = fault {
        dir = dir.seeded(f);
    }
    let d0 = dir.step(&sim.world(), &full_tick(0, size));
    ensure!(!d0.moving, "Director at rest on rig 0 reported moving");
    sim.edit(|w| {
        *w.require_mut::<Mode>(hero) = Mode(1);
    });
    sim.step(1);
    verify_exact_rest(
        &mut dir,
        &sim.world(),
        size,
        d0.camera,
        (0, 6),
        false,
        "Director",
    )?;
    Ok(())
}

#[test]
fn check_r1_7_rest_formulas_exact_for_every_rig() {
    check_rest_formulas(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_r1_7_wrong_moving_refused() {
    refused(check_rest_formulas(Some(CameraFault::DropMoving)), "moving");
}

// ---------------------------------------------------------------------------
// Fix 8a: Interrupted blend asserts intermediate cameras & all child step counts.
// ---------------------------------------------------------------------------

fn check_interrupted_blend(#[allow(unused_variables)] fault: Seed) -> Check {
    let (sim, _hero) = new_stage();
    let size = Size {
        width: 800.0,
        height: 600.0,
    };
    let (sa, sb, sc) = (
        Rc::new(Cell::new(0)),
        Rc::new(Cell::new(0)),
        Rc::new(Cell::new(0)),
    );
    let (da, db, dc) = (
        Rc::new(Cell::new(false)),
        Rc::new(Cell::new(false)),
        Rc::new(Cell::new(false)),
    );
    let pos_a = Vec3::new(0.0, 0.0, 10.0);
    let pos_b = Vec3::new(20.0, 0.0, 10.0);
    let pos_c = Vec3::new(0.0, 30.0, 10.0);
    let make_cam = |p: Vec3, h: f32| {
        Camera::new(
            Pose {
                translation: p,
                ..Pose::IDENTITY
            },
            Lens::orthographic(h),
        )
    };
    let mut blend = Blend::between(
        ProbeRig::new(make_cam(pos_a, 10.0), sa.clone(), da.clone()),
        ProbeRig::new(make_cam(pos_b, 20.0), sb.clone(), db.clone()),
        10,
        Curve::Linear,
    );
    #[cfg(debug_assertions)]
    if let Some(f) = fault {
        blend = blend.seeded(f);
    }

    let w = sim.world();
    for step in 1..=4u32 {
        let s = blend.step(&w, &full_tick(step as u64, size));
        let want = pos_a.lerp(pos_b, step as f32 / 10.0);
        ensure!(
            (s.camera.pose.translation - want).length() < 1e-4,
            "pre-interrupt step {step}: got {:?}, expected {want:?}",
            s.camera.pose.translation
        );
        ensure!(
            sa.get() == step && sb.get() == step,
            "pre-interrupt step {step}: child steps a={}, b={}",
            sa.get(),
            sb.get()
        );
    }

    // Interrupt at 4/10 with a 6-tick blend to C.
    blend.blend_to(
        ProbeRig::new(make_cam(pos_c, 30.0), sc.clone(), dc.clone()),
        6,
        Curve::Linear,
    );
    for k in 1..=6u32 {
        let s = blend.step(&w, &full_tick((4 + k) as u64, size));
        ensure!(
            sa.get() == 4 + k && sb.get() == 4 + k && sc.get() == k,
            "post-interrupt step {k}: expected steps ({}, {}, {k}), got ({}, {}, {})",
            4 + k,
            4 + k,
            sa.get(),
            sb.get(),
            sc.get()
        );
        ensure!(
            s.moving == (k < 6),
            "post-interrupt step {k}: moving={}, expected {}",
            s.moving,
            k < 6
        );
        if k < 6 {
            let inner = pos_a.lerp(pos_b, (4 + k) as f32 / 10.0);
            let want = inner.lerp(pos_c, k as f32 / 6.0);
            ensure!(
                (s.camera.pose.translation - want).length() < 1e-3,
                "post-interrupt step {k}: camera {:?} != expected intermediate {want:?}",
                s.camera.pose.translation
            );
            ensure!(
                !da.get() && !db.get() && !dc.get(),
                "post-interrupt step {k}: child dropped prematurely"
            );
        } else {
            ensure!(
                (s.camera.pose.translation - pos_c).length() < 1e-4,
                "final interrupted blend camera {:?} != {pos_c:?}",
                s.camera.pose.translation
            );
        }
    }
    ensure!(
        da.get() && db.get() && !dc.get() && !blend.is_blending(),
        "nested prior blend children were not dropped when blend ended"
    );
    Ok(())
}

#[test]
fn check_r1_8_interrupted_blend() {
    check_interrupted_blend(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_r1_8_interrupted_blend_dropping_running_refused() {
    refused(
        check_interrupted_blend(Some(CameraFault::BlendInterruptDropsRunning)),
        "post-interrupt",
    );
}

// ---------------------------------------------------------------------------
// Fix 8b: Frame counted work law (W10) at 8 and 64 targets, changed & unchanged.
// ---------------------------------------------------------------------------

#[cfg(debug_assertions)]
fn check_frame_work_law(fault: Option<CameraFault>) -> Check {
    let size = Size {
        width: 800.0,
        height: 600.0,
    };
    // Predeclared numerical bound (LLP 1177.010 W10):
    // Frame reads each target once per step (reads == N, rows_inspected == N)
    // on both changed and unchanged steps, at 8 and 64 targets (8x apart).
    for n in [8usize, 64usize] {
        let mut sim = Sim::new::<Stage>(StageArgs { scripted: false }, 1, Identity::default())
            .expect("stage");
        let entities: Vec<Entity> = sim.edit(|w| {
            let old: Vec<Entity> = w.query::<&Focus>().iter().map(|(e, _)| e).collect();
            for e in old {
                w.despawn(e);
            }
            (0..n)
                .map(|i| {
                    w.spawn((
                        Focus,
                        Transform(Pose {
                            translation: Vec3::new(i as f32 * 2.0, (i % 5) as f32, 0.0),
                            ..Pose::IDENTITY
                        }),
                    ))
                })
                .collect()
        });
        sim.step(1);

        let mut frame = Frame::new::<Focus>(Lens::orthographic(20.0)).limits(2.0, 500.0);
        if let Some(f) = fault {
            frame = frame.seeded(f);
        }

        // Changed step: move one target, reset counters, step Frame once.
        sim.edit(|w| {
            w.require_mut::<Transform>(entities[0]).0.translation.x += 5.0;
        });
        sim.step(1);
        sim.reset_counters();
        frame.reset_work();
        let _ = frame.step(&sim.world(), &full_tick(0, size));
        let changed_reads = frame.targets_read();
        let changed_rows = sim.counters().rows_inspected();
        ensure!(
            changed_reads == n as u64 && changed_rows == n as u64,
            "N={n} changed step: expected {n} reads (got targets_read={changed_reads}, rows_inspected={changed_rows})"
        );

        // Unchanged step: no edits, step sim and Frame once.
        sim.step(1);
        sim.reset_counters();
        frame.reset_work();
        let _ = frame.step(&sim.world(), &full_tick(1, size));
        let same_reads = frame.targets_read();
        let same_rows = sim.counters().rows_inspected();
        ensure!(
            same_reads == n as u64 && same_rows == n as u64,
            "N={n} unchanged step: expected {n} reads (got targets_read={same_reads}, rows_inspected={same_rows})"
        );
    }
    Ok(())
}

#[cfg(debug_assertions)]
#[test]
fn check_r1_8_frame_counted_work_law() {
    check_frame_work_law(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_r1_8_frame_walking_twice_refused() {
    refused(
        check_frame_work_law(Some(CameraFault::FrameWalksTwice)),
        "expected 8 reads",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_r2_5_frame_skipping_unchanged_refused() {
    refused(
        check_frame_work_law(Some(CameraFault::FrameSkipsUnchanged)),
        "unchanged step: expected 8 reads",
    );
}
