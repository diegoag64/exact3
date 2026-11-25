//! A pass (LLP 1183.008.022 Z2, Z3): every awake chunk's 64 blocks, shifted one
//! cell on odd passes, then a commit, then the activity for the next pass.

use crate::rule::{finish, settle};
use crate::world::{Work, World};
use crate::{roll, Bounds, Cell, Chunk, Place, Seed, CELLS, CHUNK};

/// The lower-left cells of the blocks a pass steps where every chunk that may own
/// one is awake: a chunk's 64, shifted one cell on odd passes.
pub fn pass_blocks(bounds: Bounds, pass: u64) -> Vec<[i32; 2]> {
    let shift = (pass & 1) as i32;
    let mut out = Vec::new();
    for place in bounds.owners() {
        for by in (0..CHUNK).step_by(2) {
            for bx in (0..CHUNK).step_by(2) {
                out.push([place[0] * CHUNK + shift + bx, place[1] * CHUNK + shift + by]);
            }
        }
    }
    out
}

/// A pass's buffers, kept across passes and never saved: the owners, the chunks
/// their blocks read (sorted, each copied once), and the places raised awake.
#[derive(Clone, Default)]
pub(crate) struct Scratch {
    owners: Vec<[i32; 2]>,
    places: Vec<Place>,
    chunks: Vec<Chunk>,
    dirty: Vec<bool>,
    raised: Vec<Place>,
}

/// What a pass's blocks read besides their cells: the seed, the pass, and the
/// seeds that mutate the block loop.
struct Blocks {
    seed: u64,
    pass: u64,
    stream: u64,
    stride: usize,
    unbounded: bool,
    shared: bool,
    unchanged: bool,
    work: Work,
}

impl Blocks {
    /// Steps the blocks of one 16 by 16 area in place, its lower-left cell at
    /// `origin`: whether a cell changed and whether a precondition held.
    fn run(&mut self, area: &mut Chunk, origin: [i32; 2]) -> (bool, bool) {
        let (mut changed, mut pre_any) = (false, false);
        let mut by = 0;
        while by < CHUNK as usize - 1 {
            let mut bx = 0;
            while bx < CHUNK as usize - 1 {
                let at = by * 16 + bx;
                bx += self.stride;
                count(&mut self.work.blocks_visited);
                let cells = [area[at].0, area[at + 1].0, area[at + 16].0, area[at + 17].0];
                if cells == [0; 4] {
                    continue;
                }
                let settled = settle(cells);
                if settled.sideways == 0 && settled.cells == cells {
                    continue;
                }
                let mut next = settled.cells;
                if settled.sideways != 0 {
                    let lower = [origin[0] + (at % 16) as i32, origin[1] + (at / 16) as i32];
                    let draw = if self.shared {
                        self.stream = roll(self.stream, [0, 0], 0);
                        self.stream
                    } else {
                        roll(self.seed, lower, self.pass)
                    };
                    count(&mut self.work.rolls);
                    next = finish(settled, draw);
                }
                if self.unbounded {
                    for c in &mut next {
                        if *c & 0xf0 == 0x30 {
                            *c = 0x30;
                        }
                    }
                }
                pre_any |= !self.unchanged || next != cells;
                if next != cells {
                    changed = true;
                    [area[at], area[at + 1], area[at + 16], area[at + 17]] =
                        [Cell(next[0]), Cell(next[1]), Cell(next[2]), Cell(next[3])];
                }
            }
            by += self.stride;
        }
        (changed, pre_any)
    }
}

#[inline(always)]
fn count(_n: &mut u64) {
    #[cfg(debug_assertions)]
    {
        *_n += 1;
    }
}

/// An odd pass's area: the owner's cells from `[1, 1]`, the right chunk's first
/// column, the upper chunk's first row and the upper-right chunk's first cell.
fn gather(area: &mut Chunk, from: [&Chunk; 4]) {
    let [c, r, u, ru] = from;
    for y in 0..15 {
        area[y * 16..y * 16 + 15].copy_from_slice(&c[(y + 1) * 16 + 1..(y + 2) * 16]);
        area[y * 16 + 15] = r[(y + 1) * 16];
    }
    area[240..255].copy_from_slice(&u[1..16]);
    area[255] = ru[0];
}

fn scatter(area: &Chunk, chunks: &mut [Chunk], at: [usize; 4]) {
    let [c, r, u, ru] = at;
    for y in 0..15 {
        chunks[c][(y + 1) * 16 + 1..(y + 2) * 16].copy_from_slice(&area[y * 16..y * 16 + 15]);
        chunks[r][(y + 1) * 16] = area[y * 16 + 15];
    }
    chunks[u][1..16].copy_from_slice(&area[240..255]);
    chunks[ru][0] = area[255];
}

/// Where a chunk's cells changed: anywhere, in its first column above its corner,
/// in its first row right of its corner, and at its corner.
fn edges(old: &Chunk, new: &Chunk) -> [bool; 4] {
    if old == new {
        return [false; 4];
    }
    [
        true,
        (1..16).any(|y| old[y * 16] != new[y * 16]),
        old[1..16] != new[1..16],
        old[0] != new[0],
    ]
}

impl World {
    /// Steps the awake chunks one pass.
    pub fn step(&mut self) {
        self.work = Work::default();
        self.reset_storage_work();
        let mut s = std::mem::take(&mut self.scratch);
        s.owners.clear();
        if self.seeded(Seed::StepsSleepers) {
            s.owners.extend(self.cells.generator.bounds.owners());
        } else {
            s.owners
                .extend(self.awake.rows.iter().map(|(place, _)| place.0));
        }
        let odd = self.pass & 1 == 1;
        s.places.clear();
        s.places.extend(s.owners.iter().map(|&o| Place(o)));
        if odd {
            // Four sorted runs, merged by a sort that finds runs.
            for [dx, dy] in [[1, 0], [0, 1], [1, 1]] {
                for &[x, y] in &s.owners {
                    s.places.push(Place([x + dx, y + dy]));
                }
            }
            s.places.sort();
            s.places.dedup();
        }
        #[cfg(debug_assertions)]
        if self.reverse {
            s.owners.reverse();
        }
        s.chunks.clear();
        for &place in &s.places {
            s.chunks.push(self.cells.chunk(place.0));
        }
        s.dirty.clear();
        s.dirty.resize(s.places.len(), false);
        s.raised.clear();
        let mut blocks = Blocks {
            seed: self.cells.generator.seed,
            pass: self.pass,
            stream: roll(self.cells.generator.seed, [0, 0], self.pass),
            stride: if self.seeded(Seed::ScansInPlace) {
                1
            } else {
                2
            },
            unbounded: self.seeded(Seed::UnboundedSpread),
            shared: self.seeded(Seed::SharedStream),
            unchanged: self.seeded(Seed::SleepsWhenUnchanged),
            work: Work::default(),
        };
        let find = |places: &[Place], p: [i32; 2]| places.binary_search(&Place(p)).unwrap();
        let mut area = [Cell::EMPTY; CELLS];
        for &[x, y] in &s.owners {
            let c = find(&s.places, [x, y]);
            let pre = if odd {
                let at = [
                    c,
                    find(&s.places, [x + 1, y]),
                    find(&s.places, [x, y + 1]),
                    find(&s.places, [x + 1, y + 1]),
                ];
                gather(&mut area, at.map(|i| &s.chunks[i]));
                let out = blocks.run(&mut area, [x * CHUNK + 1, y * CHUNK + 1]);
                if out.0 {
                    scatter(&area, &mut s.chunks, at);
                    for i in at {
                        s.dirty[i] = true;
                    }
                }
                out.1
            } else {
                let out = blocks.run(&mut s.chunks[c], [x * CHUNK, y * CHUNK]);
                s.dirty[c] |= out.0;
                out.1
            };
            if pre {
                s.raised.push(Place([x, y]));
            }
        }
        self.work = blocks.work;
        self.commit(&mut s);
        s.raised.sort();
        s.raised.dedup();
        self.settle_awake(&s.raised);
        self.scratch = s;
        self.pass = self.pass.wrapping_add(1);
        self.read_storage_work();
    }

    /// Writes each changed chunk once and raises the owners of every block that
    /// holds a changed cell.
    fn commit(&mut self, s: &mut Scratch) {
        let skip_corner = self.seeded(Seed::WakeSkipsCorner);
        let remove = self.seeded(Seed::RemovalMovesARow);
        for (i, &Place([x, y])) in s.places.iter().enumerate() {
            if !s.dirty[i] || !self.cells.generator.bounds.contains([x, y]) {
                continue;
            }
            let [any, column, row, corner] = match self.cells.rows.get(&Place([x, y])) {
                Some(old) => edges(old, &s.chunks[i]),
                None => edges(&self.cells.generated([x, y]), &s.chunks[i]),
            };
            if !any {
                continue;
            }
            self.cells.put([x, y], s.chunks[i], remove);
            s.raised.push(Place([x, y]));
            if column {
                s.raised.push(Place([x - 1, y]));
            }
            if row {
                s.raised.push(Place([x, y - 1]));
            }
            if corner && !skip_corner {
                s.raised.push(Place([x - 1, y - 1]));
            }
        }
    }

    /// Activity for the next pass, by one merge of the awake entries with the
    /// sorted places a precondition or a write raised: a raised place is woken,
    /// another counts down and leaves at zero.
    fn settle_awake(&mut self, raised: &[Place]) {
        let old: Vec<(Place, u8)> = self.awake.rows.iter().map(|(p, c)| (*p, *c)).collect();
        let mut next = raised.iter().peekable();
        for (place, count) in old {
            while next.next_if(|p| **p < place).is_some() {}
            if next.next_if(|p| **p == place).is_some() {
                if count != 2 {
                    self.awake.rows.insert(place, 2);
                }
            } else if count > 1 {
                self.awake.rows.insert(place, count - 1);
            } else {
                self.awake.rows.remove(&place);
            }
        }
        for place in raised {
            if self.awake.rows.get(place).is_none() {
                self.awake.rows.insert(*place, 2);
            }
        }
    }
}
