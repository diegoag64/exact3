//! What a tool needs of a type beyond its wire shape (LLP 1183.004 K14): each
//! defaulted field's default as bytes, each field's unit, the capacity of each
//! string and sequence, and which records are written by position. It is never
//! encoded, hashed or compared with a shape, so a capacity or a unit changed
//! changes no save.

use crate::Writer;

/// A type's place in [`Data::about`](crate::Data::about), beside its shape and
/// walked with it.
#[derive(Clone, Copy)]
pub enum About {
    /// Nothing beyond the shape: a leaf, or a record written by hand.
    Plain,
    /// A string of at most this many bytes, or a sequence of this many items, and
    /// what its items are.
    Capped(u32, fn() -> About),
    /// What an option's, an array's or a growing sequence's items are.
    Items(fn() -> About),
    /// A record's Rust name and its fields.
    Record(&'static str, Fields),
    /// An enum's Rust name and its variants' fields, in declaration order.
    Enum(&'static str, &'static [Fields]),
}

/// A record's or a variant's fields in declaration order, and the form it is
/// declared in. A field past the end of `fields` is plain. Each points at
/// [`DESCRIBED`], so a delivery that keeps any as data is found by its bytes.
#[derive(Clone, Copy)]
pub struct Fields {
    pub form: Form,
    pub fields: &'static [Told],
    pub marked: &'static [u8; 16],
}

/// The marker of what a tool is told of a type: bytes a delivery build's check
/// refuses to find, beside the paths of the functions that tell it (LLP
/// 1183.004 K14).
pub static DESCRIBED: [u8; 16] = *b"exact-described\x7f";

/// How a record or a variant is declared, and so written: with named fields, by
/// position (a tuple struct or variant, or one of the math crate's vectors), or
/// with no fields at all. An empty `V {}` or `V()` keeps its form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Named,
    Positional,
    Unit,
}

/// One field: its default's encoder, its unit (`""`, `"ticks"` or `"srgb8"`), and
/// what its type is.
#[derive(Clone, Copy)]
pub struct Told {
    pub default: Option<fn(&mut Writer)>,
    pub unit: &'static str,
    pub about: fn() -> About,
}

impl About {
    /// [`About::Plain`], as a function a container names for its items.
    pub fn plain() -> About {
        About::Plain
    }
}
