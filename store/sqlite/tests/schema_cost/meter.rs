// Extend the collection reader's Unix VFS meter in this test binary. The
// shared read and mmap callbacks record the same traffic in both instruments.
include!("../../../collection/tests/reading/sqlite.rs");

use std::cell::RefCell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use rusqlite::trace::{TraceEvent, TraceEventCodes};
use rusqlite::Connection;

use super::PAGE_SIZE;

const WAL_HEADER: u64 = 32;
const FRAME_HEADER: u64 = 24;
const FRAME_SIZE: u64 = PAGE_SIZE + FRAME_HEADER;

pub fn statement_count(db: &mut Connection) -> Arc<AtomicUsize> {
    let total = Arc::new(AtomicUsize::new(0));
    let count = total.clone();
    db.trace_v2(
        TraceEventCodes::SQLITE_TRACE_STMT,
        Some(move |_: TraceEvent<'_>| {
            count.fetch_add(1, Ordering::Relaxed);
        }),
    )
    .unwrap();
    total
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Traffic {
    pub pages: u64,
    pub bytes: u64,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Counts {
    pub db_read: Traffic,
    pub wal_read: Traffic,
    pub db_write: Traffic,
    pub wal_write: Traffic,
    failed_writes: u64,
}

#[derive(Default)]
struct State {
    counts: Cell<Counts>,
    pages: RefCell<Option<Vec<u32>>>,
}

#[repr(C)]
struct MeterVfs {
    base: Vfs,
    state: State,
}

#[repr(C)]
struct MeterFile {
    base: FileMethods,
    state: *const State,
}

pub struct Meter(Box<MeterVfs>);

impl Meter {
    pub fn run<T>(run: impl FnOnce(&Self) -> T) -> T {
        exclusive(|| {
            let meter = Self::register();
            run(&meter)
        })
    }

    fn register() -> Self {
        // The stable boxed prefixes have the C layouts used by the original
        // callbacks. The mutex covers registration, connection use and drop.
        unsafe {
            let parent = sqlite3_vfs_find(ptr::null());
            assert!(!parent.is_null());
            assert_eq!(std::ffi::CStr::from_ptr((*parent).zName), c"unix");
            let mut methods = *parent;
            methods.zName = c"store-schema-cost".as_ptr();
            methods.pNext = ptr::null_mut();
            methods.xOpen = Some(open_metered);
            let mut vfs = Box::new(MeterVfs {
                base: Vfs {
                    methods,
                    parent,
                    reads: Cell::default(),
                },
                state: State::default(),
            });
            let handle = (&raw mut *vfs).cast();
            assert_eq!(sqlite3_vfs_register(handle, 1), SQLITE_OK);
            Self(vfs)
        }
    }

    pub fn reset(&self) {
        self.0.base.reads.take();
        self.0.state.counts.take();
        self.0.state.pages.take();
    }

    pub fn trace_db_pages(&self) {
        self.0.state.pages.replace(Some(Vec::new()));
    }

    pub fn take(&self) -> (Counts, Vec<u32>) {
        let reads = self.0.base.reads.take();
        let counts = self.0.state.counts.take();
        assert_eq!(reads.mapped, 0, "mapped pages bypass xRead");
        assert_eq!(reads.short, 0, "short xRead has no full byte count");
        assert_eq!(counts.failed_writes, 0, "VFS write failed");
        assert_eq!(counts.db_read.bytes, reads.database.bytes);
        assert_eq!(counts.wal_read.bytes, reads.wal.bytes);
        (counts, self.0.state.pages.take().unwrap_or_default())
    }
}

impl Drop for Meter {
    fn drop(&mut self) {
        // Each caller closes its SQLite connections in the run closure.
        unsafe {
            assert_eq!(sqlite3_vfs_unregister((&raw mut *self.0).cast()), SQLITE_OK);
            assert_eq!(sqlite3_vfs_register(self.0.base.parent, 1), SQLITE_OK);
        }
    }
}

unsafe extern "C" fn open_metered(
    vfs: *mut sqlite3_vfs,
    name: *const c_char,
    file: *mut sqlite3_file,
    flags: c_int,
    out_flags: *mut c_int,
) -> c_int {
    unsafe {
        let result = open_file(vfs, name, file, flags, out_flags);
        if result != SQLITE_OK || flags & (SQLITE_OPEN_MAIN_DB | SQLITE_OPEN_WAL) == 0 {
            return result;
        }
        let mut base = *Box::from_raw((*file).pMethods.cast::<FileMethods>().cast_mut());
        base.methods.xRead = Some(read_metered);
        base.methods.xWrite = Some(write_metered);
        base.methods.xClose = Some(close_metered);
        let instrumented = Box::new(MeterFile {
            base,
            state: &raw const (*vfs.cast::<MeterVfs>()).state,
        });
        (*file).pMethods = Box::into_raw(instrumented).cast();
        result
    }
}

unsafe extern "C" fn read_metered(
    file: *mut sqlite3_file,
    output: *mut c_void,
    length: c_int,
    offset: sqlite3_int64,
) -> c_int {
    unsafe {
        let result = read_file(file, output, length, offset);
        if result == SQLITE_OK {
            let methods = &*(*file).pMethods.cast::<MeterFile>();
            let state = &*methods.state;
            let mut counts = state.counts.get();
            let offset = offset as u64;
            let length = length as u64;
            if methods.base.wal {
                counts.wal_read.bytes += length;
                counts.wal_read.pages += frame_payload_starts(offset, length);
            } else {
                counts.db_read.bytes += length;
                // Ignore pager header probes. Direct overflow reads can take
                // only a prefix of the page, starting at its page boundary.
                if offset.is_multiple_of(PAGE_SIZE) && (offset != 0 || length == PAGE_SIZE) {
                    counts.db_read.pages += 1;
                    if let Some(trace) = state.pages.borrow_mut().as_mut() {
                        trace.push((offset / PAGE_SIZE) as u32 + 1);
                    }
                }
            }
            state.counts.set(counts);
        }
        result
    }
}

unsafe extern "C" fn write_metered(
    file: *mut sqlite3_file,
    input: *const c_void,
    length: c_int,
    offset: sqlite3_int64,
) -> c_int {
    unsafe {
        let methods = &*(*file).pMethods.cast::<MeterFile>();
        let result = (*methods.base.parent).xWrite.unwrap()(file, input, length, offset);
        let state = &*methods.state;
        let mut counts = state.counts.get();
        let length = length as u64;
        if result != SQLITE_OK {
            counts.failed_writes += 1;
        } else if methods.base.wal {
            counts.wal_write.bytes += length;
            counts.wal_write.pages += frame_payload_starts(offset as u64, length);
        } else {
            counts.db_write.bytes += length;
            counts.db_write.pages += length / PAGE_SIZE;
        }
        state.counts.set(counts);
        result
    }
}

unsafe extern "C" fn close_metered(file: *mut sqlite3_file) -> c_int {
    unsafe {
        let methods = Box::from_raw((*file).pMethods.cast::<MeterFile>().cast_mut());
        (*file).pMethods = methods.base.parent;
        (*methods.base.parent).xClose.unwrap()(file)
    }
}

fn frame_payload_starts(offset: u64, length: u64) -> u64 {
    // Counting the first payload byte also handles a write split at a sector
    // boundary, and counts a rewritten frame again if SQLite sends it again.
    let before = |end: u64| {
        end.saturating_sub(WAL_HEADER + FRAME_HEADER)
            .div_ceil(FRAME_SIZE)
    };
    before(offset + length) - before(offset)
}
