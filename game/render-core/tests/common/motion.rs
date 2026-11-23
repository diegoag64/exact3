//! The same sprite yard with pose-dependent ordering and sparse continuous motion.
use super::*;
pub struct Motion;
impl Game for Motion {
    type Args = u32;
    fn registration() -> Registration {
        Stage::registration()
    }
    fn setup(w: &mut World, n: &u32) {
        Stage::setup(w, n);
    }
    fn tick(w: &mut World, input: &Input, n: &u32) {
        Stage::tick(w, input, n);
    }
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Actor>(w, |_, actor, out| {
            out.look(
                Sprite::cell(4, Vec2::splat(0.5))
                    .tint(GREY)
                    .layer(actor.layer as i16)
                    .order(exact_game_2d::Order::Y),
            );
        });
    }
    fn view(w: &Read, v: &mut ViewTick) {
        Stage::view(w, v);
    }
}
pub fn scene(n: u32, y_order: bool, y_motion: bool) -> Sim {
    let mut sim = if y_order {
        Sim::new::<Motion>(n, 1, Identity::default()).unwrap()
    } else {
        stage(n)
    };
    for i in (0..n).step_by(100) {
        direct(&mut sim, i, |actor| {
            actor.step = if y_motion {
                Vec3::new(0., 0.001, 0.)
            } else {
                Vec3::new(0.001, 0., 0.)
            };
            actor.until = u64::MAX;
        });
    }
    sim
}
