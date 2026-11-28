//! Session-owned presentation values (LLP 1183.012 V2).
use crate::authoring::{Authored, Listing};
use crate::data::{self, fnv1a, refusal::Fragment, DecodeError};
use crate::present::scopes as no;
use crate::Data;
use crate::{authoring::LookRow, Sim};
use std::{any::Any, rc::Rc};

/// Typed values by row type and key, outside every world's saved state.
#[derive(Clone, Default)]
pub struct LookRows(
    Vec<Held>,
    #[cfg(debug_assertions)] std::cell::Cell<(u64, u64)>,
);

type Held = (u64, u64, Rc<dyn Any>, Vec<u8>, String);

impl LookRows {
    fn decode<T: Data>(&self, bytes: &[u8]) -> Result<T, DecodeError> {
        #[cfg(debug_assertions)]
        self.1.set((self.1.get().0, self.1.get().1 + 1));
        data::decode(bytes)
    }

    /// Key comparisons and row decodes, in development only.
    #[cfg(debug_assertions)]
    pub fn work(&self) -> (u64, u64) {
        self.1.get()
    }

    /// Installs a value under its key; refuses a colliding or unknown key identity.
    pub fn set<T: LookRow>(&mut self, key: &str, value: T) {
        let id = (fnv1a(T::NAME.as_bytes()), fnv1a(key.as_bytes()));
        let bytes = data::encode(&value);
        let row = (id.0, id.1, Rc::new(value) as Rc<dyn Any>, bytes, key.into());
        match self.0.binary_search_by_key(&id, |r| (r.0, r.1)) {
            Ok(at) => {
                if self.0[at].4 != key {
                    crate::content::raise(no::look_part(id.0, id.1));
                }
                self.0[at] = row;
            }
            Err(at) => self.0.insert(at, row),
        }
    }

    pub(crate) fn get<T: LookRow>(
        rows: Option<&Self>,
        bake: Option<crate::authoring::LookBake>,
        key: &str,
    ) -> T {
        if rows.is_none() {
            return crate::look_read::baked(bake, key);
        }
        crate::look_read::declared::<T>(key);
        let id = (fnv1a(T::NAME.as_bytes()), fnv1a(key.as_bytes()));
        let value = rows.and_then(|rows| {
            let at = rows
                .0
                .binary_search_by_key(&id, |r| {
                    #[cfg(debug_assertions)]
                    rows.1.set((rows.1.get().0 + 1, rows.1.get().1));
                    (r.0, r.1)
                })
                .ok()?;
            rows.0[at].2.downcast_ref::<T>()
        });
        value
            .cloned()
            .unwrap_or_else(|| no::missing(T::NAME, key.to_owned()))
    }
}

impl Sim {
    /// Lends the session's immutable rows to presentation, never to a tick.
    pub fn lend_look_rows(&mut self, rows: Rc<LookRows>) {
        let initial = self.scopes.look_rows.is_none();
        let before = self.scopes.look_rows.as_deref().map_or(&[][..], |r| &r.0);
        for (from, to, removal) in [(&rows.0[..], before, false), (before, &rows.0[..], true)] {
            for row in from {
                let id = (row.0, row.1);
                let found = to
                    .binary_search_by_key(&id, |r| (r.0, r.1))
                    .ok()
                    .map(|i| to[i].3.as_slice())
                    .or_else(|| {
                        (initial && !removal)
                            .then(|| crate::look_read::bytes(self.scopes.bake, id))
                            .flatten()
                    });
                if found.is_none() || !removal && found != Some(row.3.as_slice()) {
                    self.scopes.look_changed.push(id);
                }
            }
        }
        if initial {
            for &(row, key, _) in self.scopes.bake.map_or(&[][..], |b| b.rows) {
                if rows
                    .0
                    .binary_search_by_key(&(row, key), |r| (r.0, r.1))
                    .is_err()
                {
                    self.scopes.look_changed.push((row, key));
                }
            }
        }
        self.scopes.look_rows = Some(rows);
    }
}

/// An opaque host transport: never arguments, a resource or a saved field.
pub struct LookPart(Part);
#[derive(Clone, Data)]
struct Part {
    description: u64,
    checksum: u64,
    #[data(owned)]
    rows: Vec<LookBytes>,
}
#[derive(Clone, Data)]
struct LookBytes {
    row: u64,
    key: u64,
    #[data(owned)]
    bytes: Vec<u8>,
    #[data(owned)]
    spelling: String,
}
type Decode = fn(&LookRows, &[u8]) -> Result<Rc<dyn Any>, DecodeError>;
#[derive(Default)]
pub(crate) struct Readers(Vec<(u64, Decode, &'static str)>, Option<Fragment>);
impl Listing for Readers {
    fn params<T: Data>(&mut self, _: fn() -> T) {}
    fn rows<T: crate::authoring::TableRow>(&mut self) {}
    fn looks<T: LookRow>(&mut self) {
        let id = fnv1a(T::NAME.as_bytes());
        let path = std::any::type_name::<T>();
        if let Some(previous) = self.0.iter().find(|r| r.0 == id) {
            self.1 = Some(no::look_type(previous.2, path));
        }
        self.0.push((
            id,
            |rows, bytes| {
                let value = rows.decode::<T>(bytes)?;
                if data::encode(&value) != bytes {
                    return Err(DecodeError::Invalid {
                        at: 0,
                        what: "canonical look row",
                    });
                }
                Ok(Rc::new(value) as Rc<dyn Any>)
            },
            path,
        ));
    }
}
impl Readers {
    pub(crate) fn checked<A: Authored>() -> Result<Self, Fragment> {
        let mut readers = Self::default();
        A::list(&mut readers);
        if let Some(error) = readers.1.take() {
            return Err(error);
        }
        Ok(readers)
    }
}
impl LookPart {
    /// Reads the host transport without exposing its bytes to simulation data.
    pub fn decode(bytes: &[u8]) -> Result<Self, DecodeError> {
        data::decode(bytes).map(Self)
    }
    /// The digest of its canonical bytes, including its description.
    pub fn digest(&self) -> u64 {
        let mut hash = data::Hasher::new();
        hash.bytes(&self.0.description.to_le_bytes());
        hash.bytes(&data::encode(&self.0.rows));
        hash.finish()
    }
    /// Decodes each listed row once; refuses another description, an unknown
    /// type, a duplicate or unordered key, and bytes its Data reader refuses.
    pub fn read<A: Authored>(&self, description: u64) -> Result<LookRows, Fragment> {
        if self.0.description != description {
            return Err(no::description(self.0.description, description));
        }
        if self.0.checksum != self.digest() {
            return Err(no::look_part(0, 0));
        }
        let readers = Readers::checked::<A>()?;
        let mut rows = LookRows::default();
        for row in &self.0.rows {
            let id = (row.row, row.key);
            let refused = || no::look_part(row.row, row.key);
            if fnv1a(row.spelling.as_bytes()) != row.key
                || rows.0.last().is_some_and(|r| (r.0, r.1) >= id)
            {
                return Err(refused());
            }
            let read = readers
                .0
                .iter()
                .find(|r| r.0 == row.row)
                .ok_or_else(refused)?
                .1;
            let value = read(&rows, &row.bytes).map_err(|_| refused())?;
            rows.0.push((
                row.row,
                row.key,
                value,
                row.bytes.clone(),
                row.spelling.clone(),
            ));
        }
        Ok(rows)
    }
}

#[cfg(all(test, debug_assertions))]
mod tests {
    use super::*;
    #[derive(Clone, Copy, Data)]
    struct Value {
        n: u32,
    }
    crate::authored! { Listed { params: [], tables: [], looks: [Value => &["k123e9a837ed6c9ad"]] } }

    thread_local! { static DECODED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) }; }
    #[derive(Clone)]
    struct Counted<const TWICE: bool>(u32);
    impl<const TWICE: bool> data::Named for Counted<TWICE> {
        const NAME: &'static str = "Counted";
    }
    impl<const TWICE: bool> crate::authoring::LookRow for Counted<TWICE> {}
    impl<const TWICE: bool> crate::authoring::Row for Counted<TWICE> {
        type Kind = crate::authoring::LookKind;
    }
    impl<const TWICE: bool> Data for Counted<TWICE> {
        fn encode(&self, w: &mut data::Writer) {
            self.0.encode(w);
        }
        fn decode(r: &mut data::Reader) -> Result<Self, DecodeError> {
            DECODED.set(DECODED.get() + 1);
            let value = u32::decode(r)?;
            if TWICE {
                let _ = data::decode::<Counted<false>>(&data::encode(&value))?;
            }
            Ok(Self(value))
        }
        fn shape() -> data::Shape {
            u32::shape()
        }
    }
    struct CountListing<const TWICE: bool>;
    impl<const TWICE: bool> Authored for CountListing<TWICE> {
        fn list(to: &mut impl Listing) {
            to.looks::<Counted<TWICE>>();
        }
    }
    #[test]
    fn the_real_part_reader_counts_at_the_row_codec_boundary() {
        fn acceptance<const TWICE: bool>(n: usize) {
            let mut part = LookPart(Part {
                description: 7,
                checksum: 0,
                rows: (0..n)
                    .map(|i| {
                        let spelling = format!("row{i}");
                        LookBytes {
                            row: fnv1a(b"Counted"),
                            key: fnv1a(spelling.as_bytes()),
                            bytes: data::encode(&(i as u32)),
                            spelling,
                        }
                    })
                    .collect(),
            });
            part.0.rows.sort_by_key(|r| (r.row, r.key));
            part.0.checksum = part.digest();
            DECODED.set(0);
            let rows = part.read::<CountListing<TWICE>>(7).unwrap();
            assert_eq!(
                DECODED.get(),
                n as u64,
                "actual Data decodes through LookPart::read"
            );
            assert_eq!(rows.work().1, DECODED.get());
        }
        for n in [8, 64] {
            acceptance::<false>(n);
            assert!(std::panic::catch_unwind(|| acceptance::<true>(n)).is_err());
        }
    }
    #[test]
    fn a_refused_collision_keeps_the_installed_value() {
        fn acceptance(replace: bool) {
            let mut rows = LookRows::default();
            rows.set("k123e9a837ed6c9ad", Value { n: 1 });
            let refusal = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                rows.set("k20f3c45db681bbef", Value { n: 2 });
            }));
            assert!(refusal.is_err());
            if replace {
                rows.0[0].2 = Rc::new(Value { n: 2 });
            }
            assert_eq!(
                LookRows::get::<Value>(Some(&rows), None, "k123e9a837ed6c9ad").n,
                1
            );
        }
        acceptance(false);
        assert!(std::panic::catch_unwind(|| acceptance(true)).is_err());
    }
}
