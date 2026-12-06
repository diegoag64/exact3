use crate::{Blend, Director, Follow, Frame, Orbit, Rig, RigTick, Shake};
use exact_game_core::{
    Camera, Curve, Game, Identity, Input, Insets, Lens, Read, Rect, Registration, Settings, Shot,
    Sim, Size, Transform, View, ViewId, ViewTick, World,
};
use exact_game_math::{Pose, Vec3};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

#[cfg(debug_assertions)]
#[derive(Clone, PartialEq)]
pub struct FrameReads(u64);

#[cfg(debug_assertions)]
exact_game_core::components! { looks: [FrameReads] }

struct Scene;
impl Game for Scene {
    type Args = u32;
    fn registration() -> Registration {
        let registration = Registration::new();
        #[cfg(debug_assertions)]
        let registration = registration.list(list());
        registration
    }
    fn setup(w: &mut World, points: &u32) {
        for i in 0..*points {
            w.spawn(Transform(Pose {
                translation: Vec3::new(i as f32, (i % 2) as f32, 0.0),
                ..Pose::IDENTITY
            }));
        }
    }
    fn tick(w: &mut World, _: &Input, _: &u32) {
        w.query::<&mut Transform>()
            .for_each(|mut p| p.0.translation.x += 1.0);
    }

    fn view(_: &Read, view: &mut ViewTick) {
        let _frame = view.rig(|| Frame::new::<Transform>(Lens::orthographic(4.0)));
        #[cfg(debug_assertions)]
        {
            let reads = _frame.targets_read();
            view.instance("frame reads").look(FrameReads(reads));
        }
    }
}

fn at(sim: &Sim, left: f32) -> RigTick {
    RigTick::new(
        sim.tick(),
        Size {
            width: 128.0,
            height: 128.0,
        },
        Rect {
            x: left,
            y: 0.0,
            width: 128.0 - left,
            height: 128.0,
        },
        Settings::default(),
    )
}

#[test]
fn frame_refits_retained_points_without_resampling_or_advancing() {
    for n in [8, 64] {
        for lens in [Lens::orthographic(10.0), Lens::perspective(1.0, 0.1)] {
            let mut sim = Sim::new::<Scene>(n, 0, Identity::default()).unwrap();
            let mut frame = Frame::new::<Transform>(lens).half_life(8.0);
            let mut cold = frame.clone();
            frame.step(&sim.world(), &at(&sim, 0.0));
            let refit = frame.reframe(&sim.world(), &at(&sim, 64.0)).unwrap();
            assert_eq!(refit, cold.step(&sim.world(), &at(&sim, 64.0)).camera);
            assert_eq!(refit.lens.shift().x, 0.5);

            sim.step(1);
            assert!(frame.step(&sim.world(), &at(&sim, 0.0)).moving);
            let original = frame.clone().reframe(&sim.world(), &at(&sim, 0.0)).unwrap();
            let previous_outside = frame.outside_count();
            let start = std::time::Instant::now();
            #[cfg(debug_assertions)]
            frame.reset_work();
            let mut resized = original;
            for left in [16.0, 32.0, 64.0] {
                let refit = frame.reframe(&sim.world(), &at(&sim, left)).unwrap();
                assert!((refit.lens.shift().x - left / 128.0).abs() < 1e-6);
                resized = refit;
            }
            assert_eq!(frame.outside_count(), previous_outside);
            #[cfg(debug_assertions)]
            assert_eq!(frame.targets_read(), 0, "resize does not sample the world");
            eprintln!("{n} retained points, 3 refits, {:?}", start.elapsed());
            sim.step(1);
            let followup = frame.step(&sim.world(), &at(&sim, 64.0));
            assert!(followup.moving);
            let zoom = |camera: Camera| match camera.lens {
                Lens::Orthographic { height, .. } => height,
                _ => camera.pose.translation.z,
            };
            assert!(zoom(resized) > zoom(original));
            let goal = Frame::new::<Transform>(lens)
                .step(&sim.world(), &at(&sim, 64.0))
                .camera;
            let fraction = 1.0 - 0.5f32.powf(1.0 / 8.0);
            let next_zoom = zoom(resized) + (zoom(goal) - zoom(resized)) * fraction;
            assert!(
                (zoom(followup.camera) - next_zoom).abs() < 1e-4,
                "zoom should ease from the projection: expected {next_zoom}, got {}",
                zoom(followup.camera),
            );
            let from = resized.pose.translation;
            let next_focus = from + (goal.pose.translation - from) * fraction;
            assert!(
                (followup.camera.pose.translation - next_focus).length() < 1e-4,
                "focus should ease from the projection: expected {next_focus:?}, got {:?}",
                followup.camera.pose.translation,
            );
        }
    }
}

#[test]
fn orbit_reframes_the_retained_arm_and_reads_current_pivot() {
    let mut sim = Sim::new::<Scene>(1, 0, Identity::default()).unwrap();
    let target = sim.world().query::<&Transform>().iter().next().unwrap().0;
    let sweeps = Arc::new(AtomicU32::new(0));
    let count = sweeps.clone();
    let mut orbit = Orbit::new::<Transform>(target, Lens::perspective(1.0, 0.1), |p| {
        (p.0.translation.x, 0.0)
    })
    .aim_half_life(8.0)
    .clearance(move |_: &Read<'_>, _: Vec3, _: Vec3| {
        count.fetch_add(1, Ordering::Relaxed);
        0.5
    });
    orbit.step(&sim.world(), &at(&sim, 0.0));
    sim.step(1);
    let moving = orbit.step(&sim.world(), &at(&sim, 0.0));
    assert!(moving.moving);
    orbit = orbit.pivot_offset(Vec3::Y);
    let cam = orbit.reframe(&sim.world(), &at(&sim, 32.0)).unwrap();
    assert_eq!(
        cam.pose.translation,
        moving.camera.pose.translation + Vec3::Y
    );
    assert_eq!(cam.pose.rotation, moving.camera.pose.rotation);
    assert_eq!(cam.lens.shift().x, 0.25);
    assert_eq!(sweeps.load(Ordering::Relaxed), 3);
    assert_eq!(
        orbit.reframe(&sim.world(), &at(&sim, 48.0)).unwrap().pose,
        cam.pose
    );
    assert_eq!(sweeps.load(Ordering::Relaxed), 3);
}

#[test]
fn opening_a_collapsed_first_view_frames_before_the_next_tick() {
    let sim = Sim::new::<Scene>(8, 0, Identity::default()).unwrap();
    let w = sim.world();
    let target = w.query::<&Transform>().iter().last().unwrap().0;
    let lens = Lens::orthographic(4.0);
    let mut rigs: [Box<dyn Rig>; 3] = [
        Box::new(Follow::new(target, lens)),
        Box::new(Frame::new::<Transform>(lens)),
        Box::new(Orbit::new::<Transform>(target, lens, |_| (0.0, 0.0))),
    ];
    let collapsed = at(&sim, 128.0);
    let open = at(&sim, 32.0);
    for rig in &mut rigs {
        let mut cold = rig.clone();
        let fallback = rig.step(&w, &collapsed);
        let refit = rig.reframe(&w, &open).unwrap();
        assert_ne!(refit, fallback.camera);
        assert_eq!(refit, cold.step(&w, &open).camera);
    }
}

#[test]
fn a_pending_blend_cut_waits_for_the_next_step() {
    let mut sim = Sim::new::<Scene>(1, 0, Identity::default()).unwrap();
    let target = sim.world().query::<&Transform>().iter().next().unwrap().0;
    let lens = Lens::orthographic(4.0);
    let mut blend = Blend::of(Follow::new(target, lens));
    blend.step(&sim.world(), &at(&sim, 0.0));
    blend.cut_to(Follow::new(target, lens).offset(Vec3::X * 16.0));
    assert!(blend.reframe(&sim.world(), &at(&sim, 32.0)).is_none());
    sim.step(1);
    let shot = blend.step(&sim.world(), &at(&sim, 32.0));
    assert!(shot.cut);
    assert_eq!(shot.camera.pose.translation.x, 17.0);
}

#[test]
fn director_and_shake_project_the_current_mix_without_advancing_it() {
    let mut sim = Sim::new::<Scene>(1, 0, Identity::default()).unwrap();
    let target = sim.world().query::<&Transform>().iter().next().unwrap().0;
    let follow = |x| Follow::new(target, Lens::orthographic(4.0)).offset(Vec3::X * x);
    let blend = Blend::between(follow(0.0), follow(4.0), 4, Curve::Linear);
    let director = Director::new(vec![Box::new(blend), Box::new(follow(16.0))], |w| {
        usize::from(w.tick().0 != 0)
    })
    .blend(4, Curve::Linear);
    let mut rig = Shake::new::<Transform>(director, target, |_| 1.0, 0)
        .max_translation(Vec3::ZERO)
        .max_rotation(Vec3::ZERO);
    rig.step(&sim.world(), &at(&sim, 0.0));
    sim.step(1);
    let shot = rig.step(&sim.world(), &at(&sim, 0.0));
    assert!(rig.inner().is_blending());
    assert_eq!(shot.camera.pose.translation.x, 6.5);
    let mut control = rig.clone();
    rig = rig.max_translation(Vec3::X);
    let w = sim.world();
    let at_inset = at(&sim, 32.0);
    let cam = rig.reframe(&w, &at_inset).unwrap();
    assert_eq!(cam.lens.shift().x, 0.25);
    assert_ne!(
        cam.pose.translation.x, 6.5,
        "shake uses its current amplitude"
    );
    let mut reduced = at_inset;
    reduced.settings.reduced_motion = true;
    assert_eq!(rig.reframe(&w, &reduced).unwrap().pose.translation.x, 6.5);
    rig = rig.max_translation(Vec3::ZERO);
    sim.step(1);
    let step = |rig: &mut dyn Rig| rig.step(&sim.world(), &at(&sim, 0.0));
    assert_eq!(step(&mut rig), step(&mut control));
}

#[derive(Clone)]
struct OptionalProjection;

impl Rig for OptionalProjection {
    fn step(&mut self, _: &Read, _: &RigTick) -> Shot {
        Shot::new(
            Camera::new(Pose::IDENTITY, Lens::orthographic(4.0)),
            false,
            false,
        )
    }

    fn reframe(&self, _: &Read, at: &RigTick) -> Option<Camera> {
        (at.safe.x == 20.0).then(|| {
            Camera::new(
                Pose {
                    translation: Vec3::X * 20.0,
                    ..Pose::IDENTITY
                },
                Lens::orthographic(4.0),
            )
        })
    }

    fn cut(&mut self) {}

    fn clone_rig(&self) -> Box<dyn Rig> {
        Box::new(self.clone())
    }
}

#[test]
fn blend_keeps_the_last_successful_child_projection() {
    let sim = Sim::new::<Scene>(0, 0, Identity::default()).unwrap();
    let w = sim.world();
    let mut blend = Blend::of(OptionalProjection);
    assert_eq!(
        blend.step(&w, &at(&sim, 0.0)).camera.pose.translation.x,
        0.0
    );
    let resized = blend.reframe(&w, &at(&sim, 20.0)).unwrap();
    assert_eq!(resized.pose.translation.x, 20.0);
    assert_eq!(blend.reframe(&w, &at(&sim, 40.0)), Some(resized));
}

#[test]
fn collapsed_view_holds_the_projected_follow_camera_until_reopened() {
    struct Following;
    impl Game for Following {
        type Args = u32;
        fn registration() -> Registration {
            Scene::registration()
        }
        fn setup(w: &mut World, n: &u32) {
            Scene::setup(w, n);
        }
        fn tick(w: &mut World, input: &Input, n: &u32) {
            Scene::tick(w, input, n);
        }
        fn view(w: &Read, v: &mut ViewTick) {
            let target = w.query::<&Transform>().iter().next().unwrap().0;
            v.rig(|| Follow::new(target, Lens::orthographic(4.0)));
        }
    }

    let mut sim = Sim::new::<Following>(1, 0, Identity::default()).unwrap();
    let settings = Settings::default();
    let mut view = View::new(ViewId(0), at(&sim, 0.0).size, 1.0);
    sim.view(&mut view, &settings);
    assert_eq!(view.camera().unwrap().0.lens.shift().x, 0.0);
    let inset = |left| Insets {
        left,
        ..Insets::default()
    };
    view.set_safe_area(inset(32.0));
    sim.view(&mut view, &settings);
    let projected = *view.camera().unwrap().0;
    assert_eq!(projected.lens.shift().x, 0.25);

    view.set_safe_area(inset(128.0));
    sim.view(&mut view, &settings);
    sim.advance_views(&mut [&mut view], 1, &settings, &mut |_, _| {});
    assert_eq!(view.camera(), Some((&projected, None)));
    assert!(!view.rig_moving());

    view.set_safe_area(inset(32.0));
    sim.view(&mut view, &settings);
    sim.advance_views(&mut [&mut view], 1, &settings, &mut |_, _| {});
    assert!(
        view.camera().unwrap().1.is_none(),
        "the empty tick requires a cut"
    );
    assert_eq!(view.camera().unwrap().0.pose.translation.x, 2.0);
}

#[test]
fn shake_reopening_on_a_new_tick_reads_current_trauma() {
    let mut sim = Sim::new::<Scene>(1, 0, Identity::default()).unwrap();
    let target = sim.world().query::<&Transform>().iter().next().unwrap().0;
    let mut rig =
        Shake::new::<Transform>(OptionalProjection, target, |p| 1.0 - p.0.translation.x, 17);
    let base = OptionalProjection.step(&sim.world(), &at(&sim, 0.0)).camera;
    assert_ne!(rig.step(&sim.world(), &at(&sim, 0.0)).camera, base);
    sim.step(1);
    rig.step(&sim.world(), &at(&sim, 128.0));
    assert_eq!(rig.reframe(&sim.world(), &at(&sim, 0.0)), Some(base));
}

#[test]
fn orbit_reframe_keeps_the_stepped_arm_and_angles_until_the_next_step() {
    let mut sim = Sim::new::<Scene>(1, 0, Identity::default()).unwrap();
    let target = sim.world().query::<&Transform>().iter().next().unwrap().0;
    let mut orbit = Orbit::new::<Transform>(target, Lens::perspective(1.0, 0.1), |_| (0.0, 0.5))
        .distance(10.0)
        .aim_half_life(8.0)
        .distance_half_lives(8.0, 8.0);
    let initial = orbit.step(&sim.world(), &at(&sim, 0.0)).camera;
    orbit = orbit.distance(6.0).pitch_limits(-0.2, 0.2);
    let resized = orbit.reframe(&sim.world(), &at(&sim, 32.0)).unwrap();
    assert_eq!(resized.pose, initial.pose);
    sim.step(1);
    let next = orbit.step(&sim.world(), &at(&sim, 32.0));
    let arm = (next.camera.pose.translation - Vec3::X).length();
    assert!(arm > 6.0 && arm < 10.0);
    let pitch = -next.camera.pose.rotation.rotate(Vec3::Z).y;
    assert!(pitch > exact_game_math::sin_cos(0.2).0 && pitch < exact_game_math::sin_cos(0.5).0);
}

#[test]
fn orbit_resweeps_a_pivot_moved_in_front_of_a_wall() {
    let sim = Sim::new::<Scene>(1, 0, Identity::default()).unwrap();
    let target = sim.world().query::<&Transform>().iter().next().unwrap().0;
    let mut orbit = Orbit::new::<Transform>(target, Lens::perspective(1.0, 0.1), |_| (0.0, 0.0))
        .clearance(|_: &Read<'_>, from: Vec3, to: Vec3| {
            if from.x < 1.0 {
                1.0
            } else {
                (1.0 - from.z) / (to.z - from.z)
            }
        });
    assert_eq!(
        orbit
            .step(&sim.world(), &at(&sim, 0.0))
            .camera
            .pose
            .translation
            .z,
        5.0
    );
    orbit = orbit.pivot_offset(Vec3::X);
    let projected = orbit.reframe(&sim.world(), &at(&sim, 32.0)).unwrap();
    assert_eq!(projected.pose.translation, Vec3::new(1.0, 0.0, 1.0));
}

#[test]
fn director_interrupts_from_the_last_resized_mix() {
    let mut sim = Sim::new::<Scene>(1, 0, Identity::default()).unwrap();
    let target = sim.world().query::<&Transform>().iter().next().unwrap().0;
    let rigs = [0.0, 4.0, 16.0].map(|x| {
        Box::new(Follow::new(target, Lens::orthographic(4.0)).offset(Vec3::X * x)) as Box<dyn Rig>
    });
    let mut rig =
        Director::new(Vec::from(rigs), |w| w.tick().0.min(2) as usize).blend(4, Curve::Linear);
    rig.step(&sim.world(), &at(&sim, 0.0));
    sim.step(1);
    let before = rig.step(&sim.world(), &at(&sim, 0.0));
    assert!(rig.is_blending());
    rig.reframe(&sim.world(), &at(&sim, 16.0)).unwrap();
    let resized = rig.reframe(&sim.world(), &at(&sim, 32.0)).unwrap();
    assert!(rig.reframe(&sim.world(), &at(&sim, 128.0)).is_none());
    assert_ne!(before.camera.lens.shift(), resized.lens.shift());
    sim.step(1);
    let next = rig.step(&sim.world(), &at(&sim, 32.0));
    let mut destination = Follow::new(target, Lens::orthographic(4.0)).offset(Vec3::X * 16.0);
    let destination = destination.step(&sim.world(), &at(&sim, 32.0)).camera;
    assert_eq!(
        next.camera,
        crate::math::blend_camera(resized, destination, Curve::Linear, (1, 4), true)
    );
}

#[test]
fn orbit_steps_from_the_reframed_arm() {
    let mut sim = Sim::new::<Scene>(1, 0, Identity::default()).unwrap();
    let target = sim.world().query::<&Transform>().iter().next().unwrap().0;
    let mut orbit = Orbit::new::<Transform>(target, Lens::perspective(1.0, 0.1), |_| (0.0, 0.0))
        .distance(5.0)
        .distance_half_lives(8.0, 8.0)
        .clearance(|_: &Read<'_>, from: Vec3, _: Vec3| if from.y > 0.0 { 0.2 } else { 1.0 });
    let initial = orbit.step(&sim.world(), &at(&sim, 0.0));
    assert_eq!(initial.camera.pose.translation.z, 5.0);
    orbit = orbit.pivot_offset(Vec3::Y * 0.2);
    let resized = orbit.reframe(&sim.world(), &at(&sim, 32.0)).unwrap();
    assert_eq!(resized.pose.translation.z, 1.0);
    sim.step(1);
    let next = orbit.step(&sim.world(), &at(&sim, 32.0));
    assert_eq!(
        next.camera.pose.translation,
        resized.pose.translation + Vec3::X
    );
}

#[test]
fn orbit_rechecks_clearance_after_a_same_tick_world_edit() {
    let mut sim = Sim::new::<Scene>(2, 0, Identity::default()).unwrap();
    let mut targets = sim
        .world()
        .query::<&Transform>()
        .iter()
        .map(|(e, _)| e)
        .collect::<Vec<_>>();
    let wall = targets.pop().unwrap();
    let target = targets.pop().unwrap();
    let mut orbit = Orbit::new::<Transform>(target, Lens::perspective(1.0, 0.1), |_| (0.0, 0.0))
        .clearance(move |w: &Read<'_>, _: Vec3, _: Vec3| {
            if w.get::<Transform>(wall).unwrap().0.translation.x == 0.0 {
                0.2
            } else {
                1.0
            }
        });
    let tick = at(&sim, 0.0);
    assert_eq!(
        orbit.step(&sim.world(), &tick).camera.pose.translation.z,
        5.0
    );
    sim.edit(|w| w.require_mut::<Transform>(wall).0.translation.x = 0.0);
    let resized = orbit.reframe(&sim.world(), &at(&sim, 32.0)).unwrap();
    assert_eq!(sim.tick(), tick.tick);
    assert_eq!(resized.pose.translation, Vec3::Z);
}

#[test]
fn shake_rechecks_trauma_after_a_same_tick_world_edit() {
    let mut sim = Sim::new::<Scene>(1, 0, Identity::default()).unwrap();
    let target = sim.world().query::<&Transform>().iter().next().unwrap().0;
    let mut rig =
        Shake::new::<Transform>(OptionalProjection, target, |p| 1.0 - p.0.translation.x, 17);
    let tick = at(&sim, 0.0);
    let base = OptionalProjection.step(&sim.world(), &tick).camera;
    assert_ne!(rig.step(&sim.world(), &tick).camera, base);
    sim.edit(|w| w.require_mut::<Transform>(target).0.translation.x = 1.0);
    assert_eq!(sim.tick(), tick.tick);
    assert_eq!(rig.reframe(&sim.world(), &at(&sim, 32.0)), Some(base));
}

#[test]
fn cold_frame_step_reuses_the_matching_point_sample() {
    for n in [8, 64] {
        let mut sim = Sim::new::<Scene>(n, 0, Identity::default()).unwrap();
        let lens = Lens::orthographic(4.0);
        let mut frame = Frame::new::<Transform>(lens);
        let tick = at(&sim, 32.0);
        let projected = frame.reframe(&sim.world(), &tick).unwrap();
        assert_eq!(frame.step(&sim.world(), &tick).camera, projected);
        #[cfg(debug_assertions)]
        assert_eq!(
            frame.targets_read(),
            u64::from(n),
            "one collection across resize and step"
        );
        sim.edit(|w| {
            w.query::<&mut Transform>()
                .for_each(|mut p| p.0.translation.x += 16.0);
        });
        let expected = Frame::new::<Transform>(lens)
            .step(&sim.world(), &tick)
            .camera;
        assert_ne!(expected, projected);
        assert_eq!(frame.step(&sim.world(), &tick).camera, expected);
        #[cfg(debug_assertions)]
        assert_eq!(frame.targets_read(), 2 * u64::from(n));
    }
}

#[test]
fn cold_frame_reads_targets_once_across_same_tick_resizes() {
    let settings = Settings::default();
    for n in [8, 64] {
        let sim = Sim::new::<Scene>(n, 0, Identity::default()).unwrap();
        let size = at(&sim, 0.0).size;
        let mut view = View::new(ViewId(0), size, 1.0);
        let inset = |left| Insets {
            left,
            ..Insets::default()
        };
        view.set_safe_area(inset(size.width));
        sim.view(&mut view, &settings);
        let fallback = *view.camera().unwrap().0;
        let w = sim.world();
        let insets = std::array::from_fn::<_, 9, _>(|i| inset(i as f32 * 8.0));
        let expected = insets.map(|safe| {
            Frame::new::<Transform>(Lens::orthographic(4.0))
                .step(&w, &at(&sim, safe.left))
                .camera
        });
        let mut published = [fallback; 9];
        let start = std::time::Instant::now();
        for (camera, safe) in published.iter_mut().zip(insets) {
            view.set_safe_area(safe);
            sim.view(&mut view, &settings);
            *camera = *view.camera().unwrap().0;
        }
        let elapsed = start.elapsed();
        assert!(published.iter().all(|cam| *cam != fallback));
        assert_eq!(published, expected);
        #[cfg(debug_assertions)]
        {
            sim.view(&mut view, &settings);
            let reads = view
                .looks()
                .changes(0)
                .find_map(|change| change.value::<FrameReads>().map(|(reads, _)| reads.0));
            assert_eq!(reads, Some(u64::from(n)));
        }
        eprintln!("{n} cold targets, opening and eight resizes, {elapsed:?}");
    }
}

#[test]
fn an_interrupted_director_blend_uses_the_current_safe_shift() {
    let mut sim = Sim::new::<Scene>(1, 0, Identity::default()).unwrap();
    let target = sim.world().query::<&Transform>().iter().next().unwrap().0;
    let rigs = [0.0, 4.0, 16.0].map(|x| {
        Box::new(Follow::new(target, Lens::orthographic(4.0)).offset(Vec3::X * x)) as Box<dyn Rig>
    });
    let mut rig =
        Director::new(Vec::from(rigs), |w| w.tick().0.min(2) as usize).blend(4, Curve::Linear);
    for _ in 0..3 {
        rig.step(&sim.world(), &at(&sim, 0.0));
        if sim.tick().0 < 2 {
            sim.step(1);
        }
    }
    let mut unchanged = rig.clone();
    let mut without_reframe = rig.clone();
    let resized = rig.reframe(&sim.world(), &at(&sim, 32.0)).unwrap();
    assert_eq!(
        resized.pose,
        unchanged
            .reframe(&sim.world(), &at(&sim, 0.0))
            .unwrap()
            .pose
    );
    assert_eq!(resized.lens.shift().x, 0.25);
    sim.step(1);
    let next = rig.step(&sim.world(), &at(&sim, 32.0));
    assert_eq!(
        next.camera.pose,
        unchanged.step(&sim.world(), &at(&sim, 0.0)).camera.pose
    );
    assert_eq!(next.camera.lens.shift().x, 0.25);
    assert_eq!(
        next.camera,
        without_reframe.step(&sim.world(), &at(&sim, 32.0)).camera
    );
    assert!(rig.is_blending());
}

#[test]
fn replacing_orbit_clearance_sweeps_again_without_lengthening_the_displayed_arm() {
    let mut sim = Sim::new::<Scene>(1, 0, Identity::default()).unwrap();
    let target = sim.world().query::<&Transform>().iter().next().unwrap().0;
    let wall = |_: &Read<'_>, from: Vec3, _: Vec3| if from.y > 0.0 { 0.2 } else { 1.0 };
    let mut orbit = Orbit::new::<Transform>(target, Lens::perspective(1.0, 0.1), |_| (0.0, 0.0))
        .distance_half_lives(8.0, 8.0)
        .clearance(wall);
    assert_eq!(
        orbit
            .step(&sim.world(), &at(&sim, 0.0))
            .camera
            .pose
            .translation
            .z,
        5.0
    );
    orbit = orbit.pivot_offset(Vec3::Y);
    assert_eq!(
        orbit
            .reframe(&sim.world(), &at(&sim, 0.0))
            .unwrap()
            .pose
            .translation
            .z,
        1.0
    );
    let calls = Arc::new(AtomicU32::new(0));
    let count = calls.clone();
    orbit = orbit.clearance(move |read: &Read<'_>, from, to| {
        count.fetch_add(1, Ordering::Relaxed);
        wall(read, from, to)
    });
    let mut next = orbit.clone();
    assert_eq!(
        orbit
            .reframe(&sim.world(), &at(&sim, 0.0))
            .unwrap()
            .pose
            .translation
            .z,
        1.0,
    );
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    sim.step(1);
    assert_eq!(
        next.step(&sim.world(), &at(&sim, 0.0))
            .camera
            .pose
            .translation
            .z,
        1.0,
    );
    assert_eq!(calls.load(Ordering::Relaxed), 2);
}

#[test]
fn attached_warm_frame_refits_edited_targets_at_the_same_tick() {
    let mut sim = Sim::new::<Scene>(2, 0, Identity::default()).unwrap();
    let settings = Settings::default();
    let mut view = View::new(ViewId(0), at(&sim, 0.0).size, 1.0);
    sim.view(&mut view, &settings);
    let before = *view.camera().unwrap().0;
    let tick = sim.tick();
    sim.edit(|world| {
        world
            .query::<&mut Transform>()
            .for_each(|mut p| p.0.translation.x += 16.0);
    });
    view.set_safe_area(Insets {
        left: 32.0,
        ..Insets::default()
    });
    sim.view(&mut view, &settings);
    let camera = *view.camera().unwrap().0;
    assert_eq!(sim.tick(), tick);
    let cold = Frame::new::<Transform>(Lens::orthographic(4.0))
        .step(&sim.world(), &at(&sim, 32.0))
        .camera;
    assert_eq!(camera, cold);
    assert_eq!(
        camera.pose.translation,
        before.pose.translation + Vec3::X * 16.0
    );
}

#[test]
fn an_attached_orbit_reframes_same_tick_wall_edits_at_the_same_geometry() {
    struct Wall;
    impl Game for Wall {
        type Args = ();
        fn registration() -> Registration {
            Registration::new()
        }
        fn setup(world: &mut World, _: &()) {
            Scene::setup(world, &2);
        }
        fn tick(_: &mut World, _: &Input, _: &()) {}
        fn view(read: &Read, view: &mut ViewTick) {
            let mut query = read.query::<&Transform>();
            let mut rows = query.iter().map(|(e, _)| e);
            let target = rows.next().unwrap();
            let wall = rows.next().unwrap();
            view.rig(|| {
                Orbit::new::<Transform>(target, Lens::perspective(1.0, 0.1), |_| (0.0, 0.0))
                    .clearance(move |w: &Read<'_>, _: Vec3, _: Vec3| {
                        if w.get::<Transform>(wall).unwrap().0.translation.x == 0.0 {
                            0.2
                        } else {
                            1.0
                        }
                    })
            });
        }
    }
    let mut sim = Sim::new::<Wall>((), 0, Identity::default()).unwrap();
    let settings = Settings::default();
    let mut view = View::new(ViewId(0), at(&sim, 0.0).size, 1.0);
    sim.view(&mut view, &settings);
    assert_eq!(view.camera().unwrap().0.pose.translation, Vec3::Z * 5.0);
    let tick = sim.tick();
    let wall = sim.world().query::<&Transform>().iter().last().unwrap().0;
    sim.edit(|world| world.require_mut::<Transform>(wall).0.translation.x = 0.0);
    sim.view(&mut view, &settings);
    assert_eq!(sim.tick(), tick);
    assert_eq!(view.camera().unwrap().0.pose.translation, Vec3::Z);
}

#[test]
fn frame_keeps_the_resized_shot_when_its_last_target_disappears() {
    let mut sim = Sim::new::<Scene>(1, 0, Identity::default()).unwrap();
    let target = sim.world().query::<&Transform>().iter().next().unwrap().0;
    let mut frame = Frame::new::<Transform>(Lens::orthographic(4.0));
    let initial = frame.step(&sim.world(), &at(&sim, 0.0)).camera;
    let resized = frame.reframe(&sim.world(), &at(&sim, 32.0)).unwrap();
    assert_ne!(resized, initial);
    sim.edit(|world| assert!(world.despawn(target)));
    assert!(frame.reframe(&sim.world(), &at(&sim, 32.0)).is_none());
    sim.step(1);
    assert_eq!(frame.step(&sim.world(), &at(&sim, 32.0)).camera, resized);
}

#[test]
fn orbit_holds_the_reframed_arm_after_losing_its_pivot() {
    let mut sim = Sim::new::<Scene>(1, 0, Identity::default()).unwrap();
    let target = sim.world().query::<&Transform>().iter().next().unwrap().0;
    let mut orbit = Orbit::new::<Transform>(target, Lens::perspective(1.0, 0.1), |_| (0.0, 0.0))
        .clearance(|_: &Read<'_>, from: Vec3, _: Vec3| if from.y > 0.0 { 0.2 } else { 1.0 });
    assert_eq!(
        orbit
            .step(&sim.world(), &at(&sim, 0.0))
            .camera
            .pose
            .translation
            .z,
        5.0
    );
    orbit = orbit.pivot_offset(Vec3::Y);
    let resized = orbit.reframe(&sim.world(), &at(&sim, 32.0)).unwrap();
    assert_eq!(resized.pose.translation.z, 1.0);
    sim.edit(|world| assert!(world.despawn(target)));
    assert_eq!(orbit.reframe(&sim.world(), &at(&sim, 32.0)), Some(resized));
    sim.step(1);
    assert_eq!(orbit.step(&sim.world(), &at(&sim, 32.0)).camera, resized);
}

#[test]
fn reduced_motion_removes_active_shake_on_a_paused_tick() {
    #[derive(Clone, Copy, Default, exact_game_core::Data)]
    struct Args {
        paused: bool,
    }
    struct Shaking;
    impl Game for Shaking {
        type Args = Args;
        fn registration() -> Registration {
            Registration::new().pause("paused")
        }
        fn setup(world: &mut World, _: &Args) {
            Scene::setup(world, &1);
        }
        fn tick(_: &mut World, _: &Input, _: &Args) {}
        fn view(read: &Read, view: &mut ViewTick) {
            let target = read.query::<&Transform>().iter().next().unwrap().0;
            view.rig(|| Shake::new::<Transform>(OptionalProjection, target, |_| 1.0, 17));
        }
    }
    let sim = Sim::new::<Shaking>(Args { paused: true }, 0, Identity::default()).unwrap();
    assert!(sim.is_paused());
    let tick = at(&sim, 0.0);
    let mut view = View::new(ViewId(0), tick.size, 1.0);
    let base = OptionalProjection.step(&sim.world(), &tick).camera;
    sim.view(&mut view, &Settings::default());
    let shaken = *view.camera().unwrap().0;
    assert_ne!(shaken, base);
    sim.view(
        &mut view,
        &Settings {
            reduced_motion: true,
            ..Settings::default()
        },
    );
    assert_eq!(view.camera().unwrap().0, &base);
    sim.view(&mut view, &Settings::default());
    assert_eq!(view.camera().unwrap().0, &shaken);
    assert_eq!(sim.tick(), tick.tick);
}

#[test]
fn a_cloned_frame_samples_the_world_it_is_given() {
    struct Placed;
    impl Game for Placed {
        type Args = u32;
        fn registration() -> Registration {
            Registration::new()
        }
        fn setup(w: &mut World, x: &u32) {
            w.spawn(Transform(Pose {
                translation: Vec3::new(*x as f32, 0.0, 0.0),
                ..Pose::IDENTITY
            }));
        }
        fn tick(_: &mut World, _: &Input, _: &u32) {}
    }
    let [a, b] = [0, 8].map(|x| Sim::new::<Placed>(x, 0, Identity::default()).unwrap());
    let (in_a, in_b) = (a.world(), b.world());
    assert_eq!(
        (in_a.tick(), in_a.revision()),
        (in_b.tick(), in_b.revision())
    );
    let lens = Lens::orthographic(4.0);
    let cold = |left| {
        Frame::new::<Transform>(lens)
            .step(&in_b, &at(&b, left))
            .camera
    };
    let mut frame = Frame::new::<Transform>(lens);
    assert_ne!(frame.step(&in_a, &at(&a, 0.0)).camera, cold(0.0));
    assert_eq!(frame.clone().step(&in_b, &at(&b, 0.0)).camera, cold(0.0));
    assert_eq!(
        frame.clone().reframe(&in_b, &at(&b, 32.0)),
        Some(cold(32.0))
    );
    let boxed: Box<dyn Rig> = Box::new(frame);
    assert_eq!(boxed.clone().step(&in_b, &at(&b, 0.0)).camera, cold(0.0));
}

#[test]
fn projected_wrappers_report_the_motion_of_the_rig_they_project() {
    let sim = Sim::new::<Scene>(1, 0, Identity::default()).unwrap();
    let w = sim.world();
    let target = w.query::<&Transform>().iter().next().unwrap().0;
    let shake = || Shake::new::<Transform>(OptionalProjection, target, |_| 1.0, 17);
    let open = at(&sim, 20.0);
    let still = Shot::new(
        Camera::new(Pose::IDENTITY, Lens::orthographic(4.0)),
        false,
        false,
    );

    // A shaking child that has not stepped projects its motion.
    assert!(Blend::of(shake()).reframe_shot(&w, &open, still).moving);

    // A director stepped only while collapsed reopens with its chosen rig's motion.
    let mut director = Director::new(vec![Box::new(OptionalProjection), Box::new(shake())], |_| 1);
    let collapsed = director.step(&w, &at(&sim, 128.0));
    assert!(!collapsed.moving);
    let reopened = director.reframe_shot(&w, &open, collapsed);
    assert_eq!(Some(reopened.camera), shake().reframe(&w, &open));
    assert!(reopened.moving, "a reopened director shows a shaking rig");

    // A blend started from a resting shot moves until it ends.
    let mut blend = Blend::of(OptionalProjection);
    let rest = blend.step(&w, &at(&sim, 0.0));
    assert!(!rest.moving);
    blend.blend_to(OptionalProjection, 4, Curve::Linear);
    assert!(blend.reframe_shot(&w, &open, rest).moving);
}

#[test]
fn wrappers_hold_their_reframed_camera_when_the_view_collapses() {
    let sim = Sim::new::<Scene>(1, 0, Identity::default()).unwrap();
    let target = sim.world().query::<&Transform>().iter().next().unwrap().0;
    let follow = |x: f32| Follow::new(target, Lens::orthographic(4.0)).offset(Vec3::X * x);
    let rigs: [Box<dyn Rig>; 4] = [
        Box::new(Shake::new::<Transform>(follow(0.0), target, |_| 0.0, 17)),
        Box::new(Blend::of(follow(0.0))),
        Box::new(Blend::between(follow(0.0), follow(4.0), 4, Curve::Linear)),
        Box::new(Director::new(vec![Box::new(follow(0.0))], |_| 0)),
    ];
    for (n, rig) in rigs.into_iter().enumerate() {
        for through_shot in [false, true] {
            let mut rig = rig.clone();
            let w = sim.world();
            let stepped = rig.step(&w, &at(&sim, 0.0));
            let reframed = if through_shot {
                rig.reframe_shot(&w, &at(&sim, 32.0), stepped).camera
            } else {
                rig.reframe(&w, &at(&sim, 32.0)).unwrap()
            };
            assert_ne!(reframed, stepped.camera);
            let held = rig.step(&w, &at(&sim, 128.0)).camera;
            assert_eq!(held, reframed, "rig {n}, through shot {through_shot}");
        }
    }
}

#[test]
fn an_interrupted_reframed_blend_holds_the_reframed_camera() {
    let mut sim = Sim::new::<Scene>(1, 0, Identity::default()).unwrap();
    let target = sim.world().query::<&Transform>().iter().next().unwrap().0;
    let follow = |x: f32| Follow::new(target, Lens::orthographic(4.0)).offset(Vec3::X * x);
    let mut blend = Blend::between(follow(0.0), follow(4.0), 4, Curve::Linear);
    blend.step(&sim.world(), &at(&sim, 0.0));
    sim.step(1);
    blend.step(&sim.world(), &at(&sim, 0.0));
    let w = sim.world();
    let reframed = blend.reframe(&w, &at(&sim, 32.0)).unwrap();
    blend.blend_to(follow(16.0), 4, Curve::Linear);
    assert_eq!(blend.reframe(&w, &at(&sim, 32.0)), Some(reframed));
    assert_eq!(blend.step(&w, &at(&sim, 128.0)).camera, reframed);
}

#[test]
fn shortening_a_settled_orbit_moves_from_the_displayed_arm() {
    let mut sim = Sim::new::<Scene>(1, 0, Identity::default()).unwrap();
    let target = sim.world().query::<&Transform>().iter().next().unwrap().0;
    let mut orbit = Orbit::new::<Transform>(target, Lens::perspective(1.0, 0.1), |_| (0.0, 0.0))
        .distance(10.0)
        .distance_half_lives(8.0, 8.0);
    let settled = orbit.step(&sim.world(), &at(&sim, 0.0));
    assert!(!settled.moving);
    assert_eq!(settled.camera.pose.translation, Vec3::Z * 10.0);
    orbit = orbit.distance(6.0);
    for left in [0.0, 32.0, 0.0] {
        let shot = orbit.reframe_shot(&sim.world(), &at(&sim, left), settled);
        assert_eq!(shot.camera.pose, settled.camera.pose, "the displayed arm");
        assert!(
            shot.moving,
            "a shortened orbit moves toward its new arm (left {left})"
        );
    }
    sim.step(1);
    let next = orbit.step(&sim.world(), &at(&sim, 0.0));
    let arm = (next.camera.pose.translation - Vec3::X).length();
    assert!(next.moving && arm > 6.0 && arm < 10.0, "arm {arm}");
}

/// Two points whose framing shot moves every tick under a half-life.
struct Drifting;
impl Game for Drifting {
    type Args = u32;
    fn registration() -> Registration {
        Registration::new()
    }
    fn setup(w: &mut World, points: &u32) {
        Scene::setup(w, points);
    }
    fn tick(w: &mut World, input: &Input, points: &u32) {
        Scene::tick(w, input, points);
    }
    fn view(_: &Read, view: &mut ViewTick) {
        view.rig(|| Frame::new::<Transform>(Lens::orthographic(4.0)).half_life(8.0));
    }
}

fn despawn_every_target(sim: &mut Sim) {
    let targets = sim
        .world()
        .query::<&Transform>()
        .iter()
        .map(|(e, _)| e)
        .collect::<Vec<_>>();
    sim.edit(|world| {
        for target in targets {
            assert!(world.despawn(target));
        }
    });
}

#[test]
fn a_moving_frame_rests_on_its_shown_camera_when_its_last_target_disappears() {
    let mut sim = Sim::new::<Scene>(2, 0, Identity::default()).unwrap();
    let mut frame = Frame::new::<Transform>(Lens::orthographic(4.0)).half_life(8.0);
    frame.step(&sim.world(), &at(&sim, 0.0));
    sim.step(1);
    let moving = frame.step(&sim.world(), &at(&sim, 0.0));
    assert!(moving.moving);
    let resized = frame.reframe_shot(&sim.world(), &at(&sim, 32.0), moving);
    assert!(resized.moving, "the lag still eases toward the goal");
    despawn_every_target(&mut sim);
    for (left, shown) in [(32.0, resized), (0.0, moving)] {
        let shot = frame.reframe_shot(&sim.world(), &at(&sim, left), shown);
        assert_eq!(shot.camera, shown.camera, "holds the shown camera");
        assert!(!shot.moving, "an empty frame rests (left {left})");
    }

    let settings = Settings::default();
    let mut sim = Sim::new::<Drifting>(2, 0, Identity::default()).unwrap();
    let mut view = View::new(ViewId(0), at(&sim, 0.0).size, 1.0);
    sim.view(&mut view, &settings);
    sim.step(1);
    sim.view(&mut view, &settings);
    assert!(view.rig_moving());
    let shown = *view.camera().unwrap().0;
    despawn_every_target(&mut sim);
    sim.view(&mut view, &settings);
    assert_eq!(*view.camera().unwrap().0, shown);
    assert!(
        !view.rig_moving(),
        "a view whose frame lost every target asks for no further frame"
    );
}

/// A point at the origin and a marker at `x`, which a shake reads as trauma
/// `1 - x` and an orbit's clearance reads as a wall at `x == 0`.
struct Spot;
impl Game for Spot {
    type Args = u32;
    fn registration() -> Registration {
        Registration::new()
    }
    fn setup(w: &mut World, x: &u32) {
        w.spawn(Transform(Pose::IDENTITY));
        w.spawn(Transform(Pose {
            translation: Vec3::new(*x as f32, 0.0, 0.0),
            ..Pose::IDENTITY
        }));
    }
    fn tick(_: &mut World, _: &Input, _: &u32) {}
}

#[test]
fn a_rig_given_another_world_at_an_equal_tick_and_revision_reads_that_world() {
    let [a, b] = [0, 8].map(|x| Sim::new::<Spot>(x, 0, Identity::default()).unwrap());
    let (in_a, in_b) = (a.world(), b.world());
    assert_eq!(
        (in_a.tick(), in_a.revision()),
        (in_b.tick(), in_b.revision())
    );
    let lens = Lens::orthographic(4.0);
    let cold = |left| {
        Frame::new::<Transform>(lens)
            .step(&in_b, &at(&b, left))
            .camera
    };
    let stepped_in_a = || {
        let mut frame = Frame::new::<Transform>(lens);
        assert_ne!(frame.step(&in_a, &at(&a, 0.0)).camera, cold(0.0));
        frame
    };
    assert_eq!(
        stepped_in_a().reframe(&in_b, &at(&b, 32.0)),
        Some(cold(32.0)),
        "frame reframe"
    );
    assert_eq!(
        stepped_in_a().step(&in_b, &at(&b, 0.0)).camera,
        cold(0.0),
        "frame step"
    );

    let mut rows = in_a.query::<&Transform>();
    let mut rows = rows.iter().map(|(e, _)| e);
    let (target, marker) = (rows.next().unwrap(), rows.next().unwrap());
    let trauma = |p: &Transform| 1.0 - p.0.translation.x;
    let base = OptionalProjection.step(&in_b, &at(&b, 0.0)).camera;
    let shaking = || Shake::new::<Transform>(OptionalProjection, marker, trauma, 17);
    let mut shake = shaking();
    let shaken = shake.step(&in_a, &at(&a, 0.0));
    assert!(shaken.moving && shaken.camera != base);
    let shot = shake.reframe_shot(&in_b, &at(&b, 32.0), shaken);
    assert_eq!((shot.camera, shot.moving), (base, false), "shake resized");
    let mut shake = shaking();
    shake.step(&in_a, &at(&a, 0.0));
    assert_eq!(
        shake.reframe(&in_b, &at(&b, 0.0)),
        Some(base),
        "shake at the stepped geometry"
    );

    let mut orbit = Orbit::new::<Transform>(target, Lens::perspective(1.0, 0.1), |_| (0.0, 0.0))
        .distance_half_lives(8.0, 8.0)
        .clearance(move |w: &Read<'_>, _: Vec3, _: Vec3| {
            match w.get::<Transform>(marker).unwrap().0.translation.x {
                0.0 => 0.2,
                _ => 1.0,
            }
        });
    let walled = orbit.step(&in_a, &at(&a, 0.0));
    assert_eq!(walled.camera.pose.translation, Vec3::Z);
    let shot = orbit.reframe_shot(&in_b, &at(&b, 0.0), walled);
    assert_eq!(shot.camera.pose, walled.camera.pose, "orbit keeps its arm");
    assert!(
        shot.moving,
        "orbit recovers toward the clear arm of world B"
    );
}
