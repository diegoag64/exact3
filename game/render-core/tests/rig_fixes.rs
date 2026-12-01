use crate::common;
use common::*;
use exact_game_core::math::Pose;
use exact_game_core::*;
#[derive(Clone, Default)]
struct Count(u64);
impl Rig for Count {
    fn step(&mut self, _: &Read, _: &RigTick) -> Shot {
        self.0 += 1;
        let mut pose = Pose::IDENTITY;
        pose.translation.x = self.0 as f32;
        Shot::new(Camera::new(pose, Lens::orthographic(10.)), false, false)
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
        v.rig(Count::default);
    }
}
#[test]
fn fresh_and_late_renderer_views_step_every_tick() {
    for late in [false, true] {
        for batch in [1, 8] {
            let mut s = Sim::new::<Scene>((), 1, Identity::default()).unwrap();
            let mut r = renderer(None);
            let mut v = view(100, 100);
            if late {
                r.advance(&mut s, &mut [], 20, &Settings::default());
            }
            for _ in 0..8 / batch {
                r.advance(&mut s, &mut [&mut v], batch, &Settings::default());
            }
            assert_eq!(
                v.camera().unwrap().0.pose.translation.x,
                8.,
                "renderer attachment steps every tick"
            );
        }
    }
}
