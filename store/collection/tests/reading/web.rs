use super::Io;
use exact_store_api::{Batch, Durability, Epoch, Range, Refusal, Space, Store, Value};
use exact_store_files::{FileInventory, FileLayer, FileNumber, FileRequests, Refusal as FileError};
use exact_store_web::{Host, Options, WebDirectory, WebStore};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;

const RUN_HEADER: &[u8] = b"ExBS\r\n\x1a\0\x01\0\x03\0";
const RUN_FOOTER_BYTES: usize = 40;

#[derive(Default)]
struct Trace {
    io: Io,
    lengths: BTreeMap<FileNumber, u64>,
    runs: BTreeMap<FileNumber, (u64, Option<u64>)>,
}

impl Trace {
    fn read(&mut self, number: FileNumber, at: u64, bytes: &[u8]) {
        self.io.calls += 1;
        self.io.bytes += bytes.len() as u64;
        if at == 0 && bytes.starts_with(RUN_HEADER) {
            let end = self.lengths[&number] - RUN_FOOTER_BYTES as u64;
            assert_eq!(bytes.len(), 16);
            self.runs.insert(number, (end, None));
        }
        if let Some((footer, index)) = self.runs.get_mut(&number) {
            // The run footer prices the whole index. Its offset separates index
            // page reads from data reads without looking at collection keys.
            if at == *footer && bytes.len() == RUN_FOOTER_BYTES {
                let index_bytes = u32::from_le_bytes(bytes[..4].try_into().unwrap());
                *index = Some(*footer - u64::from(index_bytes));
            } else if index.is_some_and(|index| index <= at && at < *footer) {
                self.io.index += 1;
            }
        }
    }
}

struct Volume {
    dir: PathBuf,
    files: BTreeMap<FileNumber, File>,
    writer: bool,
    allowance: Option<u64>,
    trace: Option<Trace>,
}

impl Volume {
    fn open(dir: &Path, measure: bool, allowance: Option<u64>) -> Self {
        let files = fs::read_dir(dir)
            .unwrap()
            .map(|file| {
                let file = file.unwrap();
                let number = file.file_name().into_string().unwrap().parse().unwrap();
                let handle = OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open(file.path())
                    .unwrap();
                (number, handle)
            })
            .collect();
        Self {
            dir: dir.to_owned(),
            files,
            writer: false,
            allowance,
            trace: measure.then(Trace::default),
        }
    }

    fn create(&mut self, number: FileNumber) {
        self.files.entry(number).or_insert_with(|| {
            OpenOptions::new()
                .read(true)
                .write(true)
                .create_new(true)
                .open(self.dir.join(number.to_string()))
                .unwrap()
        });
    }

    fn serve(&mut self, requests: &impl FileRequests) {
        for number in requests.finished() {
            if self.files.remove(number).is_some() {
                fs::remove_file(self.dir.join(number.to_string())).unwrap();
            }
        }
        for &number in requests.needed() {
            self.create(number);
        }
    }
}

#[derive(Clone)]
struct Disk(Rc<RefCell<Volume>>);

impl Disk {
    fn take(&self) -> Io {
        std::mem::take(&mut self.0.borrow_mut().trace.as_mut().unwrap().io)
    }
}

struct Files {
    disk: Disk,
    claimed: bool,
}

impl Drop for Files {
    fn drop(&mut self) {
        if self.claimed {
            self.disk.0.borrow_mut().writer = false;
        }
    }
}

impl FileInventory for Files {
    fn present(&self) -> Vec<FileNumber> {
        self.disk.0.borrow().files.keys().copied().collect()
    }
}

impl FileLayer for Files {
    fn len(&mut self, file: FileNumber) -> Result<u64, FileError> {
        let mut volume = self.disk.0.borrow_mut();
        let len = file_at(&volume, file)?
            .metadata()
            .map_err(file_error)?
            .len();
        if let Some(trace) = &mut volume.trace {
            trace.lengths.insert(file, len);
            trace.io.lengths += 1;
        }
        Ok(len)
    }

    fn read(&mut self, file: FileNumber, at: u64, out: &mut [u8]) -> Result<(), FileError> {
        let mut volume = self.disk.0.borrow_mut();
        file_at(&volume, file)?
            .read_exact_at(out, at)
            .map_err(file_error)?;
        if let Some(trace) = &mut volume.trace {
            trace.read(file, at, out);
        }
        Ok(())
    }

    fn write(&mut self, file: FileNumber, at: u64, bytes: &[u8]) -> Result<(), FileError> {
        let volume = self.disk.0.borrow();
        file_at(&volume, file)?
            .write_all_at(bytes, at)
            .map_err(file_error)
    }

    fn truncate(&mut self, file: FileNumber, len: u64) -> Result<(), FileError> {
        let volume = self.disk.0.borrow();
        file_at(&volume, file)?.set_len(len).map_err(file_error)
    }

    fn flush(&mut self, file: FileNumber) -> Result<(), FileError> {
        let volume = self.disk.0.borrow();
        file_at(&volume, file)?.sync_all().map_err(file_error)
    }
}

fn file_at(volume: &Volume, number: FileNumber) -> Result<&File, FileError> {
    volume.files.get(&number).ok_or(FileError::NotFound)
}

fn file_error(error: io::Error) -> FileError {
    match error.kind() {
        io::ErrorKind::UnexpectedEof => FileError::ShortRead,
        _ => FileError::Host(error.to_string()),
    }
}

impl Host for Disk {
    type Files = Files;

    fn files(&self, _: &Path) -> Result<Files, Refusal> {
        Ok(Files {
            disk: self.clone(),
            claimed: false,
        })
    }

    fn claim_writer(&self, files: &mut Files, _: Epoch) -> Result<(), Refusal> {
        let mut volume = self.0.borrow_mut();
        if volume.writer {
            return Err(Refusal::Busy);
        }
        volume.writer = true;
        files.claimed = true;
        Ok(())
    }

    fn busy(&self, _: &Path) -> bool {
        self.0.borrow().writer
    }

    fn allowance(&self, _: &Files) -> Option<u64> {
        self.0.borrow().allowance
    }
}

pub struct Native {
    store: WebStore<Files>,
    disk: Disk,
}

impl Native {
    fn open(dir: &Path, cache: Option<usize>, measure: bool, allowance: Option<u64>) -> Self {
        let disk = Disk(Rc::new(RefCell::new(Volume::open(dir, measure, allowance))));
        for number in 0..=2 {
            if !measure {
                disk.0.borrow_mut().create(number);
            }
        }
        let directory = match cache {
            None => WebDirectory::new(disk.clone()),
            Some(index_cache_bytes) => WebDirectory::with_options(
                disk.clone(),
                Options {
                    index_cache_bytes,
                    ..Options::default()
                },
            )
            .unwrap(),
        };
        let store = directory.open_checked(dir, 1).unwrap();
        disk.0.borrow_mut().serve(&store);
        Self { store, disk }
    }

    pub fn create(dir: &Path) -> Self {
        Self::open(dir, None, false, None)
    }

    pub fn at_allowance(dir: &Path, bytes: u64, reopen: bool) -> Self {
        Self::open(dir, None, reopen, Some(bytes))
    }

    pub fn cold<T>(
        dir: &Path,
        cache: Option<usize>,
        run: impl FnOnce(Self, Io, &dyn Fn() -> Io, f64) -> T,
    ) -> T {
        let start = Instant::now();
        let store = Self::open(dir, cache, true, None);
        let elapsed = super::milliseconds(start);
        let disk = store.disk.clone();
        run(store, disk.take(), &|| disk.take(), elapsed)
    }
}

impl Store for Native {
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
        let outcome = self.store.commit(batch, durability);
        self.disk.0.borrow_mut().serve(&self.store);
        outcome
    }

    fn maintain(&mut self) -> Result<bool, Refusal> {
        let more = self.store.maintain()?;
        self.disk.0.borrow_mut().serve(&self.store);
        Ok(more)
    }

    fn space(&self) -> Result<Space, Refusal> {
        self.store.space()
    }
}
