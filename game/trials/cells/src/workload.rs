//! The measured workloads and the scripted collapse whose digest two
//! architectures must agree on.

use crate::{Bounds, Cell, Generator, World, CHUNK};

/// A measured world of about a given number of awake chunks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Workload {
    /// The first pass's: one falling sand, one falling water and a stone a chunk,
    /// in one row of chunks.
    Sparse,
    /// Sand with every fourth row empty, four chunks deep, falling through four
    /// empty chunk rows onto the floor: most cells of each awake chunk move.
    Dense,
    /// Basins of water held by walls, each breached at its foot at the first
    /// tick: water spreads into empty chunks and the awake set grows.
    Dam,
}

impl Workload {
    pub const ALL: [Workload; 3] = [Workload::Sparse, Workload::Dense, Workload::Dam];

    pub fn name(self) -> &'static str {
        match self {
            Workload::Sparse => "sparse",
            Workload::Dense => "dense",
            Workload::Dam => "dam",
        }
    }

    /// Ticks run before a reading starts, so the awake set is the workload's.
    pub fn warm(self) -> u32 {
        match self {
            Workload::Sparse | Workload::Dense => 0,
            Workload::Dam => 16,
        }
    }

    /// The workload sized for about `chunks` awake chunks.
    pub fn build(self, chunks: i32) -> World {
        assert!(chunks >= 8, "a measured world needs eight awake chunks");
        match self {
            Workload::Sparse => sparse(chunks),
            Workload::Dense => dense(chunks / 6),
            Workload::Dam => dam(chunks * 5 / 22),
        }
    }
}

fn flat(seed: u64, max: [i32; 2]) -> World {
    World::new(Generator::flat(seed, Bounds::new([0, 0], max))).unwrap()
}

fn sparse(chunks: i32) -> World {
    let mut world = flat(0x6d65_6173_7572_6564, [chunks, 2]);
    for chunk in 0..chunks {
        let x = chunk * CHUNK;
        world.set([x + 2, 15], Cell::SAND);
        world.set([x + 3, 15], Cell::WATER);
        world.set([x + 4, 14], Cell::STONE);
    }
    world.set_awake_chunks(&(0..chunks).map(|x| [x, 0]).collect::<Vec<_>>());
    world
}

fn dense(width: i32) -> World {
    let mut world = flat(0x6465_6e73_6520_7361, [width, 8]);
    for y in 4 * CHUNK..8 * CHUNK {
        if y % 4 == 0 {
            continue;
        }
        for x in 0..width * CHUNK {
            world.set([x, y], Cell::SAND);
        }
    }
    world
}

/// Each unit is four chunks wide and three high: a wall at its left, water in
/// its left half to 40 cells deep, a wall at its middle with its foot removed.
fn dam(units: i32) -> World {
    let mut world = flat(0x6461_6d20_6272_6561, [units.max(1) * 4, 3]);
    for unit in 0..units.max(1) {
        let x0 = unit * 4 * CHUNK;
        for y in 0..48 {
            world.set([x0, y], Cell::STONE);
            world.set([x0 + 2 * CHUNK, y], Cell::STONE);
        }
        for x in x0 + 1..x0 + 2 * CHUNK {
            for y in 0..40 {
                world.set([x, y], Cell::WATER);
            }
        }
    }
    let mut breached = World::fork(&world.checkpoint());
    breached.set_awake_chunks(&[]);
    for unit in 0..units.max(1) {
        for y in 0..12 {
            breached.set([unit * 4 * CHUNK + 2 * CHUNK, y], Cell::EMPTY);
        }
    }
    breached
}

/// A collapse: a floor, a sand shelf over burning wood, a breached water basin,
/// sand and water at the low and left edges and on the top row.
pub fn collapse() -> World {
    let mut world = World::new(Generator::flat(0x1234, Bounds::new([-2, -2], [3, 4]))).unwrap();
    for x in -32..48 {
        world.set([x, 0], Cell::STONE);
    }
    for x in -12..=12 {
        world.set([x, 7], Cell::SAND);
        world.set([x, 8], Cell::SAND);
    }
    for x in -4..=4 {
        world.set([x, 6], Cell::WOOD);
    }
    world.set([0, 6], Cell::FIRE);
    for y in 1..14 {
        world.set([19, y], Cell::STONE);
        world.set([31, y], Cell::STONE);
    }
    for x in 20..31 {
        for y in 1..12 {
            world.set([x, y], Cell::WATER);
        }
    }
    for y in 20..26 {
        world.set([-32, y], Cell::SAND);
        world.set([-31, y], Cell::WATER);
    }
    world.set([5, 63], Cell::SAND);
    world.set([47, 63], Cell::WATER);
    world
}

/// The collapse's writes at a tick: the basin breached at tick 30, and at tick 9
/// grains that only a chunk across a corner (`[1, 1]`), below (`[2, 1]`) or to
/// the left (`[1, 2]`) can move.
pub fn script(tick: u32, set: &mut dyn FnMut([i32; 2], Cell)) {
    match tick {
        9 => {
            set([32, 32], Cell::SAND);
            set([40, 32], Cell::SAND);
            set([32, 40], Cell::WATER);
        }
        30 => {
            for y in 1..14 {
                set([19, y], Cell::EMPTY);
            }
        }
        _ => {}
    }
}

/// The architecture script's fixed 600-pass digest.
pub fn scripted_digest() -> u64 {
    let mut world = collapse();
    for tick in 0..600 {
        script(tick, &mut |cell, value| world.set(cell, value));
        world.step();
    }
    world.digest()
}
