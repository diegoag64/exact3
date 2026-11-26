// The existing meter supplies the Unix read, close and mapped-page checks.
include!("../../../collection/tests/reading/sqlite.rs");

use exact_store_file_host::Io as FileIo;

#[repr(C)]
struct CountedVfs {
    base: Vfs,
    writes: Cell<FileIo>,
}

#[repr(C)]
struct CountedFile {
    base: FileMethods,
    writes: *const Cell<FileIo>,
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
        let counted = Box::new(CountedFile {
            base,
            writes: &raw const (*vfs.cast::<CountedVfs>()).writes,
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
        }
        meter.set(counts);
        result
    }
}

unsafe extern "C" fn sync_counted(file: *mut sqlite3_file, flags: c_int) -> c_int {
    unsafe {
        let methods = &*(*file).pMethods.cast::<CountedFile>();
        let result = (*methods.base.parent).xSync.unwrap()(file, flags);
        let meter = &*methods.writes;
        let mut counts = meter.get();
        counts.sync_calls += 1;
        meter.set(counts);
        result
    }
}

unsafe extern "C" fn close_counted(file: *mut sqlite3_file) -> c_int {
    unsafe {
        let methods = Box::from_raw((*file).pMethods.cast::<CountedFile>().cast_mut());
        (*file).pMethods = methods.base.parent;
        (*methods.base.parent).xClose.unwrap()(file)
    }
}
