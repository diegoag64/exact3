//! The world: content, activity and the pass, with its checkpoints and saves.

use crate::cells::{Awake, Bytes, Cells};
use crate::step::Scratch;
use crate::{fnv64, owners, Cell, Generator, LoadError, Seed};

/// Counted work of one pass, development builds only; a release reads zero.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Work {
    /// Blocks a pass visited: 64 for each chunk it stepped.
    pub blocks_visited: u64,
    /// Rolls drawn: one for each block where the roll decides.
    pub rolls: u64,
    /// Pages of `Cells` rows copied because a checkpoint shared them.
    pub content_pages: u64,
    /// Pages of `Awake` rows so copied.
    pub awake_pages: u64,
    /// Directory nodes of both maps so copied.
    pub directory_pages: u64,
    /// Bytes of rows those page copies moved.
    pub bytes_copied: u64,
}

/// A capture of content, activity and the pass. Its maps share every page with
/// the world it was taken from until one side writes.
#[derive(Clone)]
pub struct Checkpoint {
    cells: Cells,
    awake: Awake,
    pass: u64,
}

/// The complete hostless trial state.
#[derive(Clone)]
pub struct World {
    pub(crate) cells: Cells,
    pub(crate) awake: Awake,
    pub(crate) pass: u64,
    pub(crate) work: Work,
    pub(crate) scratch: Scratch,
    #[cfg(debug_assertions)]
    pub(crate) seed: Option<Seed>,
    #[cfg(debug_assertions)]
    pub(crate) reverse: bool,
}

impl World {
    /// Refuses an unknown generator or bounds of more than 2^20 chunks.
    pub fn new(generator: Generator) -> Result<Self, LoadError> {
        generator.check()?;
        let mut awake = Awake::default();
        for place in generator.initially_awake() {
            awake.wake(place);
        }
        Ok(Self::from_parts(Cells::new(generator), awake, 0))
    }

    fn from_parts(cells: Cells, awake: Awake, pass: u64) -> Self {
        Self {
            cells,
            awake,
            pass,
            work: Work::default(),
            scratch: Scratch::default(),
            #[cfg(debug_assertions)]
            seed: None,
            #[cfg(debug_assertions)]
            reverse: false,
        }
    }

    /// Mutates one path, for a check that must refuse it.
    #[cfg(debug_assertions)]
    pub fn seed(&mut self, seed: Seed) {
        self.seed = Some(seed);
    }

    /// Visits the awake chunks in descending key order, for a check that the
    /// order changes nothing.
    #[cfg(debug_assertions)]
    pub fn visit_in_reverse(&mut self) {
        self.reverse = true;
    }

    #[inline(always)]
    pub(crate) fn seeded(&self, _seed: Seed) -> bool {
        #[cfg(debug_assertions)]
        return self.seed == Some(_seed);
        #[cfg(not(debug_assertions))]
        false
    }

    pub fn generator(&self) -> Generator {
        self.cells.generator
    }

    pub fn cells(&self) -> &Cells {
        &self.cells
    }

    pub fn pass(&self) -> u64 {
        self.pass
    }

    pub fn get(&self, cell: [i32; 2]) -> Cell {
        self.cells.get(cell)
    }

    /// Writes one cell and wakes the chunks owning the blocks that hold it.
    /// Refuses a cell outside the bounds.
    pub fn set(&mut self, cell: [i32; 2], value: Cell) {
        let (place, at) = Cells::locate(cell);
        assert!(
            self.cells.generator.bounds.contains(place),
            "a cell write must be inside generator bounds"
        );
        let mut chunk = self.cells.chunk(place);
        if chunk[at] == value {
            return;
        }
        chunk[at] = value;
        self.cells.put(place, chunk, false);
        for owner in owners(cell, self.seeded(Seed::WakeSkipsCorner)) {
            self.awake.wake(owner);
        }
    }

    pub fn awake_chunks(&self) -> usize {
        self.awake.rows.len()
    }

    pub fn awake_places(&self) -> Vec<[i32; 2]> {
        self.awake.places()
    }

    /// Replaces activity with the named chunks, as a generator's initial activity
    /// does. Refuses a chunk that owns no block of the world.
    pub fn set_awake_chunks(&mut self, places: &[[i32; 2]]) {
        self.awake = Awake::default();
        for place in places {
            assert!(
                self.cells.generator.bounds.owns(*place),
                "an awake chunk must own a block of the world"
            );
            self.awake.wake(*place);
        }
    }

    pub fn committed_rows(&self) -> usize {
        self.cells.committed_rows()
    }

    pub fn saved_rows(&self) -> usize {
        self.cells.saved_rows()
    }

    pub fn cache_entries(&self) -> usize {
        self.cells.cache_entries()
    }

    pub fn checkpoint(&mut self) -> Checkpoint {
        self.reset_storage_work();
        Checkpoint {
            cells: self.cells.clone(),
            awake: self.awake.clone(),
            pass: self.pass,
        }
    }

    pub fn fork(checkpoint: &Checkpoint) -> Self {
        Self::from_parts(
            checkpoint.cells.clone(),
            checkpoint.awake.clone(),
            checkpoint.pass,
        )
    }

    /// Installs a checkpoint. The generator's cached chunks are kept where the
    /// checkpoint's generator is this one's, id, version, seed and bounds.
    pub fn restore(&mut self, checkpoint: &Checkpoint) {
        let cache = self.cells.cache.clone();
        let same = self.cells.generator == checkpoint.cells.generator;
        self.cells = checkpoint.cells.clone();
        if same {
            self.cells.cache = cache;
        }
        self.awake = checkpoint.awake.clone();
        self.pass = checkpoint.pass;
        self.work = Work::default();
        self.reset_storage_work();
    }

    pub fn work(&self) -> Work {
        self.work
    }

    pub fn digest(&self) -> u64 {
        fnv64(&self.save())
    }

    /// `Cells`' own save bytes: the generator and the rows that differ from it.
    pub fn content_save(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.cells
            .save_into(&mut out, self.seeded(Seed::KeepsGenerated));
        out
    }

    /// Content, the whole pass, then activity.
    pub fn save(&self) -> Vec<u8> {
        let mut out = b"CELL2".to_vec();
        out.extend(self.content_save());
        out.extend(self.pass.to_le_bytes());
        self.awake.save_into(&mut out);
        out
    }

    /// Refuses another format, an unknown generator, and malformed rows.
    pub fn load(bytes: &[u8]) -> Result<Self, LoadError> {
        let mut r = Bytes::new(bytes);
        if r.take(5)? != b"CELL2" {
            return Err(LoadError::Header);
        }
        let cells = Cells::load(&mut r)?;
        let pass = r.u64()?;
        let awake = Awake::load(&mut r, cells.generator.bounds)?;
        if !r.done() {
            return Err(LoadError::Encoding);
        }
        Ok(Self::from_parts(cells, awake, pass))
    }

    #[cfg(debug_assertions)]
    pub(crate) fn reset_storage_work(&self) {
        self.cells.rows.work().reset();
        self.cells.rows.directory_work().reset();
        self.awake.rows.work().reset();
        self.awake.rows.directory_work().reset();
    }

    #[cfg(not(debug_assertions))]
    pub(crate) fn reset_storage_work(&self) {}

    #[cfg(debug_assertions)]
    pub(crate) fn read_storage_work(&mut self) {
        let rows = self.cells.rows.work().counters();
        let awake = self.awake.rows.work().counters();
        let dirs = [
            self.cells.rows.directory_work().counters(),
            self.awake.rows.directory_work().counters(),
        ];
        self.work.content_pages = rows.pages_copied();
        self.work.awake_pages = awake.pages_copied();
        self.work.directory_pages = dirs.iter().map(|d| d.pages_copied()).sum();
        self.work.bytes_copied = rows.bytes_copied() + awake.bytes_copied();
    }

    #[cfg(not(debug_assertions))]
    pub(crate) fn read_storage_work(&mut self) {}
}
