use exact_game_core::*;
use std::panic::{catch_unwind, AssertUnwindSafe};

fn camera(x: f32) -> Camera {
    let mut pose = math::Pose::IDENTITY;
    pose.translation.x = x;
    Camera::new(pose, Lens::orthographic(10.))
}
#[derive(Clone, Default)]
struct Counter(u32, std::sync::Arc<std::sync::atomic::AtomicU32>);
impl Rig for Counter {
    fn step(&mut self, _: &Read, _: &RigTick) -> Shot {
        self.0 += 1;
        self.1.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Shot::new(camera(self.0 as f32), false, true)
    }
    fn cut(&mut self) {
        self.0 = 0;
    }
    fn clone_rig(&self) -> Box<dyn Rig> {
        Box::new(self.clone())
    }
}
struct Scene;
impl Game for Scene {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn view(_: &Read, v: &mut ViewTick) {
        v.anchor("ready").expect("supply the ready anchor");
        if v.size_points().width < 300. {
            v.rig(Counter::default);
        } else {
            v.clear_rig();
        }
        if v.size_points().width < 100. {
            v.camera(camera(9.));
        }
    }
}
fn view() -> View {
    View::new(
        ViewId(0),
        Size {
            width: 50.,
            height: 50.,
        },
        1.,
    )
}
fn hand_camera(seed: impl Fn(&mut View)) {
    let mut sim = Sim::new::<Scene>((), 0, Identity::default()).unwrap();
    let mut v = view().with_anchor("ready", Rect::default());
    seed(&mut v);
    sim.view(&mut v, &Settings::default());
    assert_eq!(*v.camera().unwrap().0, camera(9.));
    v.resize(
        Size {
            width: 200.,
            height: 50.,
        },
        1.,
    );
    sim.view(&mut v, &Settings::default());
    assert_eq!(
        *v.camera().unwrap().0,
        camera(1.),
        "hand camera applies to this run"
    );
    sim.view(&mut v, &Settings::default());
    assert_eq!(
        *v.camera().unwrap().0,
        camera(1.),
        "same tick does not step the rig twice"
    );
    sim.step(1);
    sim.view(&mut v, &Settings::default());
    assert_eq!(*v.camera().unwrap().0, camera(2.));
    v.resize(
        Size {
            width: 300.,
            height: 50.,
        },
        1.,
    );
    sim.view(&mut v, &Settings::default());
    assert!(v.camera().is_none(), "removing the rig clears its shot");
}
fn initialization(route: u8, seed: impl Fn(&mut View)) {
    let mut sim = Sim::new::<Scene>((), 0, Identity::default()).unwrap();
    let mut v = view();
    seed(&mut v);
    let run = |sim: &mut Sim, v: &mut View| match route {
        0 => sim.prepare_view(v, &Settings::default()),
        1 => {
            sim.advance_views(&mut [v], 0, &Settings::default(), &mut |_, _| {});
        }
        _ => {
            sim.view(v, &Settings::default());
        }
    };
    assert!(catch_unwind(AssertUnwindSafe(|| run(&mut sim, &mut v))).is_err());
    v = v.with_anchor("ready", Rect::default());
    run(&mut sim, &mut v);
    assert_eq!(
        v.camera().map(|(c, _)| *c),
        Some(camera(if route == 1 { 1. } else { 9. })),
        "retry completes initialization"
    );
}

#[test]
fn omitted_hand_camera_uses_the_same_ticks_rig_shot() {
    hand_camera(|_| {});
}
#[test]
fn initialization_retries_after_a_view_panic() {
    for route in 0..3 {
        initialization(route, |_| {});
    }
}

#[derive(Clone, Debug)]
struct Overlay(
    std::rc::Rc<std::cell::Cell<bool>>,
    std::sync::Arc<std::sync::atomic::AtomicU32>,
);
impl PartialEq for Overlay {
    fn eq(&self, other: &Self) -> bool {
        assert!(
            !self.0.replace(false) && !other.0.replace(false),
            "interrupt overlay comparison"
        );
        true
    }
}
components! { looks: [Overlay], }
struct OverlayScene;
impl Game for OverlayScene {
    type Args = ();
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn view(_: &Read, v: &mut ViewTick) {
        let steps = v.rig(Counter::default).1.clone();
        v.instance("overlay")
            .look(Overlay(std::rc::Rc::default(), steps));
    }
}
fn overlay_retry(seed: impl Fn(&mut View)) {
    let mut sim = Sim::new::<OverlayScene>((), 0, Identity::default()).unwrap();
    let mut v = view();
    seed(&mut v);
    sim.view(&mut v, &Settings::default());
    assert_eq!(*v.camera().unwrap().0, camera(1.));
    v.looks()
        .instances::<Overlay>()
        .next()
        .unwrap()
        .1
         .0
        .set(true);
    sim.step(1);
    assert!(catch_unwind(AssertUnwindSafe(|| sim.view(&mut v, &Settings::default()))).is_err());
    assert_eq!(*v.camera().unwrap().0, camera(2.));
    sim.view(&mut v, &Settings::default());
    assert_eq!(
        *v.camera().unwrap().0,
        camera(2.),
        "retry keeps the completed shot"
    );
    assert_eq!(
        v.looks()
            .instances::<Overlay>()
            .next()
            .unwrap()
            .1
             .1
            .load(std::sync::atomic::Ordering::Relaxed),
        2,
        "one step this tick"
    );
}
#[test]
fn overlay_retry_keeps_the_completed_rig_step() {
    overlay_retry(|_| {});
}
