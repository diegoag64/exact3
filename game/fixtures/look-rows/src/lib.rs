//! Two look row types and twelve keys, compared with the same picture's constants.
#![forbid(unsafe_code)]
use exact_game_2d::{Atlas, Sprite, Sprites};
use exact_game_core::{
    math::{Pose, Vec2, Vec3},
    *,
};
use exact_game_web::{Renderer, WebGame};

#[derive(Clone, Copy, Default, Data)]
pub struct Args {}
#[derive(Clone, Copy, Default, Data)]
pub struct Colour {
    #[hint(colour)]
    pub rgba: [u8; 4],
}
#[derive(Clone, Copy, Default, Data)]
pub struct Size {
    #[hint(0.0..=8.0, step = 0.1, group = "picture")]
    pub width: f32,
}
#[derive(Clone, Copy, Data)]
pub struct Body(pub u32);
components! { saved: [Body], }
const KEYS: [&str; 6] = ["one", "two", "three", "four", "five", "six"];
authored! { pub Listed { params: [], tables: [], looks: [Colour => &KEYS, Size => &KEYS] } }
pub struct Picture;
impl Game for Picture {
    type Args = Args;
    fn registration() -> Registration {
        Registration::new().list(list()).list(exact_game_2d::list())
    }
    fn look_bake() -> Result<Option<authoring::LookBake>, data::refusal::Fragment> {
        authoring::look_bake::<Self, Listed>()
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
            let key = KEYS[_body.0 as usize];
            let colour = out.look_row::<Colour>(key);
            let size = out.look_row::<Size>(key);
            out.look(Sprite::cell(0, Vec2::new(size.width, size.width)).tint(colour.rgba));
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
