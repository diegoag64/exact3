//! The material rule (simulation content, LLP 1183.000 F7): a block's next cells
//! from its four cells, bottom-left, bottom-right, top-left, top-right, and a roll.

use crate::Cell;

const EMPTY: u8 = 0x00;
const SAND: u8 = 0x20;
const WATER: u8 = 0x30;
const WOOD: u8 = 0x40;
const FIRE: u8 = 0x50;
const SMOKE: u8 = 0x60;
/// The sideways moves a liquid makes before it must fall again.
const SPREADS: u8 = 3;

/// A block's cells after the rules no roll decides, and the rows (bit 0 the
/// bottom, bit 1 the top) where a liquid could move sideways.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Settled {
    pub cells: [u8; 4],
    pub sideways: u8,
}

/// Fire ages into smoke and lights wood in its block; smoke ages, rises and
/// clears; sand falls through empty or water; water falls into empty. Each rule
/// runs only where its material is in the block.
pub(crate) fn settle(before: [u8; 4]) -> Settled {
    let mut c = before;
    let kinds =
        (1u16 << (c[0] >> 4)) | (1 << (c[1] >> 4)) | (1 << (c[2] >> 4)) | (1 << (c[3] >> 4));
    if kinds & (1 << (FIRE >> 4) | 1 << (SMOKE >> 4)) != 0 {
        let fire = kinds & 1 << (FIRE >> 4) != 0;
        c = [
            age(c[0], fire),
            age(c[1], fire),
            age(c[2], fire),
            age(c[3], fire),
        ];
        rise(&mut c, 0, 2);
        rise(&mut c, 1, 3);
    }
    if kinds & 1 << (SAND >> 4) != 0 {
        sink(&mut c, 0, 2);
        sink(&mut c, 1, 3);
    }
    if kinds & 1 << (WATER >> 4) == 0 {
        return Settled {
            cells: c,
            sideways: 0,
        };
    }
    fall(&mut c, 0, 2);
    fall(&mut c, 1, 3);
    Settled {
        cells: c,
        sideways: u8::from(side(c[0], c[1])) | u8::from(side(c[2], c[3])) << 1,
    }
}

#[inline(always)]
fn age(b: u8, fire: bool) -> u8 {
    match (b & 0xf0, b & 0x0f) {
        (FIRE, n) if n >= 2 => SMOKE,
        (FIRE, n) => FIRE | (n + 1),
        (SMOKE, n) if n >= 3 => EMPTY,
        (SMOKE, n) => SMOKE | (n + 1),
        (WOOD, _) if fire => FIRE,
        _ => b,
    }
}

#[inline(always)]
fn rise(c: &mut [u8; 4], bottom: usize, top: usize) {
    if c[bottom] & 0xf0 == SMOKE && c[top] == EMPTY {
        c.swap(bottom, top);
    }
}

#[inline(always)]
fn sink(c: &mut [u8; 4], bottom: usize, top: usize) {
    if c[top] & 0xf0 == SAND && matches!(c[bottom] & 0xf0, EMPTY | WATER) {
        c.swap(bottom, top);
        if c[top] & 0xf0 == WATER {
            c[top] = WATER;
        }
    }
}

#[inline(always)]
fn fall(c: &mut [u8; 4], bottom: usize, top: usize) {
    if c[top] & 0xf0 == WATER && c[bottom] == EMPTY {
        c[bottom] = WATER;
        c[top] = EMPTY;
    }
}

#[inline(always)]
fn side(a: u8, b: u8) -> bool {
    (a & 0xf0 == WATER && a & 0x0f < SPREADS && b == EMPTY)
        || (b & 0xf0 == WATER && b & 0x0f < SPREADS && a == EMPTY)
}

/// Moves the liquid of the row a roll chooses, if it can move.
pub(crate) fn finish(s: Settled, roll: u64) -> [u8; 4] {
    let mut c = s.cells;
    let row = (roll & 1) as usize;
    if s.sideways >> row & 1 == 1 {
        let (a, b) = (row * 2, row * 2 + 1);
        let (from, to) = if c[a] == EMPTY { (b, a) } else { (a, b) };
        c[to] = c[from] + 1;
        c[from] = EMPTY;
    }
    c
}

/// A block's next cells under a roll.
pub fn rule(cells: [Cell; 4], roll: u64) -> [Cell; 4] {
    finish(settle(cells.map(|c| c.0)), roll).map(Cell)
}

/// A block's roll: a hash of the world's seed, its lower-left cell and the pass.
pub fn roll(seed: u64, place: [i32; 2], pass: u64) -> u64 {
    let key = (place[0] as u32 as u64) << 32 | place[1] as u32 as u64;
    [0x6365_6c6c_7061_7373, key, pass]
        .into_iter()
        .fold(seed, |mut h, word| {
            h ^= word.wrapping_add(0x9e37_79b9_7f4a_7c15);
            h ^= h >> 30;
            h = h.wrapping_mul(0xbf58_476d_1ce4_e5b9);
            h ^ (h >> 27)
        })
}
