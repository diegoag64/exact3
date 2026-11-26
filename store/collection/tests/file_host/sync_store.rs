use crate::{
    counted::{Counted, Counts},
    durable::{Fault, FaultStore},
};
use exact_store_api::{Batch, Durability, Range, Refusal, Space, Store, Value};
use std::{
    cell::{Cell, RefCell},
    time::{Duration, Instant},
};

pub(super) struct SessionStore<S> {
    store: RefCell<FaultStore<Counted<S>>>,
    time: Cell<StoreTime>,
    page_reads_before_abort: Cell<Option<usize>>,
    maintenance_on_queue: Cell<bool>,
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct StoreTime {
    pub commit: Duration,
    pub maintenance: Duration,
}

impl<S> SessionStore<S> {
    pub fn new(store: S) -> Self {
        Self {
            store: RefCell::new(FaultStore::new(Counted::new(store))),
            time: Cell::default(),
            page_reads_before_abort: Cell::default(),
            maintenance_on_queue: Cell::default(),
        }
    }

    pub fn take(&self) -> Counts {
        self.store.borrow().inner().take()
    }

    pub fn time(&self) -> StoreTime {
        self.time.get()
    }

    pub fn fault(&self, fault: Fault) {
        self.store.borrow().fault.set(fault);
    }

    pub fn interrupt_page_after(&self, gathers: usize) {
        self.page_reads_before_abort.set(Some(gathers));
    }

    pub fn observe<T>(&self, observe: impl FnOnce(&S) -> T) -> T {
        observe(self.store.borrow().inner().store_ref())
    }

    pub fn receipt(&self, bytes: &[u8]) {
        let store = self.store.borrow();
        store.inner().publication_attempt();
        store.inner().receipt(bytes);
    }

    pub fn schedule_maintenance(&self) {
        self.maintenance_on_queue.set(true);
    }
}

impl<S: Store> SessionStore<S> {
    pub fn barrier(&self) {
        let start = Instant::now();
        self.store
            .borrow_mut()
            .commit(&Batch::default(), Durability::Strict)
            .unwrap();
        self.time.update(|mut time| {
            time.commit += start.elapsed();
            time
        });
    }

    pub fn debt(&self) -> bool {
        let start = Instant::now();
        let more = self.store.borrow_mut().maintain().unwrap();
        self.time.update(|mut time| {
            time.maintenance += start.elapsed();
            time
        });
        more
    }
}

impl<S: Store> Store for SessionStore<S> {
    fn get(&self, key: &[u8]) -> Result<Option<Value>, Refusal> {
        self.store.borrow().get(key)
    }

    fn get_many(&self, keys: &[&[u8]]) -> Result<Vec<Option<Value>>, Refusal> {
        if let Some(remaining) = self.page_reads_before_abort.get() {
            if remaining == 0 {
                self.page_reads_before_abort.set(None);
                return Err(Refusal::HostFailure(
                    "stopped while gathering a page".into(),
                ));
            }
            self.page_reads_before_abort.set(Some(remaining - 1));
        }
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
        let start = Instant::now();
        let reply = self.store.get_mut().commit(batch, durability);
        self.time.get_mut().commit += start.elapsed();
        reply
    }

    fn maintain(&mut self) -> Result<bool, Refusal> {
        if self.maintenance_on_queue.get() {
            // The collection facade leaves slices to the queue, like the web carrier.
            return Ok(false);
        }
        let start = Instant::now();
        let reply = self.store.get_mut().maintain();
        self.time.get_mut().maintenance += start.elapsed();
        reply
    }

    fn space(&self) -> Result<Space, Refusal> {
        self.store.borrow().space()
    }
}
