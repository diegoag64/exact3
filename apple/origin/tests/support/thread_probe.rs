//! The simulator probe counts at the byte-store boundary, including teardown.
use crate::{attempt::Attempt, directory::Directory, presentation::Presentation};
use exact_store_api::{
    Batch, Durability, Epoch, Range, Refusal, Space, Store, StoreDirectory, Value,
};
use exact_store_file_host::NativeDirectory;
use std::{
    ffi::{c_char, c_int, c_void, CStr},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering::Relaxed},
        Arc, Condvar, Mutex,
    },
    time::{Duration, Instant},
};

#[derive(Default)]
pub(crate) struct Probe {
    writer: AtomicU64,
    main: AtomicU64,
    notifications: AtomicU64,
    settled: AtomicU64,
    certifications: AtomicU64,
    opened_ns: AtomicU64,
    began: Mutex<Option<Instant>>,
    blocked: AtomicU64,
    held: Mutex<bool>,
    changed: Condvar,
}

#[repr(C)]
pub(crate) struct Stats {
    writer: u64,
    main: u64,
    notifications: u64,
    settled: u64,
    certifications: u64,
    opened_ns: u64,
    blocked: u64,
}

extern "C" {
    fn pthread_main_np() -> c_int;
}

impl Probe {
    fn enter(&self) {
        let count = if unsafe { pthread_main_np() } == 0 {
            &self.writer
        } else {
            &self.main
        };
        count.fetch_add(1, Relaxed);
    }
    pub(crate) fn begin(&self) {
        *self.began.lock().unwrap() = Some(Instant::now());
    }
    pub(crate) fn notification(&self) {
        if self.notifications.fetch_add(1, Relaxed) == 0 {
            // The worker's first notification follows its Launched report.
            let began = self
                .began
                .lock()
                .unwrap()
                .take()
                .expect("record the carrier start");
            self.opened_ns
                .store(began.elapsed().as_nanos() as u64, Relaxed);
        }
    }
    pub(crate) fn certify(&self) {
        self.certifications.fetch_add(1, Relaxed);
        self.settle(2); // The launch and the certification each reported before Ready.
    }
    pub(crate) fn settle(&self, reports: usize) {
        self.settled.fetch_add(reports as u64, Relaxed);
    }
    pub(crate) fn hold(&self, hold: bool) {
        *self.held.lock().unwrap() = hold;
        self.changed.notify_one();
    }
    fn certification_read(&self) {
        let held = self.held.lock().unwrap();
        if *held {
            self.blocked.store(1, Relaxed);
        }
        let (_guard, elapsed) = self
            .changed
            .wait_timeout_while(held, Duration::from_secs(4), |held| *held)
            .unwrap();
        self.blocked.store(0, Relaxed);
        assert!(
            !elapsed.timed_out(),
            "the fixture did not release its certification read"
        );
    }
    pub(crate) fn read(&self) -> Stats {
        Stats {
            writer: self.writer.load(Relaxed),
            main: self.main.load(Relaxed),
            notifications: self.notifications.load(Relaxed),
            settled: self.settled.load(Relaxed),
            certifications: self.certifications.load(Relaxed),
            opened_ns: self.opened_ns.load(Relaxed),
            blocked: self.blocked.load(Relaxed),
        }
    }
}

pub(crate) struct MeasuredDirectory(pub NativeDirectory, pub Arc<Probe>);
pub(crate) struct MeasuredStore<H>(H, Arc<Probe>);

impl StoreDirectory for MeasuredDirectory {
    type Handle = MeasuredStore<<NativeDirectory as StoreDirectory>::Handle>;

    fn open_next(&self, path: &Path) -> Result<(Self::Handle, Epoch), Refusal> {
        self.1.enter();
        let (handle, epoch) = self.0.open_next(path)?;
        Ok((MeasuredStore(handle, self.1.clone()), epoch))
    }

    fn open(&self, path: &Path, epoch: Epoch) -> Result<Self::Handle, Refusal> {
        self.1.enter();
        Ok(MeasuredStore(self.0.open(path, epoch)?, self.1.clone()))
    }

    fn close(&self, store: Self::Handle) -> Result<(), Refusal> {
        self.1.enter();
        self.0.close(store.0)
    }

    fn destroy(&self, path: &Path) -> Result<(), Refusal> {
        self.1.enter();
        self.0.destroy(path)
    }
}

impl<H: Store> Store for MeasuredStore<H> {
    fn opened_durable(&self) -> bool {
        self.1.enter();
        self.0.opened_durable()
    }

    fn get(&self, key: &[u8]) -> Result<Option<Value>, Refusal> {
        self.1.enter();
        self.0.get(key)
    }

    fn get_many(&self, keys: &[&[u8]]) -> Result<Vec<Option<Value>>, Refusal> {
        self.1.certification_read();
        self.1.enter();
        self.0.get_many(keys)
    }

    fn range(
        &self,
        range: Range<'_>,
        visit: &mut dyn FnMut(&[u8], &[u8]) -> bool,
    ) -> Result<(), Refusal> {
        self.1.enter();
        self.0.range(range, visit)
    }

    fn commit(&mut self, batch: &Batch, durability: Durability) -> Result<(), Refusal> {
        self.1.enter();
        self.0.commit(batch, durability)
    }

    fn maintain(&mut self) -> Result<bool, Refusal> {
        self.1.enter();
        self.0.maintain()
    }

    fn space(&self) -> Result<Space, Refusal> {
        self.1.enter();
        self.0.space()
    }
}

#[no_mangle]
unsafe extern "C" fn exact_origin_probe_attempt(raw: *const Attempt, out: *mut Stats) {
    *out = (*raw).probe.read();
}

#[no_mangle]
unsafe extern "C" fn exact_origin_probe_live(raw: *mut c_void, out: *mut Stats) {
    *out = (*raw.cast::<Presentation>()).probe.read();
}

// The witness keeps the counters past the session without keeping the writer or its engine.
#[no_mangle]
unsafe extern "C" fn exact_origin_probe_keep(raw: *mut c_void) -> *mut Arc<Probe> {
    Box::into_raw(Box::new((*raw.cast::<Presentation>()).probe.clone()))
}

#[no_mangle]
unsafe extern "C" fn exact_origin_probe_finish(probe: *mut Arc<Probe>, out: *mut Stats) {
    *out = Box::from_raw(probe).read();
}

#[no_mangle]
unsafe extern "C" fn exact_origin_probe_hold_open(raw: *const Attempt, hold: bool) {
    (*raw).probe.hold(hold);
}

// This fixture deliberately opens a real partition on the main thread.
#[no_mangle]
unsafe extern "C" fn exact_origin_probe_open_main(raw: *const Attempt, path: *const c_char) {
    let path =
        PathBuf::from(CStr::from_ptr(path).to_string_lossy().into_owned()).with_extension("probe");
    let measured = MeasuredDirectory(
        NativeDirectory::new(1, Default::default()),
        (*raw).probe.clone(),
    );
    let directory = Directory(measured);
    let (store, _) = directory
        .open_next(&path)
        .expect("open the probe partition");
    directory.close(store).expect("close the probe partition");
}
