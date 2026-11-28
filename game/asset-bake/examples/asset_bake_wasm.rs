//! The generated game's bake as wasm (LLP 1183.006 §3 law 3): `outputs` returns
//! the hash of everything the bake writes, which `tests/laws.rs` pins natively.
//! Built for `wasm32-unknown-unknown` and called from Bun.

#![allow(dead_code)]

#[path = "../tests/common/encode.rs"]
mod encode;
#[path = "../tests/common/game.rs"]
mod game;
#[path = "../tests/models/mod.rs"]
mod models;
#[path = "../tests/models/skin.rs"]
mod skin;

use exact_game_asset_bake::{bake, Memo, Seeds};

#[no_mangle]
pub extern "C" fn outputs() -> u64 {
    let baked = bake(&game::game(40, None), &Memo::default(), Seeds::default());
    baked.map_or(0, |b| game::outputs(&b))
}

#[no_mangle]
pub extern "C" fn model_outputs() -> u64 {
    skin::model_digest()
}
