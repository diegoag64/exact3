//! Acceptance checks 10–12 (copies, Director, cut/moving propagation) for `exact-game-camera`.

#[macro_use]
mod common;

use common::script::{hero_of, mode_of, Aim, Focus, Hero, Mode, Stage, StageArgs, Trauma, Wall};
use common::Shared as Cell;
use common::*;
use exact_game_camera::*;
use exact_game_core::math::{Lerp, Pose, Vec2, Vec3};
use exact_game_core::*;
use std::sync::Arc as Rc;

// ---------------------------------------------------------------------------
// Check 10: Copies (clone_rig) at tick 100 of 200 and 8-tick rollback.
// ---------------------------------------------------------------------------

#[cfg_attr(not(debug_assertions), allow(unused_mut))]
fn check_copies_and_rollback(#[allow(unused_variables)] fault: Seed) -> Check {
    let mut sim =
        Sim::new::<Stage>(StageArgs { scripted: true }, 17, Identity::default()).expect("stage");
    sim.hold_confirmation();
    let hero = hero_of(&sim.world());
    let size = Size {
        width: 800.0,
        height: 600.0,
    };
    let insets = Insets {
        top: 30.0,
        right: 20.0,
        bottom: 40.0,
        left: 60.0,
    };

    let mut follow_2d = Follow::new(hero, Lens::orthographic(20.0))
        .offset(Vec3::new(0.0, 0.0, 10.0))
        .dead_zone(Vec2::new(0.2, 0.2))
        .half_life(6.0)
        .look_ahead(5.0, 4.0)
        .bounds(Bounds::new(Vec2::new(-30.0, -20.0), Vec2::new(30.0, 20.0)));
    let follow_3d = Follow::new(hero, Lens::perspective(1.0, 0.1))
        .look_from(Vec3::new(0.0, 6.0, 14.0), Vec3::Y)
        .half_life(5.0)
        .look_ahead(4.0, 3.0);
    let mut orbit = Orbit::new::<Aim>(hero, Lens::perspective(1.0, 0.1), |a| (a.yaw, a.pitch))
        .pivot_offset(Vec3::new(0.0, 1.5, 0.0))
        .distance(12.0)
        .aim_half_life(5.0)
        .clearance(|w: &Read, _, _| w.resource::<Wall>().fraction)
        .distance_half_lives(1.0, 8.0);
    let mut frame_o = Frame::new::<Focus>(Lens::orthographic(20.0))
        .limits(4.0, 200.0)
        .half_life(5.0);
    let mut frame_p = Frame::new::<Focus>(Lens::perspective(1.0, 0.1))
        .rotation(look_rotation(Vec3::new(0.1, -0.4, -1.0), Vec3::Y))
        .limits(4.0, 200.0)
        .half_life(5.0);
    let mut shake_follow = Shake::new::<Trauma>(follow_3d, hero, |t| t.0, 0x1234);

    let mut blend = Blend::of(
        Follow::new(hero, Lens::perspective(1.0, 0.1))
            .look_from(Vec3::new(0.0, 5.0, 12.0), Vec3::Y)
            .half_life(5.0),
    );
    let mut shake_blend = Shake::new::<Trauma>(
        Blend::of(
            Follow::new(hero, Lens::orthographic(20.0))
                .offset(Vec3::new(0.0, 0.0, 10.0))
                .half_life(4.0),
        ),
        hero,
        |t| t.0,
        0x5678,
    );
    let mut director = Director::new(
        vec![
            Box::new(
                Follow::new(hero, Lens::perspective(1.0, 0.1))
                    .look_from(Vec3::new(0.0, 6.0, 12.0), Vec3::Y)
                    .half_life(5.0),
            ),
            Box::new(
                Orbit::new::<Aim>(hero, Lens::perspective(1.0, 0.1), |a| (a.yaw, a.pitch))
                    .distance(10.0)
                    .aim_half_life(4.0),
            ),
        ],
        mode_of,
    )
    .blend(20, Curve::EaseInOut);

    #[cfg(debug_assertions)]
    if let Some(f) = fault {
        follow_2d = follow_2d.seeded(f);
        orbit = orbit.seeded(f);
        frame_o = frame_o.seeded(f);
        frame_p = frame_p.seeded(f);
        shake_follow = shake_follow.seeded(f);
        blend = blend.seeded(f);
        shake_blend = shake_blend.seeded(f);
        director = director.seeded(f);
    }

    // Run ticks 0..100, triggering blends before tick 100 so Blend/Shake<Blend>/Director are mid-blend at 100.
    let mut rigs: Vec<(&str, Box<dyn Rig>)> = vec![
        ("Follow2D", Box::new(follow_2d)),
        ("Orbit", Box::new(orbit)),
        ("FrameOrtho", Box::new(frame_o)),
        ("FramePersp", Box::new(frame_p)),
        ("Shake<Follow>", Box::new(shake_follow)),
    ];
    for t in 0..100u64 {
        sim.step(1);
        if t == 90 {
            blend.blend_to(
                Orbit::new::<Aim>(hero, Lens::perspective(1.0, 0.1), |a| (a.yaw, a.pitch))
                    .distance(9.0)
                    .aim_half_life(4.0),
                25,
                Curve::EaseInOut,
            );
            shake_blend.inner_mut().blend_to(
                Frame::new::<Focus>(Lens::orthographic(20.0)).half_life(4.0),
                25,
                Curve::Linear,
            );
        }
        if t == 95 {
            sim.edit(|w| {
                *w.require_mut::<Mode>(hero) = Mode(1);
            });
        }
        let at = inset_tick(t, size, insets);
        let w = sim.world();
        for (_, r) in &mut rigs {
            let _ = r.step(&w, &at);
        }
        let _ = blend.step(&w, &at);
        let _ = shake_blend.step(&w, &at);
        let _ = director.step(&w, &at);
    }
    rigs.push(("Blend", Box::new(blend)));
    rigs.push(("Shake<Blend>", Box::new(shake_blend)));
    rigs.push(("Director", Box::new(director)));
    // Also wrap a Box<dyn Rig> inside a Box<dyn Rig> to exercise Box<dyn Rig>::clone_rig directly.
    let boxed_inner: Box<dyn Rig> = rigs[0].1.clone_rig();
    rigs.push(("Box<dyn Rig>", Box::new(boxed_inner)));

    // Snapshot at tick 100: one copy for parallel 100..200 check, one copy for 8-tick rollback.
    let cp_sim = sim.checkpoint();
    let mut copies: Vec<Box<dyn Rig>> = rigs.iter().map(|(_, r)| r.clone_rig()).collect();
    let mut rb_copies: Vec<Box<dyn Rig>> = rigs.iter().map(|(_, r)| r.clone_rig()).collect();
    let mut shots_at_107 = Vec::with_capacity(rigs.len());

    // Part A: step original and copy over ticks 100..200; must agree bit for bit every tick.
    for t in 100..200u64 {
        sim.step(1);
        let at = inset_tick(t, size, insets);
        let w = sim.world();
        for i in 0..rigs.len() {
            let orig = rigs[i].1.step(&w, &at);
            let copy = copies[i].step(&w, &at);
            ensure!(
                same_shot_bits(orig, copy),
                "{} clone_rig differed from original at tick {t}: orig={orig:?}, copy={copy:?}",
                rigs[i].0
            );
            if t == 107 {
                shots_at_107.push(orig);
            }
        }
    }

    // Part B: rollback simulation to tick 100, replace rigs with tick-100 copies, replay 8 ticks.
    sim.restore(&cp_sim).expect("restore to tick 100");
    let mut last_replayed = vec![None; rb_copies.len()];
    for t in 100..108u64 {
        sim.step(1);
        let at = inset_tick(t, size, insets);
        let w = sim.world();
        for (i, rb) in rb_copies.iter_mut().enumerate() {
            last_replayed[i] = Some(rb.step(&w, &at));
        }
    }
    for i in 0..rigs.len() {
        let got = last_replayed[i].unwrap();
        let want = shots_at_107[i];
        ensure!(
            same_shot_bits(got, want),
            "{} rollback after 8 ticks differed: got={got:?}, want={want:?}",
            rigs[i].0
        );
    }
    Ok(())
}

#[test]
fn check_10_copies_and_rollback() {
    check_copies_and_rollback(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_10_shared_motion_copy_refused() {
    refused(
        check_copies_and_rollback(Some(CameraFault::CloneSharesMotion)),
        "clone_rig differed",
    );
}

// ---------------------------------------------------------------------------
// Check 11: Director switches at tick 3 of an 8-tick advance regardless of batching,
// blends through stated intermediates, and reports cut on exactly one shot.
// ---------------------------------------------------------------------------

struct SwitchAt3;

impl Game for SwitchAt3 {
    type Args = ();
    fn registration() -> Registration {
        Registration::new().list(common::script::list())
    }
    fn setup(w: &mut World, _: &()) {
        w.spawn((Hero, Transform(Pose::IDENTITY), Mode(0)));
    }
    fn tick(w: &mut World, _: &Input, _: &()) {
        let t = w.tick().0;
        let hero = w.query::<&Hero>().iter().next().unwrap().0;
        w.require_mut::<Transform>(hero).0.translation = Vec3::new(t as f32 * 2.0, 0.0, 0.0);
        if t == 3 {
            *w.require_mut::<Mode>(hero) = Mode(1);
        }
    }
}

fn check_director(#[allow(unused_variables)] fault: Seed, delay_batch_switch: bool) -> Check {
    let size = Size {
        width: 800.0,
        height: 600.0,
    };
    let pos_a = Vec3::new(0.0, 0.0, 10.0);
    let pos_b = Vec3::new(40.0, 20.0, 10.0);
    let cam_a = Camera::new(
        Pose {
            translation: pos_a,
            ..Pose::IDENTITY
        },
        Lens::orthographic(10.0),
    );
    let cam_b = Camera::new(
        Pose {
            translation: pos_b,
            ..Pose::IDENTITY
        },
        Lens::orthographic(30.0),
    );

    // Part 1: Blend mode over 8 ticks (component Mode changes from 0 -> 1 at tick 3).
    let steps_0 = Rc::new(Cell::new(0));
    let steps_1 = Rc::new(Cell::new(0));
    let make_blend_dir = |s0: Rc<Cell<u32>>, s1: Rc<Cell<u32>>| {
        let r0 = ProbeRig::new(cam_a, s0, Rc::new(Cell::new(false)));
        let r1 = ProbeRig::new(cam_b, s1, Rc::new(Cell::new(false)));
        let d = Director::new(vec![Box::new(r0), Box::new(r1)], mode_of).blend(4, Curve::Linear);
        #[cfg(debug_assertions)]
        let d = match fault {
            Some(f) => d.seeded(f),
            None => d,
        };
        d
    };

    let mut sim_single = Sim::new::<SwitchAt3>((), 1, Identity::default()).expect("sim");
    let mut dir_single = make_blend_dir(steps_0.clone(), steps_1.clone());
    let mut single_shots = Vec::with_capacity(8);
    for t in 0..8u64 {
        sim_single.step(1);
        let shot = dir_single.step(&sim_single.world(), &full_tick(t, size));
        ensure!(
            steps_0.get() == (t + 1) as u32 && steps_1.get() == (t + 1) as u32,
            "tick {t}: Director did not step all rigs (got r0={}, r1={})",
            steps_0.get(),
            steps_1.get()
        );
        single_shots.push(shot);
    }

    // Ticks 0, 1, 2: live on rig 0.
    for (t, shot) in single_shots.iter().enumerate().take(3) {
        ensure!(
            same_camera_bits(shot.camera, cam_a) && !shot.cut && !shot.moving,
            "tick {t}: expected rig 0 before switch, got {shot:?}"
        );
    }
    // Ticks 3, 4, 5: blend intermediates at t = 0.25, 0.50, 0.75; moving = true, cut = false.
    for (k, t) in (1..=3u32).zip(3..6usize) {
        let want = pos_a.lerp(pos_b, k as f32 / 4.0);
        let shot = single_shots[t];
        ensure!(
            (shot.camera.pose.translation - want).length() < 1e-4,
            "tick {t}: Director blend intermediate {:?} != {want:?}",
            shot.camera.pose.translation
        );
        ensure!(
            shot.moving && !shot.cut,
            "tick {t}: expected moving=true, cut=false during blend, got {shot:?}"
        );
    }
    // Ticks 6, 7: blend finished on rig 1, moving = false.
    for (t, shot) in single_shots.iter().enumerate().skip(6) {
        ensure!(
            same_camera_bits(shot.camera, cam_b) && !shot.moving && !shot.cut,
            "tick {t}: expected rig 1 after blend, got {shot:?}"
        );
    }

    // Part 2: Batching invariance ([8], [2, 6], [5, 3]).
    for batches in [&[8u64][..], &[2, 6][..], &[5, 3][..]] {
        let mut sim_b = Sim::new::<SwitchAt3>((), 1, Identity::default()).expect("sim");
        let mut dir_b = make_blend_dir(Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
        let mut batched_shots = Vec::with_capacity(8);
        let mut tick = 0u64;
        for &batch in batches {
            let cp = sim_b.checkpoint();
            sim_b.step(batch);
            if delay_batch_switch {
                // Seeded fault: only steps Director at the end of the batch.
                let s = dir_b.step(&sim_b.world(), &full_tick(tick + batch - 1, size));
                for _ in 0..batch {
                    batched_shots.push(s);
                }
            } else {
                let mut replay = cp.open();
                for offset in 0..batch {
                    replay.step(1);
                    batched_shots
                        .push(dir_b.step(&replay.world(), &full_tick(tick + offset, size)));
                }
            }
            tick += batch;
        }
        for t in 0..8usize {
            ensure!(
                same_shot_bits(single_shots[t], batched_shots[t]),
                "batched Director ({batches:?}) differed from single-tick at tick {t}"
            );
        }
    }

    // Part 3: Cut mode reports cut on tick 3 ONLY (exactly one shot out of 8).
    let mut sim_c = Sim::new::<SwitchAt3>((), 1, Identity::default()).expect("sim");
    let mut dir_cut = Director::new(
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
    .cut_on_switch();
    #[cfg(debug_assertions)]
    if let Some(f) = fault {
        dir_cut = dir_cut.seeded(f);
    }
    let mut cut_ticks = Vec::new();
    for t in 0..8u64 {
        sim_c.step(1);
        let shot = dir_cut.step(&sim_c.world(), &full_tick(t, size));
        if shot.cut {
            cut_ticks.push(t);
        }
        let want_cam = if t < 3 { cam_a } else { cam_b };
        ensure!(
            same_camera_bits(shot.camera, want_cam),
            "Director cut mode tick {t}: wrong camera"
        );
    }
    ensure!(
        cut_ticks == [3],
        "Director cut mode reported cut on ticks {cut_ticks:?}, expected [3]"
    );
    Ok(())
}

#[test]
fn check_11_director_switches_blends_and_cuts() {
    check_director(None, false).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_11_director_skips_inactive_refused() {
    refused(
        check_director(Some(CameraFault::DirectorSkipsInactive), false),
        "did not step all rigs",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_11_director_no_cut_refused() {
    refused(
        check_director(Some(CameraFault::DropCut), false),
        "expected [3]",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_11_director_sticky_cut_refused() {
    refused(
        check_director(Some(CameraFault::DirectorStickyCut), false),
        "expected [3]",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_11_director_delayed_batch_switch_refused() {
    refused(check_director(None, true), "batched Director");
}

// ---------------------------------------------------------------------------
// Check 12: cut and moving reach the outside through Shake<Blend>, Director of
// blends, and Box<dyn Rig>.
// ---------------------------------------------------------------------------

fn check_propagation(#[allow(unused_variables)] fault: Seed) -> Check {
    let (mut sim, hero) = new_stage();
    let size = Size {
        width: 800.0,
        height: 600.0,
    };
    sim.step(1);
    let cam_a = Camera::new(
        Pose {
            translation: Vec3::new(0.0, 0.0, 10.0),
            ..Pose::IDENTITY
        },
        Lens::orthographic(10.0),
    );
    let cam_b = Camera::new(
        Pose {
            translation: Vec3::new(15.0, 0.0, 10.0),
            ..Pose::IDENTITY
        },
        Lens::orthographic(20.0),
    );

    // 1. Shake<Blend> (with Curve::Step blend, trauma, and cut_to).
    let step_blend = Blend::between(
        ProbeRig::new(cam_a, Rc::new(Cell::new(0)), Rc::new(Cell::new(false))),
        ProbeRig::new(cam_b, Rc::new(Cell::new(0)), Rc::new(Cell::new(false))),
        4,
        Curve::Step,
    );
    let mut sb = Shake::new::<Trauma>(step_blend, hero, |t| t.0, 42);
    #[cfg(debug_assertions)]
    if let Some(f) = fault {
        sb = sb.seeded(f);
    }
    let w = sim.world();
    let s1 = sb.step(&w, &full_tick(1, size));
    ensure!(
        s1.moving && !s1.cut,
        "Shake<Blend(Step)> did not propagate moving=true while stepping blend active"
    );
    let _ = sb.step(&w, &full_tick(2, size));
    let _ = sb.step(&w, &full_tick(3, size));
    let s4 = sb.step(&w, &full_tick(4, size));
    ensure!(
        !s4.moving,
        "Shake<Blend(Step)> stayed moving after blend ended with trauma 0"
    );
    sb.inner_mut().cut_to(ProbeRig::new(
        cam_a,
        Rc::new(Cell::new(0)),
        Rc::new(Cell::new(false)),
    ));
    let sc = sb.step(&w, &full_tick(5, size));
    ensure!(
        sc.cut,
        "Blend::cut_to did not propagate Shot::cut through Shake<Blend>"
    );
    let sc2 = sb.step(&w, &full_tick(6, size));
    ensure!(
        !sc2.cut,
        "Shake<Blend> kept Shot::cut set on the following tick"
    );

    // 2. Director of Blends.
    let b0 = Blend::between(
        ProbeRig::new(cam_a, Rc::new(Cell::new(0)), Rc::new(Cell::new(false))),
        ProbeRig::new(cam_b, Rc::new(Cell::new(0)), Rc::new(Cell::new(false))),
        3,
        Curve::Step,
    );
    let b1 = Blend::of(ProbeRig::new(
        cam_a,
        Rc::new(Cell::new(0)),
        Rc::new(Cell::new(false)),
    ));
    let mut dir = Director::new(vec![Box::new(b0), Box::new(b1)], mode_of);
    #[cfg(debug_assertions)]
    if let Some(f) = fault {
        dir = dir.seeded(f);
    }
    let d1 = dir.step(&w, &full_tick(1, size));
    ensure!(
        d1.moving && !d1.cut,
        "Director of Blends did not propagate moving=true from live blend"
    );
    let _ = dir.step(&w, &full_tick(2, size));
    let d3 = dir.step(&w, &full_tick(3, size));
    ensure!(
        !d3.moving,
        "Director of Blends stayed moving after live blend finished"
    );
    // Cut inside live child rig propagates out through Director.
    dir.rig_mut(0).unwrap().cut();
    let dc = dir.step(&w, &full_tick(4, size));
    ensure!(
        dc.cut,
        "child cut did not propagate Shot::cut through Director"
    );
    let dc2 = dir.step(&w, &full_tick(5, size));
    ensure!(!dc2.cut, "Director kept Shot::cut set after one shot");
    // Cut on INACTIVE rig (index 1 while index 0 is live) must NOT leak to output.
    dir.rig_mut(1).unwrap().cut();
    let d_inact = dir.step(&w, &full_tick(6, size));
    ensure!(
        !d_inact.cut && !d_inact.moving,
        "inactive rig cut leaked through Director: {d_inact:?}"
    );

    // 3. Box<dyn Rig> wrapping Shake<Blend> and Director.
    let mut boxed: Box<dyn Rig> = Box::new(sb);
    boxed.cut();
    let bc = boxed.step(&w, &full_tick(7, size));
    ensure!(
        bc.cut,
        "Box<dyn Rig>::cut did not propagate Shot::cut to the outside"
    );
    sim.edit(|w| {
        *w.require_mut::<Trauma>(hero) = Trauma(0.5);
    });
    sim.step(1);
    let bm = boxed.step(&sim.world(), &full_tick(8, size));
    ensure!(
        bm.moving && !bm.cut,
        "Box<dyn Rig> did not propagate moving=true from Shake trauma"
    );
    let mut boxed_dir: Box<dyn Rig> = Box::new(dir);
    boxed_dir.cut();
    let bdc = boxed_dir.step(&sim.world(), &full_tick(9, size));
    ensure!(
        bdc.cut,
        "Box<dyn Rig>::cut on Director did not propagate Shot::cut"
    );
    let bdc2 = boxed_dir.step(&sim.world(), &full_tick(10, size));
    ensure!(!bdc2.cut, "Box<dyn Rig> on Director kept Shot::cut set");
    Ok(())
}

#[test]
fn check_12_cut_and_moving_propagate_through_wrappers() {
    check_propagation(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_12_dropped_cut_refused() {
    refused(check_propagation(Some(CameraFault::DropCut)), "Shot::cut");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_12_dropped_moving_refused() {
    refused(check_propagation(Some(CameraFault::DropMoving)), "moving");
}

#[test]
#[should_panic(expected = "at least one rig")]
fn refuses_empty_director() {
    let _ = Director::new(Vec::new(), mode_of);
}

#[test]
#[should_panic(expected = "director choice")]
fn refuses_out_of_range_director_choice() {
    let (sim, hero) = new_stage();
    let mut dir = Director::new(
        vec![Box::new(Follow::new(hero, Lens::orthographic(20.0)))],
        |_| 3,
    );
    let _ = dir.step(
        &sim.world(),
        &full_tick(
            0,
            Size {
                width: 800.0,
                height: 600.0,
            },
        ),
    );
}
