//! A worker's side of the pool in the crash model: the fixed names as raw files of the
//! faulting disk, the pool over them and the store over the pool, joined as the module
//! joins them (`Pool::open`, `Pool::destroy` and `Pool::after`).
//!
//! The worker makes every fixed name when it loads. Here a missing name is made when the
//! pool first changes it. Both leave an empty file, which the pool reads as free.
use super::pool::{Pool, Seed, FILES};
use exact_store_api::{Batch, Durability, Epoch, Range, Refusal, Space, Store, Value};
use exact_store_faults::{Crash, Files};
use exact_store_files::{
    FileInventory, FileLayer, FileNumber, FileRequests, Refusal as FileRefusal,
};
use exact_store_web::{Host, OpenFailure, Options, WebDirectory, WebStore};
use std::{
    cell::{Cell, RefCell},
    path::Path,
    rc::Rc,
    vec::Vec,
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Calls {
    pub lengths: u64,
    pub reads: u64,
    pub writes: u64,
    pub trims: u64,
    pub flushes: u64,
}

impl Calls {
    pub fn total(self) -> u64 {
        self.lengths + self.reads + self.writes + self.trims + self.flushes
    }
}

#[derive(Default)]
pub struct Trace {
    pub cuts: Option<Vec<Crash>>,
    pub calls: Calls,
    /// The count of logs in the manifest written last.
    pub manifest_logs: u32,
    /// Each write issued to a raw file: the call's number, the file, the offset and the length.
    pub writes: Vec<(u64, FileNumber, u64, usize)>,
}

/// The fixed names as raw files: 0 and 1 the slots, the pool from 2.
#[derive(Clone)]
pub struct Raw {
    disk: Files,
    trace: Rc<RefCell<Trace>>,
}

impl Raw {
    fn call(&self, file: FileNumber, changes: bool, count: impl FnOnce(&mut Calls)) {
        if changes && !self.disk.present().contains(&file) {
            self.disk.create(file).unwrap();
        }
        let mut trace = self.trace.borrow_mut();
        count(&mut trace.calls);
        if let Some(cuts) = trace.cuts.as_mut() {
            cuts.push(self.disk.crash());
        }
    }
}

impl FileLayer for Raw {
    fn len(&mut self, file: FileNumber) -> Result<u64, FileRefusal> {
        self.call(file, false, |calls| calls.lengths += 1);
        match self.disk.len(file) {
            Err(FileRefusal::NotFound) => Ok(0),
            length => length,
        }
    }

    fn read(&mut self, file: FileNumber, at: u64, out: &mut [u8]) -> Result<(), FileRefusal> {
        self.call(file, false, |calls| calls.reads += 1);
        self.disk.read(file, at, out)
    }

    fn write(&mut self, file: FileNumber, at: u64, bytes: &[u8]) -> Result<(), FileRefusal> {
        self.call(file, true, |calls| calls.writes += 1);
        let mut trace = self.trace.borrow_mut();
        let call = trace.calls.total();
        trace.writes.push((call, file, at, bytes.len()));
        if file < 2 {
            trace.manifest_logs = u32::from_le_bytes(bytes[52..56].try_into().unwrap());
        }
        drop(trace);
        self.disk.write(file, at, bytes)
    }

    fn truncate(&mut self, file: FileNumber, length: u64) -> Result<(), FileRefusal> {
        self.call(file, true, |calls| calls.trims += 1);
        self.disk.truncate(file, length)
    }

    fn flush(&mut self, file: FileNumber) -> Result<(), FileRefusal> {
        self.call(file, true, |calls| calls.flushes += 1);
        self.disk.flush(file)
    }
}

/// One worker: its pool, and what serving the store's requests came to.
#[derive(Clone)]
pub struct Rig {
    pub disk: Files,
    pub pool: Pool<Raw>,
    pub trace: Rc<RefCell<Trace>>,
    /// Pool files a serve lacked, summed.
    pub short: Rc<Cell<u32>>,
    /// The most numbered files the pool held at once.
    pub held: Rc<Cell<usize>>,
}

impl Host for Rig {
    type Files = Pool<Raw>;

    fn files(&self, _: &Path) -> Result<Pool<Raw>, Refusal> {
        Ok(self.pool.clone())
    }

    fn claim_writer(&self, _: &mut Pool<Raw>, _: Epoch) -> Result<(), Refusal> {
        Ok(())
    }

    fn busy(&self, _: &Path) -> bool {
        false
    }

    fn allowance(&self, _: &Pool<Raw>) -> Option<u64> {
        None
    }
}

impl Rig {
    pub fn new(disk: Files, piece: usize, seed: Seed) -> Self {
        let trace = Rc::<RefCell<Trace>>::default();
        let raw = Raw {
            disk: disk.clone(),
            trace: trace.clone(),
        };
        let pool = Pool::new(raw, piece);
        pool.seed(seed);
        Self {
            disk,
            pool,
            trace,
            short: Rc::default(),
            held: Rc::default(),
        }
    }

    fn served(&self, served: Result<u32, Refusal>) -> Result<(), Refusal> {
        self.held
            .set(self.held.get().max(self.pool.present().len() - 2));
        self.short.set(self.short.get() + served?);
        Ok(())
    }

    /// The worker's open. A pool step refused after the store accepted fails the open here,
    /// where the worker replies with the store open and the refusal beside it.
    pub fn open_in(
        &self,
        directory: &WebDirectory<Rig>,
        epoch: Epoch,
    ) -> Result<Served, OpenFailure> {
        let opened = self.pool.open(directory, FILES, epoch);
        self.served(Ok(0))?;
        let (store, served) = opened?;
        self.served(served)?;
        Ok(Served {
            store,
            rig: self.clone(),
        })
    }

    pub fn open(&self, epoch: Epoch) -> Result<Served, OpenFailure> {
        self.open_in(&WebDirectory::new(self.clone()), epoch)
    }

    /// A rewrite is due after any record, in slices of `slice_bytes`.
    pub fn rewriting(&self, slice_bytes: usize) -> WebDirectory<Rig> {
        let options = Options {
            rewrite_floor: 1,
            slice_bytes,
            ..Options::default()
        };
        WebDirectory::with_options(self.clone(), options).unwrap()
    }

    pub fn destroy(&self) -> Result<(), Refusal> {
        let served = self.pool.destroy(&WebDirectory::new(self.clone()), FILES)?;
        self.served(served)
    }

    pub fn calls(&self) -> Calls {
        self.trace.borrow().calls
    }
}

/// The store with its requests served inside each call it accepts, as the module serves
/// them. It asks its caller for no file.
pub struct Served {
    pub store: WebStore<Pool<Raw>>,
    pub rig: Rig,
}

impl Served {
    fn serve<T>(&self, result: Result<T, Refusal>) -> Result<T, Refusal> {
        let served = self
            .rig
            .pool
            .after(&result, self.store.finished(), self.store.needed());
        self.rig.served(served)?;
        result
    }
}

impl Store for Served {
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
        self.store.range(range, visit)
    }

    fn commit(&mut self, batch: &Batch, durability: Durability) -> Result<(), Refusal> {
        let result = self.store.commit(batch, durability);
        self.serve(result)
    }

    fn maintain(&mut self) -> Result<bool, Refusal> {
        let result = self.store.maintain();
        self.serve(result)
    }

    fn space(&self) -> Result<Space, Refusal> {
        self.store.space()
    }
}

impl FileRequests for Served {
    fn needed(&self) -> &[FileNumber] {
        &[]
    }

    fn finished(&self) -> &[FileNumber] {
        &[]
    }
}
