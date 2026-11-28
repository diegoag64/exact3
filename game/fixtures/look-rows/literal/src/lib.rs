//! The literal picture used to measure the look-row reader.
#![forbid(unsafe_code)]
use exact_game_2d::{Atlas, Sprite, Sprites};
use exact_game_core::{
    math::{Pose, Vec2, Vec3},
    *,
};
use exact_game_web::{Renderer, WebGame};

#[derive(Clone, Copy, Default, Data)]
pub struct Args {}
#[derive(Clone, Copy, Data)]
pub struct Body(pub u32);
components! { saved: [Body], }
pub struct Picture;
impl Game for Picture {
    type Args = Args;
    fn registration() -> Registration {
        Registration::new().list(list()).list(exact_game_2d::list())
    }
    fn setup(w: &mut World, _: &Args) {
        for i in 0..6 {
            w.spawn((
                Body(i),
                Transform(Pose {
                    translation: Vec3::new(i as f32 * 1.5 - 3.75, 0.0, 0.0),
                    ..Pose::IDENTITY
                }),
            ));
        }
    }
    fn tick(_: &mut World, _: &Input, _: &Args) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Body>(w, |_, _body, out| {
            out.look(Sprite::cell(0, Vec2::new(1.0, 1.0)).tint([80, 180, 240, 255]));
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(12.0)));
    }
}
impl WebGame for Picture {
    fn producers(renderer: &mut Renderer) {
        renderer.add(Sprites::new(Atlas::flat(1, 1, &[[255; 4]])));
    }
    fn identity() -> Identity {
        Identity::default()
    }
}
