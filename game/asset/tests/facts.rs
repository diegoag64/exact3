//! Facts (LLP 1183.006 B1): a fact a declaration asked for is read by handle;
//! one it did not ask for is a development refusal naming the clause; facts the
//! bake did not write are refused when supplied.

use exact_game_asset::{resolve, Fact, Facts, Picture, Sound};
use exact_game_core::Registration;

const KEEPER: Picture = Picture::named("art/keeper.png");
const THUD: Sound = Sound::named("sfx/thud.wav");

fn facts() -> Facts {
    Facts::new(vec![
        Fact {
            handle: THUD.0,
            asked: 4,
            ticks: 9,
            ..Fact::default()
        },
        Fact {
            handle: KEEPER.0,
            asked: 1,
            frames: 8,
            ..Fact::default()
        },
    ])
}

#[test]
fn a_fact_asked_for_is_read_by_its_handle() {
    let f = resolve(facts(), &Registration::new()).expect("as the bake writes them");
    assert_eq!((f.frames(KEEPER), f.ticks(THUD)), (8, 9));
}

#[cfg(debug_assertions)]
#[test]
fn a_fact_not_asked_for_is_refused_naming_its_clause() {
    let refused = std::panic::catch_unwind(|| facts().size(KEEPER)).expect_err("refused");
    let text = refused.downcast_ref::<String>().expect("a sentence");
    assert!(
        text.contains("`facts(size)`") && text.contains("assets!"),
        "{text}"
    );
    assert!(std::panic::catch_unwind(|| facts().frames(Picture::named("art/other.png"))).is_err());
}

#[test]
fn facts_the_bake_did_not_write_are_refused() {
    let unasked = Facts::new(vec![Fact {
        handle: KEEPER.0,
        asked: 1,
        frames: 8,
        width: 3,
        ..Fact::default()
    }]);
    let twice = Facts::new(vec![
        Fact {
            handle: KEEPER.0,
            asked: 1,
            frames: 8,
            ..Fact::default()
        };
        2
    ]);
    for (facts, code) in [(unasked, "E0801"), (twice, "E0800")] {
        let refused = resolve(facts, &Registration::new()).expect_err("refused");
        assert!(format!("{refused:?}").contains(code), "{refused:?}");
    }
}
