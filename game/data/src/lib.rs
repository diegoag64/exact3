//! The canonical binary form of a value (LLP 1183 D3, D4; LLP 1183.000 F6).
//!
//! [`Data`] is the one encoding the engine saves, hashes and compares. It is the same
//! bytes on every architecture: little-endian integers, floats by bit pattern with one
//! NaN, lengths as `u32`, and no padding, pointers or type ids.
//!
//! [`SavedField`] says what a saved component may hold. A field is inline (copied as
//! bytes), [`Shared`] (copied by taking a reference), or a growing `Vec` or `String`
//! that its declaration marks `#[data(owned)]` ([`OwnedField`]). Anything else is
//! refused where it is declared.

#![forbid(unsafe_code)]

/// The canonical source bytes a world may hold across active and pending content.
/// Each digest counts once; scene bundles share this ceiling with the input door.
pub const CONTENT_BYTES: usize = 1 << 28;

mod about;
mod codec;
mod fixed;
mod migration;
pub use migration::*;
mod index;
pub mod refusal;
mod shape;
mod slots;
pub use about::{
    About, Fields, Form, Hint, LookKind, LookRow, Row, TableKind, TableRow, Told, DESCRIBED,
};
pub use codec::{fnv1a, CodecFault, DecodeError, Hasher, Reader, Sip, Wire, Writer};
pub use fixed::{Seq, Shared, Str};
#[rustfmt::skip]
pub use index::{shared_sort_by, shared_sort_by_key, shared_sort_by_key_with, shared_sort_by_with, IndexFault, KeyMap, KeySet, OrderedMap, OrderedSet, PackKey, SortFault, SortScratch, SortedMap, SortedSet};
pub use shape::{
    variant_fingerprint, variant_id, Bytes, Cap, Enum, Field, Hole, Placed, Printed, Record, Shape,
    Variant, NESTING,
};
pub use slots::{fields, repeat, skip, step, step_variant, variants, Alt, Cursor, Slot};
/// A value with a canonical encoding, a decoding and a description.
pub trait Data: Sized {
    /// Appends the value's canonical bytes.
    fn encode(&self, w: &mut Writer);
    /// Reads one value, refusing bytes that are not one.
    fn decode(r: &mut Reader) -> Result<Self, DecodeError>;
    /// How the encoding is laid out: what a save's header holds for this type.
    fn shape() -> Shape;
    /// Steps over one value, refusing bytes that are not one. A container steps over
    /// its items and a derived type by its table, so a value nested in records a save
    /// evolved is read once however deep; this default decodes and drops.
    #[inline]
    fn skip(r: &mut Reader) -> Result<(), DecodeError> {
        Self::decode(r).map(drop)
    }
    /// What a tool needs beyond the shape: defaults, units, capacities.
    fn about() -> About {
        About::Plain
    }
}

/// The name a derived type's id is the hash of: the type's name, or the one
/// `#[data(name = "…")]` gives.
pub trait Named {
    const NAME: &'static str;
}

/// What a saved component, resource or argument may hold as a field.
///
/// `INLINE` is true when the value owns nothing, so a page of it is copied as bytes.
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be a saved field",
    label = "not inline, not `Shared`, and not marked `#[data(owned)]`",
    note = "a saved field is a number, a `bool`, a math type, an `Entity`, an enum or struct of those that derives `Data`, an array, or the fixed-capacity `Str<N>` or `Seq<T, N>`",
    note = "use `Shared<T>` for an immutable table, or mark a growing `Vec` or `String` field `#[data(owned)]` to accept that a page copy clones it",
    note = "a fact of the host (a view's size, a safe area, an anchor) is read in `view` and is never saved: pass a typed argument instead"
)]
pub trait SavedField: Data + Clone {
    const INLINE: bool;
}

/// A growing container, allowed in a saved component only on a field marked
/// `#[data(owned)]`.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a growing container",
    note = "`#[data(owned)]` marks a `Vec` or a `String`; remove it from this field"
)]
pub trait OwnedField: Data + Clone {}

/// A declared name as a running program shows it: itself, and empty in a delivery
/// build, whose names are in the schema sidecar the web build writes beside it. An id
/// is computed from the name itself, never from this.
pub const fn shown(name: &'static str) -> &'static str {
    if cfg!(all(target_arch = "wasm32", not(debug_assertions))) {
        ""
    } else {
        name
    }
}

/// `n` in decimal, as `n.to_string()` writes it. Text a delivery builds from
/// numbers (a shader's names, a hash for its host) uses this, so the delivery
/// links no formatting machinery for it.
pub fn decimal(mut n: u64) -> String {
    let mut digits = [0u8; 20];
    let mut at = digits.len();
    loop {
        at -= 1;
        digits[at] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            return ascii(&digits[at..]);
        }
    }
}

/// `n` as sixteen lowercase hexadecimal digits, as `format!("{n:016x}")` writes it.
pub fn hex16(n: u64) -> String {
    let mut digits = [0u8; 16];
    for (i, digit) in digits.iter_mut().enumerate() {
        *digit = b"0123456789abcdef"[(n >> (60 - 4 * i)) as usize & 15];
    }
    ascii(&digits)
}

/// The parts one after another, as `parts.concat()` gives them, from one body
/// every crate's text shares.
pub fn text(parts: &[&str]) -> String {
    let mut out = String::new();
    for part in parts {
        out.push_str(part);
    }
    out
}

/// Digits as text: they are ASCII, so every byte is a character.
fn ascii(digits: &[u8]) -> String {
    String::from(core::str::from_utf8(digits).unwrap_or_default())
}

/// The canonical bytes of one value.
pub fn encode<T: Data>(value: &T) -> Vec<u8> {
    let mut w = Writer::new();
    value.encode(&mut w);
    w.into_bytes()
}

/// One value from exactly these bytes.
pub fn decode<T: Data>(bytes: &[u8]) -> Result<T, DecodeError> {
    let mut r = Reader::new(bytes);
    let value = T::decode(&mut r)?;
    r.finish()?;
    Ok(value)
}

/// Whether `T` is `Copy`, for the derive's check that an inline type is.
#[doc(hidden)]
pub struct IsCopy<T>(core::marker::PhantomData<T>);

impl<T: Copy> IsCopy<T> {
    pub const YES: bool = true;
}

#[doc(hidden)]
pub trait NotCopy {
    const YES: bool = false;
}

impl<T> NotCopy for IsCopy<T> {}

macro_rules! leaf {
    ($($ty:ty: $put:ident, $shape:ident;)*) => {$(
        impl Data for $ty {
            #[inline]
            fn encode(&self, w: &mut Writer) {
                w.$put(*self);
            }
            #[inline]
            fn decode(r: &mut Reader) -> Result<Self, DecodeError> {
                r.$put()
            }
            fn shape() -> Shape {
                Shape::$shape
            }
            fn skip(r: &mut Reader) -> Result<(), DecodeError> {
                r.pass(std::mem::size_of::<$ty>(), Shape::$shape == Shape::Bool)
            }
        }
        impl SavedField for $ty {
            const INLINE: bool = true;
        }
    )*};
}

leaf! {
    bool: bool, Bool;
    u8: u8, U8;
    u16: u16, U16;
    u32: u32, U32;
    u64: u64, U64;
    i8: i8, I8;
    i16: i16, I16;
    i32: i32, I32;
    i64: i64, I64;
    f32: f32, F32;
    f64: f64, F64;
}

/// The unit value: no bytes.
impl Data for () {
    fn encode(&self, _: &mut Writer) {}
    fn decode(_: &mut Reader) -> Result<Self, DecodeError> {
        Ok(())
    }
    fn shape() -> Shape {
        Shape::Array(Box::new(Shape::U8), 0)
    }
}

impl<T: Data, const N: usize> Data for [T; N] {
    fn encode(&self, w: &mut Writer) {
        self.iter().for_each(|item| item.encode(w));
    }
    fn decode(r: &mut Reader) -> Result<Self, DecodeError> {
        let mut items = Vec::new();
        for _ in 0..N {
            items.push(T::decode(r)?);
        }
        Ok(items
            .try_into()
            .unwrap_or_else(|_| unreachable!("N items were read")))
    }
    fn shape() -> Shape {
        Shape::Array(Box::new(T::shape()), N as u32)
    }
    fn skip(r: &mut Reader) -> Result<(), DecodeError> {
        repeat(r, N, T::skip)
    }
    fn about() -> About {
        About::Items(T::about)
    }
}

impl<T: SavedField, const N: usize> SavedField for [T; N] {
    const INLINE: bool = T::INLINE;
}

impl<T: Data> Data for Option<T> {
    fn encode(&self, w: &mut Writer) {
        w.bool(self.is_some());
        if let Some(value) = self {
            value.encode(w);
        }
    }
    fn decode(r: &mut Reader) -> Result<Self, DecodeError> {
        if r.bool()? {
            Ok(Some(T::decode(r)?))
        } else {
            Ok(None)
        }
    }
    fn shape() -> Shape {
        Shape::Option(Box::new(T::shape()))
    }
    fn skip(r: &mut Reader) -> Result<(), DecodeError> {
        slots::items(r, |r| r.bool().map(usize::from), T::skip)
    }
    fn about() -> About {
        About::Items(T::about)
    }
}

impl<T: SavedField> SavedField for Option<T> {
    const INLINE: bool = T::INLINE;
}

impl<T: Data> Data for Vec<T> {
    fn encode(&self, w: &mut Writer) {
        w.len(self.len());
        self.iter().for_each(|item| item.encode(w));
    }
    fn decode(r: &mut Reader) -> Result<Self, DecodeError> {
        // Not `with_capacity`: a count is not trusted to size an allocation.
        let n = r.count()?;
        let mut out = Vec::new();
        for _ in 0..n {
            let at = r.position();
            let item = T::decode(r)?;
            if r.position() == at {
                return Err(DecodeError::Invalid {
                    at,
                    what: "a growing list whose items encode to at least one byte",
                });
            }
            out.push(item);
        }
        Ok(out)
    }
    fn shape() -> Shape {
        let item = T::shape();
        // `Reader::count` bounds a growing list's count by the bytes that remain, an
        // item being at least one byte. A list of values that hold nothing has only
        // a length, which no bytes bound: it is not a type.
        debug_assert!(
            item.least() > 0,
            "a growing list's item must encode to at least one byte; fix: keep the count as a number, or use `Seq<T, N>`"
        );
        Shape::Seq(Box::new(item), Cap::NONE)
    }
    fn skip(r: &mut Reader) -> Result<(), DecodeError> {
        let n = r.count()?;
        for _ in 0..n {
            let at = r.position();
            T::skip(r)?;
            if r.position() == at {
                return Err(DecodeError::Invalid {
                    at,
                    what: "a growing list whose items encode to at least one byte",
                });
            }
        }
        Ok(())
    }
    fn about() -> About {
        About::Items(T::about)
    }
}

impl<T: Data + Clone> OwnedField for Vec<T> {}

impl Data for String {
    fn encode(&self, w: &mut Writer) {
        w.str(self);
    }
    fn decode(r: &mut Reader) -> Result<Self, DecodeError> {
        r.str().map(str::to_owned)
    }
    fn shape() -> Shape {
        Shape::Str(Cap::NONE)
    }
    fn skip(r: &mut Reader) -> Result<(), DecodeError> {
        r.str().map(drop)
    }
}

impl OwnedField for String {}
/// An enum of development commands; its declaration is absent from a delivery.
pub trait DevelopmentCommands: Data {
    /// The qualified declaration name, following the core's reserved topic prefix.
    const NAME: &'static str;
}
