use super::Io;
use exact_store_sqlite::{Sqlite, SqliteDirectory};
use rusqlite::ffi::*;
use std::cell::Cell;
use std::ffi::{c_char, c_int, c_void};
use std::path::Path;
use std::ptr::{self, NonNull};
use std::sync::Mutex;

// SQLite selects its VFS process-wide. Only this test binary installs the meter, and
// it serializes all its SQLite traffic while the default can point at the meter.
static DEFAULT_VFS: Mutex<()> = Mutex::new(());

#[derive(Clone, Copy, Default)]
struct Reads {
    database: Io,
    wal: Io,
    short: u64,
    mapped: u64,
}

#[repr(C)]
struct Vfs {
    methods: sqlite3_vfs,
    parent: *mut sqlite3_vfs,
    reads: Cell<Reads>,
}

#[repr(C)]
struct FileMethods {
    methods: sqlite3_io_methods,
    parent: *const sqlite3_io_methods,
    reads: *const Cell<Reads>,
    wal: bool,
}

struct Registration(NonNull<Vfs>);

impl Registration {
    fn new() -> Self {
        // Use the original Unix file allocation, locks and methods. Only xOpen, xRead,
        // xFetch and xClose interpose. The other Unix VFS callbacks can take a copy of
        // their VFS table (including its original application data).
        unsafe {
            let parent = sqlite3_vfs_find(ptr::null());
            assert!(!parent.is_null());
            assert_eq!(std::ffi::CStr::from_ptr((*parent).zName), c"unix");
            let mut methods = *parent;
            methods.zName = c"collection-reading".as_ptr();
            methods.pNext = ptr::null_mut();
            methods.xOpen = Some(open_file);
            let allocation = Box::new(Vfs {
                methods,
                parent,
                reads: Cell::default(),
            });
            let vfs = NonNull::from(Box::leak(allocation));
            let registration = Self(vfs);
            assert_eq!(sqlite3_vfs_register(vfs.as_ptr().cast(), 1), SQLITE_OK);
            registration
        }
    }

    fn take(&self) -> Io {
        let reads = unsafe { (*self.0.as_ptr()).reads.take() };
        assert_eq!(reads.mapped, 0, "mapped pages bypass xRead");
        assert_eq!(reads.short, 0, "short xRead has no full byte count");
        Io {
            calls: reads.database.calls + reads.wal.calls,
            bytes: reads.database.bytes + reads.wal.bytes,
            wal_calls: reads.wal.calls,
            wal_bytes: reads.wal.bytes,
            ..Io::default()
        }
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        // The store and its native files have closed before the registration drops.
        unsafe {
            let vfs = self.0.as_ptr();
            let parent = (*vfs).parent;
            assert_eq!(sqlite3_vfs_unregister(vfs.cast()), SQLITE_OK);
            assert_eq!(sqlite3_vfs_register(parent, 1), SQLITE_OK);
            drop(Box::from_raw(vfs));
        }
    }
}

unsafe extern "C" fn open_file(
    vfs: *mut sqlite3_vfs,
    name: *const c_char,
    file: *mut sqlite3_file,
    flags: c_int,
    out_flags: *mut c_int,
) -> c_int {
    unsafe {
        let vfs = vfs.cast::<Vfs>();
        let parent = (*vfs).parent;
        let result = (*parent).xOpen.unwrap()(parent, name, file, flags, out_flags);
        if result != SQLITE_OK || flags & (SQLITE_OPEN_MAIN_DB | SQLITE_OPEN_WAL) == 0 {
            return result;
        }
        let original = (*file).pMethods;
        let mut methods = *original;
        methods.xRead = Some(read_file);
        methods.xClose = Some(close_file);
        if methods.iVersion >= 3 && methods.xFetch.is_some() {
            methods.xFetch = Some(fetch_file);
        }
        let instrumented = Box::new(FileMethods {
            methods,
            parent: original,
            reads: &raw const (*vfs).reads,
            wal: flags & SQLITE_OPEN_WAL != 0,
        });
        (*file).pMethods = Box::into_raw(instrumented).cast();
        result
    }
}

unsafe extern "C" fn read_file(
    file: *mut sqlite3_file,
    output: *mut c_void,
    length: c_int,
    offset: sqlite3_int64,
) -> c_int {
    unsafe {
        let methods = &*(*file).pMethods.cast::<FileMethods>();
        let result = (*methods.parent).xRead.unwrap()(file, output, length, offset);
        let mut reads = (*methods.reads).get();
        let count = if methods.wal {
            &mut reads.wal
        } else {
            &mut reads.database
        };
        count.calls += 1;
        if result == SQLITE_OK {
            count.bytes += length as u64;
        } else {
            reads.short += 1;
        }
        (*methods.reads).set(reads);
        result
    }
}

unsafe extern "C" fn fetch_file(
    file: *mut sqlite3_file,
    offset: sqlite3_int64,
    length: c_int,
    output: *mut *mut c_void,
) -> c_int {
    unsafe {
        let methods = &*(*file).pMethods.cast::<FileMethods>();
        let result = (*methods.parent).xFetch.unwrap()(file, offset, length, output);
        if result == SQLITE_OK && !(*output).is_null() {
            let mut reads = (*methods.reads).get();
            reads.mapped += 1;
            (*methods.reads).set(reads);
        }
        result
    }
}

unsafe extern "C" fn close_file(file: *mut sqlite3_file) -> c_int {
    unsafe {
        let methods = Box::from_raw((*file).pMethods.cast::<FileMethods>().cast_mut());
        (*file).pMethods = methods.parent;
        (*methods.parent).xClose.unwrap()(file)
    }
}

pub fn exclusive<T>(run: impl FnOnce() -> T) -> T {
    let _scope = DEFAULT_VFS.lock().unwrap();
    run()
}

pub fn cold<T>(dir: &Path, run: impl FnOnce(Sqlite, Io, &dyn Fn() -> Io, f64) -> T) -> T {
    let registration = Registration::new();
    let start = std::time::Instant::now();
    let store = SqliteDirectory::open_exclusive(dir, 1).unwrap();
    let elapsed = super::milliseconds(start);
    let open = registration.take();
    assert!(
        open.calls > open.wal_calls,
        "VFS must see the database open"
    );
    run(store, open, &|| registration.take(), elapsed)
}

pub fn verify_wal_reads() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("meter.sqlite");
    let writer = rusqlite::Connection::open(&path).unwrap();
    writer
        .execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;
         CREATE TABLE sample (data BLOB); INSERT INTO sample VALUES (zeroblob(16384));",
        )
        .unwrap();
    let registration = Registration::new();
    let reader = rusqlite::Connection::open(&path).unwrap();
    let bytes: Vec<u8> = reader
        .query_row("SELECT data FROM sample", [], |row| row.get(0))
        .unwrap();
    assert_eq!(bytes, vec![0; 16_384]);
    let counts = registration.take();
    assert!(counts.wal_calls > 0 && counts.wal_bytes >= bytes.len() as u64);
    println!(
        "SQLite VFS WAL probe: {} reads, {} bytes",
        counts.wal_calls, counts.wal_bytes
    );
}
