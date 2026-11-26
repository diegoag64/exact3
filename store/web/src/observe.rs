//! Exclusive read timings for the native comparison workload.

use std::{cell::Cell, time::Instant};

pub mod write;

#[derive(Clone, Copy)]
pub(crate) enum Part {
    Other,
    File,
    Checksum,
    Buffer,
    Decode,
    Index,
    Merge,
    Compare,
    Visitor,
}

const PARTS: usize = 9;

#[derive(Clone, Copy, Default)]
pub struct Reading {
    pub nanos: [u64; PARTS],
    pub spans: [u64; PARTS],
    pub runs: u64,
    pub merged_runs: u64,
}

#[derive(Clone, Copy)]
struct Clock {
    part: Part,
    since: Instant,
    reading: Reading,
}

thread_local! {
    static CLOCK: Cell<Option<Clock>> = const { Cell::new(None) };
}

pub fn start() {
    assert!(CLOCK
        .replace(Some(Clock {
            part: Part::Other,
            since: Instant::now(),
            reading: Reading::default(),
        }))
        .is_none());
}

pub fn finish() -> Reading {
    let mut clock = CLOCK.take().expect("start the read profile first");
    clock.reading.nanos[clock.part as usize] += clock.since.elapsed().as_nanos() as u64;
    clock.reading
}

fn switch(part: Part, count: bool) -> Option<Part> {
    let mut clock = CLOCK.get()?;
    let now = Instant::now();
    clock.reading.nanos[clock.part as usize] += (now - clock.since).as_nanos() as u64;
    clock.reading.spans[part as usize] += u64::from(count);
    clock.since = now;
    let previous = std::mem::replace(&mut clock.part, part);
    CLOCK.set(Some(clock));
    Some(previous)
}

pub(crate) struct Span(Option<Part>);

impl Drop for Span {
    fn drop(&mut self) {
        if let Some(previous) = self.0 {
            switch(previous, false);
        }
    }
}

pub(crate) fn span(part: Part) -> Span {
    Span(switch(part, true))
}

pub(crate) fn run() {
    if let Some(mut clock) = CLOCK.get() {
        clock.reading.runs += 1;
        CLOCK.set(Some(clock));
    }
}

pub(crate) fn merged_run() {
    if let Some(mut clock) = CLOCK.get() {
        clock.reading.merged_runs += 1;
        CLOCK.set(Some(clock));
    }
}
