//! Scenes, prefabs and tables as content (LLP 1183.004): the bundle a bake writes
//! (K17), supplied to a world by its digest as the content resource [`Scenes`]
//! and resolved against the build before it is installed (K19, K32). A game that
//! names no scene links nothing of this crate.

#![forbid(unsafe_code)]

mod bundle;
mod keys;
mod refusal;
mod resolve;
mod spawn;
mod tables;

pub use bundle::{Bundle, Hole, KeyPath, Node, Part, Row, Schema, Source, Table, FORMAT};
#[cfg(debug_assertions)]
#[doc(hidden)]
pub use keys::{inject, work, SpawnSeed, SpawnWork};
pub use keys::{of, Keys};
#[cfg(debug_assertions)]
#[doc(hidden)]
pub use resolve::resolve_seeded;
pub use resolve::{resolve, resolve_current};
pub use spawn::{NoParams, Params, PrefabId, SceneId, SceneWorld, SpawnRefused, Spawned};
#[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
pub use tables::key_texts;
pub use tables::{KeyId, TableRow, Tables};

use exact_game_core::data::{self, DecodeError, Reader, Shape, Writer};
use exact_game_core::{components, Data, Registration};
use std::rc::Rc;

components! {
    engine_saved: [Key],
    resources: [Scenes],
}

/// The id of a spawned entity's key path (LLP 1183.004 K4): `fnv1a` of the
/// path's text, with each include's key and a `/` before the entity's own.
/// Saved and hashed with the world; only a spawn writes it, through this
/// crate's capability, and neither a game nor a scene can. It rolls as its
/// path does ([`exact_game_core::RollKey`]), never as its integer.
///
/// A game cannot write one:
///
/// ```compile_fail,E0277
/// fn tick(w: &mut exact_game_core::World, e: exact_game_core::Entity) {
///     w.insert(e, exact_game_scene::Key(1));
/// }
/// ```
///
/// ```compile_fail,E0277
/// fn tick(w: &mut exact_game_core::World) {
///     w.spawn(exact_game_scene::Key(1));
/// }
/// ```
///
/// Nor take one off:
///
/// ```compile_fail,E0425
/// fn tick(w: &mut exact_game_core::World) {
///     exact_game_scene::unkeyed(w);
/// }
/// ```
///
/// ```no_run
/// fn tick(w: &mut exact_game_core::World, e: exact_game_core::Entity) {
///     let _ = w.get::<exact_game_scene::Key>(e);
/// }
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Data)]
#[data(name = "exact.scene.key")]
pub struct Key(pub u64);

/// Adds this crate's list and its capability, which keeps the index from key to
/// entity, to a registration. The bundle itself is supplied content:
/// `.supplied::<Scenes>(resolve::<Authored>)`.
pub fn register(registration: Registration) -> Registration {
    registration.capability(Some(list()), keys::made)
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
    #[cfg(debug_assertions)]
    pub seed: std::cell::Cell<Option<Seed>>,
    /// The key texts beside the bundle, where a host gave them.
    #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
    pub texts: std::cell::OnceCell<Vec<String>>,
    /// The digest of the bundle's canonical bytes, computed at the first key
    /// text comparison.
    #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
    pub text_bundle: std::cell::OnceCell<u64>,
    /// Whether the one development warning for another bundle's texts was
    /// written.
    #[cfg(debug_assertions)]
    pub text_mismatch: std::cell::OnceCell<()>,
}

/// A part resolved: its rows' literals, its holes, and a prefab's parameter
/// fields in this build's order, each its tag and shape.
pub(crate) struct ResolvedPart {
    pub rows: Vec<Option<Vec<u8>>>,
    pub holes: Vec<[u32; 3]>,
    pub fields: Vec<(u32, Shape)>,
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
    /// Table rows a read decoded, and keys it compared to find them.
    pub decoded: u64,
    pub compared: u64,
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
    /// A table's key found by a scan of its keys, not a binary search.
    KeysScanned = 13,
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
            KeysScanned,
        ]
        .into_iter()
        .find(|s| *s as u8 == n)
    }
}

/// The most bytes a bundle's encoding holds: 256 MiB, the ceiling of what a
/// check's values hold together. A bake that would write more is refused
/// before it is expanded, and supplied bytes past it are refused before they
/// are decoded.
pub use exact_game_core::data::CONTENT_BYTES as HELD;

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
        let t = self.table(row)?;
        Some(self.row_at(t, self.find(t, key)?))
    }

    /// The index of the table of the row type `row`.
    pub(crate) fn table(&self, row: u64) -> Option<usize> {
        let tables = &self.bundle.tables;
        tables.binary_search_by_key(&row, |t| t.row).ok()
    }

    /// Where a key is in table `t`: at most ⌈log₂ keys⌉ + 1 keys compared.
    pub(crate) fn find(&self, t: usize, key: u64) -> Option<usize> {
        let (keys, mut compared) = (&self.bundle.tables[t].keys, 0);
        let mut probe = |k: &u64| {
            compared += 1;
            k.cmp(&key)
        };
        let found = match self.seeded(Seed::KeysScanned) {
            true => keys.iter().position(|k| probe(k).is_eq()),
            false => keys.binary_search_by(probe).ok(),
        };
        self.count(|w| w.compared += compared);
        found
    }

    /// The row at index `i` of table `t`'s sorted keys, in the build's layout.
    pub(crate) fn row_at(&self, t: usize, i: usize) -> &[u8] {
        let (table, resolved) = (&self.bundle.tables[t], &self.resolved.tables[t]);
        let (rows, at) = match &resolved.rows {
            Some(rows) => (&rows[..], &resolved.at[..]),
            None => (&table.rows[..], &table.at[..]),
        };
        let end = at.get(i + 1).map_or(rows.len(), |e| *e as usize);
        &rows[at[i] as usize..end]
    }

    /// A prefab's parameter fields in this build's order: each tag and shape.
    pub(crate) fn fields(&self, part: usize) -> &[(u32, Shape)] {
        &self.resolved.parts[part].fields
    }

    pub(crate) fn seeded(&self, _seed: Seed) -> bool {
        #[cfg(debug_assertions)]
        return self.resolved.seed.get() == Some(_seed);
        #[cfg(not(debug_assertions))]
        false
    }

    pub(crate) fn count(&self, _count: impl FnOnce(&mut Work)) {
        #[cfg(debug_assertions)]
        {
            let mut work = self.resolved.work.get();
            _count(&mut work);
            self.resolved.work.set(work);
        }
    }

    /// What resolving this value read, wrote and decoded.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn work(&self) -> Work {
        self.resolved.work.get()
    }
}
