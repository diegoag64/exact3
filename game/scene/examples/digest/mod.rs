//! Lantern Field's bundle, kept as hexadecimal text, resolved under its build:
//! the bundle's digest and a digest of its resolved form, every row's literal
//! and every hole's offset, which every architecture must agree on.

use exact_game_core::data::{decode, Hasher, Writer};
use exact_game_core::Game;
use exact_game_lantern_field::{authored::Authored, LanternField};
use exact_game_scene::{resolve, Bundle, Scenes};

pub const FIXTURE: &str = include_str!("../../tests/field.bundle.hex");

/// The bundle's digest, its resolved form's, and the bytes the resolve validated.
pub fn digests() -> (u64, u64, u64) {
    let nibble = |c: u8| (c as char).to_digit(16).expect("hexadecimal") as u8;
    let text = FIXTURE.trim().as_bytes();
    let bytes: Vec<u8> = text
        .chunks(2)
        .map(|p| nibble(p[0]) << 4 | nibble(p[1]))
        .collect();
    let mut h = Hasher::new();
    h.bytes(&bytes);
    let bundle = decode::<Bundle>(&bytes).expect("the fixture decodes");
    let scenes = resolve::<Authored>(Scenes::new(bundle), &LanternField::registration())
        .unwrap_or_else(|_| panic!("Lantern Field's bundle resolves under its build"));
    let mut resolved = Hasher::new();
    for (p, part) in scenes.bundle().parts.iter().enumerate() {
        for r in 0..part.rows.len() {
            let mut w = Writer::new();
            scenes.assemble(p, r, &mut w, |source, w| {
                w.u32(u32::MAX);
                w.raw(&encode_source(source));
            });
            resolved.bytes(w.as_bytes());
        }
    }
    #[cfg(debug_assertions)]
    let validated = scenes.work().validated;
    #[cfg(not(debug_assertions))]
    let validated = 0;
    (h.finish(), resolved.finish(), validated)
}

fn encode_source(source: exact_game_scene::Source) -> Vec<u8> {
    exact_game_core::data::encode(&source)
}
