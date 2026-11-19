mod conformance;
mod explorer;
mod law;

use super::*;
use exact_store_faults::Files;
use exact_store_files::Refusal as FileRefusal;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::rc::Rc;

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum Defect {
    None,
    EarlyAck,
    Checksum,
    ApplyBeforeWrite,
    Retry,
    OverwriteManifest,
    LowerEpoch,
    DropLastEdit,
    ForwardOnly,
    ExtraRead,
    DuplicateWriter,
    ForgetRefusal,
    ExtraOpenLength,
}

type Writers = Rc<RefCell<BTreeSet<Epoch>>>;
type Partitions = RefCell<BTreeMap<PathBuf, (Files, Writers)>>;

#[derive(Default)]
struct TestHost {
    dirs: Partitions,
    counts: Rc<Cell<Calls>>,
}

impl TestHost {
    fn with_disk(files: Files) -> Self {
        let host = Self::default();
        host.dirs
            .borrow_mut()
            .insert(PathBuf::new(), (files, Writers::default()));
        host
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct Calls {
    lengths: u64,
    reads: u64,
    read_bytes: u64,
    writes: u64,
    written_bytes: u64,
    trims: u64,
    flushes: u64,
}

impl Calls {
    fn total(self) -> u64 {
        self.lengths + self.reads + self.writes + self.trims + self.flushes
    }
}

struct CountedFiles {
    disk: Files,
    writers: Writers,
    epoch: Option<Epoch>,
    counts: Rc<Cell<Calls>>,
}

impl Drop for CountedFiles {
    fn drop(&mut self) {
        if let Some(epoch) = self.epoch {
            self.writers.borrow_mut().remove(&epoch);
        }
    }
}

impl CountedFiles {
    fn count(&self, edit: impl FnOnce(&mut Calls)) {
        let mut counts = self.counts.get();
        edit(&mut counts);
        self.counts.set(counts);
    }
}

impl FileInventory for CountedFiles {
    fn present(&self) -> Vec<FileNumber> {
        self.disk.present()
    }
}

impl FileLayer for CountedFiles {
    fn len(&mut self, file: FileNumber) -> Result<u64, FileRefusal> {
        self.count(|c| c.lengths += 1);
        self.disk.len(file)
    }
    fn read(&mut self, file: FileNumber, at: u64, out: &mut [u8]) -> Result<(), FileRefusal> {
        self.count(|c| {
            c.reads += 1;
            c.read_bytes += out.len() as u64;
        });
        self.disk.read(file, at, out)
    }
    fn write(&mut self, file: FileNumber, at: u64, data: &[u8]) -> Result<(), FileRefusal> {
        self.count(|c| {
            c.writes += 1;
            c.written_bytes += data.len() as u64;
        });
        self.disk.write(file, at, data)
    }
    fn truncate(&mut self, file: FileNumber, length: u64) -> Result<(), FileRefusal> {
        self.count(|c| c.trims += 1);
        self.disk.truncate(file, length)
    }
    fn flush(&mut self, file: FileNumber) -> Result<(), FileRefusal> {
        self.count(|c| c.flushes += 1);
        self.disk.flush(file)
    }
}

impl Host for TestHost {
    type Files = CountedFiles;

    fn files(&self, dir: &Path) -> Result<CountedFiles, Refusal> {
        let mut dirs = self.dirs.borrow_mut();
        let (disk, writers) = dirs.entry(dir.to_owned()).or_default();
        Ok(CountedFiles {
            disk: disk.clone(),
            writers: writers.clone(),
            epoch: None,
            counts: self.counts.clone(),
        })
    }

    fn claim_writer(&self, files: &mut CountedFiles, epoch: Epoch) -> Result<(), Refusal> {
        if !files.writers.borrow_mut().insert(epoch) {
            return Err(Refusal::Busy);
        }
        files.epoch = Some(epoch);
        Ok(())
    }

    fn prepare(&self, files: &mut CountedFiles, numbers: &[FileNumber]) -> Result<(), Refusal> {
        let present = files.present();
        for &number in numbers {
            if !present.contains(&number) {
                files.disk.create(number).map_err(file_error)?;
            }
        }
        Ok(())
    }

    fn remove(&self, files: &mut CountedFiles, numbers: &[FileNumber]) -> Result<(), Refusal> {
        for &number in numbers {
            files.disk.remove(number).map_err(file_error)?;
        }
        // A clean host removes the names durably. Crash injection uses Files directly.
        self.dirs
            .borrow_mut()
            .retain(|_, (disk, _)| !disk.present().is_empty());
        Ok(())
    }

    fn busy(&self, dir: &Path) -> bool {
        self.dirs
            .borrow()
            .get(dir)
            .is_some_and(|(_, lease)| Rc::strong_count(lease) > 1)
    }

    fn allowance(&self, _: &CountedFiles) -> Option<u64> {
        Some(1 << 30)
    }
}

fn file_error(error: FileRefusal) -> Refusal {
    match error {
        FileRefusal::NoSpace => Refusal::Full,
        FileRefusal::Host(message) => Refusal::HostFailure(message),
        FileRefusal::NotFound | FileRefusal::ShortRead => {
            Refusal::CannotRecover("missing file bytes".into())
        }
    }
}

fn directory(host: TestHost, defect: Defect) -> WebDirectory<TestHost> {
    WebDirectory { host, defect }
}

const ALL: Range<'static> = Range {
    lo: exact_store_api::Bound::Unbounded,
    hi: exact_store_api::Bound::Unbounded,
    limit: usize::MAX,
    reverse: false,
};
