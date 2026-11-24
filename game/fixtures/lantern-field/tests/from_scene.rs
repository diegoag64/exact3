//! Lantern Field built from its scene (LLP 1183.004 K11; §8 lane 3) equals the
//! hand-built world column by column, `Key` left out of the comparison, at
//! tick 0 and after 600 ticks, by the first-difference report; its setup reads the round's length
//! from the `Tuning` table. Each seeded spawn is refused by the same report.

#[path = "../examples/field/mod.rs"]
mod field;

use exact_game_core::{Game, Section, Sim};
use exact_game_lantern_field::Args;
use exact_game_scene::{of, Key};

/// The first difference of the world built from the scene and the hand-built
/// one, `Key` left out, at each tick.
fn compared<G: Game<Args = Args>>(ticks: &[u64]) -> Result<(), String> {
    let (mut scene, source) = field::start::<G>(Args::default(), 11);
    let (mut hand, _) = field::start::<field::ByHand>(Args::default(), 11);
    for &tick in ticks {
        scene.step(tick - scene.tick().0);
        hand.step(tick - hand.tick().0);
        let loaded = Sim::load_with::<G>(&scene.save(), &source).expect("a load");
        let keys = [<Key as exact_game_core::Component>::ID];
        if let Some(d) = loaded
            .first_difference_except(&hand, &keys)
            .expect("both read")
        {
            return Err(format!(
                "tick {tick}: {}",
                d.describe(&field::registration())
            ));
        }
    }
    Ok(())
}

#[test]
fn lantern_field_from_its_scene_equals_the_hand_built_world_at_tick_0_and_600() {
    compared::<field::FromScene>(&[0, 600]).unwrap();
}

#[test]
fn the_scene_keys_its_walls_lanterns_and_keeper_and_keys_alone_differ() {
    let (mut scene, _) = field::start::<field::FromScene>(Args::default(), 11);
    let (hand, _) = field::start::<field::ByHand>(Args::default(), 11);
    let keyed = scene.edit(|w| {
        let keys = of(w);
        let paths = [
            "wall.west",
            "wall.north",
            "lantern.1",
            "lantern.5",
            "keeper",
        ];
        assert!(paths.iter().all(|p| keys.keyed(p).is_some()));
        keys.len()
    });
    assert_eq!(keyed, 10);
    let d = scene.first_difference(&hand).unwrap().expect("keys differ");
    assert_eq!(
        d.section,
        Section::Component(<Key as exact_game_core::Component>::ID)
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_spawns_are_refused_by_the_first_difference() {
    let refused = [
        compared::<field::FromScene<1>>(&[0]),
        compared::<field::FromScene<2>>(&[0]),
        compared::<field::FromScene<3>>(&[0]),
    ];
    for (seed, r) in field::SEEDS.iter().zip(refused) {
        let why = r.expect_err("a seeded spawn equals the hand-built world");
        println!("{seed:?}: {why}");
    }
}
