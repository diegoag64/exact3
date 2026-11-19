use exact_store_api::{Epoch, Refusal};
use exact_store_files::{FileInventory, FileLayer, FileNumber, Refusal as FileRefusal};
use exact_store_web::Host;
use std::path::Path;

#[link(wasm_import_module = "host")]
extern "C" {
    fn len(file: FileNumber) -> i64;
    fn read(file: FileNumber, at: u64, out: *mut u8, count: usize) -> i32;
    fn write(file: FileNumber, at: u64, bytes: *const u8, count: usize) -> i32;
    fn truncate(file: FileNumber, length: u64) -> i32;
    fn flush(file: FileNumber) -> i32;
    fn inventory(out: *mut FileNumber, capacity: usize) -> usize;
    fn allowance() -> i64;
    pub(crate) fn visit(key: *const u8, key_len: usize, value: *const u8, value_len: usize) -> i32;
}

// The worker holds file 0 exclusively from before inventory until after the
// last file operation or removal. Each module instance has that worker's files.
pub(crate) struct WorkerFiles;

impl Host for WorkerFiles {
    type Files = Self;

    fn files(&self, _: &Path) -> Result<Self, Refusal> {
        Ok(Self)
    }

    fn claim_writer(&self, _: &mut Self, _: Epoch) -> Result<(), Refusal> {
        Ok(())
    }

    fn busy(&self, _: &Path) -> bool {
        false
    }

    fn allowance(&self, _: &Self) -> Option<u64> {
        u64::try_from(unsafe { allowance() }).ok()
    }
}

impl FileInventory for WorkerFiles {
    fn present(&self) -> Vec<FileNumber> {
        // The worker cannot change the inventory between these two synchronous calls.
        let count = unsafe { inventory(std::ptr::null_mut(), 0) };
        let mut files = vec![0; count];
        unsafe { inventory(files.as_mut_ptr(), count) };
        files
    }
}

fn status(code: i64, reason: &str) -> Result<u64, FileRefusal> {
    match code {
        0.. => Ok(code as u64),
        -1 => Err(FileRefusal::NotFound),
        -2 => Err(FileRefusal::ShortRead),
        -3 => Err(FileRefusal::NoSpace),
        _ => Err(FileRefusal::Host(reason.into())),
    }
}

impl FileLayer for WorkerFiles {
    fn len(&mut self, file: FileNumber) -> Result<u64, FileRefusal> {
        status(unsafe { len(file) }, "could not read the store file length")
    }

    fn read(&mut self, file: FileNumber, at: u64, out: &mut [u8]) -> Result<(), FileRefusal> {
        let code = unsafe { read(file, at, out.as_mut_ptr(), out.len()) };
        status(code.into(), "could not read a store file").map(drop)
    }

    fn write(&mut self, file: FileNumber, at: u64, bytes: &[u8]) -> Result<(), FileRefusal> {
        let code = unsafe { write(file, at, bytes.as_ptr(), bytes.len()) };
        status(code.into(), "could not write a store file").map(drop)
    }

    fn truncate(&mut self, file: FileNumber, length: u64) -> Result<(), FileRefusal> {
        let code = unsafe { truncate(file, length) };
        status(code.into(), "could not truncate a store file").map(drop)
    }

    fn flush(&mut self, file: FileNumber) -> Result<(), FileRefusal> {
        status(
            unsafe { flush(file) }.into(),
            "could not flush a store file",
        )
        .map(drop)
    }
}
