use exact_game_core::math::Pose;
use exact_game_core::*;

#[derive(Clone, Copy, Default, Data)]
struct Mode {
    rig: bool,
    hand: bool,
    cut: bool,
}
components! { resources: [Mode], }
#[derive(Clone, Default)]
struct Counter(u64);
impl Rig for Counter {
    fn step(&mut self, _: &Read, at: &RigTick) -> Shot {
        self.0 += 1;
        assert_eq!(at.safe.width, 100.);
        Shot::new(camera(self.0 as f32), false, true)
    }
    fn cut(&mut self) {
        self.0 = 0;
    }
    fn clone_rig(&self) -> Box<dyn Rig> {
        Box::new(self.clone())
    }
}
fn camera(x: f32) -> Camera {
    let mut pose = Pose::IDENTITY;
    pose.translation.x = x;
    Camera::new(pose, Lens::orthographic(10.))
}
struct Scene;
impl Game for Scene {
    type Args = Mode;
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(w: &mut World, m: &Mode) {
        w.insert_resource(*m);
    }
    fn tick(_: &mut World, _: &Input, _: &Mode) {}
    fn view(w: &Read, v: &mut ViewTick) {
        let m = w.resource::<Mode>();
        if m.rig {
            v.rig(Counter::default);
        } else {
            v.clear_rig();
        }
        if m.hand {
            v.camera(camera(90.));
        }
        if m.cut {
            v.cut_camera();
        }
    }
}
fn scene(mode: Mode) -> (Sim, View) {
    (
        Sim::new::<Scene>(mode, 1, Identity::default()).unwrap(),
        View::new(
            ViewId(0),
            Size {
                width: 100.,
                height: 100.,
            },
            1.,
        ),
    )
}
fn advance(sim: &mut Sim, view: &mut View, n: u64) {
    run_advance(sim, &mut [view], n, &mut |s, views| {
        for v in views {
            s.view(v, &Settings::default());
        }
    });
}
#[test]
fn every_tick_and_installation_survive_batching() {
    let mode = Mode {
        rig: true,
        ..Mode::default()
    };
    let (mut a, mut av) = scene(mode);
    let (mut b, mut bv) = scene(mode);
    advance(&mut a, &mut av, 0);
    advance(&mut b, &mut bv, 0);
    for _ in 0..8 {
        advance(&mut a, &mut av, 1);
    }
    advance(&mut b, &mut bv, 8);
    assert_eq!(av.camera().unwrap().0, &camera(9.));
    assert_eq!(av.camera(), bv.camera());
    b.view(&mut bv, &Settings::default());
    assert_eq!(bv.camera().unwrap().0, &camera(9.));
    assert_eq!(a.hash(), b.hash());
    assert_eq!(a.save(), b.save());
}
#[test]
fn camera_precedence_and_hidden_rig_steps() {
    for rig in [false, true] {
        for hand in [false, true] {
            let (mut s, mut v) = scene(Mode {
                rig,
                hand,
                cut: false,
            });
            advance(&mut s, &mut v, 0);
            advance(&mut s, &mut v, 8);
            assert_eq!(
                v.camera().map(|(c, _)| *c),
                if hand {
                    Some(camera(90.))
                } else if rig {
                    Some(camera(9.))
                } else {
                    None
                }
            );
            assert_eq!(v.rig_moving(), rig && !hand);
            if rig && hand {
                s.edit(|w| w.resource_mut::<Mode>().hand = false);
                advance(&mut s, &mut v, 1);
                assert_eq!(v.camera().unwrap().0, &camera(10.));
            }
        }
    }
}
#[test]
fn fallback_steps_views_the_callback_does_not_read() {
    let (mut s, mut v) = scene(Mode {
        rig: true,
        ..Mode::default()
    });
    advance(&mut s, &mut v, 0);
    run_advance(&mut s, &mut [&mut v], 8, &mut |_, _| {});
    assert_eq!(v.camera().unwrap().0, &camera(9.));
}
#[test]
fn kept_rig_restores_type_and_last_tick() {
    let (mut s, mut v) = scene(Mode {
        rig: true,
        ..Mode::default()
    });
    advance(&mut s, &mut v, 0);
    s.hold_confirmation();
    advance(&mut s, &mut v, 100);
    let world = s.checkpoint();
    let kept = v.keep();
    advance(&mut s, &mut v, 8);
    let expected = *v.camera().unwrap().0;
    s.restore(&world).unwrap();
    v.put_back(&s, kept.clone()).unwrap();
    s.view(&mut v, &Settings::default());
    assert_eq!(v.camera().unwrap().0, &camera(101.));
    advance(&mut s, &mut v, 8);
    assert_eq!(*v.camera().unwrap().0, expected);
    let bytes = s.save();
    s = Sim::load::<Scene>(&bytes).unwrap();
    advance(&mut s, &mut v, 0);
    assert_eq!(v.camera().unwrap().0, &camera(1.));
    assert!(v.camera().unwrap().1.is_none());
}

fn run_advance(s: &mut Sim, views: &mut [&mut View], n: u64, each: &mut dyn FnMut(&Sim, &mut [&mut View])) {
    if TAPED {
        s.advance_around(views, n, &Settings::default(), each, &mut |_, _| true);
    } else {
        s.advance_views(views, n, &Settings::default(), each);
    }
}
