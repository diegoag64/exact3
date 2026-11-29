//! The checker of scenes, prefabs and tables (LLP 1183.004 K13): it reads the
//! authoring description a logic build exported (K14) and a game's `.scene` files
//! (K2), runs no compiler, and gives a verdict: every refusal in the files, each
//! with its file, line, column, id, path, expectation, nearest name and fix.
//!
//! A native tool. Nothing under `game/` that a game links may depend on it: its
//! refusals are sentences, built with `format!`, which a delivery build does not
//! hold.

#![forbid(unsafe_code)]
// A refusal is five sentences, returned once a lookup and never in a loop.
#![allow(clippy::result_large_err)]

mod bake;
mod command;
mod desc;
mod describe;
mod development;
mod edit;
mod inspect;
mod lex;
mod near;
mod parse;
mod resident;
mod scene;
mod value;

pub use bake::bake_schema_within;
pub use bake::{bake, bake_within, look_part, look_rust, shape, BakedLooks, LookBytes};
#[cfg(debug_assertions)]
#[doc(hidden)]
pub use bake::{
    bake_counted, bake_empty_expanded_counted, bake_schema_unchecked, bake_seeded, bake_uncharged,
    bake_variants_scanned_counted, BakeWork,
};
pub use command::command;
#[cfg(debug_assertions)]
#[doc(hidden)]
pub use command::{command_between, command_seeded, command_seeded_between};
pub use desc::Desc;
pub use edit::{canonical_path, rewrite, value_at, Refusal, Rewritten, Unwritable};
pub use near::NEAR_PER_BYTE;
pub use resident::resident;
#[cfg(debug_assertions)]
#[doc(hidden)]
pub use resident::resident_seeded;
pub use scene::{CheckedEntity, CheckedPart, CheckedUse, PartKind};
use std::fmt;
pub use value::{Checked, Field, Hole};

/// The deepest a value nests, in brackets: `(`, `[` and `{`. Deeper is refused
/// where its bracket opens (`K-syntax`), before the parser descends, and so is a
/// description holding a shape deeper (`K-schema`): every shape the checker
/// reads can be written. The deepest shape the first game's description holds is
/// six, the engine's input event; 32 is five times that, and keeps the parser and
/// the value check within a 256 KiB stack.
pub const VALUE_NESTING: u32 = 32;

/// The deepest an `entity` nests under the part's top level, the top level one.
/// Deeper is refused at its `entity` line (`K-syntax`), and its block passed over.
/// A scene writes rooms, fixtures and their parts a handful deep; a rig of bones
/// spawned from a scene is under 32 from its root to the tip of a finger.
pub const ENTITY_NESTING: u32 = 32;

/// The longest chain of includes under a part: a part with no include is at
/// depth zero, and one that includes it at one. Deeper is refused at the include
/// that passes it (`K-use`). A world of regions of rooms of fixtures of props is
/// five; the ceiling is six times that, and a path under it has at most 33
/// segments.
pub const INCLUDE_DEPTH: u32 = 32;

/// The most entities one scene or prefab makes when spawned, its includes
/// expanded: 2^20. An entity's index is 32 bits, so a world holds 2^32; one part
/// is at most 1/4,096 of that, 2,048 pages of 512 rows, which a spawn assembles in
/// scratch before its first write (K22). A part past it is refused by name,
/// before it is expanded, naming the include chain that multiplies (`K-use`).
pub const EXPANSION: u64 = 1 << 20;

/// The longest word a text holds, in bytes: a name, a key, a number. Longer is
/// refused where it stands (`K-syntax`) and read into nothing, so every name a
/// refusal or a path copies is at most this long. The longest names a game
/// writes are a few dozen bytes; the longest numbers, an `f64` written out, under
/// a hundred.
pub const WORD: usize = 256;

/// The most segments a type's path has, `a::b::C` three. More are refused at the
/// segment past it, in a text (`K-syntax`) and in a description's listed types
/// (`K-schema`). A Rust path is a crate, a few modules and a name.
pub const TYPE_SEGMENTS: u32 = 16;

/// The longest path a description holds, in bytes: a listed type's or a list's
/// module path, [`TYPE_SEGMENTS`] words joined by `::`, the longest a scene can
/// write. Longer is refused when the description is read (`K-schema`).
pub const TYPE_PATH: usize = TYPE_SEGMENTS as usize * (WORD + 2) - 2;

/// The most segments a key has, `lantern.3` two. More are refused where the key
/// stands (`K-syntax`).
pub const KEY_SEGMENTS: u32 = 16;

/// The most keys a reference names, `@room/lamp` two: one for each include it
/// crosses, at most [`INCLUDE_DEPTH`], and the key it ends at. More are refused at
/// the key past it (`K-ref`), and the rest of the reference read into nothing.
pub const REFERENCE_KEYS: u32 = INCLUDE_DEPTH + 1;

/// The bytes every part's keyed paths hold together, includes expanded, each
/// path its text and 32 for what holds it: 256 MiB, twice what one part at the
/// expansion ceiling holds with paths of 96 bytes, since the parts its includes
/// pass through hold as many again. A part that would pass it is refused by name
/// before its paths are written (`K-use`); what it reaches is its own keys.
pub const PATHS_HELD: u64 = 1 << 28;

/// The bytes every value a check writes holds together: each component's, each
/// table row's and each include's parameter record, what a bake writes (K17).
/// 256 MiB, beside [`PATHS_HELD`]: a part at the expansion ceiling whose
/// entities each write 256 bytes of components, a pose and a few small
/// records; a bundle a page loads is far smaller. Each write is charged before
/// its bytes are copied, and the component, row or record that would pass it is
/// refused by name with what the check holds (`K-capacity`), and holds nothing.
pub const ROWS_HELD: u64 = 1 << 28;

/// A place in a file: its line and column, both from one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pos {
    pub line: u32,
    pub col: u32,
}

/// A refusal, before it is placed in a file (LLP 1183.001 A12).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault {
    /// `K-syntax` and the rest of K13's table.
    pub id: &'static str,
    pub message: String,
    /// The part, each key and include, the component, and each field, variant or
    /// index down to the value.
    pub at: String,
    pub expected: String,
    pub nearest: Option<String>,
    pub fix: String,
}

impl Fault {
    pub(crate) fn new(id: &'static str, message: String, fix: String) -> Fault {
        Fault {
            id,
            message,
            at: String::new(),
            expected: String::new(),
            nearest: None,
            fix,
        }
    }

    pub(crate) fn syntax(found: &str, fix: &str) -> Fault {
        let message = format!("{found} is not allowed here");
        Fault::new("K-syntax", message, fix.into()).expected("what K2's grammar allows here")
    }

    pub(crate) fn reserved() -> Fault {
        let message = "a tile layer is reserved: the tile crate lowers it when it has landed";
        let fix = "spawn the tiles from Rust until the tile lane supplies this block's bake";
        let fault = Fault::new("K-reserved", message.into(), fix.into());
        fault.at("tiles").expected("`scene`, `prefab` or `table`")
    }

    pub(crate) fn at(mut self, at: impl Into<String>) -> Fault {
        self.at = at.into();
        self
    }

    pub(crate) fn expected(mut self, expected: impl Into<String>) -> Fault {
        self.expected = expected.into();
        self
    }

    pub(crate) fn nearest(mut self, nearest: Option<String>) -> Fault {
        if let Some(n) = &nearest {
            self.fix = format!("write `{n}`");
        }
        self.nearest = nearest;
        self
    }
}

/// A refusal in a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub file: String,
    pub pos: Pos,
    pub fault: Fault,
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (pos, fault) = (self.pos, &self.fault);
        write!(
            f,
            "{}:{}:{}: {}: {}",
            self.file, pos.line, pos.col, fault.id, fault.message
        )?;
        if !fault.at.is_empty() {
            write!(f, "\n  at  {}", fault.at)?;
        }
        if !fault.expected.is_empty() {
            write!(f, "\n  expected  {}", fault.expected)?;
        }
        if let Some(nearest) = &fault.nearest {
            write!(f, "\n  nearest  `{nearest}`")?;
        }
        write!(f, "\n  fix  {}", fault.fix)
    }
}

/// What a check gives: the description's digest it was checked against, every
/// refusal sorted by file, line and column, each part as checked, the work it
/// did, and each asset handle the files name, for the bake to find.
pub struct Verdict {
    pub digest: u64,
    pub diagnostics: Vec<Diagnostic>,
    pub parts: Vec<CheckedPart>,
    pub work: Work,
    pub assets: Vec<Handle>,
}

/// An asset handle a scene or a table writes as its path (LLP 1183.006 B2):
/// where, the path, and its kind (1 a picture, 2 a sound).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Handle {
    pub file: String,
    pub pos: Pos,
    pub path: String,
    pub kind: u8,
}

/// The work a check did, counted so that a check of the checker states its
/// bound (LLP 1177.010 W10): each in proportion to the text, at any size.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Work {
    /// Tokens lexed, each read once by the parser.
    pub tokens: u64,
    /// Values checked against a node, at every depth.
    pub values: u64,
    /// Keys and names looked up or compared: a probe of a hashed map is one.
    pub probes: u64,
    /// Entities walked, includes followed in the cycle check and expansion,
    /// parts a refusal names in a chain, and paths an expansion wrote.
    pub nodes: u64,
    /// Characters nearest names compared: at most [`NEAR_PER_BYTE`] for each byte
    /// of the text, and a floor.
    pub near: u64,
    /// Bytes written into a type path or a reference as its segments are read.
    pub joined: u64,
}

impl Verdict {
    /// Every refusal as text, one record after another.
    pub fn report(&self) -> String {
        let records: Vec<String> = self.diagnostics.iter().map(|d| d.to_string()).collect();
        records.join("\n")
    }
}

/// A behaviour broken on purpose, for the check that must refuse it. Only a
/// development build plants one.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seed {
    /// A nearest name offered past two edits.
    NearPastTwo,
    /// A report cut at the first refusal.
    FirstOnly,
    /// A capacity checked at a field and not below it.
    CapacityAtField,
    /// Keys unique among siblings, not in the whole part.
    KeysPerLevel,
    /// A parent's key joined into its child's path.
    ParentInPath,
    /// An `f32` parsed through `f64`.
    F32ThroughF64,
    /// A key found written already by a scan of the keys before it.
    LinearKeyScan,
    /// A duration past 128 bits given no value and no refusal.
    DurationUnchecked,
    /// A sign taken on an unsigned field.
    SignOnUnsigned,
    /// Ids compared among a scene's paths alone: not among parts, row types or
    /// a table's keys.
    IdsInScenesAlone,
    /// A scene include's key taken as an entity.
    SceneIncludeRoot,
    /// A colour of four bytes whatever its field.
    ColourOfFour,
    /// A turn's angle read and converted in `f64`.
    TurnThroughF64,
    /// A turn's rotation written unchecked for finiteness.
    TurnNotFinite,
    /// A one-field tuple variant handed its whole payload.
    VariantTransparent,
    /// An underscore taken anywhere in an integer.
    UnderscoreAnywhere,
    /// A name taken whether or not it is an identifier.
    NamesUnchecked,
    /// A NUL passed over with no refusal.
    NulIgnored,
    /// The first of two listed types with one name taken.
    FirstListed,
    /// A hole's path given field tags alone.
    PathByFieldsAlone,
    /// A bounded sequence written with no count.
    SeqWithoutCount,
    /// A value's nesting not checked against its ceiling.
    ValueNestingUnchecked,
    /// An entity's nesting not checked against its ceiling.
    EntityNestingUnchecked,
    /// A chain of includes not checked against its ceiling.
    IncludeDepthUnchecked,
    /// What a part expands to not checked against its ceiling.
    ExpansionUnchecked,
    /// Cycles found by following every path of includes from every part.
    CyclesByPath,
    /// Two listed types of one node taken as one.
    ListedByNode,
    /// A listed type's path matched as an ending before it is matched whole.
    EndingBeforePath,
    /// The listed types scanned at each lookup.
    ListRebuilt,
    /// Nearest names compared past their budget.
    NearUnbounded,
    /// A duration's ticks multiplied out in 128 bits before the rate is cancelled.
    DurationProduct,
    /// A negative duration's suggestions written with no sign.
    SuggestionUnsigned,
    /// A parameter hole given the tag of the place it fills, not of its field.
    ParamTagOfPlace,
    /// A reference's and a type path's segments read past their ceilings, each
    /// joined by writing the whole name again.
    SegmentsUnbounded,
    /// A cycle's whole chain collected before it is shortened.
    ChainCollected,
    /// A listed path's segments not checked, and each ending's text copied.
    EndingsCopied,
    /// A word's length not checked against its ceiling.
    WordsUnbounded,
    /// What paths hold not checked against its ceiling.
    PathsUnbounded,
    /// Each step of the widest chain found by a scan of the part's includes.
    WidestScanned,
    /// A description's names read whatever their length.
    LongNamesRead,
    /// A value's bytes copied with no charge against their ceiling.
    RowsUnbounded,
    /// The bundle and the assets each written as soon as its own check passes.
    WrittenBeforeChecked,
    /// One directory entry reports an input error.
    DirectoryEntryError,
    /// No lock taken on the bundle and its keys.
    BundleUnlocked,
    /// The bundle and its keys truncated in place before they are written.
    DirectBundleWrite,
    /// Assets published before the scene outputs are staged and admitted.
    AssetsBeforeSceneStage,
    /// Bundle outputs staged beside their destinations.
    StageBesideDestination,
    /// Staging cleanup matched every bundle name with the same prefix.
    BroadStagingCleanup,
    /// A bare output's empty parent read as a directory.
    EmptyParentAsIs,
    /// A value's span ending a byte short.
    SpanShort,
    /// A field inserted with no separator before it.
    InsertBare,
    /// A path's field found by its name anywhere in the row, the first first.
    FieldAnywhere,
    /// A resident checker's description kept when its file's bytes change.
    DescriptionHeld,
}

/// The seed a check runs with: none, outside a development build.
#[derive(Clone, Copy, Default)]
pub(crate) struct Seeds(#[cfg(debug_assertions)] Option<Seed>);

impl Seeds {
    /// Whether `seed` is planted: never, outside a development build.
    pub(crate) fn has(self, _seed: Seed) -> bool {
        #[cfg(debug_assertions)]
        return self.0 == Some(_seed);
        #[cfg(not(debug_assertions))]
        false
    }
}

/// Checks `files` (each a name and its text, in any order) against a description.
pub fn check(desc: &Desc, files: &[(String, String)]) -> Verdict {
    scene::check(desc, files, Seeds::default())
}

/// [`check`] with a seeded failure.
#[cfg(debug_assertions)]
#[doc(hidden)]
pub fn check_seeded(desc: &Desc, files: &[(String, String)], seed: Seed) -> Verdict {
    scene::check(desc, files, Seeds(Some(seed)))
}

#[cfg(test)]
mod shape_tests;
