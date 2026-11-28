//! A presentation refusal read through the real Wasm session and panic receipt.
use exact_game_core::*;
use exact_game_look_rows_fixture::{Colour, Picture};
use exact_game_web::{Renderer, WebGame};
struct Undeclared;
impl Game for Undeclared {
    type Args = ();
    fn registration() -> Registration {
        Picture::registration()
    }
    fn setup(w: &mut World, _: &()) {
        Picture::setup(w, &Default::default());
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(_: &Read, p: &mut Present, _: &Settings) {
        p.global(|out| {
            let _ = out.look_row::<Colour>("undeclared");
        });
    }
}
impl WebGame for Undeclared {
    fn identity() -> Identity {
        Identity::default()
    }
    fn producers(renderer: &mut Renderer) {
        Picture::producers(renderer);
    }
}
exact_game_web::export!(Undeclared);
