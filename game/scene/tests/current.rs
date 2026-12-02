//! A page can admit only bundles baked with its own wire shapes.
#![cfg(not(target_arch = "wasm32"))]
use crate::common;

use common::*;
use exact_game_core::{data::encode, Game};
use exact_game_scene::Scenes;

fn same_build(seed: bool) -> Result<(), &'static str> {
    let bundle = baked::<a::G, a::Authored>(PROBE);
    let scenes = Scenes::new(bundle.clone());
    // The seed installs the converting resolver on a page that asked for matching shapes.
    let resolve = if seed {
        exact_game_scene::resolve::<added::Authored>
    } else {
        exact_game_scene::resolve_current::<added::Authored>
    };
    match resolve(scenes, &added::G::<0>::registration()) {
        Ok(_) => Err("another build's shapes were admitted"),
        Err(e) if e.to_string().contains("bake the content again") => Ok(()),
        Err(_) => Err("the refusal lacks the rebake"),
    }
}

#[test]
fn current_resolve_refuses_other_shapes_with_the_rebake() {
    same_build(false).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_conversion_on_a_matching_shapes_page_is_refused() {
    assert_eq!(
        same_build(true),
        Err("another build's shapes were admitted")
    );
}

#[test]
fn current_resolve_keeps_bytes_holes_and_validation() {
    let bundle = baked::<a::G, a::Authored>(PROBE);
    let scenes = exact_game_scene::resolve_current::<a::Authored>(
        Scenes::new(bundle.clone()),
        &a::G::<0>::registration(),
    )
    .unwrap();
    assert_eq!(encode(&scenes), encode(&bundle));
    let p = part(&scenes, "s");
    assert_eq!(scenes.literal(p, 0), bundle.parts[p].rows[0].bytes);
    let refused = exact_game_scene::resolve_current::<shrunk::Authored>(
        Scenes::new(bundle),
        &shrunk::G::<0>::registration(),
    );
    assert!(refused.err().unwrap().to_string().contains("capacity"));
}
