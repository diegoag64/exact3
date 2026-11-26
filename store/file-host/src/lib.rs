//! Numbered native files for the byte-store comparison.
#![cfg(unix)]
#![forbid(unsafe_code)]

#[allow(dead_code)]
#[path = "../../web-host/src/debt.rs"]
mod debt;
mod disk;
#[cfg(test)]
mod fault;

// The browser's accounting unit is also the file format's tear unit.
mod pool {
    pub(crate) const UNIT: usize = 4096;
}

use debt::{share, Debt};
use disk::{host_error, Disk};
use exact_store_api::{
    Batch, Durability, Epoch, Range, Refusal, Space, Store, StoreDirectory, Value,
};
use exact_store_files::FileRequests;
use exact_store_web::{Host, Options, WebDirectory, WebStore};
use std::{cell::RefCell, path::Path};

#[derive(Clone, Copy, Debug, Default)]
pub struct Io {
    pub read_calls: u64,
    pub read_bytes: u64,
    pub write_calls: u64,
    pub write_bytes: u64,
    pub sync_calls: u64,
    pub renames: u64,
    pub directory_syncs: u64,
}

struct Locked(Disk);

impl Host for Locked {
    type Files = Disk;

    fn files(&self, _: &Path) -> Result<Disk, Refusal> {
        Ok(self.0.clone())
    }

    fn claim_writer(&self, _: &mut Disk, _: Epoch) -> Result<(), Refusal> {
        // The lock covers the inventory and manifest read as well as the writer.
        Ok(())
    }

    fn busy(&self, _: &Path) -> bool {
        // Only an operation already holding the lease can construct this host.
        false
    }

    fn allowance(&self, files: &Disk) -> Option<u64> {
        let held = files.held();
        Some(
            files
                .available()
                .map_or(held, |free| free.saturating_add(held)),
        )
    }
}

#[derive(Default)]
pub struct Directory {
    options: Options,
}

impl Directory {
    pub fn with_options(options: Options) -> Self {
        Self { options }
    }

    fn engine(&self, disk: &Disk) -> Result<WebDirectory<Locked>, Refusal> {
        WebDirectory::with_options(Locked(disk.clone()), self.options)
    }

    fn open_disk(&self, disk: Disk, dir: &Path, epoch: Epoch) -> Result<Handle, Refusal> {
        // Fail open if the OS cannot price the volume. A later unavailable estimate
        // reserves no additional space until the host can read it again.
        disk.available().map_err(host_error)?;
        let engine = self.engine(&disk)?;
        disk.create(0)?;
        disk.create(1)?;
        let manifests = engine.read_manifests(dir)?;
        if let Some(first) = manifests.first_log() {
            disk.create(first)?;
        }
        let store = engine
            .open_read(dir, epoch, Some(manifests))
            .map_err(|error| error.refusal)?;
        let mut debt = Debt::default();
        debt.open(store.written(), disk.held());
        // The worker serves no file request on open. The first maintenance or
        // accepted commit supplies one; an unserved request keeps idle work alive.
        Ok(Handle {
            store,
            disk,
            debt: RefCell::new(debt),
            options: self.options,
            host_failure: None,
        })
    }
}

impl StoreDirectory for Directory {
    type Handle = Handle;

    fn open(&self, dir: &Path, epoch: Epoch) -> Result<Handle, Refusal> {
        self.open_disk(Disk::open(dir)?, dir, epoch)
    }

    fn close(&self, store: Handle) -> Result<(), Refusal> {
        drop(store);
        Ok(())
    }

    fn destroy(&self, dir: &Path) -> Result<(), Refusal> {
        let disk = Disk::open(dir)?;
        let engine = self.engine(&disk)?;
        disk.create(0)?;
        disk.create(1)?;
        let requests = engine.destroy_checked(dir)?;
        for &number in requests.finished() {
            disk.remove(number)?;
        }
        Ok(())
    }
}

pub struct Handle {
    store: WebStore<Disk>,
    disk: Disk,
    debt: RefCell<Debt>,
    options: Options,
    host_failure: Option<Refusal>,
}

impl Handle {
    #[cfg(any(test, feature = "observe"))]
    pub fn take_io(&self) -> Io {
        self.disk.take_io()
    }

    fn waiting(&mut self, bytes: usize) -> Result<(), Refusal> {
        while self.debt.get_mut().state(bytes) == 1 {
            self.maintain()?;
        }
        Ok(())
    }

    fn seal_pending(&mut self) -> Result<(), Refusal> {
        if let Err(error) = self.disk.seal() {
            self.host_failure = Some(error.clone());
            return Err(error);
        }
        Ok(())
    }

    fn host_status(&self) -> Result<(), Refusal> {
        self.host_failure.clone().map_or(Ok(()), Err)
    }
}

impl Store for Handle {
    fn get(&self, key: &[u8]) -> Result<Option<Value>, Refusal> {
        self.store.get(key)
    }

    fn get_many(&self, keys: &[&[u8]]) -> Result<Vec<Option<Value>>, Refusal> {
        self.store.get_many(keys)
    }

    fn range(
        &self,
        range: Range<'_>,
        visit: &mut dyn FnMut(&[u8], &[u8]) -> bool,
    ) -> Result<(), Refusal> {
        let owed = self.store.written().owes;
        let result = self.store.range(range, visit);
        self.debt.borrow_mut().read(owed, self.store.written());
        result
    }

    fn commit(&mut self, batch: &Batch, durability: Durability) -> Result<(), Refusal> {
        self.host_status()?;
        if let Disk::Two(v) = &self.disk {
            v.borrow().admit(batch, durability)?;
        }
        self.seal_pending()?;
        // The worker's light-commit threshold charges a count and two lengths per edit.
        let bytes = 4 + batch
            .entries()
            .map(|(key, value)| 8 + key.len() + value.map_or(0, <[u8]>::len))
            .sum::<usize>();
        // The browser admits one retry after a busy answer and the work it owes.
        for attempt in 0..2 {
            self.waiting(bytes)?;
            match self.store.commit(batch, durability) {
                Ok(()) => break,
                Err(Refusal::Busy) if attempt == 0 => {
                    let pace = self.store.written();
                    self.debt
                        .get_mut()
                        .refuse(pace, self.disk.held(), share(batch, &self.options));
                    if self.debt.get_mut().state(0) != 1 {
                        return Err(Refusal::Busy);
                    }
                    self.waiting(0)?;
                }
                Err(error) => return Err(error),
            }
        }
        if let Err(e) = self.disk.head() {
            self.host_failure = Some(e.clone());
            return Err(e);
        }
        self.debt
            .get_mut()
            .charge(self.store.written(), self.disk.held(), bytes);
        // Native publication and the trailing floor belong to the worker's next step.
        if matches!(self.disk, Disk::Two(_)) {
            return Ok(());
        }
        let after_commit = self.disk.serve(&self.store).and_then(|_| {
            if self.debt.get_mut().state(bytes) == 1 {
                self.waiting(0)
            } else {
                Ok(())
            }
        });
        // The batch already took effect. A refused file request or slice fences the
        // next write so this call can still return the committed batch's answer.
        if let Err(error) = after_commit {
            self.host_failure = Some(error);
        }
        Ok(())
    }

    fn maintain(&mut self) -> Result<bool, Refusal> {
        self.host_status()?;
        self.seal_pending()?;
        let more = self.store.maintain();
        let served = if more.is_ok() {
            self.disk.serve(&self.store)
        } else {
            Ok(false)
        };
        let result = match (&more, &served) {
            (Ok(more), Ok(served)) => Ok(*more || *served),
            (Err(error), _) | (_, Err(error)) => Err(error.clone()),
        };
        self.debt.get_mut().pay(
            self.store.written(),
            more.ok().zip(served.as_ref().ok()).map(|(a, b)| a || *b),
            served.as_ref().err(),
        );
        result
    }

    fn space(&self) -> Result<Space, Refusal> {
        if let Disk::Two(v) = &self.disk {
            return v.borrow().space(self.store.finished());
        }
        self.store.space()
    }
}

mod native;
pub use native::NativeDirectory;
