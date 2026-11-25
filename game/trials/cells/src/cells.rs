//! `Cells`, the paged resource of committed chunks, and `Awake`, the activity
//! saved apart from it (LLP 1183.008.022 Z3, Z5).

use crate::{fnv64, Bounds, Cell, Chunk, Generator, LoadError, Place, CELLS};
use exact_game_core::PagedMap;
use std::cell::RefCell;
use std::rc::Rc;

/// Committed chunks by place. A row, once made, stays for the run: nothing calls
/// `remove`, so no commit moves another chunk's row. Rows equal to the generator's
/// are left out of the save, the digest and the difference. The generator's chunks
/// are cached beside the rows and shared, not copied, by a clone.
#[derive(Clone)]
pub struct Cells {
    pub(crate) generator: Generator,
    pub(crate) rows: PagedMap<Place, Chunk>,
    pub(crate) cache: Rc<RefCell<Cache>>,
}

/// The generator's chunks, made once each and found by their place.
#[derive(Clone, Default)]
pub(crate) struct Cache {
    index: Vec<u32>,
    chunks: Vec<Chunk>,
}

impl Cache {
    fn get(&mut self, generator: Generator, place: [i32; 2]) -> &Chunk {
        let b = generator.bounds;
        if self.index.is_empty() {
            self.index = vec![u32::MAX; b.area() as usize];
        }
        let height = (b.max[1] - b.min[1]) as usize;
        let at = (place[0] - b.min[0]) as usize * height + (place[1] - b.min[1]) as usize;
        if self.index[at] == u32::MAX {
            self.index[at] = self.chunks.len() as u32;
            self.chunks.push(generator.chunk(place));
        }
        &self.chunks[self.index[at] as usize]
    }

    pub fn len(&self) -> usize {
        self.chunks.len()
    }
}

impl Cells {
    pub(crate) fn new(generator: Generator) -> Self {
        Self {
            generator,
            rows: PagedMap::new(),
            cache: Rc::default(),
        }
    }

    pub fn generator(&self) -> Generator {
        self.generator
    }

    pub(crate) fn generated(&self, place: [i32; 2]) -> Chunk {
        *self.cache.borrow_mut().get(self.generator, place)
    }

    /// A chunk's cells: its row, the generator's, or stone outside the bounds.
    pub(crate) fn chunk(&self, place: [i32; 2]) -> Chunk {
        if !self.generator.bounds.contains(place) {
            return [Cell::STONE; CELLS];
        }
        self.rows
            .get(&Place(place))
            .copied()
            .unwrap_or_else(|| self.generated(place))
    }

    pub(crate) fn locate(cell: [i32; 2]) -> ([i32; 2], usize) {
        let place = [cell[0].div_euclid(16), cell[1].div_euclid(16)];
        let at = (cell[1].rem_euclid(16) * 16 + cell[0].rem_euclid(16)) as usize;
        (place, at)
    }

    pub fn get(&self, cell: [i32; 2]) -> Cell {
        let (place, at) = Self::locate(cell);
        self.chunk(place)[at]
    }

    /// Writes a chunk's row, whose cells the caller knows differ.
    pub(crate) fn put(&mut self, place: [i32; 2], chunk: Chunk, remove_equal: bool) {
        if remove_equal && chunk == self.generated(place) {
            self.rows.remove(&Place(place));
        } else {
            self.rows.insert(Place(place), chunk);
        }
    }

    fn differing(&self, keep_generated: bool) -> Vec<([i32; 2], Chunk)> {
        self.rows
            .iter()
            .filter(|(place, chunk)| keep_generated || **chunk != self.generated(place.0))
            .map(|(place, chunk)| (place.0, *chunk))
            .collect()
    }

    /// Rows a commit has made: those equal to the generator's among them.
    pub fn committed_rows(&self) -> usize {
        self.rows.len()
    }

    /// Rows the save holds: those that differ from the generator's.
    pub fn saved_rows(&self) -> usize {
        self.differing(false).len()
    }

    pub fn cache_entries(&self) -> usize {
        self.cache.borrow().len()
    }

    /// The generator's identity and the rows that differ from its chunks.
    pub(crate) fn save_into(&self, out: &mut Vec<u8>, keep_generated: bool) {
        let g = self.generator;
        put(out, &g.id.to_le_bytes());
        put(out, &g.version.to_le_bytes());
        put(out, &g.seed.to_le_bytes());
        for value in g.bounds.min.into_iter().chain(g.bounds.max) {
            put(out, &value.to_le_bytes());
        }
        let rows = self.differing(keep_generated);
        put(out, &(rows.len() as u32).to_le_bytes());
        for (place, chunk) in rows {
            put(out, &place[0].to_le_bytes());
            put(out, &place[1].to_le_bytes());
            out.extend(chunk.map(|cell| cell.0));
        }
    }

    pub fn save(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.save_into(&mut out, false);
        out
    }

    pub fn digest(&self) -> u64 {
        fnv64(&self.save())
    }

    /// Visits, in key order, the places whose cells differ from `before`'s, an
    /// absent row reading as the generator's chunk. Refuses another generator.
    pub fn changes(&self, before: &Cells, mut visit: impl FnMut([i32; 2])) {
        assert_eq!(
            self.generator, before.generator,
            "a difference is between two states of one world; fix: compare worlds of one generator"
        );
        self.rows.changes(&before.rows, |Place(place)| {
            if self.chunk(place) != before.chunk(place) {
                visit(place);
            }
        });
    }

    pub(crate) fn load(r: &mut Bytes) -> Result<Self, LoadError> {
        let generator = Generator {
            id: r.u64()?,
            version: r.u32()?,
            seed: r.u64()?,
            bounds: Bounds {
                min: [r.i32()?, r.i32()?],
                max: [r.i32()?, r.i32()?],
            },
        };
        generator.check()?;
        let mut cells = Cells::new(generator);
        let mut last = None;
        for _ in 0..r.u32()? {
            let place = [r.i32()?, r.i32()?];
            if !generator.bounds.contains(place) || last.is_some_and(|key| key >= place) {
                return Err(LoadError::Encoding);
            }
            let mut chunk = [Cell::EMPTY; CELLS];
            for (to, from) in chunk.iter_mut().zip(r.take(CELLS)?) {
                *to = Cell(*from);
            }
            cells.rows.insert(Place(place), chunk);
            last = Some(place);
        }
        Ok(cells)
    }
}

/// Activity, saved apart from cell content: a chunk's passes left awake, 2 while
/// a precondition holds in one of its blocks or a write reached it.
#[derive(Clone, Default)]
pub(crate) struct Awake {
    pub rows: PagedMap<Place, u8>,
}

impl Awake {
    pub fn places(&self) -> Vec<[i32; 2]> {
        self.rows.iter().map(|(place, _)| place.0).collect()
    }

    pub fn wake(&mut self, place: [i32; 2]) {
        if self.rows.get(&Place(place)) != Some(&2) {
            self.rows.insert(Place(place), 2);
        }
    }

    pub fn save_into(&self, out: &mut Vec<u8>) {
        put(out, &(self.rows.len() as u32).to_le_bytes());
        for (Place(place), count) in self.rows.iter() {
            put(out, &place[0].to_le_bytes());
            put(out, &place[1].to_le_bytes());
            out.push(*count);
        }
    }

    pub fn load(r: &mut Bytes, bounds: Bounds) -> Result<Self, LoadError> {
        let mut awake = Awake::default();
        let mut last = None;
        for _ in 0..r.u32()? {
            let place = [r.i32()?, r.i32()?];
            let count = r.byte()?;
            if !bounds.owns(place) || !(1..=2).contains(&count) || last.is_some_and(|k| k >= place)
            {
                return Err(LoadError::Encoding);
            }
            awake.rows.insert(Place(place), count);
            last = Some(place);
        }
        Ok(awake)
    }
}

fn put(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(bytes);
}

/// A reader of a save's little-endian fields.
pub(crate) struct Bytes<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Bytes<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }
    pub fn take(&mut self, len: usize) -> Result<&'a [u8], LoadError> {
        let end = self.at.checked_add(len).ok_or(LoadError::Encoding)?;
        let out = self.bytes.get(self.at..end).ok_or(LoadError::Encoding)?;
        self.at = end;
        Ok(out)
    }
    fn array<const N: usize>(&mut self) -> Result<[u8; N], LoadError> {
        Ok(self.take(N)?.try_into().unwrap())
    }
    pub fn byte(&mut self) -> Result<u8, LoadError> {
        Ok(self.take(1)?[0])
    }
    pub fn u32(&mut self) -> Result<u32, LoadError> {
        self.array().map(u32::from_le_bytes)
    }
    pub fn u64(&mut self) -> Result<u64, LoadError> {
        self.array().map(u64::from_le_bytes)
    }
    pub fn i32(&mut self) -> Result<i32, LoadError> {
        self.array().map(i32::from_le_bytes)
    }
    pub fn done(&self) -> bool {
        self.at == self.bytes.len()
    }
}
