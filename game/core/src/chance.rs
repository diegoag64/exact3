//! Chance is an address (LLP 1183.003 T1): a roll is a keyed hash of the world's
//! seed, a purpose, a key and the tick. There is no generator and no stream, so a
//! roll nobody makes moves no other roll.

use crate::data::fnv1a;
use exact_game_store::Entity;

/// The id of the mix below. A save names the mix it was made under, and a save made
/// under another is refused by this id.
pub const CHANCE_ID: u64 = fnv1a(b"exact.chance.mix64.1");

/// What a roll is addressed by: an entity, a number or a name.
pub trait RollKey {
    /// The key as two words: its kind, and its value.
    fn words(&self) -> [u64; 2];
}

impl RollKey for Entity {
    fn words(&self) -> [u64; 2] {
        [1, (self.generation as u64) << 32 | self.index as u64]
    }
}

impl RollKey for u64 {
    fn words(&self) -> [u64; 2] {
        [2, *self]
    }
}

impl RollKey for &str {
    fn words(&self) -> [u64; 2] {
        [3, fnv1a(self.as_bytes())]
    }
}

#[inline]
fn mix(mut x: u64) -> u64 {
    x ^= x >> 30;
    x = x.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

/// The roll at an address.
pub(crate) fn roll(seed: u64, purpose: &str, key: [u64; 2], tick: u64, i: u32) -> u64 {
    let words = [fnv1a(purpose.as_bytes()), key[0], key[1], tick, i as u64];
    words.iter().fold(seed, |h, word| {
        mix(h.wrapping_add(0x9e37_79b9_7f4a_7c15) ^ word)
    })
}
