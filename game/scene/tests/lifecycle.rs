//! A bundle as content (LLP 1183.004 K19, K25; §8 lane 2b): its digest is the
//! hash of the baked bytes; a save names it and holds none of them; a load
//! resolves it from the session's source and is refused, by name, without it,
//! with other bytes, or against a build its schemas do not evolve to; a load into
//! a build that added a defaulted field succeeds, and so does one of a save whose
//! bundle lacks the row `setup` required, since a load runs no `setup`.

#![cfg(not(target_arch = "wasm32"))]
use crate::common;

use common::*;
use exact_game_core::data::{encode, Named};
use exact_game_core::{Component, Content, Identity, InputEvent, InputKind, Player, Sim, Tick};
use exact_game_scene::Scenes;
use std::panic::{catch_unwind, AssertUnwindSafe};

fn start(source: &Content, digest: u64) -> Sim {
    let starts = [(Scenes::ID, digest)];
    Sim::new_with::<a::G>((), 7, Identity::default(), source, &starts).expect("a start")
}

fn refused<T, E: std::fmt::Display>(result: Result<T, E>) -> String {
    match result {
        Ok(_) => panic!("a refused load succeeded"),
        Err(e) => e.to_string(),
    }
}

#[test]
fn a_save_names_the_bundle_and_a_load_resolves_it_or_is_refused_by_name() {
    let bundle = baked::<a::G, a::Authored>(PROBE);
    let bytes = encode(&bundle);
    let source = Content::default();
    let d = source.add(bytes.clone());
    assert_eq!(
        d,
        digest(&bundle),
        "the digest is the hash of the baked bytes"
    );
    let sim = start(&source, d);
    let save = sim.save();
    assert_eq!(Sim::inspect(&save).unwrap().content, [(Scenes::ID, d)]);
    assert!(!save.windows(bytes.len()).any(|w| w == bytes));
    let schemas = encode(&bundle.schemas);
    assert!(!save.windows(schemas.len()).any(|w| w == schemas));
    let loaded = Sim::load_with::<a::G>(&save, &source).expect("a load from the source");
    assert_eq!(loaded.hash(), sim.hash());
    let missing = refused(Sim::load_with::<a::G>(&save, &Content::default()));
    assert!(
        missing.contains(Scenes::NAME) && missing.contains("supply the content"),
        "{missing}"
    );
    #[cfg(debug_assertions)]
    {
        let other = encode(&baked::<a::G, a::Authored>(
            "table of Row\n  a { xs: [] }\n",
        ));
        for (bytes, sentence) in [
            (other, "canonical"),
            (bytes[..bytes.len() - 1].to_vec(), "decode"),
        ] {
            let bad = Content::default();
            bad.add_seeded(d, bytes);
            let error = refused(Sim::load_with::<a::G>(&save, &bad));
            assert!(
                error.contains(Scenes::NAME) && error.contains(sentence),
                "{error}"
            );
        }
    }
    let evolved = Sim::load_with::<added::G>(&save, &source);
    assert!(
        evolved.is_ok(),
        "a build that added a defaulted field loads"
    );
    let row = exact_game_core::data::fnv1a(reshaped::Row::NAME.as_bytes());
    let error = refused(Sim::load_with::<reshaped::G>(&save, &source));
    assert!(
        error.contains(&format!("schema of {row:#018x} does not evolve")),
        "{error}"
    );
}

#[test]
fn a_save_whose_bundle_lacks_the_row_setup_required_loads() {
    let source = Content::default();
    let a = source.add(encode(&baked::<a::G, a::Authored>(PROBE)));
    let b = source.add(encode(&baked::<a::G, a::Authored>(
        "table of Row\n  b { xs: [] }\n",
    )));
    let fresh = catch_unwind(AssertUnwindSafe(|| start(&source, b)));
    assert!(fresh.is_err(), "setup requires the row");
    let mut sim = start(&source, a);
    let kind = InputKind::Content {
        resource: Scenes::ID,
        digest: b,
    };
    let edit = InputEvent {
        at: Tick(2),
        player: Player(0),
        kind,
    };
    sim.input(edit).expect("an edit of supplied content");
    sim.step(3);
    let save = sim.save();
    assert_eq!(Sim::inspect(&save).unwrap().content, [(Scenes::ID, b)]);
    let loaded = Sim::load_with::<a::G>(&save, &source).expect("a load runs no setup");
    assert_eq!(loaded.hash(), sim.hash());
}
