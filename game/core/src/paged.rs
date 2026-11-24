//! Paged resources and deterministic keyed access (LLP 1183 D4).
use crate::data::{Data, DecodeError, Field, Reader, Record, SavedField, Shape, Writer};
use crate::paged_index::Index;
use crate::{Registration, Resource};
use exact_game_store::paged_text as text;
pub use exact_game_store::{PagedDifference, PagedMut, PagedPage, PagedVec};

/// Supplies a content hash and retained difference covering every saved field.
pub trait PagedResource: Resource {
    fn paged_hash(&self, cached: bool) -> u64;
    /// The first differing saved field, with its index or key, from retained roots.
    fn paged_difference(&self, other: &Self) -> Option<PagedDifference>;
}
pub(crate) type PagedDiff =
    fn(&dyn crate::AnyResource, &dyn crate::AnyResource) -> Option<PagedDifference>;
pub(crate) type PagedOps = (u64, PagedHash, PagedDiff, PagedCheck);
type PagedCheck = fn(&Registration) -> Result<(), crate::SimError>;
pub(crate) type PagedHash = fn(&dyn crate::AnyResource, bool) -> u64;
impl Registration {
    /// Registers paged operations; refuses unlisted, duplicate, or content declarations.
    pub fn paged<R: PagedResource>(mut self) -> Self {
        let hash: PagedHash =
            |v, cached| v.as_any().downcast_ref::<R>().unwrap().paged_hash(cached);
        let diff: PagedDiff = |a, b| {
            a.as_any()
                .downcast_ref::<R>()
                .unwrap()
                .paged_difference(b.as_any().downcast_ref::<R>().unwrap())
        };
        self.paged.push((R::ID, hash, diff, check));
        self
    }
}

fn check(registration: &Registration) -> Result<(), crate::SimError> {
    for (i, (id, ..)) in registration.paged.iter().enumerate() {
        if !registration
            .lists
            .iter()
            .flat_map(|list| list.resources)
            .any(|r| r.id == *id)
            || registration.content.contains(id)
            || registration.paged[..i]
                .iter()
                .any(|(other, ..)| other == id)
        {
            return Err(crate::SimError::Shape { what: "paged resource declaration invalid; register its list and declare it paged once, without content" });
        }
    }
    Ok(())
}

/// A canonical map with logarithmic lookup; structural writes stage pages and poison on unwind.
pub struct PagedMap<K: Data + Copy + Ord + 'static, V: Data + Copy + 'static> {
    poisoned: bool,
    #[cfg(debug_assertions)]
    fault: Option<MapFault>,
    index: Index<K>,
    rows: PagedVec<Entry<K, V>>,
}
/// Structural faults retained by the paged map checks.
#[cfg(debug_assertions)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MapFault {
    ForgetPoison,
    KeepVacancies,
    Allocation,
    ShareRows,
    TouchedSlots,
    IdentityEq,
    MarkChanges,
    WalkAll,
}
impl<K: Data + Copy + Ord + 'static, V: Data + Copy + 'static> Clone for PagedMap<K, V> {
    fn clone(&self) -> Self {
        self.check();
        Self {
            poisoned: false,
            #[cfg(debug_assertions)]
            fault: None,
            index: self.index.clone(),
            rows: self.rows.clone(),
        }
    }
}
impl<K: Data + Copy + Ord + 'static, V: Data + Copy + 'static> PartialEq for PagedMap<K, V> {
    fn eq(&self, other: &Self) -> bool {
        self.check();
        other.check();
        if self.fault_is(5) {
            return self.rows == other.rows;
        }
        if self.len() != other.len() {
            return false;
        }
        let mut equal = true;
        self.changes(other, |_| equal = false);
        equal
    }
}
impl<K: Data + Copy + Ord + 'static, V: Data + Copy + 'static> Default for PagedMap<K, V> {
    fn default() -> Self {
        Self::new()
    }
}
impl<K: Data + Copy + Ord + 'static, V: Data + Copy + 'static> PagedMap<K, V> {
    pub fn new() -> Self {
        Self {
            poisoned: false,
            #[cfg(debug_assertions)]
            fault: None,
            index: Index::new(),
            rows: PagedVec::keyed(),
        }
    }
    fn check(&self) {
        assert!(
            !self.poisoned || self.fault_is(0),
            "the paged map is poisoned by an unwound mutation; open a checkpoint"
        );
    }
    fn fault_is(&self, _n: u8) -> bool {
        #[cfg(debug_assertions)]
        {
            self.fault.map(|f| f as u8) == Some(_n)
        }
        #[cfg(not(debug_assertions))]
        false
    }
    #[cfg(debug_assertions)]
    pub fn inject(&mut self, fault: MapFault) {
        self.fault = Some(fault);
        match fault {
            MapFault::IdentityEq => self.rows.inject(exact_game_store::PagedFault::IdentityEq),
            MapFault::MarkChanges => self.rows.inject(exact_game_store::PagedFault::MarkChanges),
            MapFault::WalkAll => self.rows.inject(exact_game_store::PagedFault::WalkAll),
            _ => {}
        }
    }
    #[cfg(debug_assertions)]
    pub fn storage_rows(&self) -> u32 {
        self.rows.len()
    }
    pub fn len(&self) -> usize {
        self.check();
        self.index.len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn get(&self, key: &K) -> Option<&V> {
        self.check();
        Some(&self.stored(key)?.value)
    }
    /// The entry a key finds, with the key as it was inserted: `K`'s order may read
    /// less of a key than its encoding holds.
    fn stored(&self, key: &K) -> Option<&Entry<K, V>> {
        self.rows.get(*self.index.get(key)?)
    }
    pub fn insert(&mut self, key: K, value: V) -> Option<V> {
        self.check();
        self.poisoned = true;
        let old = if let Some(&at) = self.index.get(&key) {
            Some(std::mem::replace(
                &mut self.rows.get_mut(at).unwrap().value,
                value,
            ))
        } else {
            let mut index = self.index.clone();
            index.insert(key, self.rows.len());
            assert!(!self.fault_is(2), "seeded allocation failure");
            let _shared = self.fault_is(3).then(|| self.rows.clone());
            self.rows.push(Entry { key, value });
            self.index = index;
            None
        };
        self.poisoned = false;
        old
    }
    pub fn remove(&mut self, key: &K) -> Option<V> {
        self.check();
        self.poisoned = true;
        let old = if let Some(&at) = self.index.get(key) {
            let value = self.rows.get(at).unwrap().value;
            let last = self.rows.len() - 1;
            let mut index = self.index.clone();
            index.remove(key);
            if at != last && !self.fault_is(1) {
                index.insert(self.rows.get(last).unwrap().key, at);
            }
            let _shared = self.fault_is(3).then(|| self.rows.clone());
            assert!(!self.fault_is(2), "seeded allocation failure");
            if self.fault_is(1) {
                self.rows.erase(at);
            } else {
                self.rows.swap_remove(at);
            }
            self.index = index;
            Some(value)
        } else {
            None
        };
        self.poisoned = false;
        old
    }
    pub fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        self.check();
        self.index
            .iter()
            .map(|(key, index)| (key, &self.rows.get(*index).unwrap().value))
    }
    pub fn digest(&self, cached: bool) -> u64 {
        self.check();
        self.rows.digest(cached)
    }
    /// Visits exactly the keys whose stored entry (the key and the value, as a save
    /// writes them) differs or is missing on one side, in ascending key order, each as
    /// `self` stores it, or as `before` does where `self` has none. Candidates come
    /// from unshared pages; physical slot changes alone are invisible.
    pub fn changes(&self, before: &Self, mut visit: impl FnMut(K)) {
        self.check();
        before.check();
        let mut keys = Vec::new();
        self.rows.changes(&before.rows, |i| {
            for row in [self.rows.get(i), before.rows.get(i)].into_iter().flatten() {
                keys.push(row.key);
            }
        });
        keys.sort_unstable();
        keys.dedup();
        let (mut a, mut b) = (Writer::new(), Writer::new());
        for key in keys {
            #[cfg(debug_assertions)]
            self.rows
                .work()
                .add(exact_game_store::Count::RowMarksProbed, 1);
            a.clear();
            b.clear();
            let (now, was) = (self.stored(&key), before.stored(&key));
            now.copied().encode(&mut a);
            was.copied().encode(&mut b);
            if self.fault_is(4) || self.fault_is(6) || a.as_bytes() != b.as_bytes() {
                visit(now.or(was).map_or(key, |entry| entry.key));
            }
        }
    }
    /// The first differing key in canonical order; retained rows skip shared subtrees.
    pub fn first_difference(&self, other: &Self, field: Vec<u32>) -> Option<PagedDifference> {
        let mut first = None;
        self.changes(other, |key| {
            first.get_or_insert(key);
        });
        let key = first?;
        let side = |map: &Self| {
            let entry = map.stored(&key);
            let name = text(Some(entry.map_or(&key, |entry| &entry.key)));
            format!("key {name}: {}", text(entry.map(|entry| &entry.value)))
        };
        Some(PagedDifference {
            field,
            a: side(self),
            b: side(other),
        })
    }
    #[cfg(debug_assertions)]
    pub fn work(&self) -> exact_game_store::Work {
        self.rows.work()
    }
}
impl<K: Data + Copy + Ord + 'static, V: Data + Copy + 'static> Data for PagedMap<K, V> {
    fn encode(&self, w: &mut Writer) {
        w.len(self.len());
        for (key, value) in self.iter() {
            key.encode(w);
            value.encode(w);
        }
    }
    fn decode(r: &mut Reader) -> Result<Self, DecodeError> {
        let mut out = Self::new();
        let mut last = None;
        for _ in 0..r.count()? {
            let at = r.position();
            let key = K::decode(r)?;
            if last.is_some_and(|last| last >= key) {
                return Err(DecodeError::Invalid {
                    at,
                    what: "paged keys must be unique and ascending; save the map in key order",
                });
            }
            out.insert(key, V::decode(r)?);
            last = Some(key);
        }
        Ok(out)
    }
    fn shape() -> Shape {
        Shape::Record(Record {
            id: MAP_ID,
            name: "PagedMap",
            fields: vec![Field {
                tag: 0,
                name: "entries",
                shape: Shape::Seq(Box::new(Entry::<K, V>::shape()), crate::data::Cap::NONE),
                default: None,
            }],
        })
    }
}
impl<K: Data + Copy + Ord + 'static, V: Data + Copy + 'static> SavedField for PagedMap<K, V> {
    const INLINE: bool = false;
}
pub(crate) const MAP_ID: u64 = crate::data::fnv1a(b"exact.paged.map");

#[derive(Clone, Copy)]
struct Entry<K, V> {
    key: K,
    value: V,
}
impl<K: Data, V: Data> Data for Entry<K, V> {
    fn encode(&self, w: &mut Writer) {
        self.key.encode(w);
        self.value.encode(w);
    }
    fn decode(r: &mut Reader) -> Result<Self, DecodeError> {
        Ok(Self {
            key: K::decode(r)?,
            value: V::decode(r)?,
        })
    }
    fn shape() -> Shape {
        Shape::Record(Record {
            id: crate::data::fnv1a(b"exact.paged.entry"),
            name: "Entry",
            fields: vec![
                Field {
                    tag: 0,
                    name: "key",
                    shape: K::shape(),
                    default: None,
                },
                Field {
                    tag: 1,
                    name: "value",
                    shape: V::shape(),
                    default: None,
                },
            ],
        })
    }
}

#[cfg(test)]
#[path = "../tests/paged/registration.rs"]
mod registration_tests;
