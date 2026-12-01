use crate::common;
use common::*;
use exact_game_core::math::{Pose, Vec2, Vec3};
use exact_game_core::*;
use exact_game_render_core::{RenderFault, ViewMath};

#[derive(Clone, Copy, Default, Data)]
struct Control {
    cut: bool,
    hand: bool,
}
components! { resources: [Control], }
#[derive(Clone)]
struct Pan;
impl Rig for Pan {
    fn step(&mut self, w: &Read, at: &RigTick) -> Shot {
        Shot::new(
            camera(at.tick.0 as f32),
            w.resource::<Control>().cut,
            at.tick.0 < 3,
        )
    }
    fn cut(&mut self) {}
    fn clone_rig(&self) -> Box<dyn Rig> {
        Box::new(self.clone())
    }
}
fn camera(x: f32) -> Camera {
    Camera::new(
        Pose {
            translation: Vec3::new(x, 0., 0.),
            ..Pose::IDENTITY
        },
        Lens::orthographic(16.),
    )
}
struct Scene;
impl Game for Scene {
    type Args = Control;
    fn registration() -> Registration {
        yard::Yard::registration().list(list())
    }
    fn setup(w: &mut World, a: &Control) {
        w.insert_resource(*a);
        w.spawn((
            yard::Prop {
                kind: 2,
                rgba: u32::MAX,
                degrees: 0.,
            },
            Transform(Pose::IDENTITY),
        ));
    }
    fn tick(_: &mut World, _: &Input, _: &Control) {}
    fn present(w: &Read, p: &mut Present, s: &Settings) {
        yard::Yard::present(w, p, s);
    }
    fn view(w: &Read, v: &mut ViewTick) {
        v.rig(|| Pan);
        if w.resource::<Control>().hand {
            v.camera(camera(w.tick().0 as f32));
            if w.resource::<Control>().cut {
                v.cut_camera();
            }
        }
    }
}
fn cuts(fault: Option<RenderFault>) {
    for hand in [false, true] {
        for cut in [false, true] {
            let mut s = Sim::new::<Scene>(Control { cut, hand }, 1, Identity::default()).unwrap();
            let mut v = view(256, 256);
            let mut r = renderer(fault);
            r.add(yard::Panes::default());
            r.advance(&mut s, &mut [&mut v], 2, &Settings::default());
            for phase in [0., 0.5, 1.] {
                let report = r.report(&s, &v, phase);
                let x = if cut { 2. } else { 1. + phase };
                assert!(
                    (report.seen[0].placed.rect[0] - (120. - 16. * x)).abs() < 0.001,
                    "cut camera interpolated"
                );
            }
        }
    }
}
#[test]
fn rig_and_hand_cuts_reach_every_report_phase() {
    cuts(None);
}
#[test]
fn shifted_projection_has_no_depth_parallax() {
    for lens in [Lens::orthographic(10.), Lens::perspective(1., 0.1)] {
        let a = ViewMath::of(&Camera::new(Pose::IDENTITY, lens), [800, 600]);
        let b = ViewMath::of(
            &Camera::new(Pose::IDENTITY, lens.with_shift(Vec2::new(0.2, -0.3))),
            [800, 600],
        );
        for z in [-10., -80.] {
            let p = Vec3::new(1., 2., z);
            let (a, b) = (a.project(p).unwrap(), b.project(p).unwrap());
            assert!((b[0] - a[0] - 80.).abs() < 0.0001);
            assert!((b[1] - a[1] - 90.).abs() < 0.0001);
        }
    }
}
#[test]
fn rig_motion_wakes_an_unchanged_world_until_settled() {
    let mut s = Sim::new::<Scene>(Control::default(), 1, Identity::default()).unwrap();
    let mut v = view(256, 256);
    let mut r = renderer(None);
    r.add(yard::Panes::default());
    for tick in 1..=3 {
        r.advance(&mut s, &mut [&mut v], 1, &Settings::default());
        r.frame(&s, &v, 1., target(0, 1));
        assert_eq!(r.wants_frame(&s, &v), tick < 3);
    }
}
