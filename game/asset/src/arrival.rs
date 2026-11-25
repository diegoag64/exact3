//! Pictures as a host holds them (LLP 1183.006 B6 to B8).
//!
//! - **The shelf** ([`Shelf`]): the catalogue and whether the `start` group has
//!   arrived, shared by the producer that draws pictures by handle and the host
//!   that writes them. It holds no pixel: the producer keeps a layer's.
//! - **Arrival** ([`Arrival`]): each record of the `start` group, given by its
//!   digest, is checked against it and opened with the reader; then its rows are
//!   decoded in the catalogue's order, a row at a time, into one staging buffer
//!   and written into its layer, at most a bound of bytes a step. A record is
//!   dropped once its rows are written.
//!
//! Where a step's writes are split depends on the records and the bound alone,
//! never on when a record came: what a host draws first is the same on every host.

use crate::catalogue::{Catalogue, Entry, Place};
use crate::record::{self, PictureRecord, ReadSeed, Rect, Refused, Sampling, Seeded};
use exact_game_core::data::{fnv1a, Hasher};
use std::cell::RefCell;
use std::rc::Rc;

/// The `start` group's hash: a handle is in it unless its settings say otherwise.
pub const START: u64 = fnv1a(b"start");

/// The catalogue, checked, and whether `start` has arrived; cloned, it is shared.
#[derive(Clone, Default)]
pub struct Shelf(Rc<RefCell<(Vec<u8>, bool)>>);

/// A picture's rectangle as the catalogue places it: where (an array, or its
/// producer's own texture), how it is sampled, its layer, and the rectangle in
/// layer pixels with its name's hash and its pivot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Found {
    pub place: Place,
    pub sampling: Sampling,
    pub layer: u32,
    pub rect: Rect,
}

/// Where a picture's rectangle is drawn from in an array: its sampling, its
/// layer and the rectangle `[x, y, width, height]` in layer pixels.
pub type Placed = (Sampling, u32, [u32; 4]);

impl Shelf {
    /// A layer's side and the nearest and the linear array's layers, once a
    /// catalogue is shelved.
    pub fn arrays(&self) -> Option<(u32, [u32; 2])> {
        let c = Catalogue::checked(&self.0.borrow().0).map(|c| (c.layer, c.pools));
        c
    }

    /// Rectangle `frame` of `picture` as the catalogue places it, once every
    /// record of `start` has arrived and been written; none for a picture not
    /// arrived or not in the catalogue, or a frame past its last.
    pub fn find(&self, picture: u64, frame: u32) -> Option<Found> {
        let s = self.0.borrow();
        let c = Catalogue::checked(&s.0)?;
        let e = c.find(picture).filter(|e| s.1 && e.group == START)?;
        let rect = c.rect(&e, frame)?;
        let (place, sampling, layer) = (e.place, e.sampling, e.layer);
        Some(Found {
            place,
            sampling,
            layer,
            rect,
        })
    }

    /// [`find`](Self::find) for a picture in an array; none for one elsewhere,
    /// and the look then draws its placeholder.
    pub fn placed(&self, picture: u64, frame: u32) -> Option<Placed> {
        let f = self
            .find(picture, frame)
            .filter(|f| f.place <= Place::Linear)?;
        let r = f.rect;
        Some((f.sampling, f.layer, [r.x, r.y, r.w, r.h]))
    }
}

/// One record `start` waits for: its catalogue row and, once given, its bytes.
struct Wanted {
    entry: Entry,
    bytes: Option<Vec<u8>>,
}

/// Where a step writes rows: a picture's sampling, its layer, the rectangle and
/// its rows.
pub type Write<'a> = &'a mut dyn FnMut(Sampling, u32, [u32; 4], &[u8]);

/// A refusal of arrival: why, and the handle whose record it was.
pub type Missed = (Refused, u64);

/// The arrival of `start`'s pictures (B7, B8).
pub struct Arrival {
    shelf: Shelf,
    wanted: Vec<Wanted>,
    at: usize,
    row: u32,
    staging: Vec<u8>,
    above: Vec<u8>,
    bound: u32,
    seeds: Seeded,
    /// Rows decoded, for a check that a steady frame does no asset work.
    #[doc(hidden)]
    pub rows: u64,
    /// Indices and rectangles a check of a record's data visited, for a check
    /// that each record's is checked once.
    #[doc(hidden)]
    pub visits: u64,
}

/// Whether record `p`, `len` bytes, is the picture row `e` of `c` places: its
/// bytes, size, sampling, border and every rectangle, the record's moved by the
/// row's origin. Returns the rectangles compared.
fn alike(c: &Catalogue, e: &Entry, p: &PictureRecord, len: usize) -> Option<u64> {
    let moved = |r: Rect| Rect {
        x: r.x.saturating_add(e.origin[0]),
        y: r.y.saturating_add(e.origin[1]),
        ..r
    };
    let same = len == e.bytes as usize
        && [p.width, p.height] == e.size
        && (p.sampling, p.border) == (e.sampling, e.border);
    let rects = (0..=p.frames()).all(|i| c.rect(e, i) == p.rect(i).map(moved));
    (same && rects).then_some(u64::from(p.frames()) + 1)
}

/// The staging a step writes rows into: the largest picture, or the bound.
fn staging(wanted: &[Wanted], bound: u32) -> Vec<u8> {
    let most = wanted
        .iter()
        .map(|w| pitch(&w.entry) * w.entry.size[1] as usize);
    vec![0; most.max().unwrap_or(0).min(bound as usize)]
}

/// A row of `bytes` four bytes a pixel, in a step's staging.
fn pitch(e: &Entry) -> usize {
    e.size[0] as usize * 4
}

impl Arrival {
    /// Checks `catalogue` and shelves it: arrival then waits for each picture of
    /// `start` placed in an array, in the catalogue's order, writing at most
    /// `bound` bytes a step.
    pub fn begin(shelf: &Shelf, catalogue: Vec<u8>, bound: u32) -> Result<Arrival, Refused> {
        let c = Catalogue::read(&catalogue)?;
        let entries = (0..c.len()).filter_map(|i| c.entry(i));
        let wanted: Vec<Wanted> = entries
            .filter(|e| e.group == START && e.place <= Place::Linear)
            .map(|entry| Wanted { entry, bytes: None })
            .collect();
        let widest = wanted.iter().map(|w| pitch(&w.entry)).max().unwrap_or(0);
        let staging = staging(&wanted, bound);
        *shelf.0.borrow_mut() = (catalogue, false);
        Ok(Arrival {
            shelf: shelf.clone(),
            wanted,
            at: 0,
            row: 0,
            staging,
            above: Vec::with_capacity(widest),
            bound,
            seeds: Seeded::default(),
            rows: 0,
            visits: 0,
        })
    }

    /// Arrival with a check broken.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn seed(&mut self, seed: ReadSeed) {
        self.seeds = Seeded(Some(seed));
        if seed == ReadSeed::WrittenWhole {
            self.staging = staging(&self.wanted, u32::MAX);
        }
    }

    /// The bytes a step writes, at most.
    pub fn bound(&mut self, bytes: u32) {
        (self.bound, self.staging) = (bytes, staging(&self.wanted, bytes));
    }

    /// The digests of the records not yet given, in the order they are written.
    pub fn wanted(&self) -> impl Iterator<Item = u64> + '_ {
        let waiting = self.wanted[self.at..].iter().filter(|w| w.bytes.is_none());
        waiting.map(|w| w.entry.digest)
    }

    /// Gives the record whose digest is `digest`: refused where its bytes do not
    /// hash to it, the reader refuses it, or it is not the picture a row that
    /// names it places, with that row's handle; nothing is taken then. A record
    /// no row waits for is ignored. Its data is checked here, once.
    pub fn record(&mut self, digest: u64, bytes: Vec<u8>) -> Result<(), Missed> {
        let waits = |w: &Wanted| w.entry.digest == digest && w.bytes.is_none();
        let rows: Vec<usize> = (self.at..self.wanted.len())
            .filter(|&i| waits(&self.wanted[i]))
            .collect();
        let Some(&first) = rows.first() else {
            return Ok(());
        };
        let refused = |why| (why, self.wanted[first].entry.handle);
        let mut h = Hasher::new();
        h.bytes(&bytes);
        if h.finish() != digest && !self.seeds.has(ReadSeed::DigestUnchecked) {
            return Err(refused(Refused::Digest));
        }
        let p = record::opened(&bytes, Seeded::default()).map_err(refused)?;
        let mut visits = p.data(Seeded::default()).map_err(refused)?;
        let shelf = self.shelf.0.borrow();
        let c = Catalogue::checked(&shelf.0).ok_or(refused(Refused::Unlike))?;
        for &i in &rows {
            let e = &self.wanted[i].entry;
            visits += alike(&c, e, &p, bytes.len()).ok_or((Refused::Unlike, e.handle))?;
        }
        drop(shelf);
        self.visits += visits;
        for &i in &rows {
            self.wanted[i].bytes = Some(bytes.clone());
        }
        Ok(())
    }

    /// The handle of the first record not given: a host that cannot fetch it
    /// refuses arrival with it ([`Refused::Absent`]).
    pub fn missing(&self) -> Option<u64> {
        let waiting = self.wanted[self.at..].iter().find(|w| w.bytes.is_none());
        waiting.map(|w| w.entry.handle)
    }

    /// Writes rows of the records given, in order, until `bound` bytes are
    /// written or the next record has not come: `write` takes a picture's
    /// sampling, its layer, the rectangle and its rows. True once every record
    /// of `start` is written; the shelf then says so.
    pub fn step(&mut self, write: Write<'_>) -> Result<bool, Missed> {
        let whole = self.seeds.has(ReadSeed::WrittenWhole);
        let mut room = [self.bound as usize, usize::MAX][usize::from(whole)];
        while let Some(w) = self.wanted.get(self.at) {
            let Some(bytes) = &w.bytes else { break };
            let (e, n) = (w.entry, pitch(&w.entry));
            let refused = |why| (why, e.handle);
            let record = record::opened(bytes, Seeded::default()).map_err(refused)?;
            if self.seeds.has(ReadSeed::CheckedEachStep) {
                self.visits += record.data(Seeded::default()).map_err(refused)?;
            }
            let rows = (room / n).min((e.size[1] - self.row) as usize) as u32;
            if rows == 0 {
                if room == self.bound as usize || whole {
                    return Err((Refused::Bound, e.handle));
                }
                break;
            }
            let staging = &mut self.staging[..rows as usize * n];
            for (i, out) in staging.chunks_exact_mut(n).enumerate() {
                let y = self.row + i as u32;
                let above = (y > 0).then_some(&self.above[..]);
                record.row_into(y, above, out).map_err(refused)?;
                self.above.clear();
                self.above.extend_from_slice(out);
            }
            self.rows += u64::from(rows);
            let rect = [e.origin[0], e.origin[1] + self.row, e.size[0], rows];
            write(e.sampling, e.layer, rect, staging);
            (room, self.row) = (room - rows as usize * n, self.row + rows);
            if self.row == e.size[1] {
                (self.wanted[self.at].bytes, self.at, self.row) = (None, self.at + 1, 0);
            }
        }
        let done = self.at == self.wanted.len();
        self.shelf.0.borrow_mut().1 = done;
        Ok(done)
    }
}
