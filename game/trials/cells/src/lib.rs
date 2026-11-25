//! Hostless trial of a living grid of cells (LLP 1183.008.022 Z1 to Z5).
//!
//! A world is a bounded rectangle of 16 by 16 chunks of one-byte cells. A pass
//! pairs cells into 2 by 2 blocks, shifted one cell on odd passes; a block's next
//! cells are a function of its four cells, the material rule and one roll keyed by
//! its lower-left cell and the pass. Only chunks in `Awake` are stepped.
#![forbid(unsafe_code)]

mod cells;
mod rule;
mod step;
mod workload;
mod world;

pub use cells::Cells;
pub use rule::{roll, rule};
pub use step::pass_blocks;
pub use workload::{collapse, script, scripted_digest, Workload};
pub use world::{Checkpoint, Work, World};

use exact_game_core::Data;

/// A chunk is 16 by 16 one-byte cells. Its paged-map row is 264 bytes.
pub const CHUNK: i32 = 16;
const CELLS: usize = (CHUNK * CHUNK) as usize;
const FLAT_ID: u64 = 0x6365_6c6c_666c_6174;
const SMOKE_ID: u64 = 0x6365_6c6c_736d_6f6b;
const VERSION: u32 = 1;
/// The most chunks a world's bounds may hold.
const MOST_CHUNKS: i64 = 1 << 20;

/// One byte of simulation content. The high nibble is the material; the low
/// nibble is a bounded water-spread or fire/smoke-age count.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
pub struct Cell(pub u8);

impl Cell {
    pub const EMPTY: Self = Self(0x00);
    pub const STONE: Self = Self(0x10);
    pub const SAND: Self = Self(0x20);
    pub const WATER: Self = Self(0x30);
    pub const WOOD: Self = Self(0x40);
    pub const FIRE: Self = Self(0x50);
    pub const SMOKE: Self = Self(0x60);

    /// The material: the high nibble.
    pub fn kind(self) -> u8 {
        self.0 & 0xf0
    }
}

type Chunk = [Cell; CELLS];

/// A chunk's place as a map key: saved as `[i32; 2]` is and ordered as it is (x,
/// then y), but compared as one integer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Data)]
pub(crate) struct Place(pub [i32; 2]);

impl Place {
    #[inline(always)]
    fn key(self) -> u64 {
        let x = u64::from(self.0[0] as u32 ^ 0x8000_0000);
        x << 32 | u64::from(self.0[1] as u32 ^ 0x8000_0000)
    }
}

impl Ord for Place {
    #[inline(always)]
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.key().cmp(&other.key())
    }
}

impl PartialOrd for Place {
    #[inline(always)]
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// Inclusive lower and exclusive upper chunk coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounds {
    pub min: [i32; 2],
    pub max: [i32; 2],
}

impl Bounds {
    /// Refuses empty bounds.
    pub fn new(min: [i32; 2], max: [i32; 2]) -> Self {
        assert!(
            min[0] < max[0] && min[1] < max[1],
            "cell bounds must not be empty"
        );
        Self { min, max }
    }

    #[inline]
    pub fn contains(self, [x, y]: [i32; 2]) -> bool {
        x >= self.min[0] && x < self.max[0] && y >= self.min[1] && y < self.max[1]
    }

    /// Whether a chunk may own a block holding a cell of the world: the bounds and
    /// one chunk more below and to the left, whose odd-pass blocks reach in.
    #[inline]
    pub fn owns(self, [x, y]: [i32; 2]) -> bool {
        x >= self.min[0] - 1 && x < self.max[0] && y >= self.min[1] - 1 && y < self.max[1]
    }

    /// Every chunk that may own a block, in key order.
    pub fn owners(self) -> impl Iterator<Item = [i32; 2]> {
        (self.min[0] - 1..self.max[0])
            .flat_map(move |x| (self.min[1] - 1..self.max[1]).map(move |y| [x, y]))
    }

    pub(crate) fn area(self) -> i64 {
        i64::from(self.max[0] - self.min[0]) * i64::from(self.max[1] - self.min[1])
    }
}

/// The generator identity carried by a save and a hash.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Generator {
    pub id: u64,
    pub version: u32,
    pub seed: u64,
    pub bounds: Bounds,
}

impl Generator {
    /// Stone below the line `y = 0`, empty above.
    pub fn flat(seed: u64, bounds: Bounds) -> Self {
        Self {
            id: FLAT_ID,
            version: VERSION,
            seed,
            bounds,
        }
    }

    /// The flat world with one smoke cell at `[1, 0]`, its chunk named awake.
    pub fn smoke(seed: u64, bounds: Bounds) -> Self {
        Self {
            id: SMOKE_ID,
            version: VERSION,
            seed,
            bounds,
        }
    }

    fn check(self) -> Result<(), LoadError> {
        if self.version != VERSION || !matches!(self.id, FLAT_ID | SMOKE_ID) {
            return Err(LoadError::GeneratorVersion);
        }
        let b = self.bounds;
        if b.min[0] >= b.max[0] || b.min[1] >= b.max[1] || b.area() > MOST_CHUNKS {
            return Err(LoadError::Bounds);
        }
        Ok(())
    }

    fn chunk(self, place: [i32; 2]) -> Chunk {
        let fill = if place[1] < 0 {
            Cell::STONE
        } else {
            Cell::EMPTY
        };
        let mut out = [fill; CELLS];
        if self.id == SMOKE_ID && place == [0, 0] {
            out[1] = Cell::SMOKE;
        }
        out
    }

    fn initially_awake(self) -> Vec<[i32; 2]> {
        if self.id == SMOKE_ID && self.bounds.contains([0, 0]) {
            vec![[0, 0]]
        } else {
            Vec::new()
        }
    }
}

/// A test-only mutation of one path of the step, its sleep or its save; each is
/// refused by an acceptance check. A release build cannot set one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seed {
    /// A chunk sleeps when its blocks' rolls changed nothing, though a precondition held.
    SleepsWhenUnchanged,
    /// Blocks are applied to the cells as they are visited, one window a cell.
    ScansInPlace,
    /// Rolls are drawn from one stream in visiting order.
    SharedStream,
    /// A write to a chunk's corner cell does not wake the chunk diagonally below it.
    WakeSkipsCorner,
    /// The step visits every chunk of the world, sleeping or not.
    StepsSleepers,
    /// A chunk committed equal to the generator's is removed from the rows.
    RemovalMovesARow,
    /// A row equal to the generator's stays in the save.
    KeepsGenerated,
    /// A liquid's spread count never grows, so a spread is always possible.
    UnboundedSpread,
}

/// A load refusal names the part the caller must replace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadError {
    /// Not a save of this trial's format: save it again with this build.
    Header,
    /// An unknown generator or version: load it with the build that saved it.
    GeneratorVersion,
    /// Empty bounds, or more than 2^20 chunks: save a smaller world.
    Bounds,
    /// Truncated or out-of-order rows: the bytes are not a save.
    Encoding,
}

/// The chunks owning the two blocks that hold a cell: the even pass's block has its
/// lower-left cell at even coordinates, the odd pass's at odd ones.
fn owners(cell: [i32; 2], skip_corner: bool) -> [[i32; 2]; 2] {
    let even = [
        (cell[0] & !1).div_euclid(CHUNK),
        (cell[1] & !1).div_euclid(CHUNK),
    ];
    let odd = [
        ((cell[0] - 1) | 1).div_euclid(CHUNK),
        ((cell[1] - 1) | 1).div_euclid(CHUNK),
    ];
    if skip_corner && odd[0] != even[0] && odd[1] != even[1] {
        return [even, even];
    }
    [even, odd]
}

fn fnv64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x1000_0000_01b3)
    })
}
