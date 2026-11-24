//! Lantern Field built from its scene, run 600 ticks beside the hand-built
//! game: prints both worlds' first difference, keys aside, and the hash.
//! `cargo run -p exact-game-lantern-field --example lantern_from_scene`

#[path = "field/mod.rs"]
mod field;

use exact_game_lantern_field::Args;

fn main() {
    let (mut scene, source) = field::start::<field::FromScene>(Args::default(), 11);
    let (mut hand, _) = field::start::<field::ByHand>(Args::default(), 11);
    for tick in [0, 600] {
        scene.step(tick - scene.tick().0);
        hand.step(tick - hand.tick().0);
        let loaded = exact_game_core::Sim::load_with::<field::FromScene>(&scene.save(), &source);
        let keys = [<exact_game_scene::Key as exact_game_core::Component>::ID];
        let difference = loaded
            .expect("a load")
            .first_difference_except(&hand, &keys);
        let difference = difference.expect("both saves read");
        let found = difference.map_or("none".into(), |d| format!("{d:?}"));
        println!(
            "tick {tick}: first difference {found}; hash {:#018x}",
            scene.hash()
        );
    }
}
