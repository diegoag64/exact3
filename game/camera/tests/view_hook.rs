//! Built-in rigs run through the core's attached-view advance.
use exact_game_camera::{Director, Follow, Orbit, Rig, RigTick, Shot};
use exact_game_core::math::{Pose, Vec3};
use exact_game_core::*;

#[derive(Clone, Copy, Default, Data)]
struct Choice(bool);
components! { resources: [Choice, Wall], }
struct Scene;
impl Game for Scene {
    type Args = Choice;
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(w: &mut World, a: &Choice) {
        w.insert_resource(*a);
        w.spawn((Transform(Pose::IDENTITY),));
    }
    fn tick(w: &mut World, _: &Input, _: &Choice) {
        for (_, mut t) in w.query::<&mut Transform>().iter() {
            t.0.translation.x = 10.;
        }
    }
    fn view(w: &Read, v: &mut ViewTick) {
        let target = w.query::<&WorldPose>().iter().next().unwrap().0;
        if w.resource::<Choice>().0 {
            v.rig(|| Watch {
                director: Director::new(vec![Box::new(Fixed(1.)), Box::new(Fixed(2.))], |w| {
                    usize::from(w.tick().0 >= 3)
                })
                .cut_on_switch(),
                switched: 0,
            });
        } else {
            v.rig(|| Follow::new(target, Lens::orthographic(20.)).half_life(4.));
        }
    }
}
#[derive(Clone)]
struct Fixed(f32);
impl Rig for Fixed {
    fn step(&mut self, _: &Read, _: &RigTick) -> Shot {
        Shot::new(
            Camera::new(
                Pose {
                    translation: Vec3::new(self.0, 0., 0.),
                    ..Pose::IDENTITY
                },
                Lens::orthographic(20.),
            ),
            false,
            false,
        )
    }
    fn cut(&mut self) {}
    fn clone_rig(&self) -> Box<dyn Rig> {
        Box::new(self.clone())
    }
}
#[derive(Clone)]
struct Watch {
    director: Director,
    switched: u64,
}
impl Rig for Watch {
    fn step(&mut self, w: &Read, at: &RigTick) -> Shot {
        let mut shot = self.director.step(w, at);
        if at.tick.0 > 0 && shot.cut {
            self.switched = at.tick.0;
        }
        shot.camera.pose.translation.y = self.switched as f32;
        shot
    }
    fn cut(&mut self) {
        self.director.cut();
        self.switched = 0;
    }
    fn clone_rig(&self) -> Box<dyn Rig> {
        Box::new(self.clone())
    }
}
fn scene(director: bool) -> (Sim, View) {
    (
        Sim::new::<Scene>(Choice(director), 1, Identity::default()).unwrap(),
        View::new(
            ViewId(0),
            Size {
                width: 800.,
                height: 600.,
            },
            1.,
        ),
    )
}
fn advance(s: &mut Sim, v: &mut View, n: u64) {
    s.advance_views(&mut [v], n, &Settings::default(), &mut |s, views| {
        for v in views {
            s.view(v, &Settings::default());
        }
    });
}
#[test]
fn follow_and_director_are_independent_of_batching() {
    for director in [false, true] {
        let (mut a, mut av) = scene(director);
        let (mut b, mut bv) = scene(director);
        for _ in 0..8 {
            advance(&mut a, &mut av, 1);
        }
        advance(&mut b, &mut bv, 8);
        assert_eq!(av.camera(), bv.camera());
        if director {
            assert_eq!(av.camera().unwrap().0.pose.translation.y, 3.);
        }
    }
}
#[test]
fn follow_rests_on_the_formula_tick() {
    let (mut s, mut v) = scene(false);
    advance(&mut s, &mut v, 0);
    // ceil(4 * log2(10 / 0.001)) = 54.
    for tick in 1..=55 {
        advance(&mut s, &mut v, 1);
        assert_eq!(v.rig_moving(), tick < 54, "tick {tick}");
    }
}
#[test]
fn a_fork_and_an_opened_checkpoint_cut_a_retained_view() {
    let (mut s, mut v) = scene(false);
    advance(&mut s, &mut v, 0);
    advance(&mut s, &mut v, 8);
    let kept = v.keep();
    let checkpoint = s.checkpoint();
    let fork = s.fork(ForkBudget { ticks: 8, bytes: 0 }).unwrap();
    for mut other in [fork, checkpoint.open()] {
        v.put_back(&s, kept.clone()).unwrap();
        advance(&mut other, &mut v, 0);
        assert!(v.camera().unwrap().1.is_none());
        assert_eq!(v.camera().unwrap().0.pose.translation.x, 10.);
    }
}

#[derive(Clone, Copy, Data)]
struct Wall(bool);

#[derive(Clone, Copy, Default, Data)]
struct Paused {
    paused: bool,
}

struct Projected;
impl Game for Projected {
    type Args = Paused;
    fn registration() -> Registration {
        Registration::new().list(list()).pause("paused")
    }
    fn setup(w: &mut World, _: &Paused) {
        w.insert_resource(Wall(false));
        w.spawn((Transform(Pose::IDENTITY),));
    }
    fn tick(_: &mut World, _: &Input, _: &Paused) {}
    fn view(w: &Read, v: &mut ViewTick) {
        let target = w.query::<&WorldPose>().iter().next().unwrap().0;
        let lens = Lens::orthographic(20.0);
        v.rig(|| {
            Orbit::new(target, lens, |_: &Transform| (0.0, 0.0))
                .distance(5.0)
                .distance_half_lives(0.0, 1.0)
                .clearance(|w: &Read, _, _| if w.resource::<Wall>().0 { 0.2 } else { 1.0 })
        });
    }
}

#[test]
fn a_paused_orbit_recovers_its_arm_only_on_a_step() {
    let settings = Settings::default();
    let mut s = Sim::new::<Projected>(Paused { paused: true }, 1, Identity::default()).unwrap();
    let (_, mut v) = scene(false);
    s.view(&mut v, &settings);
    let arm = |v: &View| v.camera().unwrap().0.pose.translation.z;
    assert_eq!(arm(&v), 5.0);
    for wall in [true, false] {
        s.edit(|w| w.resource_mut::<Wall>().0 = wall);
        s.view(&mut v, &settings);
        assert_eq!(arm(&v), 1.0, "paused arm with wall={wall}");
        assert_eq!(s.tick(), Tick(0));
        // The renderer reads this flag for the view: a held arm short of its
        // goal wants frames until a step recovers it.
        assert_eq!(v.rig_moving(), !wall, "pending recovery with wall={wall}");
    }
    s.set_args(Paused { paused: false });
    advance(&mut s, &mut v, 1);
    assert_eq!(s.tick(), Tick(1));
    assert_eq!(arm(&v), 3.0);
    assert!(v.rig_moving());
}

#[test]
fn a_missing_follow_target_keeps_the_reframed_camera() {
    let (mut s, v) = scene(false);
    let target = s.world().query::<&WorldPose>().iter().next().unwrap().0;
    let mut rig = Follow::new(target, Lens::orthographic(20.0));
    let at = |tick, width| {
        RigTick::new(
            Tick(tick),
            Size {
                width,
                height: 100.0,
            },
            Rect {
                width,
                height: 100.0,
                ..Rect::default()
            },
            Settings::default(),
        )
    };
    assert_eq!(
        rig.step(&s.world(), &at(0, v.size_pixels()[0] as f32))
            .camera
            .pose
            .translation
            .x,
        0.0
    );
    rig = rig.offset(Vec3::X * 3.0);
    let displayed = rig.reframe(&s.world(), &at(0, 200.0)).unwrap();
    assert_eq!(displayed.pose.translation.x, 3.0);
    assert!(s.edit(|w| w.despawn(target)));
    assert_eq!(rig.step(&s.world(), &at(1, 200.0)).camera, displayed);
}
