//! Drift in a page: its existing sprites and props, plus held input receipts.

#![forbid(unsafe_code)]

use exact_game_core::*;
pub use exact_game_drift::interactive::{Args, Receipt, IDENTITY};
use exact_game_drift::{interactive, Body};
use exact_game_web::{Renderer, WebGame};

/// [`interactive::Drift`] with the page's panic probes.
pub struct Drift;
impl Game for Drift {
    type Args = Args;
    fn registration() -> Registration {
        interactive::Drift::registration()
    }
    fn setup(w: &mut World, args: &Args) {
        interactive::Drift::setup(w, args);
    }
    fn tick(w: &mut World, input: &Input, args: &Args) {
        if args.panic_at == u32::MAX as u64 {
            exact_game_2d::Atlas::new([2, 3], [1, 1], Vec::new());
        }
        if args.panic_at != 0 && w.tick().0 + 1 == args.panic_at {
            panic!("fixture panic at tick {}", args.panic_at);
        }
        interactive::Drift::tick(w, input, args);
    }
    fn present(w: &Read, p: &mut Present, settings: &Settings) {
        interactive::Drift::present(w, p, settings);
    }
    fn view(w: &Read, v: &mut ViewTick) {
        interactive::Drift::view(w, v);
    }
}
impl WebGame for Drift {
    fn producers(r: &mut Renderer) {
        interactive::producers(r);
    }
    fn identity() -> Identity {
        IDENTITY
    }
    fn inspect(sim: &Sim) -> String {
        let w = sim.world();
        let mut bodies = w.query::<&Body>();
        let x = bodies.iter().next().map_or(0., |(_, b)| b.position.x);
        drop(bodies);
        let [a, b] = w.resource::<Receipt>().pointer;
        // The same JSON without `Debug` or formatting, which a delivery would link
        // only for this.
        #[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
        return data::text(&[
            "{\"x_bits\":",
            &data::decimal(x.to_bits().into()),
            ",\"pointer\":[",
            &data::signed(a.into()),
            ",",
            &data::signed(b.into()),
            "]}",
        ]);
        #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
        format!("{{\"x\":{x},\"pointer\":{:?}}}", [a, b])
    }
}
exact_game_web::export!(Drift);
