//! Copies: what a tick's page copies cost while a capture is held.
//!
//! Five saved inline columns of 200 bytes an entity. A tick writes the 40-byte pose
//! and one 8-byte column of the entities that move. Beside the engine's pages, a
//! journal on the same pages: it saves a row's old bytes at its first write after a
//! capture, and the whole page once a quarter of its rows are saved.

use crate::scramble;
use exact_game_core::math::Pose;
use exact_game_core::*;
use std::collections::VecDeque;
use std::mem::MaybeUninit;

#[derive(Clone, Copy, Data)]
pub struct Placed {
    pub pose: Pose,
}

#[derive(Clone, Copy, Data)]
pub struct Stamp {
    pub at: u64,
}

#[derive(Clone, Copy, Data)]
pub struct Shell {
    pub values: [f32; 12],
}

#[derive(Clone, Copy, Data)]
pub struct Cargo {
    pub values: [f32; 12],
}

#[derive(Clone, Copy, Data)]
pub struct Trim {
    pub values: [f32; 14],
}

/// Marks an entity that moves. It holds no bytes.
#[derive(Clone, Copy, Data)]
pub struct Mover;

components! { saved: [Placed, Stamp, Shell, Cargo, Trim, Mover] }

/// The bytes of a row a tick writes: its pose and its stamp.
const WRITTEN: u64 = 48;

/// Which entities move: a percentage, in consecutive indexes or scattered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
pub struct Moving {
    pub entities: u32,
    pub percent: u32,
    pub clustered: bool,
}

impl Moving {
    pub fn moves(&self, i: u32) -> bool {
        match self.clustered {
            true => (i as u64) < self.entities as u64 * self.percent as u64 / 100,
            false => scramble(i) % 100 < self.percent,
        }
    }
}

/// The world a tick's copies are measured in, in pages of `ROWS` rows.
pub struct Copies<const ROWS: usize>;

impl<const ROWS: usize> Game for Copies<ROWS> {
    type Args = Moving;
    fn registration() -> Registration {
        Registration::new().list(list()).page_rows(ROWS)
    }
    fn setup(w: &mut World, moving: &Moving) {
        for i in 0..moving.entities {
            let (shell, cargo) = (Shell { values: [1.0; 12] }, Cargo { values: [2.0; 12] });
            let rest = (Stamp { at: 0 }, shell, cargo, Trim { values: [3.0; 14] });
            let entity = w.spawn((
                Placed {
                    pose: Pose::IDENTITY,
                },
                rest.0,
                rest.1,
                rest.2,
                rest.3,
            ));
            if moving.moves(i) {
                w.insert(entity, Mover);
            }
        }
    }
    fn tick(w: &mut World, _: &Input, _: &Moving) {
        let at = w.tick().0;
        for (_, (mut placed, mut stamp)) in w
            .query::<(&mut Placed, &mut Stamp)>()
            .with::<Mover>()
            .iter()
        {
            placed.pose.translation.x += 1.0;
            stamp.at = at;
        }
    }
}

/// When a capture is taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cadence {
    None,
    EveryTick,
    EightHeld,
}

/// One cell of the copies table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    pub moving: Moving,
    pub rows: usize,
    pub cadence: Cadence,
}

/// Every cell, in the table's order.
pub fn cells() -> Vec<Cell> {
    let mut cells = Vec::new();
    for entities in crate::SIZES {
        for (percent, clustered) in [(1, true), (1, false), (10, true), (10, false), (100, true)] {
            for rows in [512, 64] {
                for cadence in [Cadence::None, Cadence::EveryTick, Cadence::EightHeld] {
                    let moving = Moving {
                        entities,
                        percent,
                        clustered,
                    };
                    cells.push(Cell {
                        moving,
                        rows,
                        cadence,
                    });
                }
            }
        }
    }
    cells
}

/// What a tick of a cell must cost, from the cell alone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Law {
    /// Pages of each written column that hold an entity that moves.
    pub pages: u64,
    /// Bytes a tick copies: nothing with no capture, and the written pages of the
    /// two written columns under one.
    pub copied: u64,
    /// Bytes of canonical encoding `hash()` reads after a tick: the rows of the
    /// written pages.
    pub hashed: u64,
}

impl Cell {
    pub fn law(&self) -> Law {
        let (rows, entities) = (self.rows as u32, self.moving.entities);
        let mut law = Law::default();
        for page in 0..entities.div_ceil(rows) {
            let present = rows.min(entities - page * rows);
            if (page * rows..page * rows + present).any(|i| self.moving.moves(i)) {
                law.pages += 1;
                law.hashed += present as u64 * WRITTEN;
            }
        }
        if self.cadence != Cadence::None {
            law.copied = law.pages * rows as u64 * WRITTEN;
        }
        law
    }

    fn world(&self) -> Sim {
        let made = match self.rows {
            64 => Sim::new::<Copies<64>>(self.moving, 1, Identity::default()),
            _ => Sim::new::<Copies<512>>(self.moving, 1, Identity::default()),
        };
        let mut sim = made.expect("the bench's registration holds");
        sim.hold_confirmation();
        sim
    }
}

/// A cell's world, running under its cadence.
pub struct Run {
    pub sim: Sim,
    held: VecDeque<Checkpoint>,
    cadence: Cadence,
}

impl Run {
    /// The world after enough ticks that the pool and the captures are steady.
    pub fn new(cell: Cell) -> Run {
        let mut run = Run {
            sim: cell.world(),
            held: VecDeque::new(),
            cadence: cell.cadence,
        };
        (0..10).for_each(|_| run.tick());
        run
    }

    /// One tick, then the capture its cadence takes.
    pub fn tick(&mut self) {
        self.sim.step(1);
        match self.cadence {
            Cadence::None => {}
            Cadence::EveryTick => {
                self.held.clear();
                self.held.push_back(self.sim.checkpoint());
            }
            Cadence::EightHeld => {
                self.held.push_back(self.sim.checkpoint());
                if self.held.len() > 8 {
                    self.held.pop_front();
                }
            }
        }
    }

    /// The bytes one tick copied and the bytes the hash after it encoded, by the
    /// engine's counters. Both are zero in a build that does not count.
    pub fn counted(&mut self) -> (u64, u64) {
        self.sim.hash();
        self.sim.reset_counters();
        self.tick();
        let copied = self.sim.counters().bytes_copied();
        self.sim.reset_counters();
        self.sim.hash();
        (copied, self.sim.counters().bytes_hashed())
    }
}

/// The alternative that is proportional to rows: old bytes, saved before a write.
#[derive(Default)]
pub struct Journal {
    rows: usize,
    /// A bit for each row saved since the capture.
    saved: Vec<u64>,
    /// Rows saved in each page, or `u32::MAX` once the page is saved whole.
    count: Vec<u32>,
    log: Vec<(u32, Placed, Stamp)>,
    whole: Vec<u32>,
    pages: (Vec<MaybeUninit<Placed>>, Vec<MaybeUninit<Stamp>>),
    /// Bytes saved since the capture.
    pub bytes: u64,
}

impl Journal {
    /// Starts a journal at a capture.
    fn begin(&mut self, cell: Cell) {
        let entities = cell.moving.entities as usize;
        *self = Journal {
            rows: cell.rows,
            ..std::mem::take(self)
        };
        self.saved.clear();
        self.saved.resize(entities.div_ceil(64), 0);
        self.count.clear();
        self.count.resize(entities.div_ceil(cell.rows), 0);
        self.log.clear();
        self.pages.0.clear();
        self.pages.1.clear();
        self.bytes = 0;
    }

    /// Saves a row's bytes, if this is its first write since the capture and its
    /// page is not yet saved whole.
    #[inline]
    fn note(&mut self, index: u32, placed: &Placed, stamp: &Stamp) {
        let page = index as usize / self.rows;
        let (word, bit) = (index as usize / 64, 1u64 << (index % 64));
        if self.count[page] == u32::MAX || self.saved[word] & bit != 0 {
            return;
        }
        self.saved[word] |= bit;
        self.log.push((index, *placed, *stamp));
        self.bytes += WRITTEN;
        self.count[page] += 1;
        if self.count[page] as usize * 4 >= self.rows {
            self.count[page] = u32::MAX;
            self.whole.push(page as u32);
        }
    }

    /// A tick under the journal, with no capture held: the rows about to be written
    /// are saved, then the tick writes them.
    pub fn tick(&mut self, sim: &mut Sim) {
        sim.edit(|w| {
            for (entity, (placed, stamp)) in w.query::<(&Placed, &Stamp)>().with::<Mover>().iter() {
                self.note(entity.index, placed, stamp);
            }
        });
        {
            let w = sim.world();
            let (placed, stamps) = (w.pages::<Placed>(), w.pages::<Stamp>());
            for page in self.whole.drain(..) {
                let rows = placed.page(page as usize).map(|page| page.rows());
                self.pages.0.extend_from_slice(rows.unwrap_or_default());
                let rows = stamps.page(page as usize).map(|page| page.rows());
                self.pages.1.extend_from_slice(rows.unwrap_or_default());
                self.bytes += self.rows as u64 * WRITTEN;
            }
        }
        sim.step(1);
    }
}

/// A cell's world under the journal: a new journal at each tick, as a capture at
/// each tick would start one.
pub struct Journaled {
    sim: Sim,
    journal: Journal,
    cell: Cell,
}

impl Journaled {
    pub fn new(cell: Cell) -> Journaled {
        let mut run = Journaled {
            sim: cell.world(),
            journal: Journal::default(),
            cell,
        };
        for _ in 0..10 {
            run.tick();
        }
        run
    }

    /// One tick, and the bytes the journal saved for it.
    pub fn tick(&mut self) -> u64 {
        self.journal.begin(self.cell);
        self.journal.tick(&mut self.sim);
        self.journal.bytes
    }
}

/// The times of one cell, in nanoseconds.
pub struct Times {
    pub tick: f64,
    /// `hash()` after a tick.
    pub hash: f64,
    /// A restore that goes back eight ticks.
    pub restore: f64,
    /// A tick under the journal, and the bytes it saved.
    pub journal: f64,
    pub journal_bytes: u64,
}

/// Times one cell.
#[cfg(not(target_arch = "wasm32"))]
pub fn measure(cell: Cell) -> Times {
    use std::hint::black_box;
    const TICKS: u32 = 24;
    let mut run = Run::new(cell);
    let tick = crate::least(5, || (0..TICKS).for_each(|_| run.tick())) / TICKS as f64;
    let mut hash = f64::INFINITY;
    for _ in 0..5 {
        run.tick();
        hash = hash.min(crate::least(1, || {
            black_box(run.sim.hash());
        }));
    }
    let mut restore = f64::INFINITY;
    for _ in 0..5 {
        let checkpoint = run.sim.checkpoint();
        (0..8).for_each(|_| run.tick());
        let back = crate::least(1, || {
            run.sim.restore(&checkpoint).expect("nothing is confirmed")
        });
        restore = restore.min(back);
    }
    let mut journaled = Journaled::new(cell);
    let journal_bytes = journaled.tick();
    let journal = crate::least(5, || {
        (0..TICKS).for_each(|_| {
            journaled.tick();
        })
    }) / TICKS as f64;
    Times {
        tick,
        hash,
        restore,
        journal,
        journal_bytes,
    }
}

/// The cells, for a host that times them from outside: how many there are, one
/// parameter of one, a run of one, its ticks, and its end.
#[cfg(target_arch = "wasm32")]
mod host {
    use super::*;

    #[no_mangle]
    pub extern "C" fn copies_cells() -> u32 {
        cells().len() as u32
    }

    #[no_mangle]
    pub extern "C" fn copies_param(cell: u32, which: u32) -> u32 {
        let cell = cells()[cell as usize];
        match which {
            0 => cell.moving.entities,
            1 => cell.moving.percent,
            2 => cell.moving.clustered as u32,
            3 => cell.rows as u32,
            _ => cell.cadence as u32,
        }
    }

    #[no_mangle]
    pub extern "C" fn copies_new(cell: u32) -> *mut Run {
        Box::into_raw(Box::new(Run::new(cells()[cell as usize])))
    }

    /// # Safety
    /// `run` came from `copies_new` and has not been passed to `copies_free`.
    #[no_mangle]
    pub unsafe extern "C" fn copies_ticks(run: *mut Run, ticks: u32) {
        // SAFETY: the caller's contract: the pointer is a live, unshared `Run`.
        let run = unsafe { &mut *run };
        (0..ticks).for_each(|_| run.tick());
    }

    /// # Safety
    /// `run` came from `copies_new` and is not used again.
    #[no_mangle]
    pub unsafe extern "C" fn copies_free(run: *mut Run) {
        // SAFETY: the caller's contract: the pointer came from `Box::into_raw`.
        drop(unsafe { Box::from_raw(run) });
    }
}
