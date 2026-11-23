//! Built-in rigs run through the core's attached-view advance.
use exact_game_camera::{Director, Follow, Rig, RigTick, Shot};
use exact_game_core::math::{Pose, Vec3};
use exact_game_core::*;

#[derive(Clone, Copy, Default, Data)]
struct Choice(bool);
components! { resources: [Choice], }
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
