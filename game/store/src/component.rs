//! Identity: an entity, and what makes a type a component of a list (LLP 1183 D3).

use exact_game_data::{fnv1a, Data, DecodeError, Field, Reader, Record, SavedField, Shape, Writer};
use std::fmt;

/// A row of the world: an index and the generation of that index it names.
///
/// The lowest free index is reused first, and freeing a row advances its generation,
/// so a handle kept past a despawn never resolves to the entity that took its place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Entity {
    pub index: u32,
    pub generation: u32,
}

impl fmt::Display for Entity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}v{}", self.index, self.generation)
    }
}

impl Data for Entity {
    fn encode(&self, w: &mut Writer) {
        w.u32(self.index);
        w.u32(self.generation);
    }
    fn decode(r: &mut Reader) -> Result<Self, DecodeError> {
        Ok(Self {
            index: r.u32()?,
            generation: r.u32()?,
        })
    }
    fn shape() -> Shape {
        let field = |tag, name| Field {
            tag,
            name,
            shape: Shape::U32,
            default: None,
        };
        Shape::Record(Record {
            id: fnv1a(b"Entity"),
            name: "Entity",
            fields: vec![field(0, "index"), field(1, "generation")],
            retired: exact_game_data::Retired::default(),
        })
    }
}

impl SavedField for Entity {
    const INLINE: bool = true;
}

/// The list a component was declared in: one per crate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ListId(pub u64);

/// How a component is kept (LLP 1183 D3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// Written by `setup` and `tick`; saved, hashed and queried.
    Saved,
    /// A cache a tick may read; in a checkpoint by reference, in no save and no hash.
    Derived,
    /// Written only in `present`; never saved, hashed or seen by a tick.
    Look,
}

/// Proof that an implementation was written by `components!`.
#[doc(hidden)]
pub struct Listed(());

impl Listed {
    #[doc(hidden)]
    pub const fn by_the_list_macro() -> Self {
        Self(())
    }
}

/// A type declared in a crate's `components!` list.
///
/// `ID` is the FNV-1a hash of the declared name and is what a save and a hash order
/// by. `LIST` and `INDEX` find the component's column in a world: the base a game's
/// registration gave the list, plus the index. Nothing names a slot.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is in no component list",
    label = "not declared in a `components!` list",
    note = "add it to its crate's list: `components! {{ saved: [{Self}] }}`"
)]
pub trait Component: Sized + 'static {
    const ID: u64;
    const LIST: ListId;
    const INDEX: u32;
    const CLASS: Class;
    #[doc(hidden)]
    const LISTED: Listed;
}

/// A component with a column in the world: a saved or a derived one.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a saved or derived component, so the world does not store it",
    label = "the world stores saved and derived components",
    note = "a look is not state: write a look in `present`, and save its cause",
    note = "a type in no list is added to its crate's `components!`"
)]
pub trait Stored: Component + Clone {}

/// Finds a declared list's slot; an absent list names the registration fix.
#[doc(hidden)]
#[inline]
pub fn listed_slot(bases: &[(ListId, u32)], list: ListId, index: u32, name: &str) -> usize {
    let base = bases.iter().find(|(id, _)| *id == list).unwrap_or_else(|| {
        panic!("`{name}` belongs to a list this game does not register; add its crate's `list()` to the game's registration")
    });
    (base.1 + index) as usize
}
