use exact_store_files::{FileInventory, FileLayer, FileNumber, Refusal};
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

pub const UNIT: usize = 4096;
const SECTOR: usize = 512;
const MAX_FILE: usize = 16 * 1024 * 1024;
pub type Image = BTreeMap<FileNumber, Rc<Vec<u8>>>;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Op {
    Write(usize, Rc<[u8]>),
    Resize(usize),
    LoseName,
    Remove,
}

impl Op {
    pub(super) fn units(&self) -> usize {
        match self {
            Self::Write(at, bytes) => (at + bytes.len()).div_ceil(UNIT) - at / UNIT,
            _ => 0,
        }
    }

    pub(super) fn last_mode(&self, index: usize) -> u8 {
        let Self::Write(at, bytes) = self else {
            unreachable!("write unit")
        };
        let unit = (at / UNIT + index) * UNIT;
        let start = (*at).max(unit);
        let end = (at + bytes.len()).min(unit + UNIT);
        let cuts = (end - 1) / SECTOR - start / SECTOR;
        b'2' + cuts as u8 + u8::from(cuts >= 2)
    }

    pub(super) fn apply(&self, file: &mut Vec<u8>, modes: &[u8]) {
        match self {
            Self::Resize(len) => file.resize(*len, 0),
            Self::LoseName | Self::Remove => {}
            Self::Write(at, bytes) => {
                let end = at + bytes.len();
                for (i, mode) in modes.iter().enumerate() {
                    let unit = (at / UNIT + i) * UNIT;
                    let past = end.min(unit + UNIT);
                    match mode {
                        b'0' => {}
                        b'2' => {
                            file.resize(file.len().max(past), 0);
                            let limit = file.len().min(unit + UNIT);
                            file[unit..limit].fill(0);
                        }
                        mode => {
                            let start = (*at).max(unit);
                            let stop = if *mode == b'1' {
                                past
                            } else {
                                (start / SECTOR + usize::from(*mode - b'2')) * SECTOR
                            };
                            if *mode != b'1' && stop >= past {
                                // Leave the second touched sector old.
                                let first = (start / SECTOR + 1) * SECTOR;
                                let third = first + SECTOR;
                                write(file, start, &bytes[start - at..first - at]);
                                write(file, third, &bytes[third - at..past - at]);
                            } else {
                                write(file, start, &bytes[start - at..stop - at]);
                            }
                        }
                    }
                }
            }
        }
    }
}

fn write(file: &mut Vec<u8>, at: usize, bytes: &[u8]) {
    file.resize(file.len().max(at + bytes.len()), 0);
    file[at..at + bytes.len()].copy_from_slice(bytes);
}

#[derive(Default)]
struct File {
    live: Rc<Vec<u8>>,
    durable: Rc<Vec<u8>>,
    pending: Vec<Op>,
    flushed: bool,
    removed: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Crash {
    pub(super) base: Image,
    pub(super) ops: Vec<(FileNumber, Op)>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Call {
    Write,
    Truncate,
    Flush,
    InsideFlush,
}

#[derive(Default)]
struct Disk {
    files: BTreeMap<FileNumber, File>,
    call: usize,
    edits: usize,
    fault: Option<(usize, Refusal)>,
    fault_kind: Option<Call>,
    trace: Option<Vec<(usize, Option<Call>, Crash)>>,
    trace_reads: bool,
}

#[derive(Clone, Default)]
pub struct Files(Rc<RefCell<Disk>>);

impl Files {
    pub fn from_image(image: Image) -> Self {
        let files = image.into_iter().map(|(id, durable)| {
            (
                id,
                File {
                    live: durable.clone(),
                    durable,
                    flushed: true,
                    ..File::default()
                },
            )
        });
        Self(Rc::new(RefCell::new(Disk {
            files: files.collect(),
            ..Disk::default()
        })))
    }

    pub fn create(&self, file: FileNumber) -> Result<(), Refusal> {
        let mut disk = self.0.borrow_mut();
        let std::collections::btree_map::Entry::Vacant(slot) = disk.files.entry(file) else {
            return Err(Refusal::Host("file number already used".into()));
        };
        slot.insert(File::default());
        disk.edits = disk.edits.saturating_add(1);
        Ok(())
    }

    pub fn remove(&self, file: FileNumber) -> Result<(), Refusal> {
        let mut disk = self.0.borrow_mut();
        disk.file(file)?.removed = true;
        disk.edits = disk.edits.saturating_add(1);
        Ok(())
    }

    pub fn fail_at(&self, call: usize, refusal: Refusal) {
        self.0.borrow_mut().fault = Some((call, refusal));
    }

    pub(super) fn refuse_next(&self, kind: Call) {
        self.0.borrow_mut().fault_kind = Some(kind);
    }

    pub(super) fn refusal_pending(&self) -> bool {
        self.0.borrow().fault_kind.is_some()
    }

    pub fn crash(&self) -> Crash {
        Disk::crash(&self.0.borrow().files)
    }

    pub(super) fn bytes(&self, id: FileNumber, range: std::ops::Range<usize>) -> Option<Vec<u8>> {
        Some(self.0.borrow_mut().file(id).ok()?.live.get(range)?.to_vec())
    }

    pub(super) fn edits(&self) -> usize {
        self.0.borrow().edits
    }

    pub(super) fn take_trace(&self, trace_reads: bool) -> Vec<(usize, Option<Call>, Crash)> {
        let mut disk = self.0.borrow_mut();
        disk.trace_reads = trace_reads;
        disk.trace.replace(Vec::new()).unwrap_or_default()
    }
}

impl Disk {
    fn crash(files: &BTreeMap<FileNumber, File>) -> Crash {
        let mut base = Image::new();
        let mut ops = Vec::new();
        for (&id, file) in files {
            base.insert(id, file.durable.clone());
            ops.extend(file.pending.iter().cloned().map(|op| (id, op)));
            if !file.flushed {
                ops.push((id, Op::LoseName));
            }
            if file.removed {
                ops.push((id, Op::Remove));
            }
        }
        Crash { base, ops }
    }

    fn step(&mut self, kind: Option<Call>) -> Result<(), Refusal> {
        self.call = self.call.saturating_add(1);
        self.edits = self.edits.saturating_add(usize::from(kind.is_some()));
        if kind.is_some() || self.trace_reads {
            self.record(kind);
        }
        if kind.is_some() && kind == self.fault_kind {
            self.fault_kind = None;
            return Err(Refusal::NoSpace);
        }
        match &self.fault {
            Some((call, refusal)) if *call == self.call => Err(refusal.clone()),
            _ => Ok(()),
        }
    }

    fn record(&mut self, kind: Option<Call>) {
        if let Some(trace) = &mut self.trace {
            trace.push((self.call, kind, Self::crash(&self.files)));
        }
    }

    fn file(&mut self, id: FileNumber) -> Result<&mut File, Refusal> {
        self.files
            .get_mut(&id)
            .filter(|file| !file.removed)
            .ok_or(Refusal::NotFound)
    }
}

impl FileInventory for Files {
    fn present(&self) -> Vec<FileNumber> {
        self.0
            .borrow()
            .files
            .iter()
            .filter_map(|(&id, file)| (!file.removed).then_some(id))
            .collect()
    }
}

impl FileLayer for Files {
    fn len(&mut self, file: FileNumber) -> Result<u64, Refusal> {
        let mut disk = self.0.borrow_mut();
        disk.step(None)?;
        Ok(disk.file(file)?.live.len() as u64)
    }

    fn read(&mut self, file: FileNumber, at: u64, out: &mut [u8]) -> Result<(), Refusal> {
        let mut disk = self.0.borrow_mut();
        disk.step(None)?;
        let live = &disk.file(file)?.live;
        let at = usize::try_from(at).map_err(|_| Refusal::ShortRead)?;
        let bytes = live
            .get(at..)
            .and_then(|tail| tail.get(..out.len()))
            .ok_or(Refusal::ShortRead)?;
        out.copy_from_slice(bytes);
        Ok(())
    }

    fn write(&mut self, file: FileNumber, at: u64, bytes: &[u8]) -> Result<(), Refusal> {
        let mut disk = self.0.borrow_mut();
        let result = disk.step(Some(Call::Write));
        if bytes.is_empty() {
            return result.and(disk.file(file).map(|_| ()));
        }
        if !matches!(result, Ok(()) | Err(Refusal::NoSpace)) {
            return result;
        }
        let at = extent(at, bytes.len())?;
        let file = disk.file(file)?;
        let visible = if result.is_err() {
            let cut = (at + bytes.len() - 1) / SECTOR * SECTOR;
            &bytes[..cut.saturating_sub(at)]
        } else {
            bytes
        };
        if !visible.is_empty() {
            write(Rc::make_mut(&mut file.live), at, visible);
        }
        file.pending.push(Op::Write(at, bytes.into()));
        result
    }

    fn truncate(&mut self, file: FileNumber, len: u64) -> Result<(), Refusal> {
        let mut disk = self.0.borrow_mut();
        disk.step(Some(Call::Truncate))?;
        let file = disk.file(file)?;
        let len = extent(len, 0)?;
        Rc::make_mut(&mut file.live).resize(len, 0);
        file.pending.push(Op::Resize(len));
        Ok(())
    }

    fn flush(&mut self, file: FileNumber) -> Result<(), Refusal> {
        let mut disk = self.0.borrow_mut();
        let result = disk.step(Some(Call::Flush));
        disk.record(Some(Call::InsideFlush));
        result?;
        let file = disk.file(file)?;
        if !file.pending.is_empty() {
            file.durable = file.live.clone();
            file.pending.clear();
        }
        file.flushed = true;
        Ok(())
    }
}

fn extent(at: u64, len: usize) -> Result<usize, Refusal> {
    let at = usize::try_from(at).map_err(|_| Refusal::NoSpace)?;
    at.checked_add(len)
        .filter(|&end| end <= MAX_FILE)
        .map(|_| at)
        .ok_or(Refusal::NoSpace)
}
