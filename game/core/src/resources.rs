//! Resources: one value of a type a world, saved and hashed with it.
//!
//! A resource is held by reference, so a checkpoint shares it; the first write
//! after a checkpoint copies it. A write marks it with the world's revision.

use crate::data::{Hasher, Writer};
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

#[derive(Default)]
struct Slot {
    value: RefCell<Value>,
    /// The revision of the last write.
    mark: Cell<u64>,
    hash: Cell<Option<u64>>,
    /// The line that made the last write.
    #[cfg(debug_assertions)]
    at: Cell<Option<&'static std::panic::Location<'static>>>,
}

impl Slot {
    /// Puts a value in the slot and returns the one it held. The slot is marked
    /// and its cached hash cleared before the caller can drop that value, so a
    /// `Drop` that panics leaves no hash of a value that is gone. `first` drops
    /// it before either (a seeded fault).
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
}

impl Resources {
    pub fn new(schema: &Schema) -> Resources {
        let slots = schema.resources.iter().map(|_| Slot::default()).collect();
        Resources {
            slots,
            bases: schema.resource_bases.clone(),
        }
    }

    fn slot<R: Resource>(&self) -> &Slot {
        let base = self
            .bases
            .iter()
            .find(|(list, _)| *list == R::LIST)
            .unwrap_or_else(|| {
                panic!(
                    "`{}` belongs to a list this game does not register; add its crate's \
                 `list()` to the game's registration",
                    type_name::<R>()
                )
            });
        &self.slots[(base.1 + R::INDEX) as usize]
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
        assert!(
            !store.frozen(),
            "the resource `{}` cannot be written here: the world is read-only in `present` \
             and `view`; change saved state in `tick`",
            type_name::<R>()
        );
        let slot = self.slot::<R>();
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
        let first = work.fault(Fault::DropResourceFirst);
        drop(
            self.slot::<R>()
                .replace(Some(Rc::new(value)), revision, first),
        );
    }

    /// Puts a decoded resource in its slot.
    pub fn set(&mut self, slot: usize, value: Rc<dyn AnyResource>, revision: Revision) {
        drop(self.slots[slot].replace(Some(value), revision, false));
    }

    /// Every resource as it is now, shared.
    pub fn capture(&self) -> Vec<Value> {
        self.slots
            .iter()
            .map(|slot| slot.value.borrow().clone())
            .collect()
    }

    /// Makes the resources what a capture holds, and returns the values it
    /// replaced, for the caller to drop once everything else is in place. Each
    /// one that changed is marked.
    #[must_use]
    pub fn restore(&mut self, capture: &[Value], revision: Revision) -> Vec<Value> {
        let mut replaced = Vec::new();
        for (slot, value) in self.slots.iter().zip(capture) {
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

    /// The hash of the resource in a slot, cached until it is written.
    pub fn hash(&self, slot: usize, scratch: &mut Writer, cached: bool, store: &Store) -> u64 {
        let cell = &self.slots[slot].hash;
        if let Some(hash) = cell.get().filter(|_| cached) {
            return hash;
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
