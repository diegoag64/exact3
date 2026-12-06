use std::cell::{RefCell, RefMut};
use std::thread::{self, ThreadId};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    App,
    Session,
    #[cfg(feature = "ibex-carrier")]
    IbexCarrier,
    #[cfg(feature = "delivery")]
    Delivery,
    #[cfg(feature = "gestures")]
    GestureSession,
}

#[repr(C)]
struct Tag {
    kind: Kind,
    owner: ThreadId,
}

#[repr(C)]
pub struct Shell<T> {
    tag: Tag,
    slot: RefCell<Option<Box<T>>>,
}

impl<T> Shell<T> {
    pub(super) fn new(kind: Kind, state: T) -> Box<Self> {
        Box::new(Self {
            tag: Tag {
                kind,
                owner: thread::current().id(),
            },
            slot: RefCell::new(Some(Box::new(state))),
        })
    }

    /// The caller supplies zero or an issued address. Session addresses expire at app destroy.
    pub(super) unsafe fn at<'a>(raw: i64, kind: Kind) -> Result<&'a Self, String> {
        let tag = unsafe { (raw as *const Tag).as_ref() };
        match tag {
            Some(tag) if tag.kind == kind && tag.owner == thread::current().id() => {
                Ok(unsafe { &*(raw as *const Self) })
            }
            _ => Err("use a handle of the requested kind on its creating thread".into()),
        }
    }

    pub fn open(&self) -> Result<RefMut<'_, T>, String> {
        RefMut::filter_map(self.borrow()?, Option::as_deref_mut)
            .map_err(|_| "create a new handle; this handle is closed".into())
    }

    pub fn close(&self) -> Result<(), String> {
        let state = self.borrow()?.take();
        state
            .map(drop)
            .ok_or_else(|| "create a new handle; this handle is closed".into())
    }

    fn borrow(&self) -> Result<RefMut<'_, Option<Box<T>>>, String> {
        self.slot
            .try_borrow_mut()
            .map_err(|_| "finish the active call before reusing its handle".into())
    }
}

/// A handle any thread may use: its kind is checked and its thread is not. Calls clone the
/// state out under a short read lock and release it before they block; closing takes the
/// state out under the write lock and drops it after releasing the lock. A closed handle
/// keeps its address, so a late call reports the handle closed.
#[cfg(feature = "delivery")]
#[repr(C)]
pub struct SharedShell<T> {
    tag: Tag,
    slot: std::sync::RwLock<Option<std::sync::Arc<T>>>,
}

#[cfg(feature = "delivery")]
impl<T> SharedShell<T> {
    pub(super) fn new(kind: Kind, state: T) -> Box<Self> {
        Box::new(Self {
            tag: Tag {
                kind,
                owner: thread::current().id(),
            },
            slot: std::sync::RwLock::new(Some(std::sync::Arc::new(state))),
        })
    }

    /// The caller supplies zero or an issued address of any kind.
    pub(super) unsafe fn at<'a>(raw: i64, kind: Kind) -> Result<&'a Self, String> {
        match unsafe { (raw as *const Tag).as_ref() } {
            Some(tag) if tag.kind == kind => Ok(unsafe { &*(raw as *const Self) }),
            _ => Err("use a handle of the requested kind".into()),
        }
    }

    pub fn open(&self) -> Result<std::sync::Arc<T>, String> {
        self.slot
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
            .ok_or_else(|| "create a new handle; this handle is closed".into())
    }

    /// Runs `call` on the open state without blocking, cloning nothing and dropping nothing;
    /// `None` when the handle is closed or a close holds it at this instant.
    pub fn try_with<R>(&self, call: impl FnOnce(&T) -> R) -> Option<R> {
        let slot = match self.slot.try_read() {
            Ok(slot) => slot,
            Err(std::sync::TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return None,
        };
        slot.as_deref().map(call)
    }

    pub fn close(&self) -> Result<(), String> {
        let state = self
            .slot
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        state
            .map(drop)
            .ok_or_else(|| "create a new handle; this handle is closed".into())
    }
}
