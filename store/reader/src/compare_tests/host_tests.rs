use super::full_schedule::{Call, Fill};
use exact_store_api::{Epoch, Refusal};
use exact_store_faults::{Crash, Files, Image};
use exact_store_files::{
    FileInventory, FileLayer, FileNumber, FileRequests, Refusal as FileRefusal,
};
use exact_store_web::{Host, Options, WebDirectory};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeSet,
    path::Path,
    rc::Rc,
    vec::Vec,
};

pub(super) fn dir() -> &'static Path {
    Path::new("")
}

#[derive(Default)]
pub(super) struct Trace {
    pub cuts: Option<Vec<Crash>>,
    calls: usize,
    pub heads: Vec<(FileNumber, u8)>,
    pub manifests: Vec<u64>,
    pub manifest_logs: u32,
    pub no_space_during_mutation: bool,
    pub append: Option<Append>,
}

#[derive(Clone, Copy)]
pub(super) struct Append {
    pub file: FileNumber,
    pub at: u64,
    pub number: u64,
}

#[derive(Clone)]
pub(super) struct Rig {
    pub disk: Files,
    pub trace: Rc<RefCell<Trace>>,
    writers: Rc<RefCell<BTreeSet<Epoch>>>,
    pub fill: Rc<Fill>,
    pub allowance: Rc<Cell<Option<u64>>>,
}

impl Rig {
    pub fn new(disk: Files) -> Self {
        Self {
            disk,
            trace: Rc::default(),
            writers: Rc::default(),
            fill: Rc::default(),
            allowance: Rc::default(),
        }
    }

    /// A rewrite is due after any record, as the full-disk schedule asks.
    pub fn eager_directory(&self) -> WebDirectory<Self> {
        let options = Options {
            slice_bytes: 256 * 1024,
            freeze_bytes: 1,
            ..Options::default()
        };
        WebDirectory::with_options(self.clone(), options).unwrap()
    }

    /// The comparison's logs may hold more than an open is left to replay (a 4 MiB entry
    /// and a commit after it), so they are bounded by their extent alone.
    pub fn directory(&self) -> WebDirectory<Self> {
        let options = Options {
            replay_bytes: u64::MAX,
            replay_entries: u64::MAX,
            ..Options::default()
        };
        WebDirectory::with_options(self.clone(), options).unwrap()
    }

    pub fn rewriting_directory(&self, slice_bytes: usize) -> WebDirectory<Self> {
        WebDirectory::with_options(
            self.clone(),
            Options {
                freeze_bytes: 1,
                slice_bytes,
                ..Options::default()
            },
        )
        .unwrap()
    }

    /// Use only the two slots to ask which handles the host must prepare.
    pub fn prepare(&self) -> Result<Option<FileNumber>, Refusal> {
        let mut slots = self.disk.crash().resolve("-").unwrap();
        slots.retain(|number, _| *number < 2);
        let bootstrap = Self::new(Files::from_image(slots))
            .directory()
            .read_manifests(dir())
            .map(|read| read.first_log());
        for number in [Some(0), Some(1), bootstrap.as_ref().ok().copied().flatten()]
            .into_iter()
            .flatten()
        {
            if !self.disk.present().contains(&number) {
                self.disk.create(number).unwrap();
            }
        }
        bootstrap
    }

    pub fn remove_finished(&self, requests: &impl FileRequests) {
        for &file in requests.finished() {
            self.disk.remove(file).unwrap();
        }
    }

    pub fn image(&self) -> Image {
        let mut image = self.disk.crash().resolve("-").unwrap();
        let present = self.disk.present();
        image.retain(|file, _| present.contains(file));
        image
    }
}

pub(super) struct Handles {
    rig: Rig,
    epoch: Option<Epoch>,
}

impl Drop for Handles {
    fn drop(&mut self) {
        if let Some(epoch) = self.epoch {
            self.rig.writers.borrow_mut().remove(&epoch);
        }
    }
}

impl Handles {
    fn cut(&self) {
        let mut trace = self.rig.trace.borrow_mut();
        trace.calls += 1;
        if let Some(cuts) = trace.cuts.as_mut() {
            cuts.push(self.rig.disk.crash());
        }
    }

    fn fill(&self, call: Call, file: FileNumber, bytes: usize) -> Result<(), FileRefusal> {
        let index = self.rig.trace.borrow().calls;
        let result = self
            .rig
            .fill
            .before(&self.rig.disk, index, call, file, bytes);
        self.mutation(result)
    }

    fn mutation(&self, result: Result<(), FileRefusal>) -> Result<(), FileRefusal> {
        if result == Err(FileRefusal::NoSpace) {
            self.rig.trace.borrow_mut().no_space_during_mutation = true;
        }
        result
    }
}

impl FileInventory for Handles {
    fn present(&self) -> Vec<FileNumber> {
        self.rig.disk.present()
    }
}

impl FileLayer for Handles {
    fn len(&mut self, file: FileNumber) -> Result<u64, FileRefusal> {
        self.cut();
        self.rig.disk.len(file)
    }

    fn read(&mut self, file: FileNumber, at: u64, out: &mut [u8]) -> Result<(), FileRefusal> {
        self.cut();
        self.rig.disk.read(file, at, out)?;
        if file > 1 && at == 0 && out.get(..8) == Some(b"ExBS\r\n\x1a\0") {
            if let Some(&kind) = out.get(10) {
                self.rig.trace.borrow_mut().heads.push((file, kind));
            }
        }
        Ok(())
    }

    fn write(&mut self, file: FileNumber, at: u64, data: &[u8]) -> Result<(), FileRefusal> {
        self.cut();
        self.fill(Call::Write, file, data.len())?;
        let result = self.rig.disk.write(file, at, data);
        self.mutation(result)?;
        let mut trace = self.rig.trace.borrow_mut();
        if file < 2 {
            // The count of logs follows the list of runs.
            let word = |at: usize| u32::from_le_bytes(data[at..at + 4].try_into().unwrap());
            trace.manifest_logs = word(40 + 16 * word(36) as usize);
            trace
                .manifests
                .push(u64::from_le_bytes(data[16..24].try_into().unwrap()));
        } else if at >= 4096 {
            trace.append = data.get(8..16).map(|word| Append {
                file,
                at,
                number: u64::from_le_bytes(word.try_into().unwrap()),
            });
        }
        Ok(())
    }

    fn truncate(&mut self, file: FileNumber, len: u64) -> Result<(), FileRefusal> {
        self.cut();
        self.fill(Call::Truncate, file, len as usize)?;
        let result = self.rig.disk.truncate(file, len);
        self.mutation(result)
    }

    fn flush(&mut self, file: FileNumber) -> Result<(), FileRefusal> {
        self.cut();
        self.fill(Call::Flush, file, 0)?;
        let result = self.rig.disk.flush(file);
        self.mutation(result)
    }
}

impl Host for Rig {
    type Files = Handles;

    fn files(&self, _: &Path) -> Result<Handles, Refusal> {
        Ok(Handles {
            rig: self.clone(),
            epoch: None,
        })
    }

    fn claim_writer(&self, handles: &mut Handles, epoch: Epoch) -> Result<(), Refusal> {
        if !self.writers.borrow_mut().insert(epoch) {
            return Err(Refusal::Busy);
        }
        handles.epoch = Some(epoch);
        Ok(())
    }

    fn busy(&self, _: &Path) -> bool {
        !self.writers.borrow().is_empty()
    }

    fn allowance(&self, _: &Handles) -> Option<u64> {
        self.allowance.get()
    }
}
