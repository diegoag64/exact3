//! The played session's drive as wasm: the wasm legs of `scripts/three-architectures`.
//! The page's exports give it a session to hold the drive's bytes; the game they
//! make is Plant Life itself, with no producers, since nothing here is drawn.
#![forbid(unsafe_code)]

#[cfg(target_arch = "wasm32")]
mod wasm {
    use exact_game_core::{
        Game, Identity, Input, Present, Read, Registration, Settings, ViewTick, World,
    };
    use exact_game_plant_life::{Args, PlantLife, IDENTITY};
    use exact_game_web::{Renderer, WebGame};

    pub struct Drive;

    impl Game for Drive {
        type Args = Args;
        fn registration() -> Registration {
            PlantLife::registration()
        }
        fn setup(world: &mut World, args: &Args) {
            PlantLife::setup(world, args);
        }
        fn tick(world: &mut World, input: &Input, args: &Args) {
            PlantLife::tick(world, input, args);
        }
        fn present(read: &Read, present: &mut Present, settings: &Settings) {
            PlantLife::present(read, present, settings);
        }
        fn view(read: &Read, view: &mut ViewTick) {
            PlantLife::view(read, view);
        }
    }

    impl WebGame for Drive {
        fn producers(_: &mut Renderer) {}
        fn identity() -> Identity {
            IDENTITY
        }
    }

    exact_game_web::export!(Drive);

    exact_game_web::calls! {
        drive_alloc(s, len: u32) -> *mut u8 = s.allocate(len);
        drive_run(s) -> u32 = run(s);
        drive_output(s) -> *const u8 = s.output.as_ptr();
        drive_output_len(s) -> u32 = s.output.len() as u32;
    }

    fn run(s: &mut exact_game_web::Session) -> u32 {
        s.output.clear();
        match exact_game_scenario::drive::<PlantLife>(&s.bytes) {
            Ok(hashes) => {
                for h in hashes {
                    s.output.extend_from_slice(&h.tick.0.to_le_bytes());
                    s.output.extend_from_slice(&h.world.to_le_bytes());
                    s.output.extend_from_slice(&h.emitted.to_le_bytes());
                }
                0
            }
            Err(error) => {
                s.output.extend_from_slice(error.as_bytes());
                1
            }
        }
    }
}
