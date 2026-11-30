//! The containers a saved component may hold without owning an allocation of its own:
//! a string and a sequence of fixed capacity, and an immutable value behind a counted
//! reference.

use crate::{About, Cap, Data, DecodeError, Reader, SavedField, Shape, Writer};
use std::fmt;
use std::ops::Deref;
use std::rc::Rc;

/// UTF-8 text of at most `N` bytes, stored inline. `N` is at most 255.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Str<const N: usize> {
    len: u8,
    bytes: [u8; N],
}

impl<const N: usize> Str<N> {
    /// The text, refused when it is longer than `N` bytes.
    pub fn new(text: &str) -> Result<Self, DecodeError> {
        const { assert!(N <= 255, "a `Str` holds at most 255 bytes") };
        if text.len() > N {
            return Err(DecodeError::TooLong {
                capacity: N,
                len: text.len(),
            });
        }
        let mut bytes = [0; N];
        bytes[..text.len()].copy_from_slice(text.as_bytes());
        Ok(Self {
            len: text.len() as u8,
            bytes,
        })
    }

    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.bytes[..self.len as usize]).expect("built from a `str`")
    }
}

impl<const N: usize> Default for Str<N> {
    fn default() -> Self {
        Self {
            len: 0,
            bytes: [0; N],
        }
    }
}

impl<const N: usize> fmt::Debug for Str<N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.as_str().fmt(f)
    }
}

impl<const N: usize> Data for Str<N> {
    fn encode(&self, w: &mut Writer) {
        w.str(self.as_str());
    }
    fn decode(r: &mut Reader) -> Result<Self, DecodeError> {
        Self::new(r.str()?)
    }
    fn about() -> About {
        About::Capped(N as u32, About::plain)
    }
    fn shape() -> Shape {
        Shape::Str(Cap(N as u32))
    }
}

impl<const N: usize> SavedField for Str<N> {
    const INLINE: bool = true;
}

/// At most `N` items, stored inline. Slots past the length hold `T::default()`.
#[derive(Clone, Copy)]
pub struct Seq<T, const N: usize> {
    len: u32,
    items: [T; N],
}

impl<T: Copy + Default, const N: usize> Seq<T, N> {
    pub fn new() -> Self {
        Self {
            len: 0,
            items: [T::default(); N],
        }
    }

    /// Appends an item, refused when the sequence is full.
    pub fn push(&mut self, item: T) -> Result<(), DecodeError> {
        let len = self.len as usize;
        if len == N {
            return Err(DecodeError::TooLong {
                capacity: N,
                len: N + 1,
            });
        }
        self.items[len] = item;
        self.len += 1;
        Ok(())
    }

    pub fn pop(&mut self) -> Option<T> {
        self.len = self.len.checked_sub(1)?;
        Some(std::mem::take(&mut self.items[self.len as usize]))
    }

    pub fn clear(&mut self) {
        while self.pop().is_some() {}
    }
}

impl<T: Copy + Default, const N: usize> Default for Seq<T, N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T, const N: usize> Deref for Seq<T, N> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        &self.items[..self.len as usize]
    }
}

impl<T: PartialEq, const N: usize> PartialEq for Seq<T, N> {
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}

impl<T: fmt::Debug, const N: usize> fmt::Debug for Seq<T, N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        (**self).fmt(f)
    }
}

impl<T: Data + Copy + Default, const N: usize> Data for Seq<T, N> {
    fn encode(&self, w: &mut Writer) {
        w.len(self.len());
        self.iter().for_each(|item| item.encode(w));
    }
    fn decode(r: &mut Reader) -> Result<Self, DecodeError> {
        let len = r.u32()? as usize;
        if len > N {
            return Err(DecodeError::TooLong { capacity: N, len });
        }
        let mut seq = Self::new();
        for _ in 0..len {
            seq.push(T::decode(r)?)?;
        }
        Ok(seq)
    }
    fn shape() -> Shape {
        Shape::Seq(Box::new(T::shape()), Cap(N as u32))
    }
    fn skip(r: &mut Reader) -> Result<(), DecodeError> {
        let len = r.u32()? as usize;
        if len > N {
            return Err(DecodeError::TooLong { capacity: N, len });
        }
        for _ in 0..len {
            T::skip(r)?;
        }
        Ok(())
    }
    fn about() -> About {
        About::Capped(N as u32, T::about)
    }
}

impl<T: SavedField + Copy + Default, const N: usize> SavedField for Seq<T, N> {
    const INLINE: bool = T::INLINE;
}

/// An immutable value behind a counted reference: a table or a blob that many rows
/// name. A copy takes a reference; nothing can write through it.
#[derive(Debug, PartialEq, Eq)]
pub struct Shared<T>(Rc<T>);

impl<T> Shared<T> {
    pub fn new(value: T) -> Self {
        Self(Rc::new(value))
    }
}

impl<T> Clone for Shared<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T> Deref for Shared<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T: Data> Data for Shared<T> {
    fn encode(&self, w: &mut Writer) {
        self.0.encode(w);
    }
    fn decode(r: &mut Reader) -> Result<Self, DecodeError> {
        T::decode(r).map(Self::new)
    }
    fn shape() -> Shape {
        T::shape()
    }
    fn skip(r: &mut Reader) -> Result<(), DecodeError> {
        T::skip(r)
    }
    fn about() -> About {
        T::about()
    }
}

impl<T: Data> SavedField for Shared<T> {
    const INLINE: bool = false;
}
