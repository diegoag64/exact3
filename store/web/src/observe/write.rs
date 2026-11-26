//! Opt-in write measurements for the real-file comparison.

use exact_store_files::FileNumber;
use std::{cell::RefCell, collections::BTreeMap, time::Instant};

#[derive(Clone, Copy, Debug)]
pub enum Cause {
    Log,
    Rows,
    Freeze,
    Job,
    Read,
    Write,
    Checksum,
    Sync,
    Slice,
    InlineSlice,
}

const CAUSES: usize = Cause::InlineSlice as usize + 1;

#[derive(Clone, Copy, Debug, Default)]
pub struct Work {
    pub bytes: u64,
    pub calls: u64,
    pub nanos: u64,
    pub max_nanos: u64,
}

#[derive(Debug)]
pub struct Job {
    pub file: FileNumber,
    pub reason: &'static str,
    pub driver: &'static str,
    pub inputs: Vec<u64>,
    pub frozen: u64,
    pub output: Option<u64>,
    pub published_by: Option<&'static str>,
    pub work: [Work; CAUSES],
}

pub struct Reading {
    pub work: [Work; CAUSES],
    pub jobs: BTreeMap<FileNumber, Job>,
    pub drivers: BTreeMap<&'static str, [Work; CAUSES]>,
    driver: &'static str,
    current: Option<FileNumber>,
    row: fn(&[u8], &[u8]),
}

thread_local! {
    static WRITE: RefCell<Option<Reading>> = const { RefCell::new(None) };
}

pub fn start(row: fn(&[u8], &[u8])) {
    WRITE.with(|reading| {
        assert!(reading
            .replace(Some(Reading {
                work: Default::default(),
                jobs: BTreeMap::new(),
                drivers: BTreeMap::new(),
                driver: "commit",
                current: None,
                row,
            }))
            .is_none());
    });
}

pub fn finish() -> Reading {
    WRITE.with(|reading| reading.take().expect("start the write profile first"))
}

pub fn driver(driver: &'static str) {
    WRITE.with_borrow_mut(|reading| {
        if let Some(reading) = reading {
            reading.driver = driver;
        }
    });
}

pub(crate) fn begin(
    file: FileNumber,
    reason: &'static str,
    inputs: impl Iterator<Item = u64>,
    frozen: u64,
) {
    WRITE.with_borrow_mut(|reading| {
        if let Some(reading) = reading {
            let job = Job {
                file,
                reason,
                driver: reading.driver,
                inputs: inputs.collect(),
                frozen,
                output: None,
                published_by: None,
                work: Default::default(),
            };
            assert!(reading.jobs.insert(file, job).is_none());
        }
    });
}

pub(crate) fn published(file: FileNumber, bytes: u64) {
    WRITE.with_borrow_mut(|reading| {
        if let Some(reading) = reading {
            if let Some(job) = reading.jobs.get_mut(&file) {
                job.output = Some(bytes);
                job.published_by = Some(reading.driver);
            }
        }
    });
}

pub(crate) fn row(key: &[u8], value: &[u8]) {
    let visit = WRITE.with_borrow(|reading| reading.as_ref().map(|reading| reading.row));
    if let Some(visit) = visit {
        visit(key, value);
    }
}

pub(crate) struct Active(Option<FileNumber>);

impl Drop for Active {
    fn drop(&mut self) {
        WRITE.with_borrow_mut(|reading| {
            if let Some(reading) = reading {
                reading.current = self.0;
            }
        });
    }
}

pub(crate) fn job(file: FileNumber) -> Active {
    Active(WRITE.with_borrow_mut(|reading| {
        reading.as_mut().and_then(|reading| {
            if reading.jobs.contains_key(&file) {
                reading.current.replace(file)
            } else {
                reading.current.take()
            }
        })
    }))
}

pub(crate) struct Span {
    start: Option<Instant>,
    cause: Cause,
    bytes: u64,
}

pub(crate) fn span(cause: Cause, bytes: u64) -> Span {
    Span {
        start: WRITE.with_borrow(|reading| reading.as_ref().map(|_| Instant::now())),
        cause,
        bytes,
    }
}

impl Span {
    pub(crate) fn bytes(mut self, bytes: u64) {
        self.bytes = bytes;
    }
}

impl Drop for Span {
    fn drop(&mut self) {
        let Some(start) = self.start else { return };
        let nanos = start.elapsed().as_nanos() as u64;
        let add = |work: &mut Work| {
            work.calls += 1;
            work.bytes += self.bytes;
            work.nanos += nanos;
            work.max_nanos = work.max_nanos.max(nanos);
        };
        WRITE.with_borrow_mut(|reading| {
            let reading = reading.as_mut().unwrap();
            let cause = self.cause as usize;
            add(&mut reading.work[cause]);
            add(&mut reading.drivers.entry(reading.driver).or_default()[cause]);
            if let Some(file) = reading.current {
                add(&mut reading.jobs.get_mut(&file).unwrap().work[cause]);
            }
        });
    }
}
