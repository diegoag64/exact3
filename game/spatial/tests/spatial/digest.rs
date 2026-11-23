//! Check 7: the answers to a fixed script are pinned, and agree natively and as
//! wasm32 (`scripts/three-architectures` reads the pin from here).

#[path = "../common/script.rs"]
mod script;

const PINNED_DIGEST: u64 = 0xb694_20f9_27aa_4289;

#[test]
fn the_scripts_answers_are_pinned() {
    let digest = script::digest();
    assert_eq!(
        digest, PINNED_DIGEST,
        "the script's digest is {digest:#018x}"
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_answers_about_unturned_boxes_are_refused() {
    use exact_game_spatial::{self as spatial, Seed};
    let digest = script::digest_with(|sim| sim.edit(|w| spatial::inject(w, Seed::AxisBox)));
    assert_ne!(
        digest, PINNED_DIGEST,
        "a script whose boxes ignore their rotation kept the pinned digest"
    );
}
