//! The bake (LLP 1183.004 K17, K30; §7's baking law): the bytes a scene's part
//! takes are the formula K30 counts from the codec, for Lantern Field's scene
//! and for generated scenes of 1,000 and 8,000 lantern instances, stated before
//! the run: a part's header is 33 bytes, a keyed lantern instance 110.

mod common;

use common::*;
use exact_game_core::data::{encode, fnv1a};
use exact_game_scene::Bundle;
use exact_game_scene_text::{bake, bake_within, check, Desc};

/// The bytes the part of a name takes in a bundle.
fn part_bytes(bundle: &Bundle, name: &str) -> usize {
    let id = fnv1a(name.as_bytes());
    encode(
        bundle
            .parts
            .iter()
            .find(|p| p.id == id)
            .expect("a baked part"),
    )
    .len()
}

const HEADER: usize = 33;

fn generated(n: usize) -> String {
    let field = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../fixtures/lantern-field/content/field.scene"
    ))
    .expect("the scene");
    let mut text = field + "\nscene big\n";
    for i in 0..n {
        text += &format!("  use lantern lantern.{i} {{ at: ({i}, 0, 0) }}\n");
    }
    text
}

fn law(bake: fn(&Desc, &exact_game_scene_text::Verdict) -> Result<Bundle, String>) {
    let desc = &lantern_field();
    for n in [1_000, 8_000] {
        let verdict = check(desc, &[("big.scene".into(), generated(n))]);
        assert_eq!(verdict.report(), "");
        let bundle = bake(desc, &verdict).expect("a bake");
        assert_eq!(
            part_bytes(&bundle, "field"),
            HEADER + 1_141,
            "Lantern Field's scene"
        );
        assert_eq!(part_bytes(&bundle, "big"), HEADER + 110 * n, "{n} lanterns");
    }
}

#[test]
fn a_scene_bakes_to_the_bytes_its_law_counts() {
    law(bake);
}

/// Seed: each scene node's key path kept as text, as a prefab's is.
#[cfg(debug_assertions)]
#[test]
fn seeded_a_bake_that_keeps_scene_key_texts_is_refused() {
    let refused = std::panic::catch_unwind(|| law(exact_game_scene_text::bake_seeded));
    assert!(refused.is_err());
}

/// A game whose component holds a growing string.
mod noted {
    use exact_game_core::*;
    #[derive(Clone, Debug, Default, PartialEq, Data)]
    pub struct Note {
        #[data(owned)]
        pub text: String,
    }
    components! { saved: [Note], }
    pub struct G;
    impl Game for G {
        type Args = ();
        fn registration() -> Registration {
            Registration::new().list(list())
        }
        fn setup(_: &mut World, _: &()) {}
        fn tick(_: &mut World, _: &Input, _: &()) {}
    }
}

fn noted() -> Desc {
    let description = exact_game_core::authoring::describe::<noted::G, ()>().expect("described");
    Desc::read(&description.export()).expect("it reads")
}

/// A prefab holding a string of `len` bytes, included `times` times.
fn included(len: usize, times: usize) -> String {
    let mut text = format!(
        "prefab big\n  entity\n    Note {{ text: \"{}\" }}\n\nscene s\n",
        "x".repeat(len)
    );
    for i in 0..times {
        text += &format!("  use big big.{i}\n");
    }
    text
}

/// The charge, exactly: a row of a 100-byte string is 104 bytes, held by the
/// prefab and by each of ten copies, 1,144 together.
fn charge_law(bake: fn(&Desc, &exact_game_scene_text::Verdict, u64) -> Result<Bundle, String>) {
    let desc = &noted();
    let verdict = check(desc, &[("big.scene".into(), included(100, 10))]);
    assert_eq!(verdict.report(), "");
    assert!(
        bake(desc, &verdict, 1_144).is_ok(),
        "the rows at the ceiling bake"
    );
    let past = bake(desc, &verdict, 1_143).expect_err("one byte past is refused");
    assert!(
        past.contains("`s` expands to more bytes of rows than a bundle holds"),
        "{past}"
    );
}

#[test]
fn a_bake_charges_each_copy_an_include_makes_before_it_writes_it() {
    charge_law(bake_within);
}

/// Seed: a part's own values charged, and not the copies its includes make.
#[cfg(debug_assertions)]
#[test]
fn seeded_a_bake_that_charges_only_its_source_is_refused() {
    let refused = std::panic::catch_unwind(|| charge_law(exact_game_scene_text::bake_uncharged));
    assert!(refused.is_err());
}

/// The review's case: a prefab holding a 1 MiB string, included 1,024 times,
/// passes the check's ceiling on the values it writes and would bake over a
/// gibibyte; the bake refuses it before writing a copy.
#[test]
fn a_prefab_of_a_mebibyte_included_a_thousand_times_is_refused_at_bake() {
    let desc = &noted();
    let verdict = check(desc, &[("big.scene".into(), included(1 << 20, 1_024))]);
    assert_eq!(verdict.report(), "");
    let refused = bake(desc, &verdict).expect_err("past the ceiling");
    assert!(refused.contains("past 268435456"), "{refused}");
}
