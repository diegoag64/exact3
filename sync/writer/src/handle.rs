use std::cell::{Cell, RefCell};

use exact_store_api::{Batch, Durability, Range, Refusal, Space, Store, Value};

pub(crate) struct Handle<S> {
    store: RefCell<S>,
    owed: Cell<bool>,
    commit_busy: Cell<bool>,
    tending: RefCell<Option<Refusal>>,
}

impl<S> Handle<S> {
    pub(crate) fn new(store: S) -> Self {
        Self {
            store: RefCell::new(store),
            owed: Cell::new(true),
            commit_busy: Cell::new(false),
            tending: RefCell::new(None),
        }
    }

    pub(crate) fn take_commit_busy(&self) -> bool {
        self.commit_busy.take()
    }

    pub(crate) fn owed(&self) -> bool {
        self.owed.get()
    }

    pub(crate) fn tending(&self) -> Option<Refusal> {
        self.tending.borrow().clone()
    }
}

impl<S: Store> Handle<S> {
    pub(crate) fn maintain_idle(&self) -> Result<bool, Refusal> {
        self.maintain_if_owed().inspect_err(|error| {
            self.tending.replace(Some(error.clone()));
        })
    }

    /// A busy commit can request service after the previous debt has cleared.
    pub(crate) fn maintain_if_owed(&self) -> Result<bool, Refusal> {
        if !self.owed() {
            return Ok(false);
        }
        self.maintain_slice()
    }

    fn maintain_slice(&self) -> Result<bool, Refusal> {
        let more = self.store.borrow_mut().maintain()?;
        self.owed.set(more);
        self.tending.replace(None);
        Ok(more)
    }
}

impl<S: Store> Store for Handle<S> {
    fn opened_durable(&self) -> bool {
        self.store.borrow().opened_durable()
    }

    fn get(&self, key: &[u8]) -> Result<Option<Value>, Refusal> {
        self.store.borrow().get(key)
    }

    fn get_many(&self, keys: &[&[u8]]) -> Result<Vec<Option<Value>>, Refusal> {
        self.store.borrow().get_many(keys)
    }

    fn range(
        &self,
        range: Range<'_>,
        visit: &mut dyn FnMut(&[u8], &[u8]) -> bool,
    ) -> Result<(), Refusal> {
        self.store.borrow().range(range, visit)
    }

    fn commit(&mut self, batch: &Batch, durability: Durability) -> Result<(), Refusal> {
        let result = self.store.get_mut().commit(batch, durability);
        let busy = result == Err(Refusal::Busy);
        self.commit_busy.set(busy);
        self.owed.set(self.owed() || busy || result.is_ok());
        result
    }

    fn maintain(&mut self) -> Result<bool, Refusal> {
        self.maintain_slice()
    }

    fn space(&self) -> Result<Space, Refusal> {
        self.store.borrow().space()
    }
}
