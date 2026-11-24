//! Scenes, prefabs and tables as content (LLP 1183.004): the bundle a bake writes
//! (K17), supplied to a world by its digest as the content resource [`Scenes`]
//! and resolved against the build before it is installed (K19, K32). A game that
//! names no scene links nothing of this crate.

#![forbid(unsafe_code)]

mod bundle;
mod refusal;
mod resolve;

pub use bundle::{Bundle, Hole, KeyPath, Node, Part, Row, Schema, Source, Table, FORMAT};
pub use resolve::resolve;
#[cfg(debug_assertions)]
#[doc(hidden)]
pub use resolve::resolve_seeded;

use exact_game_core::data::{self, DecodeError, Reader, Shape, Writer};
use exact_game_core::{components, Data};
use std::rc::Rc;

components! {
    resources: [Scenes],
}

/// A game's baked content as one resource: the bundle, whose canonical encoding
/// is what its digest names, and beside it the form resolving derived (rows in
/// the build's layout, each hole's offset), which is never encoded, saved or
/// hashed. A checkpoint captures both, so neither a restore nor a fork resolves.
#[derive(Clone)]
pub struct Scenes {
    bundle: Rc<Bundle>,
    resolved: Rc<Resolved>,
}

/// What a resolve derived: for each part, each row's literal in the build's
/// layout (none where it is the baked one) and each hole as its row, its offset
/// and its index in the part, sorted by row and offset; for each table, its rows
/// in the build's layout (none where they are the baked ones) and their offsets.
#[derive(Default)]
pub(crate) struct Resolved {
    pub parts: Vec<ResolvedPart>,
    pub tables: Vec<ResolvedTable>,
    #[cfg(debug_assertions)]
    pub work: std::cell::Cell<Work>,
}

pub(crate) struct ResolvedPart {
    pub rows: Vec<Option<Vec<u8>>>,
    pub holes: Vec<[u32; 3]>,
}

pub(crate) struct ResolvedTable {
    pub rows: Option<Vec<u8>>,
    pub at: Vec<u32>,
}

/// The bytes a resolve's passes read, wrote and decoded, each counted by the
/// pass as it ran, so its check states its law (LLP 1183.004 §7): converting
/// reads each baked row byte once and writes each resolved byte once, and
/// under the build's own schema neither; a walk reads a row under the build's
/// own schema once, and a filled row with holes once to find them again;
/// validation decodes each filled row byte once.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Work {
    pub read: u64,
    pub written: u64,
    pub walked: u64,
    pub validated: u64,
}

/// A resolve's behaviour broken on purpose, for the check that must refuse it.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seed {
    /// Parameters spliced into the baked layout, its rows left unconverted.
    BakedLayout = 1,
    /// Rows converted, each hole left at its offset in the baked layout.
    BakedOffsets = 2,
    /// No row validated where the carried schema is the build's.
    EqualUnvalidated = 3,
    /// Every row converted, its schema the build's or not.
    AlwaysConvert = 4,
    /// Holes at one offset kept in the bundle's order, not the build's.
    BakedOrder = 5,
    /// Every row converted twice.
    ConvertTwice = 6,
    /// Each parameter hole filled with zeros, not its probe.
    LeastFill = 7,
    /// A field added with no default refused at its schema, under a hole too.
    DefaultAtSchema = 8,
    /// No parameter field's capacities compared with its place's.
    Unfitted = 9,
    /// No row's encoding compared with its bytes.
    Uncanonical = 10,
    /// A type listed for tools taken for no saved column.
    ListedNoColumn = 11,
    /// A sequence's count compared with the bytes that remain, its holes not.
    CountInBytes = 12,
}

impl Seed {
    #[cfg(debug_assertions)]
    fn of(n: u8) -> Option<Seed> {
        use Seed::*;
        [
            BakedLayout,
            BakedOffsets,
            EqualUnvalidated,
            AlwaysConvert,
            BakedOrder,
            ConvertTwice,
            LeastFill,
            DefaultAtSchema,
            Unfitted,
            Uncanonical,
            ListedNoColumn,
            CountInBytes,
        ]
        .into_iter()
        .find(|s| *s as u8 == n)
    }
}

/// The most bytes a bundle's encoding holds: 256 MiB, the ceiling of what a
/// check's values hold together. A bake that would write more is refused
/// before it is expanded, and supplied bytes past it are refused before they
/// are decoded.
pub const HELD: usize = 1 << 28;

impl Data for Scenes {
    fn encode(&self, w: &mut Writer) {
        self.bundle.encode(w);
    }
    /// The bundle as baked, not yet resolved: a content resource is resolved
    /// before it is installed.
    /// Supplied content is decoded from its own bytes, refused past [`HELD`].
    fn decode(r: &mut Reader) -> Result<Self, DecodeError> {
        if r.rest().len() > HELD {
            let (at, what) = (r.position(), "a scene bundle of at most 256 MiB");
            return Err(DecodeError::Invalid { at, what });
        }
        Ok(Scenes::new(Bundle::decode(r)?))
    }
    fn shape() -> Shape {
        Bundle::shape()
    }
    fn skip(r: &mut Reader) -> Result<(), DecodeError> {
        Bundle::skip(r)
    }
}

impl data::Named for Scenes {
    const NAME: &'static str = "exact.scene.scenes";
}

impl data::SavedField for Scenes {
    const INLINE: bool = false;
}

impl Scenes {
    /// A bundle, not yet resolved.
    pub fn new(bundle: Bundle) -> Scenes {
        Scenes {
            bundle: Rc::new(bundle),
            resolved: Rc::default(),
        }
    }

    /// The bundle as baked.
    pub fn bundle(&self) -> &Bundle {
        &self.bundle
    }

    /// The index of the scene or prefab of id `id`.
    pub fn part(&self, id: u64) -> Option<usize> {
        self.bundle.parts.binary_search_by_key(&id, |p| p.id).ok()
    }

    /// A row's literal in the build's layout, with nothing where a hole stands.
    pub fn literal(&self, part: usize, row: usize) -> &[u8] {
        let resolved = self.resolved.parts[part].rows[row].as_deref();
        resolved.unwrap_or(&self.bundle.parts[part].rows[row].bytes)
    }

    /// Appends a row of a part in the build's layout, each hole filled by `fill`
    /// with its source's canonical encoding (K17's assembly). Converts nothing.
    pub fn assemble(
        &self,
        part: usize,
        row: usize,
        to: &mut Writer,
        mut fill: impl FnMut(Source, &mut Writer),
    ) {
        let (literal, holes) = (self.literal(part, row), &self.resolved.parts[part].holes);
        let first = holes.partition_point(|h| (h[0] as usize) < row);
        let mut last = 0;
        for &[_, offset, hole] in holes[first..].iter().take_while(|h| h[0] as usize == row) {
            to.raw(&literal[last..offset as usize]);
            last = offset as usize;
            fill(self.bundle.parts[part].holes[hole as usize].source, to);
        }
        to.raw(&literal[last..]);
    }

    /// The row of key id `key` in the table of the row type whose record has id
    /// `row`, in the build's layout.
    pub fn row(&self, row: u64, key: u64) -> Option<&[u8]> {
        let t = self
            .bundle
            .tables
            .binary_search_by_key(&row, |t| t.row)
            .ok()?;
        let (table, resolved) = (&self.bundle.tables[t], &self.resolved.tables[t]);
        let i = table.keys.binary_search(&key).ok()?;
        let (rows, at) = match &resolved.rows {
            Some(rows) => (&rows[..], &resolved.at[..]),
            None => (&table.rows[..], &table.at[..]),
        };
        let end = at.get(i + 1).map_or(rows.len(), |e| *e as usize);
        Some(&rows[at[i] as usize..end])
    }

    /// What resolving this value read, wrote and decoded.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn work(&self) -> Work {
        self.resolved.work.get()
    }
}
