//! Saved resources share references across checkpoints and copy on their first marking write.

use crate::data::{Hasher, Writer};
#[cfg(debug_assertions)]
use crate::registry::ContentFault;
use crate::registry::{Resource, Schema};
use exact_game_store::{Count, Fault, ListId, Revision, Store, Work};
use std::any::{type_name, Any};
use std::cell::{Cell, Ref as CellRef, RefCell, RefMut};
use std::ops::{Deref, DerefMut};
use std::rc::Rc;

/// A resource without its type: what a save, a hash and a checkpoint need of it.
pub trait AnyResource: Any {
    #[doc(hidden)]
    fn clone_rc(&self) -> Rc<dyn AnyResource>;
    #[doc(hidden)]
    fn encode(&self, w: &mut Writer);
    #[doc(hidden)]
    fn as_any(&self) -> &dyn Any;
    #[doc(hidden)]
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

impl<R: Resource> AnyResource for R {
    fn clone_rc(&self) -> Rc<dyn AnyResource> {
        Rc::new(self.clone())
    }
    fn encode(&self, w: &mut Writer) {
        crate::data::Data::encode(self, w);
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

type Value = Option<Rc<dyn AnyResource>>;

/// Resource references and sealed content digests held by a checkpoint.
pub(crate) struct ResourceCapture {
    values: Vec<Value>,
    content_hashes: Vec<Option<u64>>,
}

#[derive(Default)]
struct Slot {
    value: RefCell<Value>,
    /// The revision of the last write.
    mark: Cell<u64>,
    hash: Cell<Option<u64>>,
    content: bool,
    paged_hash: Option<crate::paged::PagedHash>,
    name: &'static str,
    /// The line that made the last write.
    #[cfg(debug_assertions)]
    at: Cell<Option<&'static std::panic::Location<'static>>>,
}

impl Slot {
    /// Marks and clears the hash before returning the replaced value for dropping.
    /// The `first` seed drops before invalidation, leaving stale state after an unwind.
    #[must_use]
    fn replace(&self, value: Value, revision: Revision, first: bool) -> Value {
        let held = self.value.replace(value).filter(|_| !first);
        self.mark.set(revision.0);
        self.hash.set(None);
        held
    }
}

/// A world's resources, by slot.
pub(crate) struct Resources {
    slots: Vec<Slot>,
    bases: Vec<(ListId, u32)>,
    #[cfg(debug_assertions)]
    fault: Option<ContentFault>,
}

impl Resources {
    pub fn new(schema: &Schema) -> Resources {
        let slots = schema
            .resources
            .iter()
            .enumerate()
            .map(|(i, entry)| Slot {
                content: schema.content.contains(&i),
                paged_hash: schema
                    .registration
                    .paged
                    .iter()
                    .find(|(id, ..)| *id == entry.id)
                    .map(|(_, hash, ..)| *hash),
                name: entry.name,
                ..Slot::default()
            })
            .collect();
        Resources {
            slots,
            bases: schema.resource_bases.clone(),
            #[cfg(debug_assertions)]
            fault: schema.registration.content_fault,
        }
    }

    fn slot<R: Resource>(&self) -> &Slot {
        &self.slots[exact_game_store::listed_slot(
            &self.bases,
            R::LIST,
            R::INDEX,
            exact_game_data::shown(type_name::<R>()),
        )]
    }

    #[track_caller]
    pub fn get<R: Resource>(&self) -> Res<'_, R> {
        let slot = self.slot::<R>();
        let value = slot.value.try_borrow().unwrap_or_else(|_| {
            panic!(
                "the resource `{}` is being written, so it cannot be read",
                type_name::<R>()
            )
        });
        Res(CellRef::map(value, |value| {
            let value = value.as_ref().unwrap_or_else(|| unset::<R>());
            value
                .as_any()
                .downcast_ref()
                .expect("a slot holds its list's resource")
        }))
    }

    #[track_caller]
    pub fn get_mut<'w, R: Resource>(&'w self, store: &'w Store) -> ResMut<'w, R> {
        assert!(!store.frozen(), "the resource `{}` cannot be written here: the world is read-only in `present` and `view`; change saved state in `tick`", type_name::<R>());
        let slot = self.slot::<R>();
        assert!(!slot.content, "the content resource `{}` is immutable; change the content the game is built with, not the running world", slot.name);
        let value = slot.value.try_borrow_mut().unwrap_or_else(|_| {
            panic!(
                "the resource `{}` is borrowed, so it cannot be written",
                type_name::<R>()
            )
        });
        if value.is_none() {
            unset::<R>();
        }
        ResMut {
            value,
            slot,
            store,
            written: false,
            #[cfg(debug_assertions)]
            at: std::panic::Location::caller(),
            _resource: std::marker::PhantomData,
        }
    }

    /// The line that last wrote the resource in a slot.
    #[cfg(debug_assertions)]
    pub fn written_at(&self, slot: usize) -> Option<&'static std::panic::Location<'static>> {
        self.slots[slot].at.get()
    }

    #[track_caller]
    pub fn insert<R: Resource>(&mut self, value: R, revision: Revision, work: &Work) {
        #[cfg(debug_assertions)]
        (self.slot::<R>().at).set(Some(std::panic::Location::caller()));
        let slot = self.slot::<R>();
        if slot.content && slot.value.borrow().is_some() {
            panic!("the content resource `{}` is already fixed; set it once in `Game::setup`, before the first tick", slot.name);
        }
        let first = work.fault(Fault::DropResourceFirst);
        drop(slot.replace(Some(Rc::new(value)), revision, first));
        if slot.content {
            let mut bytes = Writer::new();
            slot.value.borrow().as_ref().unwrap().encode(&mut bytes);
            let mut hash = Hasher::new();
            hash.bytes(bytes.as_bytes());
            work.add(Count::BytesHashed, bytes.as_bytes().len() as u64);
            slot.hash.set(Some(hash.finish()));
        }
    }

    /// Puts a decoded resource in its slot.
    pub fn set(&mut self, slot: usize, value: Rc<dyn AnyResource>, revision: Revision) {
        assert!(
            !self.slots[slot].content,
            "a load installs content from setup"
        );
        drop(self.slots[slot].replace(Some(value), revision, false));
    }

    /// Fixes every content value after setup.
    pub fn seal_content(&mut self) {
        for slot in self.slots.iter().filter(|s| s.content) {
            assert!(
                slot.value.borrow().is_some(),
                "the content resource `{}` is not set; set it once in `Game::setup`",
                slot.name
            );
        }
    }

    /// Installs the sealed content references a setup or checkpoint capture holds.
    pub fn install_content(&mut self, source: &ResourceCapture) {
        for (i, slot) in self.slots.iter().enumerate().filter(|p| p.1.content) {
            *slot.value.borrow_mut() = source.values[i].clone();
            slot.hash.set(source.content_hashes[i]);
        }
    }

    /// Every resource as it is now, shared.
    pub fn capture(&self) -> ResourceCapture {
        ResourceCapture {
            values: self
                .slots
                .iter()
                .map(|slot| slot.value.borrow().clone())
                .collect(),
            content_hashes: self
                .slots
                .iter()
                .map(|slot| slot.hash.get().filter(|_| slot.content))
                .collect(),
        }
    }

    /// Installs and marks a capture; returns replaced values to drop after the complete restore.
    #[must_use]
    pub fn restore(&mut self, capture: &ResourceCapture, revision: Revision) -> Vec<Value> {
        let mut replaced = Vec::new();
        for (slot, value) in self.slots.iter().zip(&capture.values) {
            if slot.content {
                continue;
            }
            let same = match (&*slot.value.borrow(), value) {
                (Some(a), Some(b)) => Rc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            };
            if !same {
                replaced.push(slot.replace(value.clone(), revision, false));
            }
        }
        replaced
    }

    /// Whether the resource in a slot was written after `since`.
    pub fn marked(&self, slot: usize, since: Revision) -> bool {
        self.slots[slot].mark.get() > since.0
    }

    /// Appends the resource in a slot: whether it is set, then its encoding.
    pub fn encode(&self, slot: usize, w: &mut Writer) {
        let value = self.slots[slot].value.borrow();
        w.bool(value.is_some());
        if let Some(value) = &*value {
            value.encode(w);
        }
    }

    pub fn retained_difference(
        &self,
        other: &Self,
        slot: usize,
        other_slot: usize,
        diff: crate::paged::PagedDiff,
    ) -> Option<crate::PagedDifference> {
        let (a, b) = (
            self.slots[slot].value.borrow(),
            other.slots[other_slot].value.borrow(),
        );
        match (a.as_ref(), b.as_ref()) {
            (None, None) => None,
            (Some(a), Some(b)) if Rc::ptr_eq(a, b) => None,
            (Some(a), Some(b)) => diff(&**a, &**b),
            _ => Some(crate::PagedDifference {
                field: vec![],
                a: if a.is_some() { "present" } else { "absent" }.into(),
                b: if b.is_some() { "present" } else { "absent" }.into(),
            }),
        }
    }
    /// The digest computed when content was set.
    pub fn content_digest(&self, slot: usize) -> u64 {
        self.slots[slot]
            .hash
            .get()
            .expect("sealed content has a digest")
    }

    #[cfg(debug_assertions)]
    pub fn fault(&self, fault: ContentFault) -> bool {
        self.fault == Some(fault)
    }

    #[cfg(debug_assertions)]
    pub fn bytes_in_save(&self) -> bool {
        self.fault(ContentFault::BytesInSave)
    }
    #[cfg(not(debug_assertions))]
    pub fn bytes_in_save(&self) -> bool {
        false
    }

    #[cfg(debug_assertions)]
    pub fn is_paged(&self, slot: usize) -> bool {
        self.slots[slot].paged_hash.is_some()
    }

    /// The hash of the resource in a slot, cached until it is written.
    pub fn hash(&self, slot: usize, scratch: &mut Writer, cached: bool, store: &Store) -> u64 {
        let cell = &self.slots[slot].hash;
        let content = self.slots[slot].content;
        #[cfg(debug_assertions)]
        let rehash = content && self.fault(ContentFault::Rehash);
        #[cfg(not(debug_assertions))]
        let rehash = false;
        if content && !rehash {
            return cell.get().expect("sealed content has a digest");
        }
        if let Some(hash) = cell.get().filter(|_| cached && !rehash) {
            return hash;
        }
        if let Some(hash) = self.slots[slot].paged_hash {
            if let Some(value) = self.slots[slot].value.borrow().as_ref() {
                let digest = hash(&**value, cached);
                cell.set(Some(digest));
                return digest;
            }
        }
        scratch.clear();
        self.encode(slot, scratch);
        let mut hash = Hasher::new();
        hash.bytes(scratch.as_bytes());
        store
            .work()
            .add(Count::BytesHashed, scratch.as_bytes().len() as u64);
        cell.set(Some(hash.finish()));
        hash.finish()
    }
}

#[track_caller]
fn unset<R>() -> ! {
    panic!(
        "the resource `{}` is not set; `insert_resource` it in `setup`",
        type_name::<R>()
    )
}

/// A resource, read.
pub struct Res<'w, R>(CellRef<'w, R>);

impl<R> Deref for Res<'_, R> {
    type Target = R;
    fn deref(&self) -> &R {
        &self.0
    }
}

/// A resource, held for writing. Reading through it marks nothing; the first
/// mutable dereference marks it, and copies it first if a checkpoint shares it.
pub struct ResMut<'w, R> {
    value: RefMut<'w, Value>,
    slot: &'w Slot,
    store: &'w Store,
    written: bool,
    /// The line that took the guard.
    #[cfg(debug_assertions)]
    at: &'static std::panic::Location<'static>,
    _resource: std::marker::PhantomData<R>,
}

impl<R: Resource> Deref for ResMut<'_, R> {
    type Target = R;
    fn deref(&self) -> &R {
        let value = self
            .value
            .as_ref()
            .expect("checked when the guard was made");
        value
            .as_any()
            .downcast_ref()
            .expect("a slot holds its list's resource")
    }
}

impl<R: Resource> DerefMut for ResMut<'_, R> {
    fn deref_mut(&mut self) -> &mut R {
        let value = self
            .value
            .as_mut()
            .expect("checked when the guard was made");
        if !self.written {
            self.written = true;
            #[cfg(debug_assertions)]
            self.slot.at.set(Some(self.at));
            self.slot.mark.set(self.store.mark().0);
            self.slot.hash.set(None);
            if Rc::get_mut(value).is_none() {
                *value = value.clone_rc();
            }
        }
        let value = Rc::get_mut(value).expect("made this world's own above");
        value
            .as_any_mut()
            .downcast_mut()
            .expect("a slot holds its list's resource")
    }
}
