//! A worker's side of the pool in the crash model: the fixed names as raw files of the
//! faulting disk, the pool over them and the store over the pool, joined as the module
//! joins them (`Pool::open`, `Pool::destroy` and `Pool::serve`).
//!
//! The worker makes every fixed name at its first open. Here a missing name is made when the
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
    /// The lengths and reads among them of the manifest's two slots.
    pub slots: u64,
    /// The count of logs in the manifest written last.
    pub manifest_logs: u32,
    /// Each write issued to a raw file: the call's number, the file, the offset and the length.
    pub writes: Vec<(u64, FileNumber, u64, usize)>,
    /// The numbers of the writes, truncates and flushes the pool made to serve the store's
    /// requests.
    pub served: Vec<u64>,
    /// The flushes among them.
    pub pool_flushes: u64,
    /// The bytes the host holds across every name, a pool file's unit included, and the
    /// calls it refused because they would have passed that.
    pub limit: Option<u64>,
    pub over: u32,
    serving: bool,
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
        trace.slots += u64::from(file < 2 && !changes);
        if trace.serving && changes {
            let call = trace.calls.total();
            trace.served.push(call);
        }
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
            // The count of logs follows the list of runs.
            let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
            trace.manifest_logs = word(40 + 16 * word(36) as usize);
        }
        if let Some(limit) = trace.limit {
            let mut disk = self.disk.clone();
            let mut length = |file| disk.len(file).unwrap_or(0);
            let (old, mut held) = (length(file), 0);
            for other in self.disk.present() {
                held += length(other);
            }
            if held - old + old.max(at + bytes.len() as u64) > limit {
                trace.over += 1;
                return Err(FileRefusal::NoSpace);
            }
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
        let mut trace = self.trace.borrow_mut();
        trace.pool_flushes += u64::from(trace.serving);
        drop(trace);
        self.disk.flush(file)
    }
}

/// One worker: its pool, and what serving the store's requests came to.
#[derive(Clone)]
pub struct Rig {
    pub disk: Files,
    pub pool: Pool<Raw>,
    pub trace: Rc<RefCell<Trace>>,
    /// The serves that found no pool file free for a needed file.
    pub short: Rc<Cell<u32>>,
    /// The most numbered files the pool held at once.
    pub held: Rc<Cell<usize>>,
    /// When set, a pool step refused after the store accepted a call is counted here and the
    /// call's own answer stands, as the worker replies. The next accepted call retries.
    pub retried: Rc<Cell<Option<u32>>>,
    /// The pool files this worker holds.
    pub files: Rc<Cell<usize>>,
    /// The pool steps in an open's reply and in a commit's or a maintenance call's. The
    /// module takes none in an open and one in each of the others.
    pub steps: Rc<Cell<(usize, usize)>>,
    /// What the host states as its allowance.
    pub allowance: Rc<Cell<Option<u64>>>,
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
        self.allowance.get()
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
            retried: Rc::default(),
            files: Rc::new(Cell::new(FILES)),
            steps: Rc::new(Cell::new((0, 1))),
            allowance: Rc::default(),
        }
    }

    fn served(&self, served: Result<bool, Refusal>) -> Result<bool, Refusal> {
        self.held
            .set(self.held.get().max(self.pool.present().len() - 2));
        match (served, self.retried.get()) {
            (Err(Refusal::Busy), _) => self.short.set(self.short.get() + 1),
            (Err(_), Some(count)) => self.retried.set(Some(count + 1)),
            (served, _) => return served,
        }
        Ok(false)
    }

    /// The pool's `serve`, with its raw calls marked in the trace.
    pub fn serve<S: FileRequests>(
        &self,
        accepted: bool,
        store: &mut S,
        steps: usize,
        claim: impl FnOnce(&mut S) -> Result<(), Refusal>,
    ) -> Result<bool, Refusal> {
        self.trace.borrow_mut().serving = true;
        let served = self.pool.serve(accepted, store, steps, claim);
        self.trace.borrow_mut().serving = false;
        served
    }

    /// The worker's open. A pool step refused after the store accepted fails the open here,
    /// where the worker replies with the store open and the refusal beside it.
    pub fn open_in(
        &self,
        directory: &WebDirectory<Rig>,
        epoch: Epoch,
    ) -> Result<Served, OpenFailure> {
        let opened = self
            .pool
            .open(directory, self.files.get(), epoch, self.steps.get().0);
        self.served(Ok(false))?;
        let (store, served, fresh) = opened?;
        self.served(served)?;
        Ok(Served {
            store,
            rig: self.clone(),
            fresh,
        })
    }

    pub fn open(&self, epoch: Epoch) -> Result<Served, OpenFailure> {
        self.open_in(&WebDirectory::new(self.clone()), epoch)
    }

    /// An open and the steps it left, as the calls of a worker left alone take them.
    pub fn settled(&self, epoch: Epoch) -> Result<Served, OpenFailure> {
        let mut store = self.open(epoch)?;
        store.steps()?;
        Ok(store)
    }

    /// A rewrite is due after any record, in slices of `slice_bytes`.
    pub fn rewriting(&self, slice_bytes: usize) -> WebDirectory<Rig> {
        let options = Options {
            freeze_bytes: 1,
            slice_bytes,
            ..Options::default()
        };
        WebDirectory::with_options(self.clone(), options).unwrap()
    }

    pub fn destroy(&self) -> Result<(), Refusal> {
        let served = self.pool.destroy(&WebDirectory::new(self.clone()), FILES)?;
        self.served(served).map(drop)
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
    /// What the open said: it found no store and began one.
    pub fresh: bool,
}

impl Served {
    /// One step of the store's requests after a call, as the module's session takes it.
    fn serve<T>(
        &mut self,
        result: &Result<T, Refusal>,
        claim: fn(&mut WebStore<Pool<Raw>>) -> Result<(), Refusal>,
    ) -> Result<bool, Refusal> {
        let steps = self.rig.steps.get().1;
        let served = self
            .rig
            .serve(result.is_ok(), &mut self.store, steps, claim);
        self.rig.served(served)
    }
}

impl Served {
    /// The pool steps the store's requests ask for, each as a call of the worker's own
    /// takes it: one step in a call, after the writer check.
    pub fn steps(&mut self) -> Result<(), Refusal> {
        while self.serve(&Ok(()), WebStore::claim)? {}
        Ok(())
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
        self.serve(&result, |_| Ok(()))?;
        result
    }

    fn maintain(&mut self) -> Result<bool, Refusal> {
        let result = self.store.maintain();
        let owed = self.serve(&result, WebStore::claim)?;
        result.map(|more| more || owed)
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
