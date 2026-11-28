// The existing meter supplies the Unix read, close and mapped-page checks.
include!("../../../collection/tests/reading/sqlite.rs");

use exact_store_file_host::Io as FileIo;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default)]
pub struct WalWork {
    pub checkpoints: usize,
    pub peak_bytes: u64,
    pub synced_bytes: u64,
    pub wal_sync: Duration,
    pub database_sync: Duration,
}

#[repr(C)]
struct CountedVfs {
    base: Vfs,
    writes: Cell<FileIo>,
    wal_work: Cell<WalWork>,
}

#[repr(C)]
struct CountedFile {
    base: FileMethods,
    writes: *const Cell<FileIo>,
    wal_work: *const Cell<WalWork>,
    wal_directory_sync: Cell<bool>,
}

pub struct Meter(Box<CountedVfs>);

impl Meter {
    pub fn new() -> Self {
        // One instrumented store at a time in this single-threaded reading process.
        unsafe {
            let parent = sqlite3_vfs_find(ptr::null());
            assert!(!parent.is_null());
            assert_eq!(std::ffi::CStr::from_ptr((*parent).zName), c"unix");
            let mut methods = *parent;
            methods.zName = c"file-host-comparison".as_ptr();
            methods.pNext = ptr::null_mut();
            methods.xOpen = Some(open_counted);
            let mut vfs = Box::new(CountedVfs {
                base: Vfs {
                    methods,
                    parent,
                    reads: Cell::default(),
                },
                writes: Cell::default(),
                wal_work: Cell::default(),
            });
            assert_eq!(sqlite3_vfs_register((&raw mut *vfs).cast(), 1), SQLITE_OK);
            Self(vfs)
        }
    }

    pub fn take(&self) -> FileIo {
        let reads = self.0.base.reads.take();
        assert_eq!(reads.mapped, 0, "mmap would bypass the read meter");
        let mut io = self.0.writes.take();
        io.read_calls = reads.database.calls + reads.wal.calls;
        io.read_bytes = reads.database.bytes + reads.wal.bytes;
        io
    }

    pub fn checkpoints(&self) -> usize {
        self.0.wal_work.get().checkpoints
    }

    pub fn take_wal_work(&self) -> WalWork {
        self.0.wal_work.take()
    }
}

impl Drop for Meter {
    fn drop(&mut self) {
        // Connections must be closed before restoring the wrapped VFS.
        unsafe {
            assert_eq!(sqlite3_vfs_unregister((&raw mut *self.0).cast()), SQLITE_OK);
            assert_eq!(sqlite3_vfs_register(self.0.base.parent, 1), SQLITE_OK);
        }
    }
}

unsafe extern "C" fn open_counted(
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
        base.methods.xWrite = Some(write_counted);
        base.methods.xSync = Some(sync_counted);
        base.methods.xClose = Some(close_counted);
        if base.methods.xShmLock.is_some() {
            base.methods.xShmLock = Some(shm_lock_counted);
        }
        let counted = Box::new(CountedFile {
            base,
            writes: &raw const (*vfs.cast::<CountedVfs>()).writes,
            wal_work: &raw const (*vfs.cast::<CountedVfs>()).wal_work,
            // Unix xSync syncs the directory on the first successful sync of a
            // WAL opened with CREATE, including a reopening of that WAL.
            wal_directory_sync: Cell::new(
                flags & (SQLITE_OPEN_WAL | SQLITE_OPEN_CREATE)
                    == SQLITE_OPEN_WAL | SQLITE_OPEN_CREATE,
            ),
        });
        (*file).pMethods = Box::into_raw(counted).cast();
        result
    }
}

unsafe extern "C" fn write_counted(
    file: *mut sqlite3_file,
    input: *const c_void,
    len: c_int,
    at: sqlite3_int64,
) -> c_int {
    unsafe {
        let methods = &*(*file).pMethods.cast::<CountedFile>();
        let result = (*methods.base.parent).xWrite.unwrap()(file, input, len, at);
        let meter = &*methods.writes;
        let mut counts = meter.get();
        counts.write_calls += 1;
        if result == SQLITE_OK {
            counts.write_bytes += len as u64;
            if methods.base.wal {
                let meter = &*methods.wal_work;
                let mut work = meter.get();
                work.peak_bytes = work.peak_bytes.max((at + i64::from(len)) as u64);
                meter.set(work);
            }
        }
        meter.set(counts);
        result
    }
}

unsafe extern "C" fn sync_counted(file: *mut sqlite3_file, flags: c_int) -> c_int {
    unsafe {
        let methods = &*(*file).pMethods.cast::<CountedFile>();
        let start = Instant::now();
        let result = (*methods.base.parent).xSync.unwrap()(file, flags);
        let elapsed = start.elapsed();
        let work = &*methods.wal_work;
        let mut counts = work.get();
        let longest = if methods.base.wal {
            if result == SQLITE_OK {
                counts.synced_bytes = counts.peak_bytes;
            }
            &mut counts.wal_sync
        } else {
            &mut counts.database_sync
        };
        *longest = (*longest).max(elapsed);
        work.set(counts);
        let meter = &*methods.writes;
        let mut counts = meter.get();
        counts.sync_calls += 1;
        if result == SQLITE_OK && methods.wal_directory_sync.replace(false) {
            counts.directory_syncs += 1;
        }
        meter.set(counts);
        result
    }
}

unsafe extern "C" fn shm_lock_counted(
    file: *mut sqlite3_file,
    offset: c_int,
    len: c_int,
    flags: c_int,
) -> c_int {
    unsafe {
        let methods = &*(*file).pMethods.cast::<CountedFile>();
        // The bundled SQLite takes WAL_CKPT_LOCK (byte 1) alone for each
        // checkpoint, including NOOP. Recovery locks a range of bytes.
        if offset == 1 && len == 1 && flags == SQLITE_SHM_LOCK | SQLITE_SHM_EXCLUSIVE {
            let meter = &*methods.wal_work;
            let mut work = meter.get();
            work.checkpoints += 1;
            meter.set(work);
        }
        (*methods.base.parent).xShmLock.unwrap()(file, offset, len, flags)
    }
}

unsafe extern "C" fn close_counted(file: *mut sqlite3_file) -> c_int {
    unsafe {
        let methods = Box::from_raw((*file).pMethods.cast::<CountedFile>().cast_mut());
        (*file).pMethods = methods.base.parent;
        (*methods.base.parent).xClose.unwrap()(file)
    }
}
