use crate::{
    session::{request, Maintain, Pending, Request, Serve},
    split::{self, Activity, Call},
    vfs,
    workload::count_io,
    FileIo,
};
use exact_collection::Engine;
use exact_store_api::{Batch, Durability, Range, Refusal, Space, Store, StoreDirectory, Value};
use exact_store_file_host::{Handle, NativeDirectory};
use exact_store_sqlite::SqliteDirectory;
use std::{cell::Cell, path::Path, time::Instant};

use super::rows::Layout;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Given {
    pub puts: u64,
    pub key_bytes: u64,
    pub value_bytes: u64,
    pub deletes: u64,
    /// Puts of fields stored apart, counted in `puts` as well.
    pub fields: u64,
}

/// Store calls the engine makes, and the keys its point reads name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Asked {
    pub gets: u64,
    pub ranges: u64,
    pub keys: u64,
}

impl Given {
    fn count(batch: &Batch) -> Self {
        let mut given = Self::default();
        for (key, value) in batch.entries() {
            if let Some(value) = value {
                given.puts += 1;
                given.key_bytes += key.len() as u64;
                given.value_bytes += value.len() as u64;
                given.fields += u64::from(key.starts_with(b"C\x01") && key.get(6) == Some(&6));
            } else {
                given.deletes += 1;
            }
        }
        given
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Backend {
    Native,
    Sqlite,
}

impl Backend {
    pub const ALL: [Self; 2] = [Self::Native, Self::Sqlite];

    pub fn name(self) -> &'static str {
        match self {
            Self::Native => "native",
            Self::Sqlite => "sqlite",
        }
    }
}

pub(super) enum Operation {
    Commit { io: FileIo, busy: bool },
    Maintain(Call),
}

pub(super) struct Timed {
    pub start: Instant,
    pub end: Instant,
    pub operation: Operation,
}

impl Timed {
    pub fn io(&self) -> FileIo {
        match &self.operation {
            Operation::Commit { io, .. } => *io,
            Operation::Maintain(call) => call.io,
        }
    }
}

pub(super) struct Commit {
    pub given: Given,
    pub prepare_io: FileIo,
    pub events: Vec<Timed>,
}

impl Commit {
    pub fn totals(&self) -> (FileIo, FileIo) {
        let (mut offer, mut all) = (self.prepare_io, self.prepare_io);
        for event in &self.events {
            let io = event.io();
            count_io(&mut all, io);
            if matches!(event.operation, Operation::Commit { .. }) {
                count_io(&mut offer, io);
            }
        }
        (offer, all)
    }
}

pub(super) struct Metered<'a, S> {
    inner: Option<S>,
    close: &'a dyn Fn(S) -> Result<(), Refusal>,
    meter: &'a dyn Fn(&S) -> FileIo,
    observe: &'a dyn Fn(&S) -> Activity,
    serve: Serve<S>,
    pending: Pending<S>,
    measured: Cell<bool>,
    commit: Cell<Option<Commit>>,
    maintenance: Cell<Option<Timed>>,
    asked: Cell<Asked>,
}

impl<'a, S: Store> Metered<'a, S> {
    fn new(
        inner: S,
        close: &'a dyn Fn(S) -> Result<(), Refusal>,
        meter: &'a dyn Fn(&S) -> FileIo,
        observe: &'a dyn Fn(&S) -> Activity,
        serve: Serve<S>,
        pending: Pending<S>,
    ) -> Self {
        Self {
            inner: Some(inner),
            close,
            meter,
            observe,
            serve,
            pending,
            measured: Cell::default(),
            commit: Cell::default(),
            maintenance: Cell::default(),
            asked: Cell::default(),
        }
    }

    pub fn take_asked(&self) -> Asked {
        self.asked.take()
    }

    fn ask(&self, gets: u64, ranges: u64, keys: u64) {
        let mut asked = self.asked.get();
        asked.gets += gets;
        asked.ranges += ranges;
        asked.keys += keys;
        self.asked.set(asked);
    }

    pub fn take_io(&self) -> FileIo {
        (self.meter)(self.inner.as_ref().unwrap())
    }

    pub fn take_maintenance(&self) -> Option<Timed> {
        self.maintenance.take()
    }

    pub fn measure(&self) {
        assert!(
            !self.measured.replace(true),
            "take the previous commit before measuring"
        );
    }

    pub fn take_commit(&self) -> Option<Commit> {
        self.measured.set(false);
        self.commit.take()
    }
}

impl<S> Drop for Metered<'_, S> {
    fn drop(&mut self) {
        let result = (self.close)(self.inner.take().unwrap());
        if !std::thread::panicking() {
            result.expect("store did not close cleanly");
        }
    }
}

fn maintenance<S: Store>(
    inner: &mut S,
    meter: &dyn Fn(&S) -> FileIo,
    observe: &dyn Fn(&S) -> Activity,
) -> (Result<bool, Refusal>, Timed) {
    let (result, start, end, call) = Call::measure(inner, meter, observe);
    (
        result,
        Timed {
            start,
            end,
            operation: Operation::Maintain(call),
        },
    )
}

fn work<S: Store>(
    inner: &mut S,
    batch: &Batch,
    mode: Durability,
    (serve, pending): (Serve<S>, Pending<S>),
    meter: &dyn Fn(&S) -> FileIo,
    observe: &dyn Fn(&S) -> Activity,
    mut trace: Option<&mut Commit>,
) -> Result<(), Refusal> {
    let size = request(batch);
    let maintain = |inner: &mut S, commit: Option<&mut Commit>| {
        if let Some(commit) = commit {
            let (result, event) = maintenance(inner, meter, observe);
            commit.events.push(event);
            result
        } else {
            inner.maintain()
        }
    };
    serve(inner, size, &mut |inner| {
        maintain(inner, trace.as_deref_mut())
    })?;

    // Use the byte-store probe's bounded retry policy. A checkpoint or a
    // native slice between refused offers stays on the same worker timeline.
    for retries in 0..=65_536 {
        let start = Instant::now();
        let result = inner.commit(batch, mode);
        let end = Instant::now();
        let busy = matches!(result, Err(Refusal::Busy));
        if let Some(commit) = &mut trace {
            commit.events.push(Timed {
                start,
                end,
                operation: Operation::Commit {
                    io: meter(inner),
                    busy,
                },
            });
        }
        if !busy || retries == 65_536 {
            return result;
        }
        pending(inner, size, &mut |inner| {
            maintain(inner, trace.as_deref_mut())
        })?;
    }
    unreachable!()
}

impl<S: Store> Store for Metered<'_, S> {
    fn get(&self, key: &[u8]) -> Result<Option<Value>, Refusal> {
        self.ask(1, 0, 1);
        self.inner.as_ref().unwrap().get(key)
    }

    fn get_many(&self, keys: &[&[u8]]) -> Result<Vec<Option<Value>>, Refusal> {
        self.ask(1, 0, keys.len() as u64);
        self.inner.as_ref().unwrap().get_many(keys)
    }

    fn range(
        &self,
        range: Range<'_>,
        visit: &mut dyn FnMut(&[u8], &[u8]) -> bool,
    ) -> Result<(), Refusal> {
        self.ask(0, 1, 0);
        self.inner.as_ref().unwrap().range(range, visit)
    }

    fn commit(&mut self, batch: &Batch, mode: Durability) -> Result<(), Refusal> {
        assert!(
            self.commit.get_mut().is_none(),
            "collection offered two store commits"
        );
        let mut trace = self.measured.get().then(|| Commit {
            given: Given::count(batch),
            prepare_io: self.take_io(),
            events: Vec::new(),
        });
        let result = work(
            self.inner.as_mut().unwrap(),
            batch,
            mode,
            (self.serve, self.pending),
            self.meter,
            self.observe,
            trace.as_mut(),
        );
        self.commit.set(trace.filter(|_| result.is_ok()));
        result
    }

    fn maintain(&mut self) -> Result<bool, Refusal> {
        let (result, timed) = maintenance(self.inner.as_mut().unwrap(), self.meter, self.observe);
        self.maintenance.set(Some(timed));
        result
    }

    fn space(&self) -> Result<Space, Refusal> {
        self.inner.as_ref().unwrap().space()
    }
}

pub(super) trait Open {
    type Store: Store;

    fn open(&self) -> Metered<'_, Self::Store>;

    fn engine(&self, layout: Layout) -> Engine<'static, Metered<'_, Self::Store>> {
        Engine::new(layout.schema(), self.open()).unwrap()
    }
}

struct Native<'a> {
    path: &'a Path,
    directory: &'a NativeDirectory,
    close: &'a dyn Fn(Handle) -> Result<(), Refusal>,
}

impl Open for Native<'_> {
    type Store = Handle;

    fn open(&self) -> Metered<'_, Handle> {
        Metered::new(
            self.directory.open(self.path, 1).unwrap(),
            self.close,
            &Handle::take_io,
            &split::native_activity,
            native_serve,
            native_pending,
        )
    }
}

fn native_pending(
    store: &mut Handle,
    (bytes, entries): Request,
    maintain: &mut Maintain<'_, Handle>,
) -> Result<bool, Refusal> {
    loop {
        let more = maintain(store)?;
        if !more || !store.commit_held(bytes, entries) {
            return Ok(more);
        }
    }
}

fn native_serve(
    store: &mut Handle,
    (bytes, entries): Request,
    maintain: &mut Maintain<'_, Handle>,
) -> Result<(), Refusal> {
    if bytes <= 65_536 && entries <= 32 {
        if !store.jump(false) {
            maintain(store)?;
        }
    } else {
        while store.commit_held(0, 0) {
            if !maintain(store)? && store.commit_held(0, 0) {
                return Err(Refusal::Busy);
            }
        }
    }
    Ok(())
}

type SqliteHandle = exact_store_sqlite::Sqlite;

struct Sqlite<'a> {
    path: &'a Path,
    close: &'a dyn Fn(SqliteHandle) -> Result<(), Refusal>,
    meter: &'a dyn Fn(&SqliteHandle) -> FileIo,
    activity: &'a dyn Fn(&SqliteHandle) -> Activity,
}

impl Open for Sqlite<'_> {
    type Store = SqliteHandle;

    fn open(&self) -> Metered<'_, SqliteHandle> {
        Metered::new(
            SqliteDirectory::open_exclusive(self.path, 1).unwrap(),
            self.close,
            self.meter,
            self.activity,
            |_, _, _| Ok(()),
            |store, _, maintain| maintain(store),
        )
    }
}

pub(super) fn native<T>(path: &Path, run: impl FnOnce(&dyn Open<Store = Handle>) -> T) -> T {
    let directory = NativeDirectory::new(1, Default::default());
    directory
        .close(directory.create(path, 1, 1).unwrap())
        .unwrap();
    run(&Native {
        path,
        directory: &directory,
        close: &|store| directory.close(store),
    })
}

pub(super) fn sqlite<T>(path: &Path, run: impl FnOnce(&dyn Open<Store = SqliteHandle>) -> T) -> T {
    // The measured connection must close before the shared VFS is restored.
    vfs::exclusive(|| {
        let vfs = vfs::Meter::new();
        SqliteDirectory
            .close(SqliteDirectory::open_exclusive(path, 1).unwrap())
            .unwrap();
        vfs.take();
        run(&Sqlite {
            path,
            close: &|store| {
                let result = SqliteDirectory.close(store);
                vfs.take();
                result
            },
            meter: &|_| vfs.take(),
            activity: &|_| Activity::Sqlite(vfs.checkpoints()),
        })
    })
}
