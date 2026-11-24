//! The baked form (LLP 1183.004 K17): one value in the engine's own codec, which a
//! bake writes and a build resolves. Its canonical encoding is the bytes a digest
//! names; nothing a build derives from it is part of it.

use exact_game_core::Data;

/// The format a bake writes, which a resolve refuses any other of.
pub const FORMAT: u32 = 1;

/// Every scene, prefab and table of a game's content, with the wire schema of each
/// column, parameter record and row type it holds, and the tick rate its
/// durations were baked at.
#[derive(Clone, Debug, PartialEq, Data)]
#[data(name = "exact.scene.bundle")]
pub struct Bundle {
    pub format: u32,
    pub hz: u32,
    /// Sorted by id.
    #[data(owned)]
    pub schemas: Vec<Schema>,
    /// Sorted by id.
    #[data(owned)]
    pub parts: Vec<Part>,
    /// Sorted by row type.
    #[data(owned)]
    pub tables: Vec<Table>,
}

/// A wire schema the bundle was baked under, as a save's header encodes it: a
/// column's by its id, a parameter record's or a row type's by its record's id.
#[derive(Clone, Debug, PartialEq, Data)]
pub struct Schema {
    pub id: u64,
    #[data(owned)]
    pub shape: Vec<u8>,
}

/// A scene or a prefab: its id (`fnv1a` of its name), its parameter record's id
/// (zero for none), its nodes in creation order, a prefab's keyed paths below its
/// root, and its rows and holes.
#[derive(Clone, Debug, PartialEq, Data)]
pub struct Part {
    pub id: u64,
    pub prefab: bool,
    pub params: u64,
    #[data(owned)]
    pub nodes: Vec<Node>,
    #[data(owned)]
    pub paths: Vec<KeyPath>,
    #[data(owned)]
    pub rows: Vec<Row>,
    /// Sorted by row, then by place in the row.
    #[data(owned)]
    pub holes: Vec<Hole>,
}

/// An entity a spawn makes: in a scene its key path's id; its parent's node
/// (`u32::MAX` for none); its rows, `count` of them from `first`.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Node {
    pub key: Option<u64>,
    pub parent: u32,
    pub first: u32,
    pub count: u16,
}

/// A prefab's keyed node below its root, and its path relative to the root, the
/// text a spawn hashes under its key (K4).
#[derive(Clone, Debug, PartialEq, Data)]
pub struct KeyPath {
    pub node: u32,
    #[data(owned)]
    pub path: Vec<u8>,
}

/// A component's value: its column by index into the schemas, and its literal
/// bytes in the layout of that schema, with nothing where a hole stands.
#[derive(Clone, Debug, PartialEq, Data)]
pub struct Row {
    pub column: u16,
    #[data(owned)]
    pub bytes: Vec<u8>,
}

/// A place in a row a spawn fills, by its path from the row's root, and what
/// fills it.
#[derive(Clone, Debug, PartialEq, Data)]
pub struct Hole {
    pub row: u32,
    #[data(owned)]
    pub path: Vec<u32>,
    pub source: Source,
}

/// What fills a hole: a node's entity, the prefab's root, or a parameter
/// field's whole value, by the field's tag.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Data)]
pub enum Source {
    Node(u32),
    Root,
    Param(u32),
}

/// A table: its row type's record id, its keys' ids sorted, each row's offset in
/// `rows` in that order, the authored order as indices into `keys`, and the rows.
#[derive(Clone, Debug, PartialEq, Data)]
pub struct Table {
    pub row: u64,
    #[data(owned)]
    pub keys: Vec<u64>,
    #[data(owned)]
    pub at: Vec<u32>,
    #[data(owned)]
    pub order: Vec<u32>,
    #[data(owned)]
    pub rows: Vec<u8>,
}
